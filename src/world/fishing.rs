// world/fishing.rs - Pêche (canne, attente, touche, butin) — module pur.
//
// Le module décrit l'**état** d'une partie de pêche, la physique du bouchon
// (`FishingHook`) et son avancement à 20 Hz. L'application l'instancie au
// lancer (`FishingState::start_cast_from_player` pour un lancer joueur avec
// position/vitesse initiales, `start_cast` pour un bouchon posé/ancré),
// appelle [`FishingState::tick_with_owner`] (ou [`FishingState::tick`]/

// [`FishingState::tick_with_water`] en test/hors monde) puis
// [`FishingState::catch`] quand le joueur ferre.
//
// ## Physique du bouchon (`FishingHook.tick`, 1.20.1)
//
// - lancer : position `yeux + direction horizontale × 0,3`, vitesse
//   `(-f3, clamp(-tan(pitch), -5, 5), -f2) × (0,6 / |v| + triangle(0,5,
//   0,0103365))` (un triangle indépendant par composante) ;
// - vol : gravité `-0,03` hors eau, traînée `0,92` par tick, collisions par
//   axe avec les blocs solides ; au sol ou en collision horizontale, la
//   vitesse est annulée et le bouchon est remonté après 1200 ticks ;
// - entrée dans l'eau : vitesse × `(0,3, 0,2, 0,3)`, état `BOBBING` ; la
//   surface est `floor(y) + 8/9`, le bouchon est rappelé vers elle
//   (`d0 × rand × 0,2`), traînée horizontale `0,9`, compteur
//   `outOfWaterTime` (0..10) qui coupe l'eau libre hors de l'eau ;
// - propriétaire : ligne remontée si le bouchon s'éloigne de plus de 32 blocs
//   (`distanceToSqr > 1024`).
//
// Ferror une entité (`FishingHook` en `HOOKED_IN_ENTITY`) : le bouchon
// s'arrête (`bobber_velocity = 0`, compteurs d'eau gelés) et suit l'ancre de
// l'entité ferrée (`getY(0.8)` : pieds + `0.8 × hauteur`) ; `retrieve` renvoie
// `3` pour un `ItemEntity` et `5` pour un mob (dégâts de canne appliqués par
// `ItemStack.hurt_with`), puis `pullEntity` ajoute `(joueur − bouchon) × 0,1`
// à la vélocité de la cible. Le test de collision et l'entité ciblée sont
// résolus par l'app (les entités vivent dans `App`) ; la ligne ne remonte que
// si la cible reste à portée du bouchon, sinon l'état redevient `FLYING`.
//
// `FishingHook.catchingFish` : l'attente, l'approche et la fenêtre de touche
// suivent l'ordre et les tirages Java (probabilité d'éclaboussure `f5`,
// `fishAngle += triangle(0, 9.188)`, contrôle du bloc d'eau sous chaque point
// d'effet, `nibble = nextInt(20, 40)`, pitch du son d'éclaboussure
// `1 + (rand − rand) × 0,4`). Les particules `FISHING` (`WakeParticle`),
// `BUBBLE` et `SPLASH` sont accumulées dans une file pure (`FishingParticle`,
// `take_particles`) avec les dispersions gaussiennes client de
// `ClientPacketListener.handleParticleEvent` sur un flux visuel séparé (aucun
// tirage supplémentaire sur le PRNG de jeu) ; `app::mobs::tick_fishing` les
// injecte dans le `ParticleSystem`.
//
// `shouldStopFishing` est complet : propriétaire absent (`owner == None`,
// `getPlayerOwner() == null`), propriétaire mort/retiré (`alive == false` via
// `tick_with_owner_and_rod_alive`), canne absente de la main principale et de
// la seconde main (`has_rod`), ou distance > 32 blocs. Toute la partie
// (physique du bouchon, compteurs d'attente/touche, PRNG de jeu et flux
// visuel `fx_rng`, particules en attente, pitch de touche, entité ferrée)
// est persistée dans `entities.json` (`SavedFishing`), avec repli sur les
// valeurs par défaut pour les anciennes sauvegardes.
// L'accroche est balayée le long du déplacement réel du bouchon
// (`bobber_prev_pos` → `bobber_pos`, AABB gonflée de 0,3) ; Vanilla teste le
// vecteur `position → position + deltaMovement` avant gravité et déplacement
// (écart < 1 tick de gravité). `fishAngle` est désormais persisté
// (`SavedFishing::fish_angle`).
//
// ## Règles Vanilla (1.20.1) reprises
//
// - attente : `100..=600` ticks, réduite de `100 × Lure` ticks (Lure I..III) ;
// - approche : `20..=80` ticks (`timeUntilHooked`) puis fenêtre de touche
//   `nibble` de `20..=40` ticks avant que le poisson ne s'échappe ;
// - butin : trois catégories — poisson (85), trésor (5, eau libre seulement),
//   déchet (10). Luck of the Sea **et** `Player.getLuck()` (attribut
//   `generic.luck` + effets Luck/Unluck) déplacent les poids par
//   `floor(weight + quality × luck)` (`fish: -1`, `treasure: +2`, `junk: -2`,
//   poids borné à 0), comme `FishingHook.retrieve` (`((float)this.luck +
//   player.getLuck())`) ;
// - les piles sont tirées des **tables de butin extraites**
//   (`gameplay/fishing/{fish,treasure,junk}`) via `minecraft_data::loot`,
//   avec `set_damage` (canne/arc), `set_count` (encre ×10),
//   `enchant_with_levels` (arc/canne/livre) et `set_potion` (fiole d'eau) ;
// - durabilité : 1 point par prise (64 max pour une canne) via
//   `ItemStack.hurt_with` (Solidité, `Unbreakable`) ; la canne casse quand la
//   durabilité est atteinte.
//
// Les catalogues publics ([`FISH_CATALOG`], etc.) servent de repli si les
// données JSON ne sont pas chargées et documentent les contenus attendus.

use cgmath::{InnerSpace, Vector3};

use crate::inventory::ItemStack;
use crate::minecraft_data::loot::{self, LootContext, LootDrop};
use crate::minecraft_data::ItemMeta;
use crate::world::chunk::BLOCK_WATER;
use crate::world::world::World;

/// Attente minimale avant la touche (ticks).
pub const MIN_WAIT_TICKS: u32 = 100;
/// Attente maximale avant la touche (ticks).
pub const MAX_WAIT_TICKS: u32 = 600;
/// Réduction d'attente par niveau de Lure (ticks).
pub const LURE_WAIT_REDUCTION: u32 = 100;
/// Délai minimal de la touche (ticks).
pub const MIN_BITE_TICKS: u32 = 20;
/// Délai maximal de la touche (ticks).
pub const MAX_BITE_TICKS: u32 = 80;
/// Fenêtre de touche minimale (`nibble`) avant fuite du poisson (ticks).
pub const MIN_NIBBLE_TICKS: u32 = 20;
/// Fenêtre de touche maximale (`nibble`) avant fuite du poisson (ticks).
pub const MAX_NIBBLE_TICKS: u32 = 40;
/// Durabilité maximale d'une canne non enchantée.
pub const ROD_MAX_DAMAGE: u16 = 64;
/// Points de durabilité consommés par une prise.
pub const ROD_DAMAGE_PER_CATCH: u16 = 1;
/// Gravité du bouchon hors eau (`FishingHook.tick` : `-0.03D`).
pub const BOBBER_GRAVITY: f32 = 0.03;
/// Traînée aérienne par tick (`FishingHook.tick` : `scale(0.92D)`).
pub const BOBBER_DRAG: f32 = 0.92;
/// Distance maximale propriétaire → bouchon (blocs, `distanceToSqr > 1024`).
pub const MAX_OWNER_DISTANCE: f32 = 32.0;
/// Hauteur de surface d'une source d'eau (`WaterFluid.getHeight` = 8/9).
pub const WATER_SURFACE_HEIGHT: f32 = 8.0 / 9.0;
/// Durée au sol avant remontée automatique (`FishingHook` : 1200 ticks).
pub const MAX_GROUND_LIFE: u32 = 1200;
/// Largeur de l'AABB du bouchon (`EntityType.FISHING_BOBBER.sized(0.25F, 0.25F)`).
pub const BOBBER_WIDTH: f32 = 0.25;
/// Hauteur de l'AABB du bouchon (`EntityType.FISHING_BOBBER`).
pub const BOBBER_HEIGHT: f32 = 0.25;

/// Catalogue de poissons (table `gameplay/fishing/fish`).
pub const FISH_CATALOG: &[&str] = &["cod", "salmon", "tropical_fish", "pufferfish"];
/// Catalogue de trésors (table `gameplay/fishing/treasure`).
pub const TREASURE_CATALOG: &[&str] = &[
    "bow",
    "book",
    "enchanted_book",
    "fishing_rod",
    "name_tag",
    "nautilus_shell",
    "saddle",
];
/// Catalogue de déchets (table `gameplay/fishing/junk`).
pub const JUNK_CATALOG: &[&str] = &[
    "lily_pad",
    "leather_boots",
    "leather",
    "bone",
    "potion",
    "string",
    "fishing_rod",
    "bowl",
    "stick",
    "ink_sac",
    "tripwire_hook",
    "rotten_flesh",
    "bamboo",
];

/// Catégorie de butin de pêche (`FishingHook` : 3 sous-tables).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FishingCategory {
    Fish,
    Treasure,
    Junk,
}

impl FishingCategory {
    /// Nom de la table de butin extraite.
    pub fn loot_table(self) -> &'static str {
        match self {
            FishingCategory::Fish => "gameplay/fishing/fish",
            FishingCategory::Treasure => "gameplay/fishing/treasure",
            FishingCategory::Junk => "gameplay/fishing/junk",
        }
    }

    /// Catalogue de repli / documentation.
    pub fn catalog(self) -> &'static [&'static str] {
        match self {
            FishingCategory::Fish => FISH_CATALOG,
            FishingCategory::Treasure => TREASURE_CATALOG,
            FishingCategory::Junk => JUNK_CATALOG,
        }
    }
}

/// Type d'entité ferrée par le bouchon (`FishingHook.hookedIn`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HookedEntityKind {
    /// `ItemEntity` : `retrieve` renvoie `3` (3 points de durabilité).
    Item,
    /// Mob vivant (`LivingEntity`) : `retrieve` renvoie `5` (5 points).
    Mob,
}

impl HookedEntityKind {
    /// Code de retour `FishingHook.retrieve` (`i`), utilisé par
    /// `FishingRodItem.use` comme montant de `hurtAndBreak`.
    pub fn retrieve_code(self) -> u16 {
        match self {
            HookedEntityKind::Item => 3,
            HookedEntityKind::Mob => 5,
        }
    }
}

/// Résultat d'une remontée avec la pile réelle (`reel_with_rod_meta`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FishingReel {
    /// Ce que le bouchon ramenait.
    pub kind: ReelKind,
    /// La canne a cassé pendant l'usure.
    pub rod_broken: bool,
}

/// Nature de la remontée (`FishingHook.retrieve`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReelKind {
    /// Entité ferrée (`i = 3` item / `5` mob) : `pullEntity` + cadence.
    Hooked(HookedEntityKind),
    /// Bouchon posé au sol sans prise (`i = 2`).
    Ground,
    /// Ligne en vol sans prise (`i = 0`).
    Empty,
}

/// Type de particule `FishingHook.catchingFish` (Vanilla `ParticleTypes`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FishingParticleKind {
    /// `ParticleTypes.BUBBLE` (`BubbleParticle`).
    Bubble,
    /// `ParticleTypes.FISHING` (`WakeParticle`).
    Fishing,
    /// `ParticleTypes.SPLASH` (`SplashParticle`).
    Splash,
}

/// Particule de pêche prête à être injectée dans le `ParticleSystem` de rendu
/// (position et vitesse déjà résolues comme côté client Vanilla).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FishingParticle {
    pub kind: FishingParticleKind,
    pub position: Vector3<f32>,
    pub velocity: Vector3<f32>,
}

/// Événements de pêche (son, particules, HUD) pour l'application.
#[derive(Debug, Clone, PartialEq)]
pub enum FishingEvent {
    /// Le bouchon vient de se poser / l'attente commence.
    Cast,
    /// Fin de l'attente : éclaboussure (le poisson approche).
    Splash,
    /// Touche : le joueur peut ferrer.
    Bite,
    /// Une prise a été remontée.
    Catch(FishingCatch),
    /// Le joueur a remonté la ligne sans prise.
    Reel,
    /// La canne a cassé.
    RodBroke,
}

/// Résultat d'une prise.
#[derive(Debug, Clone, PartialEq)]
pub struct FishingCatch {
    pub category: FishingCategory,
    pub loot: Vec<ItemStack>,
    /// Métadonnées latérales de chaque pile (`set_damage` : canne/arc usés ;
    /// `enchant_with_levels` : arc, canne et livre enchantés). Même longueur
    /// que [`Self::loot`] ; `None` = pile sans métadonnée.
    pub loot_meta: Vec<Option<ItemMeta>>,
    pub xp: u32,
    pub rod_broken: bool,
}

/// État d'une partie de pêche.
#[derive(Debug, Clone)]
pub struct FishingState {
    /// Ligne lancée.
    pub cast: bool,
    /// Ticks restants avant l'approche du poisson.
    pub wait_ticks: u32,
    /// Ticks restants avant la touche (`0` = touche en cours).
    pub bite_ticks: u32,
    /// Fenêtre de touche (`nibble`, `20..=40`) : le poisson mord puis
    /// s'échappe si le joueur ne ferre pas à temps.
    pub nibble_ticks: u32,
    /// Niveau de Lure utilisé pour le tirage d'attente en cours (permet de
    /// recalculer l'attente si la canne enchantée est synchronisée après le
    /// lancer).
    pub wait_lure: u8,
    /// Position du bouchon (monde).
    pub bobber_pos: Vector3<f32>,
    /// Position du bouchon au début du dernier déplacement (segment balayé
    /// pour l'accroche des entités, `ProjectileUtil.getHitResultOnMoveVector`).
    pub bobber_prev_pos: Vector3<f32>,
    /// Vitesse courante du bouchon (blocs/tick).
    pub bobber_velocity: Vector3<f32>,
    /// Physique active (lancer joueur) ; `false` = bouchon ancré (`start_cast`).
    pub bobber_physics: bool,
    /// État `BOBBING` du bouchon (posé sur l'eau).
    pub bobber_bobbing: bool,
    /// Compteur `outOfWaterTime` (0..10) pour `calculateOpenWater`.
    pub bobber_out_of_water: u8,
    /// Ticks passés au sol (`life`, remontée à 1200).
    pub bobber_life: u32,
    /// Niveau de Lure (0-3) : réduit l'attente.
    pub lure: u8,
    /// Niveau de Luck of the Sea (0-3) : déplace les poids de butin.
    pub luck: u8,
    /// `Player.getLuck()` au moment de la prise (attribut `generic.luck` +
    /// effets Luck/Unluck), ajouté au niveau de Luck of the Sea comme
    /// `FishingHook.retrieve` (`(float)this.luck + player.getLuck()`).
    pub player_luck: f32,
    /// Eau libre autour du bouchon (condition du trésor).
    pub in_open_water: bool,
    /// Durabilité consommée sur la canne.
    pub rod_damage: u16,
    /// Durabilité maximale de la canne.
    pub rod_max_damage: u16,
    /// La canne a cassé (état terminal jusqu'à réarmement).
    pub rod_broken: bool,
    /// PRNG déterministe (xorshift, même famille que le reste du moteur).
    pub rng: u32,
    /// Dernière catégorie tirée (diagnostic/HUD).
    pub last_category: Option<FishingCategory>,
    /// Entité ferrée (`FishingHook.hookedIn`), `None` = état `FLYING`/`BOBBING`.
    pub hooked_entity: Option<HookedEntityKind>,
    /// `FishingHook.fishAngle` (degrés) : direction de l'approche du poisson.
    pub fish_angle: f32,
    /// Flux visuel séparé (gaussiennes des paquets de particules client) :
    /// ne touche jamais au PRNG de jeu `rng`.
    fx_rng: u32,
    /// Particules émises depuis le dernier drainage (`take_particles`).
    pending_particles: Vec<FishingParticle>,
    /// Dernier pitch du son `entity.fishing_bobber.splash`
    /// (`1 + (rand − rand) × 0,4`), lu par l'app au moment de `Bite`.
    bite_sound_pitch: f32,
}

impl Default for FishingState {
    fn default() -> Self {
        Self::new(0, 0, 0x5EED_F15A)
    }
}

impl FishingState {
    /// Nouvelle partie de pêche. `seed` doit être non nul (0 remplacé).
    pub fn new(lure: u8, luck: u8, seed: u32) -> Self {
        Self {
            cast: false,
            wait_ticks: 0,
            bite_ticks: 0,
            nibble_ticks: 0,
            wait_lure: 0,
            bobber_pos: Vector3::new(0.0, 0.0, 0.0),
            bobber_prev_pos: Vector3::new(0.0, 0.0, 0.0),
            bobber_velocity: Vector3::new(0.0, 0.0, 0.0),
            bobber_physics: false,
            bobber_bobbing: false,
            bobber_out_of_water: 0,
            bobber_life: 0,
            lure: lure.min(3),
            luck: luck.min(3),
            player_luck: 0.0,
            in_open_water: false,
            rod_damage: 0,
            rod_max_damage: ROD_MAX_DAMAGE,
            rod_broken: false,
            rng: if seed == 0 { 0xA5A5_5A5A } else { seed },
            last_category: None,
            hooked_entity: None,
            fish_angle: 0.0,
            fx_rng: if seed == 0 { 0x9E37_79B9 } else { seed ^ 0x85EB_CA6B },
            pending_particles: Vec::new(),
            bite_sound_pitch: 1.0,
        }
    }

    /// Canne avec une durabilité maximale explicite (`Item.getMaxDamage`).
    pub fn with_rod_damage(mut self, max_damage: u16) -> Self {
        self.rod_max_damage = max_damage.max(1);
        self
    }

    /// Lance la ligne à `bobber_pos`. Faux si une ligne est déjà lancée ou si
    /// la canne est cassée.
    pub fn start_cast(&mut self, bobber_pos: Vector3<f32>) -> bool {
        if self.cast || self.rod_broken {
            return false;
        }
        self.cast = true;
        self.bobber_pos = bobber_pos;
        self.bobber_prev_pos = bobber_pos;
        self.wait_lure = self.lure;
        self.wait_ticks = self.roll_wait_ticks();
        self.bite_ticks = 0;
        self.nibble_ticks = 0;
        self.in_open_water = false;
        // `start_cast` reste un bouchon ancré (tests, sauvegarde) : pas de
        // physique tant que `start_cast_from_player` n'a pas posé la vitesse.
        self.bobber_velocity = Vector3::new(0.0, 0.0, 0.0);
        self.bobber_physics = false;
        self.bobber_bobbing = false;
        self.bobber_out_of_water = 0;
        self.bobber_life = 0;
        self.hooked_entity = None;
        true
    }

    /// Lancer depuis un joueur (`new FishingHook(Player, Level, luck, lure)`).
    ///
    /// `eye` = position des yeux, `yaw`/`pitch` en degrés (convention caméra
    /// du moteur : `yaw = 0` vers +X, `pitch > 0` vers le bas). Initialise la
    /// position à `eye + avant_horizontal × 0,3` et la vitesse Vanilla, puis
    /// arme l'attente (même ordre de tirages RNG que le constructeur Java).
    pub fn start_cast_from_player(
        &mut self,
        eye: Vector3<f32>,
        yaw: f32,
        pitch: f32,
    ) -> bool {
        if self.cast || self.rod_broken {
            return false;
        }
        let yaw_rad = yaw.to_radians();
        let flat_x = yaw_rad.cos();
        let flat_z = yaw_rad.sin();
        let pitch_rad = pitch.to_radians();
        // `tan(±90°)` en f32 bascule de signe : borner explicitement à ±5.
        let y_raw = if pitch >= 90.0 {
            -5.0
        } else if pitch <= -90.0 {
            5.0
        } else {
            (-pitch_rad.tan()).clamp(-5.0, 5.0)
        };
        let raw = Vector3::new(flat_x, y_raw, flat_z);
        let len = raw.magnitude().max(1.0e-6);
        // `random.triangle(0.5D, 0.0103365D)` : trois tirages indépendants.
        let mut triangle = |rng: &mut u32| {
            0.5 + 0.0103365
                * (crate::entity::rand01(rng) - crate::entity::rand01(rng))
        };
        let factor_x = 0.6 / len + triangle(&mut self.rng);
        let factor_y = 0.6 / len + triangle(&mut self.rng);
        let factor_z = 0.6 / len + triangle(&mut self.rng);
        let velocity = Vector3::new(
            raw.x * factor_x,
            raw.y * factor_y,
            raw.z * factor_z,
        );
        let start = Vector3::new(
            eye.x + flat_x * 0.3,
            eye.y,
            eye.z + flat_z * 0.3,
        );
        if !self.start_cast(start) {
            return false;
        }
        self.bobber_velocity = velocity;
        self.bobber_physics = true;
        true
    }

    /// Synchronise la chance du joueur (`Player.getLuck()`) utilisée au
    /// tirage de la prise (catégorie et table, `FishingHook.retrieve`).
    pub fn sync_player_luck(&mut self, luck: f32) {
        self.player_luck = luck;
    }

    /// Chance totale de pêche : niveau de Luck of the Sea + chance du joueur,
    /// sans plafond (Vanilla : `(float)this.luck + player.getLuck()`).
    pub fn total_luck(&self) -> f32 {
        self.luck as f32 + self.player_luck
    }

    /// Synchronise Lure et Luck of the Sea depuis la canne tenue
    /// (`EnchantmentHelper.getFishingSpeedBonus` / `getFishingLuckBonus`).
    ///
    /// Si l'attente en cours a été tirée avec un autre niveau de Lure (le
    /// lancer précède la synchronisation du premier tick), elle est retirée
    /// avec le nouveau niveau. Le butin n'est jamais encore tiré à ce stade :
    /// Luck ne sert qu'au moment de [`Self::catch`].
    pub fn sync_rod_enchantments(&mut self, lure: u8, luck: u8) {
        let lure = lure.min(3);
        let luck = luck.min(3);
        self.luck = luck;
        if self.lure != lure {
            self.lure = lure;
            if self.cast && self.wait_ticks > 0 && self.wait_lure != lure {
                self.wait_lure = lure;
                self.wait_ticks = self.roll_wait_ticks();
            }
        }
    }

    /// Remonte la ligne. Réinitialise l'attente, sans durabilité perdue.
    pub fn reel_in(&mut self) -> Option<FishingEvent> {
        if !self.cast {
            return None;
        }
        self.reset_line();
        Some(FishingEvent::Reel)
    }

    /// Vrai si le bouchon est accroché à une entité (`HOOKED_IN_ENTITY`).
    pub fn is_hooked(&self) -> bool {
        self.cast && self.hooked_entity.is_some()
    }

    /// Accroche le bouchon à une entité (`FishingHook.onHitEntity`) : autorisé
    /// seulement en vol (`FLYING`), pas en `BOBBING` ni déjà accroché.
    /// Retourne vrai si l'état a changé (`HOOKED_IN_ENTITY`).
    pub fn hook_entity(&mut self, kind: HookedEntityKind, anchor: Vector3<f32>) -> bool {
        if !self.cast
            || !self.bobber_physics
            || self.bobber_bobbing
            || self.hooked_entity.is_some()
        {
            return false;
        }
        self.hooked_entity = Some(kind);
        self.bobber_pos = anchor;
        self.bobber_prev_pos = anchor;
        self.bobber_velocity = Vector3::new(0.0, 0.0, 0.0);
        true
    }

    /// Met à jour la position du bouchon sur l'ancre de l'entité ferrée
    /// (`setPos(hookedIn.getX(), hookedIn.getY(0.8), …)`).
    pub fn update_hooked_position(&mut self, anchor: Vector3<f32>) {
        if self.hooked_entity.is_some() {
            self.bobber_pos = anchor;
            self.bobber_prev_pos = anchor;
            self.bobber_velocity = Vector3::new(0.0, 0.0, 0.0);
        }
    }

    /// Libère l'entité ferrée (`setHookedEntity(null)`), le bouchon reprend
    /// son vol (`currentState = FLYING`).
    pub fn clear_hooked_entity(&mut self) {
        self.hooked_entity = None;
        self.bobber_velocity = Vector3::new(0.0, 0.0, 0.0);
    }

    /// Vrai quand la touche est en cours et que [`Self::catch`] peut aboutir.
    pub fn is_biting(&self) -> bool {
        self.cast
            && self.hooked_entity.is_none()
            && self.wait_ticks == 0
            && self.bite_ticks == 0
    }

    /// Attente tirée dans `100..=600`, moins `100 × Lure`.
    ///
    /// Vanilla (`FishingHook.catchingFish`) retire `lureSpeed × 20 × 5` ; si
    /// le résultat est `<= 0`, le tirage est refait au tick suivant. On
    /// reproduit ce comportement en refaisant le tirage jusqu'à obtenir une
    /// attente strictement positive.
    pub fn roll_wait_ticks(&mut self) -> u32 {
        loop {
            let base = MIN_WAIT_TICKS
                + crate::entity::rand_int(&mut self.rng, MAX_WAIT_TICKS - MIN_WAIT_TICKS + 1);
            let reduced = base as i32 - self.lure as i32 * LURE_WAIT_REDUCTION as i32;
            if reduced > 0 {
                return reduced as u32;
            }
        }
    }

    /// Délai d'approche du poisson tiré dans `20..=80`
    /// (`timeUntilHooked`).
    pub fn roll_bite_ticks(&mut self) -> u32 {
        MIN_BITE_TICKS + crate::entity::rand_int(&mut self.rng, MAX_BITE_TICKS - MIN_BITE_TICKS + 1)
    }

    /// Fenêtre de touche tirée dans `20..=40` (`nibble`).
    pub fn roll_nibble_ticks(&mut self) -> u32 {
        MIN_NIBBLE_TICKS
            + crate::entity::rand_int(&mut self.rng, MAX_NIBBLE_TICKS - MIN_NIBBLE_TICKS + 1)
    }

    /// Un tick avec lecture de l'eau autour du bouchon.
    ///
    /// Le bouchon est « dans l'eau » si la case courante ou celle juste en
    /// dessous est de l'eau (comme un bouchon qui flotte à la surface). L'eau
    /// libre est calculée sur une zone 5×5 (condition Vanilla du trésor).
    pub fn tick(&mut self, world: &World) -> Vec<FishingEvent> {
        // Sans propriétaire fourni : le bouchon est traité comme tenu par un
        // pêcheur vivant à sa position (physique/particules pures de test).
        let owner = Some(self.bobber_pos);
        self.tick_with_owner(world, owner)
    }

    /// Un tick avec lecture du monde et contrôle de distance au propriétaire.
    ///
    /// `owner` est la position du joueur (pieds) pour `shouldStopFishing` :
    /// au-delà de [`MAX_OWNER_DISTANCE`], la ligne est remontée. La physique
    /// du bouchon n'est active que si le lancer vient de
    /// [`Self::start_cast_from_player`].
    pub fn tick_with_owner(
        &mut self,
        world: &World,
        owner: Option<Vector3<f32>>,
    ) -> Vec<FishingEvent> {
        self.tick_with_owner_and_rod(world, owner, true)
    }

    /// Comme [`Self::tick_with_owner`], avec le test `has_rod` de
    /// `FishingHook.shouldStopFishing` : une canne doit être tenue en main
    /// principale **ou** en seconde main (`Items.FISHING_ROD`), sinon la ligne
    /// est remontée silencieusement (`discard()`, sans son ni usure).
    pub fn tick_with_owner_and_rod(
        &mut self,
        world: &World,
        owner: Option<Vector3<f32>>,
        has_rod: bool,
    ) -> Vec<FishingEvent> {
        self.tick_with_owner_and_rod_alive(world, owner, has_rod, true)
    }

    /// Comme [`Self::tick_with_owner_and_rod`], avec `alive` = `Player.isAlive()`
    /// (`!isRemoved() && isAlive()` dans `FishingHook.shouldStopFishing`) : un
    /// propriétaire mort/retiré fait remonter la ligne silencieusement.
    pub fn tick_with_owner_and_rod_alive(
        &mut self,
        world: &World,
        owner: Option<Vector3<f32>>,
        has_rod: bool,
        alive: bool,
    ) -> Vec<FishingEvent> {
        if !self.cast {
            return Vec::new();
        }
        if self.should_stop_fishing_alive(owner, has_rod, alive) {
            self.reset_line();
            return Vec::new();
        }
        // `HOOKED_IN_ENTITY` : le bouchon est collé à l'entité ferrée, vitesse
        // nulle et compteurs gelés jusqu'à ce que l'app la libère.
        if self.hooked_entity.is_some() {
            self.bobber_velocity = Vector3::new(0.0, 0.0, 0.0);
            return Vec::new();
        }
        if self.bobber_physics && self.tick_bobber_physics(world) {
            return Vec::new();
        }
        if !self.cast {
            return Vec::new();
        }
        let in_water = block_at_bobber(world, &self.bobber_pos) == BLOCK_WATER;
        if in_water {
            self.in_open_water = open_water(world, &self.bobber_pos);
            self.catching_fish(Some(world))
        } else {
            self.in_open_water = false;
            Vec::new()
        }
    }

    /// `FishingHook.shouldStopFishing` : la ligne doit être remontée si le
    /// propriétaire est absent (`getPlayerOwner() == null`), s'éloigne de plus
    /// de 32 blocs (`distanceToSqr > 1024`) ou ne tient plus de canne
    /// (`has_rod` faux). Variante historique : propriétaire réputé vivant.
    pub fn should_stop_fishing(&self, owner: Option<Vector3<f32>>, has_rod: bool) -> bool {
        self.should_stop_fishing_alive(owner, has_rod, true)
    }

    /// Variante complète de `FishingHook.shouldStopFishing(Player)` incluant
    /// `!player.isRemoved() && player.isAlive()`.
    pub fn should_stop_fishing_alive(
        &self,
        owner: Option<Vector3<f32>>,
        has_rod: bool,
        alive: bool,
    ) -> bool {
        let Some(owner) = owner else {
            return true;
        };
        if !alive || !has_rod {
            return true;
        }
        let d = owner - self.bobber_pos;
        d.magnitude2() > MAX_OWNER_DISTANCE * MAX_OWNER_DISTANCE
    }

    /// Physique d'un tick (`FishingHook.tick`). Renvoie `true` si le bouchon
    /// vient d'entrer dans l'eau (l'état passe en `BOBBING` et le tick Vanilla
    /// s'arrête là, sans avancer les compteurs de pêche).
    fn tick_bobber_physics(&mut self, world: &World) -> bool {
        let in_water = block_at(world, &self.bobber_pos) == BLOCK_WATER;
        if !self.bobber_bobbing && in_water {
            self.bobber_velocity.x *= 0.3;
            self.bobber_velocity.y *= 0.2;
            self.bobber_velocity.z *= 0.3;
            self.bobber_bobbing = true;
            return true;
        }
        if self.bobber_bobbing {
            let bx = self.bobber_pos.x.floor();
            let by = self.bobber_pos.y.floor();
            let bz = self.bobber_pos.z.floor();
            // Colonne d'eau : la surface visée est le haut de la colonne
            // d'eau contiguë (`top + 8/9`), pas le haut du bloc local quand
            // le bouchon est immergé profondément (stabilité de la flottaison).
            let surface = if in_water {
                water_surface_height(world, bx as i32, by as i32, bz as i32)
            } else {
                by
            };
            let mut d0 = self.bobber_pos.y + self.bobber_velocity.y - surface;
            if d0.abs() < 0.01 {
                d0 += d0.signum() * 0.1;
            }
            self.bobber_velocity.x *= 0.9;
            self.bobber_velocity.z *= 0.9;
            self.bobber_velocity.y -=
                d0 * crate::entity::rand01(&mut self.rng) * 0.2;
            if in_water {
                self.bobber_out_of_water =
                    self.bobber_out_of_water.saturating_sub(1);
            } else {
                self.bobber_out_of_water =
                    (self.bobber_out_of_water + 1).min(10);
            }
        }
        if !in_water {
            self.bobber_velocity.y -= BOBBER_GRAVITY;
        }
        self.bobber_prev_pos = self.bobber_pos;
        let (on_ground, horizontal_collision) = self.move_bobber(world);
        if !self.bobber_bobbing && (on_ground || horizontal_collision) {
            self.bobber_velocity = Vector3::new(0.0, 0.0, 0.0);
        }
        self.bobber_velocity *= BOBBER_DRAG;
        if on_ground {
            self.bobber_life = self.bobber_life.saturating_add(1);
            if self.bobber_life >= MAX_GROUND_LIFE {
                self.reset_line();
            }
        } else {
            self.bobber_life = 0;
        }
        false
    }

    /// Déplacement avec collisions balayées sur les **formes réelles** des
    /// blocs (`Entity.move(MoverType.SELF, ...)` d'un `FishingHook`, AABB
    /// `0,25 × 0,25` comme `EntityType.FISHING_BOBBER`).
    ///
    /// Le balayage continu ([`crate::physics::collision::sweep_movement`])
    /// remplace l'ancienne boîte pleine approchée : dalles, escaliers,
    /// clôtures (hauteur 1,5) et ouvertures sont respectés, et un lancer rapide
    /// ne traverse plus un bloc entre deux pas. Les drapeaux `on_ground` /
    /// `horizontal_collision` suivent `Entity.move` (Y puis axe horizontal
    /// dominant) et la vitesse bloquée est annulée sur le même axe.
    fn move_bobber(&mut self, world: &World) -> (bool, bool) {
        let p = self.bobber_pos;
        let v = self.bobber_velocity;
        let aabb = crate::physics::collision::Aabb::new(
            cgmath::Point3::new(p.x, p.y, p.z),
            BOBBER_WIDTH,
            BOBBER_HEIGHT,
        );
        let delta = crate::physics::collision::sweep_movement(world, &aabb, v);
        let horizontal =
            (delta.x - v.x).abs() > crate::physics::EPSILON
                || (delta.z - v.z).abs() > crate::physics::EPSILON;
        let vertical_blocked = (delta.y - v.y).abs() > crate::physics::EPSILON;
        let on_ground = v.y < 0.0 && vertical_blocked;
        self.bobber_pos = Vector3::new(p.x + delta.x, p.y + delta.y, p.z + delta.z);
        self.bobber_velocity = Vector3::new(
            delta.x,
            if vertical_blocked { 0.0 } else { delta.y },
            delta.z,
        );
        (on_ground, horizontal)
    }

    /// Un tick sans monde (tests, serveur sans chunks chargés). Le bloc sous
    /// chaque point d'effet est considéré comme de l'eau.
    pub fn tick_with_water(&mut self, in_water: bool) -> Vec<FishingEvent> {
        if !self.cast || !in_water || self.hooked_entity.is_some() {
            return Vec::new();
        }
        self.catching_fish(None)
    }

    /// Ferre et remonte le butin. `None` si la touche n'est pas en cours.
    ///
    /// Consomme [`ROD_DAMAGE_PER_CATCH`] sur [`Self::rod_damage`] ; la canne
    /// casse à `rod_max_damage`.
    pub fn catch(&mut self) -> Option<FishingCatch> {
        let mut caught = self.take_catch()?;
        self.damage_rod(ROD_DAMAGE_PER_CATCH);
        caught.rod_broken = self.rod_broken;
        Some(caught)
    }

    /// Comme [`Self::catch`], mais applique la durabilité à la pile de canne
    /// réelle (`ItemStack.damage`) et vide la pile si elle casse. Variante
    /// sans métadonnée : ignore Solidité/`Unbreakable` (cf.
    /// [`Self::catch_with_rod_meta`] pour le chemin fidèle `hurtAndBreak`).
    pub fn catch_with_rod(&mut self, rod: &mut ItemStack) -> Option<FishingCatch> {
        let mut rng = 0u32;
        self.catch_with_rod_meta(rod, None, &mut rng)
    }

    /// `FishingHook.retrieve` → `ItemStack.hurtAndBreak(1, player, …)` :
    /// applique [`ROD_DAMAGE_PER_CATCH`] via [`ItemStack::hurt_with`] avec la
    /// métadonnée de la canne (`Unbreakable` annule, Solidité tire
    /// `1/(niveau+1)` par point) et le PRNG `rng` ; la pile est vidée
    /// (`shrink(1)`) et passe à la durabilité maximale si elle casse.
    pub fn catch_with_rod_meta(
        &mut self,
        rod: &mut ItemStack,
        meta: Option<&ItemMeta>,
        rng: &mut u32,
    ) -> Option<FishingCatch> {
        let mut caught = self.take_catch()?;
        if rod.is_empty() {
            self.rod_broken = true;
        } else {
            let before = rod.damage;
            let broke = rod.hurt_with(ROD_DAMAGE_PER_CATCH, meta, rng);
            if broke {
                rod.count = 0;
                rod.damage = rod.max_damage();
                self.rod_broken = true;
            } else if rod.damage == before {
                // Solidité/`Unbreakable` : aucun point appliqué, pile intacte.
                rod.damage = before;
            }
            self.rod_damage = rod.damage;
        }
        caught.rod_broken = self.rod_broken;
        Some(caught)
    }

    /// `FishingRodItem.use` quand le joueur remonte sans prise : applique
    /// l'usure `FishingHook.retrieve` (`2` au sol, `3` item ferré, `5` mob
    /// ferré, `0` en vol) et réinitialise la ligne. Retourne `None` si aucune
    /// ligne n'est lancée.
    pub fn reel_with_rod_meta(
        &mut self,
        rod: &mut ItemStack,
        meta: Option<&ItemMeta>,
        rng: &mut u32,
    ) -> Option<FishingReel> {
        if !self.cast {
            return None;
        }
        let kind = if let Some(hooked) = self.hooked_entity {
            ReelKind::Hooked(hooked)
        } else if self.bobber_life > 0 {
            // `onGround()` : le compteur `life` n'est incrémenté qu'au sol.
            ReelKind::Ground
        } else {
            ReelKind::Empty
        };
        let amount = match kind {
            ReelKind::Hooked(hooked) => hooked.retrieve_code(),
            ReelKind::Ground => 2,
            ReelKind::Empty => 0,
        };
        self.reset_line();
        if amount > 0 {
            self.apply_rod_stack_damage(rod, meta, rng, amount);
        }
        Some(FishingReel {
            kind,
            rod_broken: self.rod_broken,
        })
    }

    /// `ItemStack.hurtAndBreak(amount, player, …)` sur la pile de canne :
    /// décrémente la durabilité via `hurt_with` (Solidité/`Unbreakable`) et
    /// vide la pile en cas de casse.
    fn apply_rod_stack_damage(
        &mut self,
        rod: &mut ItemStack,
        meta: Option<&ItemMeta>,
        rng: &mut u32,
        amount: u16,
    ) -> bool {
        if rod.is_empty() {
            self.rod_broken = true;
            return true;
        }
        let before = rod.damage;
        let broke = rod.hurt_with(amount, meta, rng);
        if broke {
            rod.count = 0;
            rod.damage = rod.max_damage();
            self.rod_broken = true;
        } else if rod.damage == before {
            rod.damage = before;
        }
        self.rod_damage = rod.damage;
        broke
    }

    fn take_catch(&mut self) -> Option<FishingCatch> {
        if !self.is_biting() {
            return None;
        }
        let luck = self.total_luck();
        let category = roll_category_with_luck(&mut self.rng, luck, self.in_open_water);
        let drops = roll_loot_drops_with_luck(category, luck, self.in_open_water, &mut self.rng);
        let (loot, loot_meta): (Vec<ItemStack>, Vec<Option<ItemMeta>>) = drops
            .into_iter()
            .map(|drop| (drop.stack, drop.meta))
            .unzip();
        let xp = 1 + crate::entity::rand_int(&mut self.rng, 6);
        self.last_category = Some(category);
        self.reset_line();
        Some(FishingCatch {
            category,
            loot,
            loot_meta,
            xp,
            rod_broken: self.rod_broken,
        })
    }

    /// Applique des dégâts à la canne ; renvoie vrai si elle casse.
    pub fn damage_rod(&mut self, amount: u16) -> bool {
        if self.rod_broken {
            return true;
        }
        self.rod_damage = self.rod_damage.saturating_add(amount);
        if self.rod_damage >= self.rod_max_damage {
            self.rod_broken = true;
            self.cast = false;
        }
        self.rod_broken
    }

    /// Réarme une canne cassée (nouvelle canne donnée par l'inventaire).
    pub fn replace_rod(&mut self, max_damage: u16) {
        self.rod_damage = 0;
        self.rod_max_damage = max_damage.max(1);
        self.rod_broken = false;
    }

    fn reset_line(&mut self) {
        self.cast = false;
        self.wait_ticks = 0;
        self.bite_ticks = 0;
        self.nibble_ticks = 0;
        self.in_open_water = false;
        self.bobber_velocity = Vector3::new(0.0, 0.0, 0.0);
        self.bobber_physics = false;
        self.bobber_bobbing = false;
        self.bobber_out_of_water = 0;
        self.bobber_life = 0;
        self.hooked_entity = None;
        self.fish_angle = 0.0;
        self.bobber_prev_pos = self.bobber_pos;
        self.pending_particles.clear();
    }

    /// Pitch du dernier son d'éclaboussure de touche
    /// (`1 + (rand − rand) × 0,4`, `FishingHook.catchingFish`).
    pub fn bite_sound_pitch(&self) -> f32 {
        self.bite_sound_pitch
    }

    /// Rétablit le pitch de touche persisté (`SavedFishing`).
    pub fn set_bite_sound_pitch(&mut self, pitch: f32) {
        self.bite_sound_pitch = pitch;
    }

    /// PRNG du flux visuel séparé (gaussiennes des particules client).
    pub fn visual_rng(&self) -> u32 {
        self.fx_rng
    }

    /// Rétablit le PRNG du flux visuel persisté (`SavedFishing`).
    pub fn set_visual_rng(&mut self, rng: u32) {
        self.fx_rng = if rng == 0 { 0x9E37_79B9 } else { rng };
    }

    /// Réinjecte des particules persistées avant le premier tick après
    /// chargement (même ordre que la file d'origine).
    pub fn restore_particles(&mut self, particles: Vec<FishingParticle>) {
        self.pending_particles = particles;
    }

    /// Instantané de la file de particules sans la vider (persistance).
    pub fn particles_snapshot(&self) -> &[FishingParticle] {
        &self.pending_particles
    }

    /// Drains les particules de pêche accumulées depuis le dernier appel.
    pub fn take_particles(&mut self) -> Vec<FishingParticle> {
        std::mem::take(&mut self.pending_particles)
    }

    /// `ServerLevel.sendParticles` + `ClientPacketListener.handleParticleEvent` :
    /// `count == 0` envoie une particule à la position exacte avec la vitesse
    /// `maxSpeed × (xDist, yDist, zDist)` ; `count > 0` tire pour chaque
    /// particule 3 gaussiennes d'offset puis 3 gaussiennes de vitesse.
    #[allow(clippy::too_many_arguments)]
    fn send_particle_packet(
        &mut self,
        kind: FishingParticleKind,
        x: f32,
        y: f32,
        z: f32,
        count: i32,
        x_dist: f32,
        y_dist: f32,
        z_dist: f32,
        max_speed: f32,
    ) {
        if count <= 0 {
            self.pending_particles.push(FishingParticle {
                kind,
                position: Vector3::new(x, y, z),
                velocity: Vector3::new(
                    max_speed * x_dist,
                    max_speed * y_dist,
                    max_speed * z_dist,
                ),
            });
            return;
        }
        for _ in 0..count {
            let dx = crate::entity::next_gaussian(&mut self.fx_rng) * x_dist;
            let dy = crate::entity::next_gaussian(&mut self.fx_rng) * y_dist;
            let dz = crate::entity::next_gaussian(&mut self.fx_rng) * z_dist;
            let vx = crate::entity::next_gaussian(&mut self.fx_rng) * max_speed;
            let vy = crate::entity::next_gaussian(&mut self.fx_rng) * max_speed;
            let vz = crate::entity::next_gaussian(&mut self.fx_rng) * max_speed;
            self.pending_particles.push(FishingParticle {
                kind,
                position: Vector3::new(x + dx, y + dy, z + dz),
                velocity: Vector3::new(vx, vy, vz),
            });
        }
    }

    /// `FishingHook.catchingFish` (1.20.1, l. 276-347) : avance l'attente,
    /// l'approche ou la fenêtre de touche et émet les particules/sons.
    /// `world == None` (tests purs) considère le bloc sous chaque point
    /// d'effet comme de l'eau.
    fn catching_fish(&mut self, world: Option<&World>) -> Vec<FishingEvent> {
        let mut events = Vec::new();
        let is_water = |x: f32, y: f32, z: f32| -> bool {
            match world {
                Some(w) => {
                    w.get_block_world(x.floor() as i32, y.floor() as i32, z.floor() as i32)
                        == BLOCK_WATER
                }
                None => true,
            }
        };
        // Java : `if (this.nibble > 0) { --nibble; ... }`
        if self.nibble_ticks > 0 {
            self.nibble_ticks -= 1;
            if self.nibble_ticks == 0 {
                self.wait_lure = self.lure;
                self.wait_ticks = self.roll_wait_ticks();
            }
            return events;
        }
        if self.bite_ticks > 0 {
            self.bite_ticks -= 1;
            if self.bite_ticks > 0 {
                // `fishAngle += random.triangle(0.0, 9.188)`
                let r1 = crate::entity::rand01(&mut self.rng);
                let r2 = crate::entity::rand01(&mut self.rng);
                self.fish_angle += (r1 - r2) * 9.188;
                let f = self.fish_angle.to_radians();
                let f1 = f.sin();
                let f2 = f.cos();
                let d0 = self.bobber_pos.x
                    + f1 * self.bite_ticks as f32 * 0.1;
                let d1 = self.bobber_pos.y.floor() + 1.0;
                let d2 = self.bobber_pos.z
                    + f2 * self.bite_ticks as f32 * 0.1;
                if is_water(d0, d1 - 1.0, d2) {
                    if crate::entity::rand01(&mut self.rng) < 0.15 {
                        self.send_particle_packet(
                            FishingParticleKind::Bubble,
                            d0,
                            d1 - 0.1,
                            d2,
                            1,
                            f1,
                            0.1,
                            f2,
                            0.0,
                        );
                    }
                    let f3 = f1 * 0.04;
                    let f4 = f2 * 0.04;
                    self.send_particle_packet(
                        FishingParticleKind::Fishing,
                        d0,
                        d1,
                        d2,
                        0,
                        f4,
                        0.01,
                        -f3,
                        1.0,
                    );
                    self.send_particle_packet(
                        FishingParticleKind::Fishing,
                        d0,
                        d1,
                        d2,
                        0,
                        -f4,
                        0.01,
                        f3,
                        1.0,
                    );
                }
            } else {
                // Fin de `timeUntilHooked` : son d'éclaboussure + particules.
                let r1 = crate::entity::rand01(&mut self.rng);
                let r2 = crate::entity::rand01(&mut self.rng);
                self.bite_sound_pitch = 1.0 + (r1 - r2) * 0.4;
                let d3 = self.bobber_pos.y + 0.5;
                // `getBbWidth()` de `FishingHook` = 0.25 → `(int)(1 + 0.25·20)` = 6.
                let count = (1.0 + 0.25 * 20.0) as i32;
                self.send_particle_packet(
                    FishingParticleKind::Bubble,
                    self.bobber_pos.x,
                    d3,
                    self.bobber_pos.z,
                    count,
                    0.25,
                    0.0,
                    0.25,
                    0.2,
                );
                self.send_particle_packet(
                    FishingParticleKind::Fishing,
                    self.bobber_pos.x,
                    d3,
                    self.bobber_pos.z,
                    count,
                    0.25,
                    0.0,
                    0.25,
                    0.2,
                );
                self.nibble_ticks = self.roll_nibble_ticks();
                events.push(FishingEvent::Bite);
            }
            return events;
        }
        if self.wait_ticks > 0 {
            self.wait_ticks -= 1;
            let mut f5 = 0.15f32;
            if self.wait_ticks < 20 {
                f5 += (20 - self.wait_ticks) as f32 * 0.05;
            } else if self.wait_ticks < 40 {
                f5 += (40 - self.wait_ticks) as f32 * 0.02;
            } else if self.wait_ticks < 60 {
                f5 += (60 - self.wait_ticks) as f32 * 0.01;
            }
            if crate::entity::rand01(&mut self.rng) < f5 {
                let angle = crate::entity::rand01(&mut self.rng) * 360.0;
                let radius = 25.0 + crate::entity::rand01(&mut self.rng) * 35.0;
                let f6 = angle.to_radians();
                let d4 = self.bobber_pos.x + f6.sin() * radius * 0.1;
                let d5 = self.bobber_pos.y.floor() + 1.0;
                let d6 = self.bobber_pos.z + f6.cos() * radius * 0.1;
                if is_water(d4, d5 - 1.0, d6) {
                    let count = 2 + crate::entity::rand_int(&mut self.rng, 2) as i32;
                    self.send_particle_packet(
                        FishingParticleKind::Splash,
                        d4,
                        d5,
                        d6,
                        count,
                        0.1,
                        0.0,
                        0.1,
                        0.0,
                    );
                }
            }
            if self.wait_ticks == 0 {
                self.fish_angle = crate::entity::rand01(&mut self.rng) * 360.0;
                self.bite_ticks = self.roll_bite_ticks();
                events.push(FishingEvent::Splash);
            }
            return events;
        }
        // `else` Vanilla : tirage d'une nouvelle attente (Lure appliquée).
        self.wait_lure = self.lure;
        self.wait_ticks = self.roll_wait_ticks();
        events
    }
}

/// Poids Vanilla des catégories, modifiés par `Luck of the Sea`
/// (`weight + quality × luck`, borné à 0 ; trésor seulement en eau libre).
pub fn category_weights(luck: u8, open_water: bool) -> (u32, u32, u32) {
    category_weights_with_luck(luck.min(3) as f32, open_water)
}

/// Poids Vanilla des catégories pour une chance flottante (`quality × luck`
/// de `gameplay/fishing.json` : poisson 85/−1, trésor 5/+2, déchet 10/−2,
/// chaque poids `floor(weight + quality × luck)` borné à 0).
pub fn category_weights_with_luck(luck: f32, open_water: bool) -> (u32, u32, u32) {
    let weight = |base: f32, quality: f32| (base + quality * luck).floor().max(0.0) as u32;
    let fish = weight(85.0, -1.0);
    let junk = weight(10.0, -2.0);
    let treasure = if open_water { weight(5.0, 2.0) } else { 0 };
    (fish, treasure, junk)
}

/// Tirage pondéré d'une catégorie (déterministe pour un `rng` donné).
pub fn roll_category(rng: &mut u32, luck: u8, open_water: bool) -> FishingCategory {
    roll_category_with_luck(rng, luck.min(3) as f32, open_water)
}

/// Tirage pondéré d'une catégorie avec la chance totale (Luck of the Sea +
/// `Player.getLuck()`).
pub fn roll_category_with_luck(rng: &mut u32, luck: f32, open_water: bool) -> FishingCategory {
    let (fish, treasure, junk) = category_weights_with_luck(luck, open_water);
    let total = fish + treasure + junk;
    if total == 0 {
        return FishingCategory::Fish;
    }
    let mut pick = crate::entity::rand_int(rng, total);
    if pick < fish {
        return FishingCategory::Fish;
    }
    pick -= fish;
    if pick < treasure {
        return FishingCategory::Treasure;
    }
    FishingCategory::Junk
}

/// Tirage du butin d'une catégorie depuis les tables extraites, **avec**
/// métadonnées (`set_damage` sur canne/arc, `enchant_with_levels` sur
/// arc/canne/livre, `set_potion` sur la fiole d'eau, `set_count` sur l'encre).
/// Repli sur le catalogue si les données ne sont pas chargées.
///
/// `luck` et `open_water` sont portés par le contexte (la catégorie a déjà
/// été tirée par [`roll_category`]) ; `Luck of the Sea` y ajoute son niveau
/// comme `FishingHook.retrieve` (`luck + player.getLuck()`).
pub fn roll_loot_drops(
    category: FishingCategory,
    luck: u8,
    open_water: bool,
    rng: &mut u32,
) -> Vec<LootDrop> {
    roll_loot_drops_with_luck(category, luck.min(3) as f32, open_water, rng)
}

/// Variante de [`roll_loot_drops`] avec la chance totale flottante
/// (`Luck of the Sea + Player.getLuck()`, `LootContext.withLuck`).
pub fn roll_loot_drops_with_luck(
    category: FishingCategory,
    luck: f32,
    open_water: bool,
    rng: &mut u32,
) -> Vec<LootDrop> {
    let ctx = LootContext::bare()
        .with_luck(luck)
        .with_open_water(open_water)
        .with_meta_functions();
    let drops = loot::roll_drops(category.loot_table(), &ctx, rng);
    if !drops.is_empty() {
        return drops;
    }
    let catalog = category.catalog();
    if catalog.is_empty() {
        return Vec::new();
    }
    let idx = crate::entity::rand_int(rng, catalog.len() as u32) as usize;
    let name = catalog[idx];
    if let Some(id) = crate::minecraft_data::item_id_u16(name) {
        vec![LootDrop::stack_only(ItemStack::new_item(id, 1))]
    } else {
        Vec::new()
    }
}

/// Variante historique (piles seules), sans Luck/eau libre.
pub fn roll_loot(category: FishingCategory, rng: &mut u32) -> Vec<ItemStack> {
    roll_loot_drops(category, 0, true, rng)
        .into_iter()
        .map(|drop| drop.stack)
        .collect()
}

/// Volume d'appel du lancer (`FishingRodItem.use` : `playSound(..., 0.5F, …)`).
pub const ROD_SOUND_THROW_VOLUME: f32 = 0.5;
/// Volume d'appel de la remontée (`FishingRodItem.use` : `1.0F`).
pub const ROD_SOUND_RETRIEVE_VOLUME: f32 = 1.0;

/// Pitch Vanilla des sons de canne :
/// `0.4F / (random.nextFloat() * 0.4F + 0.8F)` (`FishingRodItem.use`).
pub fn rod_sound_pitch(rng: &mut u32) -> f32 {
    0.4 / (crate::entity::rand01(rng) * 0.4 + 0.8)
}

/// Collision ponctuelle du bouchon (boîte 0,25×0,25×0,25 centrée en x/z,
/// Surface absolue de la colonne d'eau contiguë contenant `(x, y, z)` : haut
/// du dernier bloc d'eau + `8/9` (`FlowingFluid.getHeight` d'un sommet de
/// colonne). `0` si le bloc n'est pas de l'eau.
fn water_surface_height(world: &World, x: i32, y: i32, z: i32) -> f32 {
    if block_at(world, &Vector3::new(x as f32, y as f32, z as f32)) != BLOCK_WATER {
        return 0.0;
    }
    let mut top = y;
    while block_at(world, &Vector3::new(x as f32, (top + 1) as f32, z as f32))
        == BLOCK_WATER
    {
        top += 1;
    }
    top as f32 + WATER_SURFACE_HEIGHT
}

fn block_at(world: &World, pos: &Vector3<f32>) -> u16 {
    world.get_block_world(
        pos.x.floor() as i32,
        pos.y.floor() as i32,
        pos.z.floor() as i32,
    )
}

fn block_at_bobber(world: &World, pos: &Vector3<f32>) -> u16 {
    let x = pos.x.floor() as i32;
    let y = pos.y.floor() as i32;
    let z = pos.z.floor() as i32;
    let current = world.get_block_world(x, y, z);
    if current == BLOCK_WATER {
        return current;
    }
    world.get_block_world(x, y - 1, z)
}

/// Type d'une zone d'eau (`FishingHook.OpenWaterType`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum OpenWaterType {
    Invalid,
    AboveWater,
    InsideWater,
}

/// `FishingHook.getOpenWaterTypeForBlock` : air ou nénuphar = au-dessus de
/// l'eau ; eau **source** (sans collision) = dans l'eau ; tout le reste est
/// invalide.
fn open_water_type_for_block(state: u16) -> OpenWaterType {
    if state == crate::world::chunk::BLOCK_AIR {
        return OpenWaterType::AboveWater;
    }
    let block = crate::world::block::block_of_state(state);
    let name = crate::minecraft_data::block_name(block);
    if name == "lily_pad" {
        return OpenWaterType::AboveWater;
    }
    // `FluidState.isSource()` : `level == 0` pour l'eau Vanilla, ou bloc
    // waterloggé (`waterlogged=true` → eau source) ; la forme de collision
    // doit être vide (`getCollisionShape(...).isEmpty()`).
    let water_source = (name == "water"
        && crate::world::block::property(state, "level") == Some("0"))
        || crate::world::block::property(state, "waterlogged") == Some("true");
    if water_source
        && crate::physics::collision::block_collision_boxes_for_state(state).is_empty()
    {
        return OpenWaterType::InsideWater;
    }
    OpenWaterType::Invalid
}

/// `FishingHook.getOpenWaterTypeForArea` : une zone 5×5 n'est valide que si
/// ses 25 blocs ont le **même** type.
fn open_water_type_for_area(world: &World, x: i32, y: i32, z: i32) -> OpenWaterType {
    let mut kind = None;
    for dx in -2..=2 {
        for dz in -2..=2 {
            let t = open_water_type_for_block(world.get_state_world(x + dx, y, z + dz));
            match kind {
                None => kind = Some(t),
                Some(k) if k == t => {}
                Some(_) => return OpenWaterType::Invalid,
            }
        }
    }
    kind.unwrap_or(OpenWaterType::Invalid)
}

/// Eau libre Vanilla (`FishingHook.calculateOpenWater`) : quatre couches
/// `y-1 ..= y+2`, chacune 5×5 homogène. La première couche doit être dans
/// l'eau ; une couche « au-dessus de l'eau » ne peut pas être suivie d'une
/// couche « dans l'eau ».
fn open_water(world: &World, pos: &Vector3<f32>) -> bool {
    let x = pos.x.floor() as i32;
    let y = pos.y.floor() as i32;
    let z = pos.z.floor() as i32;
    // Le bouchon peut flotter juste au-dessus de la case d'eau.
    let water_y = if world.get_block_world(x, y, z) == BLOCK_WATER {
        y
    } else if world.get_block_world(x, y - 1, z) == BLOCK_WATER {
        y - 1
    } else {
        return false;
    };

    let mut previous = OpenWaterType::Invalid;
    for dy in -1..=2 {
        let current = open_water_type_for_area(world, x, water_y + dy, z);
        match current {
            OpenWaterType::Invalid => return false,
            OpenWaterType::AboveWater => {
                if previous == OpenWaterType::Invalid {
                    return false;
                }
            }
            OpenWaterType::InsideWater => {
                if previous == OpenWaterType::AboveWater {
                    return false;
                }
            }
        }
        previous = current;
    }
    true
}

/// `AABB.clip(start, end)` : paramètre `t ∈ [0, 1]` de la première entrée du
/// segment `start → end` dans la boîte `[min, max]`, `None` si aucun contact
/// (méthode des dalles, arêtes/coins inclus). Un `start` déjà dans la boîte
/// renvoie `Some(0.0)` comme Vanilla.
pub fn clip_segment_aabb(
    start: Vector3<f32>,
    end: Vector3<f32>,
    min: cgmath::Point3<f32>,
    max: cgmath::Point3<f32>,
) -> Option<f32> {
    let d = end - start;
    let mut tmin = 0.0f32;
    let mut tmax = 1.0f32;
    for (s, dv, lo, hi) in [
        (start.x, d.x, min.x, max.x),
        (start.y, d.y, min.y, max.y),
        (start.z, d.z, min.z, max.z),
    ] {
        if dv.abs() < 1.0e-8 {
            if s < lo || s > hi {
                return None;
            }
        } else {
            let inv = 1.0 / dv;
            let mut t1 = (lo - s) * inv;
            let mut t2 = (hi - s) * inv;
            if t1 > t2 {
                std::mem::swap(&mut t1, &mut t2);
            }
            tmin = tmin.max(t1);
            tmax = tmax.min(t2);
            if tmin > tmax {
                return None;
            }
        }
    }
    Some(tmin)
}

/// Accroche balayée (`ProjectileUtil.getEntityHitResult`) : paramètre `t` du
/// segment `start → end` contre l'AABB `[min, max]` gonflée de `inflate`.
pub fn swept_aabb_hit(
    start: Vector3<f32>,
    end: Vector3<f32>,
    min: cgmath::Point3<f32>,
    max: cgmath::Point3<f32>,
    inflate: f32,
) -> Option<f32> {
    clip_segment_aabb(
        start,
        end,
        min - Vector3::new(inflate, inflate, inflate),
        max + Vector3::new(inflate, inflate, inflate),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::chunk::Chunk;
    use std::sync::{Arc, Mutex};

    fn data() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
    }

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

    fn set_water(world: &mut World, x: i32, y: i32, z: i32) {
        let water = crate::minecraft_data::id_by_name("water").expect("water");
        world.set_block_world(x, y, z, water);
    }

    fn stack_name(stack: &ItemStack) -> &'static str {
        if stack.item {
            crate::minecraft_data::item_name_by_id(stack.id as u32).unwrap_or("?")
        } else {
            crate::minecraft_data::block_name(stack.id)
        }
    }

    #[test]
    fn entite_ferree_physique_et_usure_retrieve() {
        data();
        let mut f = FishingState::new(0, 0, 5);
        let eye = Vector3::new(0.5, 64.0, 0.5);
        assert!(f.start_cast_from_player(eye, 0.0, 90.0));
        let anchor = Vector3::new(1.25, 65.0, 0.75);
        assert!(f.hook_entity(HookedEntityKind::Item, anchor));
        assert!(f.is_hooked());
        assert!(!f.is_biting(), "accroché : pas de touche");
        let wait = f.wait_ticks;
        assert!(f.tick_with_water(true).is_empty());
        assert_eq!(f.wait_ticks, wait, "compteurs d'eau gelés");
        let world = empty_world();
        f.tick(&world);
        assert_eq!(f.bobber_pos, anchor);
        assert_eq!(f.bobber_velocity, Vector3::new(0.0, 0.0, 0.0));
        // L'ancre suit l'entité.
        let moved = Vector3::new(1.5, 65.2, 0.9);
        f.update_hooked_position(moved);
        assert_eq!(f.bobber_pos, moved);
        // Une entité déjà accrochée ne peut pas être ré-accrochée.
        assert!(!f.hook_entity(HookedEntityKind::Mob, moved));
        // Libération : retour en vol (la ligne reste lancée).
        f.clear_hooked_entity();
        assert!(!f.is_hooked() && f.cast);

        // `retrieve` : 3 points pour un item ferré.
        let rod_id = crate::minecraft_data::item_id_by_name("fishing_rod").unwrap() as u16;
        let mut rod = ItemStack::new_item(rod_id, 1);
        let mut f = FishingState::new(0, 0, 5);
        assert!(f.start_cast_from_player(eye, 0.0, 90.0));
        assert!(f.hook_entity(HookedEntityKind::Item, anchor));
        let mut rng = 0x1234u32;
        let reel = f
            .reel_with_rod_meta(&mut rod, None, &mut rng)
            .expect("ligne lancée");
        assert_eq!(reel.kind, ReelKind::Hooked(HookedEntityKind::Item));
        assert_eq!(rod.damage, 3, "ItemEntity : hurtAndBreak(3)");
        assert!(!f.cast && !f.is_hooked());

        // Mob ferré : 5 points.
        let mut rod = ItemStack::new_item(rod_id, 1);
        let mut f = FishingState::new(0, 0, 5);
        assert!(f.start_cast_from_player(eye, 0.0, 90.0));
        assert!(f.hook_entity(HookedEntityKind::Mob, anchor));
        let reel = f
            .reel_with_rod_meta(&mut rod, None, &mut rng)
            .expect("ligne lancée");
        assert_eq!(reel.kind, ReelKind::Hooked(HookedEntityKind::Mob));
        assert_eq!(rod.damage, 5, "mob : hurtAndBreak(5)");

        // Bouchon posé au sol : 2 points.
        let mut rod = ItemStack::new_item(rod_id, 1);
        let mut f = FishingState::new(0, 0, 5);
        assert!(f.start_cast_from_player(eye, 0.0, 90.0));
        f.bobber_life = 1;
        let reel = f.reel_with_rod_meta(&mut rod, None, &mut rng).unwrap();
        assert_eq!(reel.kind, ReelKind::Ground);
        assert_eq!(rod.damage, 2, "au sol : hurtAndBreak(2)");

        // Ligne en vol sans prise : aucun point.
        let mut rod = ItemStack::new_item(rod_id, 1);
        let mut f = FishingState::new(0, 0, 5);
        assert!(f.start_cast_from_player(eye, 0.0, 90.0));
        let reel = f.reel_with_rod_meta(&mut rod, None, &mut rng).unwrap();
        assert_eq!(reel.kind, ReelKind::Empty);
        assert_eq!(rod.damage, 0, "en vol : hurtAndBreak(0)");

        // Canne cassée par l'usure de l'entité ferrée (64 max, 62 + 5).
        let mut rod = ItemStack::new_item(rod_id, 1);
        rod.damage = 62;
        let mut f = FishingState::new(0, 0, 5);
        assert!(f.start_cast_from_player(eye, 0.0, 90.0));
        assert!(f.hook_entity(HookedEntityKind::Mob, anchor));
        let reel = f.reel_with_rod_meta(&mut rod, None, &mut rng).unwrap();
        assert!(reel.rod_broken && f.rod_broken);
        assert_eq!(rod.count, 0);
        // `Unbreakable` annule l'usure.
        let mut rod = ItemStack::new_item(rod_id, 1);
        let mut meta = ItemMeta::new();
        meta.unbreakable = true;
        let mut f = FishingState::new(0, 0, 5);
        assert!(f.start_cast_from_player(eye, 0.0, 90.0));
        assert!(f.hook_entity(HookedEntityKind::Item, anchor));
        let reel = f.reel_with_rod_meta(&mut rod, Some(&meta), &mut rng).unwrap();
        assert!(!reel.rod_broken);
        assert_eq!(rod.damage, 0);
    }

    #[test]
    fn wait_bounds_and_lure_reduction() {
        for seed in 1..64u32 {
            let mut f = FishingState::new(0, 0, seed);
            assert!(f.start_cast(Vector3::new(0.5, 63.5, 0.5)));
            assert!(
                (MIN_WAIT_TICKS..=MAX_WAIT_TICKS).contains(&f.wait_ticks),
                "attente {} hors bornes",
                f.wait_ticks
            );
        }
        for seed in 1..64u32 {
            let mut f = FishingState::new(3, 0, seed);
            f.start_cast(Vector3::new(0.5, 63.5, 0.5));
            assert!(
                f.wait_ticks <= MAX_WAIT_TICKS - 3 * LURE_WAIT_REDUCTION,
                "Lure III : {} > 300",
                f.wait_ticks
            );
        }
    }

    #[test]
    fn bite_delay_is_twenty_to_eighty_ticks() {
        let mut f = FishingState::new(0, 0, 42);
        f.start_cast(Vector3::new(0.5, 63.5, 0.5));
        f.wait_ticks = 1;
        f.bite_ticks = 0;
        let events = f.tick_with_water(true);
        assert_eq!(events, vec![FishingEvent::Splash]);
        assert!((MIN_BITE_TICKS..=MAX_BITE_TICKS).contains(&f.bite_ticks));
        assert!(!f.is_biting());

        let mut ticks = 0;
        while !f.is_biting() {
            f.tick_with_water(true);
            ticks += 1;
            assert!(ticks <= MAX_BITE_TICKS + 1, "touche jamais atteinte");
        }
        assert!(
            (MIN_BITE_TICKS..=MAX_BITE_TICKS).contains(&ticks),
            "{ticks}"
        );
    }

    #[test]
    fn catch_requires_bite_and_returns_catalog_item() {
        data();
        let mut f = FishingState::new(0, 0, 99);
        f.start_cast(Vector3::new(0.5, 63.5, 0.5));
        assert!(f.catch().is_none(), "pas de prise sans touche");

        f.wait_ticks = 0;
        f.bite_ticks = 0;
        assert!(f.is_biting());
        let caught = f.catch().expect("prise");
        assert!(!f.cast, "la ligne est remontée");
        assert_eq!(caught.loot.len(), 1);
        let name = stack_name(&caught.loot[0]);
        assert!(
            caught.category.catalog().contains(&name),
            "{name} hors catalogue {:?}",
            caught.category.catalog()
        );
        assert!((1..=6).contains(&caught.xp));
        assert_eq!(f.rod_damage, ROD_DAMAGE_PER_CATCH);
    }

    #[test]
    fn loot_tables_cover_fish_treasure_and_junk() {
        data();
        for (category, catalog) in [
            (FishingCategory::Fish, FISH_CATALOG),
            (FishingCategory::Treasure, TREASURE_CATALOG),
            (FishingCategory::Junk, JUNK_CATALOG),
        ] {
            let mut rng = 0x1234_5678u32;
            let mut seen = 0usize;
            for _ in 0..200 {
                let stacks = roll_loot(category, &mut rng);
                assert_eq!(stacks.len(), 1, "{category:?}");
                let name = stack_name(&stacks[0]);
                assert!(
                    catalog.contains(&name),
                    "{category:?} : {name} hors catalogue"
                );
                seen += 1;
            }
            assert_eq!(seen, 200);
        }
    }

    #[test]
    fn treasure_requires_open_water() {
        let (fish, treasure, junk) = category_weights(0, false);
        assert_eq!((fish, treasure, junk), (85, 0, 10));
        let (_, treasure, _) = category_weights(3, true);
        assert_eq!(treasure, 11);
        let mut rng = 1u32;
        for _ in 0..5000 {
            assert_ne!(
                roll_category(&mut rng, 3, false),
                FishingCategory::Treasure,
                "trésor hors eau libre"
            );
        }
        let mut rng = 1u32;
        let mut saw = false;
        for _ in 0..5000 {
            saw |= roll_category(&mut rng, 3, true) == FishingCategory::Treasure;
        }
        assert!(saw, "trésor possible en eau libre");
    }

    #[test]
    fn rod_durability_breaks_and_rearms() {
        let mut f = FishingState::new(0, 0, 5).with_rod_damage(2);
        for i in 0..2 {
            f.start_cast(Vector3::new(0.5, 63.5, 0.5));
            f.wait_ticks = 0;
            f.bite_ticks = 0;
            let caught = f.catch().expect("prise");
            assert_eq!(caught.rod_broken, i == 1);
        }
        assert!(f.rod_broken);
        assert!(!f.start_cast(Vector3::new(0.5, 63.5, 0.5)), "canne cassée");
        f.replace_rod(ROD_MAX_DAMAGE);
        assert!(f.start_cast(Vector3::new(0.5, 63.5, 0.5)));
    }

    #[test]
    fn tick_reads_water_from_world_and_dry_bobber_waits() {
        let mut world = empty_world();
        // Eau sur 3 couches : `y-1` et `y` dans l'eau, `y+1`/`y+2` à l'air
        // (condition Vanilla des quatre couches de `calculateOpenWater`).
        for x in -2..=2 {
            for z in -2..=2 {
                for y in 61..=63 {
                    set_water(&mut world, x, y, z);
                }
            }
        }
        let mut f = FishingState::new(0, 0, 11);
        f.start_cast(Vector3::new(0.5, 63.5, 0.5));
        f.wait_ticks = 2;
        let events = f.tick(&world);
        assert_eq!(f.wait_ticks, 1);
        assert!(events.is_empty());
        assert!(f.in_open_water, "grande nappe d'eau = eau libre");

        // Un seul bloc d'eau peu profond : la couche `y-1` est de l'air, donc
        // la première couche « au-dessus de l'eau » invalide la zone.
        let mut shallow = empty_world();
        for x in -2..=2 {
            for z in -2..=2 {
                set_water(&mut shallow, x, 63, z);
            }
        }
        let mut g = FishingState::new(0, 0, 12);
        g.start_cast(Vector3::new(0.5, 63.5, 0.5));
        g.tick(&shallow);
        assert!(!g.in_open_water, "eau d'un bloc = pas d'eau libre");

        let dry = empty_world();
        f.tick(&dry);
        assert_eq!(f.wait_ticks, 1, "hors de l'eau, l'attente est figée");
    }

    #[test]
    fn catch_with_rod_applies_item_durability() {
        data();
        let rod_id = crate::minecraft_data::item_id_u16("fishing_rod").expect("fishing_rod");
        let mut rod = ItemStack::new_item(rod_id, 1);
        let mut f = FishingState::new(0, 0, 3);
        f.start_cast(Vector3::new(0.0, 63.5, 0.0));
        f.wait_ticks = 0;
        f.bite_ticks = 0;
        let caught = f.catch_with_rod(&mut rod).expect("prise");
        assert!(!caught.rod_broken);
        assert_eq!(rod.damage, 1);
    }

    #[test]
    fn catch_with_rod_unbreakable_et_solidite() {
        data();
        let rod_id = crate::minecraft_data::item_id_u16("fishing_rod").expect("fishing_rod");
        // `Unbreakable` : aucune usure, la canne reste entière.
        let mut rod = ItemStack::new_item(rod_id, 1);
        let mut f = FishingState::new(0, 0, 3);
        f.start_cast(Vector3::new(0.0, 63.5, 0.0));
        f.wait_ticks = 0;
        f.bite_ticks = 0;
        let unbreakable = ItemMeta {
            unbreakable: true,
            ..Default::default()
        };
        let mut rng = 12345u32;
        let caught = f
            .catch_with_rod_meta(&mut rod, Some(&unbreakable), &mut rng)
            .expect("prise");
        assert!(!caught.rod_broken);
        assert_eq!(rod.damage, 0, "Unbreakable annule hurtAndBreak");
        assert_eq!(f.rod_damage, 0);

        // Solidité III : sur 100 prises, environ 1/4 usent la canne (jamais
        // 100 % ni 0 % de façon déterministe pour ce PRNG).
        let mut rod2 = ItemStack::new_item(rod_id, 1);
        let mut meta = ItemMeta::default();
        meta.enchantments.push(crate::minecraft_data::EnchantmentInstance {
            id: "minecraft:unbreaking".to_string(),
            level: 3,
        });
        let mut damaged = 0u32;
        let mut rng2 = 42u32;
        for _ in 0..100 {
            let mut f2 = FishingState::new(0, 0, 3);
            f2.start_cast(Vector3::new(0.0, 63.5, 0.0));
            f2.wait_ticks = 0;
            f2.bite_ticks = 0;
            let before = rod2.damage;
            let caught = f2
                .catch_with_rod_meta(&mut rod2, Some(&meta), &mut rng2)
                .expect("prise");
            assert!(!caught.rod_broken);
            if rod2.damage > before {
                damaged += 1;
            }
        }
        assert!(
            (10..=45).contains(&damaged),
            "Solidité III : {damaged}/100 usures (≈ 25 %)"
        );
    }

    /// Chance totale = Luck of the Sea + `Player.getLuck()`, sans plafond :
    /// poids `floor(weight + quality × luck)` (poisson 85/−1, trésor 5/+2,
    /// déchet 10/−2) et prise qui utilise cette chance.
    #[test]
    fn chance_du_joueur_ajoutee_au_luck_of_the_sea() {
        data();
        assert_eq!(category_weights_with_luck(3.0, true), (82, 11, 4));
        assert_eq!(category_weights_with_luck(2.5, true), (82, 10, 5));
        assert_eq!(category_weights_with_luck(-2.0, true), (87, 1, 14));
        assert_eq!(category_weights_with_luck(3.0, false), (82, 0, 4));
        assert_eq!(category_weights(2, true), category_weights_with_luck(2.0, true));

        let mut f = FishingState::new(1, 2, 9);
        assert_eq!(f.total_luck(), 2.0);
        f.sync_player_luck(1.75);
        assert_eq!(f.player_luck, 1.75);
        assert_eq!(f.total_luck(), 3.75);

        // Prise : la catégorie et la table reçoivent la chance totale.
        let mut rod = ItemStack::new_item(
            crate::minecraft_data::item_id_by_name("fishing_rod").unwrap() as u16,
            1,
        );
        f.start_cast(Vector3::new(0.5, 63.5, 0.5));
        f.wait_ticks = 0;
        f.bite_ticks = 0;
        f.in_open_water = true;
        f.nibble_ticks = 5;
        f.sync_player_luck(5.0);
        assert_eq!(f.total_luck(), 7.0);
        let mut rng = 1234;
        let caught = f.catch_with_rod_meta(&mut rod, None, &mut rng).expect("prise");
        assert!(!caught.loot.is_empty());
        assert!(!f.cast);
    }

    #[test]
    fn particules_bulle_sillage_eclaboussure_et_pitch() {
        data();
        // Approche : `timeUntilHooked > 0` émet deux `FISHING` (count 0,
        // vitesses `(f4, 0.01, -f3)` et `(-f4, 0.01, f3)`), plus parfois une
        // `BUBBLE` (probabilité 0,15) ; sans aucun tirage sur le PRNG de jeu
        // pour les gaussiennes client (flux visuel séparé).
        let mut f = FishingState::new(0, 0, 7);
        f.start_cast(Vector3::new(0.5, 63.5, 0.5));
        f.wait_ticks = 0;
        f.bite_ticks = 2;
        f.fish_angle = 0.0;
        let rng_before = f.rng;
        let events = f.tick_with_water(true);
        assert!(events.is_empty());
        assert_eq!(f.bite_ticks, 1);
        let parts = f.take_particles();
        let fishing: Vec<_> = parts
            .iter()
            .filter(|p| p.kind == FishingParticleKind::Fishing)
            .collect();
        assert_eq!(fishing.len(), 2, "deux particules FISHING par tick d'approche");
        let f1 = f.fish_angle.to_radians().sin();
        let f2 = f.fish_angle.to_radians().cos();
        let expected_speed = f2 * 0.04;
        let expected_x = 0.5 + f1 * 1.0 * 0.1;
        let expected_z = 0.5 + f2 * 1.0 * 0.1;
        assert!(fishing.iter().all(|p| (p.position.x - expected_x).abs() < 1.0e-5));
        assert!(fishing.iter().all(|p| (p.position.z - expected_z).abs() < 1.0e-5));
        assert!(fishing.iter().all(|p| (p.velocity.y - 0.01).abs() < 1.0e-5));
        assert!(
            (fishing[0].velocity.x - expected_speed).abs() < 1.0e-4
                && (fishing[1].velocity.x + expected_speed).abs() < 1.0e-4
        );
        // Le PRNG de jeu a fait : triangle (2 tirages) + nextFloat 0,15 (1 tirage).
        assert_ne!(f.rng, rng_before);
        assert!(parts.iter().all(|p| !p.position.x.is_nan()));

        // Touche : `nibble = nextInt(20, 40)`, son `1 + (rand−rand)*0.4`,
        // 6 `BUBBLE` + 6 `FISHING` centrées sur le bouchon (+0,5 en Y).
        let mut g = FishingState::new(0, 0, 11);
        g.start_cast(Vector3::new(2.5, 64.5, 3.5));
        g.wait_ticks = 0;
        g.bite_ticks = 1;
        let events = g.tick_with_water(true);
        assert_eq!(events, vec![FishingEvent::Bite]);
        assert!(g.is_biting());
        assert!((MIN_NIBBLE_TICKS..=MAX_NIBBLE_TICKS).contains(&g.nibble_ticks));
        assert!((0.6 - 1.0e-4..=1.4 + 1.0e-4).contains(&g.bite_sound_pitch()));
        let parts = g.take_particles();
        assert_eq!(
            parts
                .iter()
                .filter(|p| p.kind == FishingParticleKind::Bubble)
                .count(),
            6
        );
        assert_eq!(
            parts
                .iter()
                .filter(|p| p.kind == FishingParticleKind::Fishing)
                .count(),
            6
        );
        for p in &parts {
            assert!((p.position.y - 65.0).abs() < 1.0);
            assert!(p.velocity.y.abs() <= 0.8, "vitesse maxSpeed 0,2 × gaussienne");
        }

        // Attente : les éclaboussures `SPLASH` sont probabilistes (`f5`) et
        // toutes les particules générées sont retirées par `take_particles`.
        let mut h = FishingState::new(0, 0, 3);
        h.start_cast(Vector3::new(0.5, 63.5, 0.5));
        h.wait_ticks = 25;
        let mut saw_splash = false;
        for _ in 0..25 {
            h.tick_with_water(true);
            for p in h.take_particles() {
                if p.kind == FishingParticleKind::Splash {
                    saw_splash = true;
                }
            }
        }
        assert!(saw_splash, "des SPLASH pendant l'attente");
        assert_eq!(h.wait_ticks, 0);
        assert!(h.bite_ticks > 0, "approche armée à la fin de l'attente");
    }

    #[test]
    fn particules_respectent_le_bloc_d_eau_du_monde() {
        data();
        let mut world = empty_world();
        // Bouchon hors d'une nappe d'eau : aucun `FISHING` n'est émis car le
        // bloc sous le point d'effet n'est pas de l'eau.
        let mut f = FishingState::new(0, 0, 7);
        f.start_cast(Vector3::new(10.5, 70.5, 10.5));
        f.wait_ticks = 0;
        f.bite_ticks = 2;
        let bobber = f.bobber_pos;
        f.tick_with_owner(&world, Some(bobber));
        assert!(f.take_particles().is_empty());

        // Même tick avec l'eau sous le bouchon : deux `FISHING`.
        for x in 14..=17 {
            for z in 14..=17 {
                for y in 68..=70 {
                    set_water(&mut world, x, y, z);
                }
            }
        }
        let mut g = FishingState::new(0, 0, 7);
        g.start_cast(Vector3::new(15.5, 70.5, 15.5));
        g.wait_ticks = 0;
        g.bite_ticks = 2;
        let bobber = g.bobber_pos;
        g.tick_with_owner(&world, Some(bobber));
        assert_eq!(
            g.take_particles()
                .iter()
                .filter(|p| p.kind == FishingParticleKind::Fishing)
                .count(),
            2
        );
    }

    #[test]
    fn nibble_window_lets_the_fish_escape() {
        let mut f = FishingState::new(0, 0, 21);
        f.start_cast(Vector3::new(0.5, 63.5, 0.5));
        f.wait_ticks = 0;
        f.bite_ticks = 1;
        let events = f.tick_with_water(true);
        assert_eq!(events, vec![FishingEvent::Bite], "fin de l'approche");
        assert!((MIN_NIBBLE_TICKS..=MAX_NIBBLE_TICKS).contains(&f.nibble_ticks));
        assert!(f.is_biting(), "fenêtre de touche ouverte");

        // Sans ferrage, le poisson s'échappe à la fin du `nibble` et une
        // nouvelle attente est tirée.
        let mut ticks = 0;
        while f.nibble_ticks > 0 {
            f.tick_with_water(true);
            ticks += 1;
            assert!(ticks <= MAX_NIBBLE_TICKS + 1);
        }
        assert!(!f.is_biting());
        assert!(f.wait_ticks > 0, "nouvelle attente après fuite");
    }

    #[test]
    fn sync_rod_enchantments_recomputes_wait_with_lure() {
        let mut f = FishingState::new(0, 0, 7);
        f.start_cast(Vector3::new(0.5, 63.5, 0.5));
        assert!(f.wait_ticks > 0);
        f.sync_rod_enchantments(3, 2);
        assert_eq!(f.lure, 3);
        assert_eq!(f.luck, 2);
        assert!(
            f.wait_ticks <= MAX_WAIT_TICKS - 3 * LURE_WAIT_REDUCTION,
            "Lure III synchronisé : {}",
            f.wait_ticks
        );
    }

    #[test]
    fn luck_weights_match_the_fishing_table_quality() {
        // `gameplay/fishing.json` : fish 85 (quality -1), junk 10 (-2),
        // treasure 5 (+2). En eau fermée, le trésor est filtré par la
        // condition `entity_properties` (poids 0).
        for luck in 0u8..=3 {
            let (fish, treasure, junk) = category_weights(luck, true);
            assert_eq!(fish, 85 - luck as u32);
            assert_eq!(junk, 10 - 2 * luck as u32);
            assert_eq!(treasure, 5 + 2 * luck as u32);
            let (fish, treasure, junk) = category_weights(luck, false);
            assert_eq!(fish, 85 - luck as u32);
            assert_eq!(junk, 10 - 2 * luck as u32);
            assert_eq!(treasure, 0);
        }
    }

    #[test]
    fn fishing_loot_is_deterministic_and_has_real_tables() {
        data();
        // Même graine → mêmes piles et mêmes métadonnées.
        let mut a = 0xDEAD_BEEFu32;
        let mut b = 0xDEAD_BEEFu32;
        let first = roll_loot_drops(FishingCategory::Treasure, 3, true, &mut a);
        let second = roll_loot_drops(FishingCategory::Treasure, 3, true, &mut b);
        assert_eq!(first, second);
        assert_eq!(a, b, "même nombre de tirages");

        // Le trésor réel contient des items de la table (arc, canne, livre,
        // nametag, selle, coquille) avec `set_damage`/`enchant_with_levels`.
        let mut saw_damage = false;
        let mut saw_enchant = false;
        let mut saw_book = false;
        let mut rng = 0x5EED_1234u32;
        for _ in 0..400 {
            for drop in roll_loot_drops(FishingCategory::Treasure, 3, true, &mut rng) {
                let name = stack_name(&drop.stack);
                assert!(
                    TREASURE_CATALOG.contains(&name),
                    "{name} hors table trésor"
                );
                if let Some(meta) = &drop.meta {
                    if !meta.enchantments.is_empty() {
                        saw_enchant = true;
                    }
                    if name == "enchanted_book" {
                        saw_book = true;
                    }
                }
                if drop.stack.damage > 0 {
                    saw_damage = true;
                    // `SetItemDamageFunction` : `damage = floor((1 − fraction)
                    // × max)` avec `fraction ∈ [0, 0.25]` → durabilité restante
                    // 75..100 %.
                    let max = drop.stack.max_damage() as u32;
                    assert!(
                        drop.stack.damage as u32 + 1 >= max * 3 / 4,
                        "set_damage 0..25 % : {}/{}",
                        drop.stack.damage,
                        max
                    );
                    assert!(drop.stack.damage as u32 <= max);
                }
            }
        }
        assert!(saw_damage, "set_damage sur canne/arc");
        assert!(saw_enchant, "enchant_with_levels sur le trésor");
        assert!(saw_book, "livre → livre enchanté");
    }

    #[test]
    fn junk_set_count_and_water_potion() {
        data();
        let mut saw_ink = false;
        let mut saw_potion = false;
        let mut rng = 0x0BAD_F00Du32;
        for _ in 0..2000 {
            for drop in roll_loot_drops(FishingCategory::Junk, 0, false, &mut rng) {
                let name = stack_name(&drop.stack);
                if name == "ink_sac" {
                    assert_eq!(drop.stack.count, 10, "set_count 10");
                    saw_ink = true;
                }
                if name == "potion" {
                    assert_eq!(
                        drop.meta.as_ref().and_then(|m| m.potion.as_deref()),
                        Some("water"),
                        "set_potion water"
                    );
                    saw_potion = true;
                }
            }
        }
        assert!(saw_ink, "encre ×10");
        assert!(saw_potion, "fiole d'eau");
    }

    #[test]
    fn bouchon_lance_physique_vol_eau_et_proprietaire() {
        let mut world = empty_world();
        let mut f = FishingState::new(0, 0, 77);
        let eye = Vector3::new(0.5, 68.0, 0.5);
        assert!(f.start_cast_from_player(eye, 0.0, 90.0));
        assert!(f.bobber_physics);
        assert!((f.bobber_pos.x - 0.8).abs() < 1e-4, "départ œil + 0,3 avant");
        let start = f.bobber_pos;
        let events = f.tick_with_owner(&world, Some(Vector3::new(0.5, 68.0, 0.5)));
        assert!(events.is_empty());
        assert!(f.bobber_pos.y < start.y, "la gravité fait tomber le bouchon");
        assert!(f.bobber_velocity.y < 0.0);

        // Bassin profond : le bouchon entre dans l'eau, flotte et la touche
        // avance.
        let mut pool = empty_world();
        for x in -8..=8 {
            for z in -8..=8 {
                for y in 60..=63 {
                    set_water(&mut pool, x, y, z);
                }
            }
        }
        let mut f = FishingState::new(0, 0, 77);
        assert!(f.start_cast_from_player(Vector3::new(0.5, 68.0, 0.5), 0.0, 90.0));
        let wait_before = f.wait_ticks;
        for _ in 0..160 {
            f.tick_with_owner(&pool, Some(Vector3::new(0.5, 68.0, 0.5)));
        }
        let expected_y = 63.0 + WATER_SURFACE_HEIGHT;
        assert!(f.bobber_bobbing, "état BOBBING");
        assert!(
            (f.bobber_pos.y - expected_y).abs() < 0.08,
            "surface de l'eau : y={} attendu {expected_y}",
            f.bobber_pos.y
        );
        assert!(
            f.wait_ticks < wait_before,
            "l'attente avance une fois dans l'eau"
        );

        // Éloignement du propriétaire (> 32 blocs) : la ligne se remonte.
        let mut f = FishingState::new(0, 0, 5);
        assert!(f.start_cast(Vector3::new(0.5, 63.5, 0.5)));
        f.tick_with_owner(&pool, Some(Vector3::new(100.0, 63.5, 0.5)));
        assert!(!f.cast, "ligne remontée au-delà de 32 blocs");

        // Bouchon posé au sol : la vie au sol avance et remonte à 1200 ticks.
        let mut ground = empty_world();
        for x in -4..=4 {
            for z in -4..=4 {
                ground.set_block_world(
                    x,
                    62,
                    z,
                    crate::minecraft_data::id_by_name("stone").unwrap(),
                );
            }
        }
        let mut f = FishingState::new(0, 0, 3);
        assert!(f.start_cast_from_player(Vector3::new(0.5, 64.0, 0.5), 0.0, 90.0));
        for _ in 0..40 {
            f.tick_with_owner(&ground, Some(Vector3::new(0.5, 64.0, 0.5)));
        }
        assert!(f.cast);
        assert!(f.bobber_life > 0, "compteur au sol");
        for _ in 0..1260 {
            if !f.cast {
                break;
            }
            f.tick_with_owner(&ground, Some(Vector3::new(0.5, 64.0, 0.5)));
        }
        assert!(!f.cast, "remontée automatique après 1200 ticks au sol");

        // Sans propriétaire ni physique (start_cast), le comportement ancré
        // historique reste inchangé.
        let mut anchored = FishingState::new(0, 0, 11);
        assert!(anchored.start_cast(Vector3::new(0.5, 63.5, 0.5)));
        let pos = anchored.bobber_pos;
        anchored.tick(&pool);
        assert_eq!(anchored.bobber_pos, pos);
    }

    /// Collisions sur les **formes réelles** : le bouchon s'arrête au sommet
    /// d'une clôture (1,5 bloc, Vanilla `FenceBlock`), pas à `y+1`, et sur une
    /// dalle (`0,5`).
    #[test]
    fn collision_formes_fines_cloture_et_dalle() {
        use crate::physics::collision::block_collision_boxes_for_state_at;
        let stone = crate::minecraft_data::id_by_name("stone").unwrap();
        let fence = crate::minecraft_data::id_by_name("oak_fence").unwrap();
        let mut world = empty_world();
        world.set_block_world(0, 60, 0, stone);
        world.set_block_world(0, 61, 0, fence);
        let fence_top = 61.0
            + block_collision_boxes_for_state_at(&world, 0, 61, 0)
                .iter()
                .map(|b| b[4])
                .fold(0.0f32, f32::max);
        assert!(
            fence_top > 62.0,
            "clôture Vanilla > 1 bloc (top {fence_top})"
        );
        let mut f = FishingState::new(0, 0, 5);
        f.start_cast(Vector3::new(0.5, 63.0, 0.5));
        f.bobber_pos = Vector3::new(0.5, 63.0, 0.5);
        f.bobber_velocity = Vector3::new(0.0, 0.0, 0.0);
        f.bobber_physics = true;
        f.bobber_bobbing = false;
        for _ in 0..60 {
            f.tick_with_owner(&world, Some(Vector3::new(0.5, 64.0, 0.5)));
        }
        assert!(
            (f.bobber_pos.y - fence_top).abs() < 0.02,
            "bouchon sur clôture : y={} attendu {fence_top}",
            f.bobber_pos.y
        );
        assert!(f.bobber_life > 0, "posé au sol sur la clôture");

        // Dalle : sommet à mi-bloc (ou celui de l'état par défaut).
        let mut slab_world = empty_world();
        let slab = crate::minecraft_data::id_by_name("oak_slab").unwrap();
        slab_world.set_block_world(0, 59, 0, stone);
        slab_world.set_block_world(0, 60, 0, slab);
        let slab_top = 60.0
            + block_collision_boxes_for_state_at(&slab_world, 0, 60, 0)
                .iter()
                .map(|b| b[4])
                .fold(0.0f32, f32::max);
        assert!(slab_top < 61.0, "dalle sous un bloc plein (top {slab_top})");
        let mut g = FishingState::new(0, 0, 6);
        g.start_cast(Vector3::new(0.5, 62.0, 0.5));
        g.bobber_pos = Vector3::new(0.5, 62.0, 0.5);
        g.bobber_velocity = Vector3::new(0.0, 0.0, 0.0);
        g.bobber_physics = true;
        g.bobber_bobbing = false;
        for _ in 0..60 {
            g.tick_with_owner(&slab_world, Some(Vector3::new(0.5, 64.0, 0.5)));
        }
        assert!(
            (g.bobber_pos.y - slab_top).abs() < 0.02,
            "bouchon sur dalle : y={} attendu {slab_top}",
            g.bobber_pos.y
        );
    }

    /// `shouldStopFishing` : sans canne (main + seconde main), la ligne est
    /// remontée sans usure ni événement ; avec canne, les compteurs avancent.
    #[test]
    fn should_stop_fishing_exige_une_canne() {
        data();
        let world = empty_world();
        let owner = Some(Vector3::new(0.5, 64.0, 0.5));
        let mut f = FishingState::new(0, 0, 5);
        assert!(f.start_cast_from_player(Vector3::new(0.5, 64.0, 0.5), 0.0, 90.0));
        assert!(!f.should_stop_fishing(owner, true));
        assert!(f.should_stop_fishing(owner, false));
        // Hors portée (> 32 blocs) : remontée.
        assert!(f.should_stop_fishing(Some(Vector3::new(100.0, 64.0, 0.5)), true));

        let events = f.tick_with_owner_and_rod(&world, owner, false);
        assert!(events.is_empty(), "discard silencieux");
        assert!(!f.cast, "ligne remontée quand la canne n'est plus tenue");
        assert_eq!(f.rod_damage, 0, "aucune usure à la remontée automatique");
        // Une canne toujours tenue : la ligne reste lancée.
        let mut g = FishingState::new(0, 0, 5);
        assert!(g.start_cast_from_player(Vector3::new(0.5, 64.0, 0.5), 0.0, 90.0));
        g.bobber_physics = false; // bouchon ancré : compteurs d'eau stables
        let wait_before = g.wait_ticks;
        g.wait_ticks = 3;
        g.tick_with_owner_and_rod(&world, owner, true);
        assert!(g.cast);
        assert_eq!(g.wait_ticks, 3, "ligne conservée : compteur inchangé hors eau");
        let _ = wait_before;
    }

    /// `FishingHook.tick` / `shouldStopFishing` : propriétaire absent
    /// (`getPlayerOwner() == null`) ou mort/retiré → la ligne est remontée
    /// silencieusement sans usure.
    #[test]
    fn proprietaire_absent_ou_mort_remonte_la_ligne() {
        data();
        let world = empty_world();
        let owner = Vector3::new(0.5, 64.0, 0.5);
        let mut f = FishingState::new(0, 0, 5);
        assert!(f.start_cast_from_player(owner, 0.0, 90.0));
        assert!(f.should_stop_fishing(None, true), "propriétaire absent");
        assert!(f.should_stop_fishing_alive(Some(owner), true, false));
        assert!(!f.should_stop_fishing_alive(Some(owner), true, true));
        let events = f.tick_with_owner_and_rod_alive(&world, Some(owner), true, false);
        assert!(events.is_empty());
        assert!(!f.cast, "ligne remontée à la mort du propriétaire");
        assert_eq!(f.rod_damage, 0, "aucune usure");
        let mut g = FishingState::new(0, 0, 5);
        assert!(g.start_cast_from_player(owner, 0.0, 90.0));
        g.tick_with_owner_and_rod(&world, None, true);
        assert!(!g.cast, "owner None remonte aussi la ligne");
    }

    /// Accroche balayée : un bouchon rapide qui traverse l'AABB entre deux
    /// positions accroche quand même l'entité, au paramètre d'entrée le plus
    /// proche ; un segment qui passe à côté ne touche rien.
    #[test]
    fn accroche_balayee_segment_aabb() {
        let min = cgmath::Point3::new(1.0, 64.0, 1.0);
        let max = cgmath::Point3::new(1.5, 66.0, 1.5);
        // Traversée en x de -1 vers 3 à y=65, z=1.2 : entrée dans l'AABB
        // gonflée de 0.3 à x=0.7 → t = (0.7 - (-1)) / 4 = 0.425.
        let t = swept_aabb_hit(
            Vector3::new(-1.0, 65.0, 1.2),
            Vector3::new(3.0, 65.0, 1.2),
            min,
            max,
            0.3,
        )
        .expect("le segment traverse l'entité");
        assert!((t - 0.425).abs() < 1.0e-5, "t={t}");
        // Segment au-dessus (y=67) : aucune intersection.
        assert!(swept_aabb_hit(
            Vector3::new(-1.0, 67.0, 1.2),
            Vector3::new(3.0, 67.0, 1.2),
            min,
            max,
            0.3
        )
        .is_none());
        // Départ déjà dans la boîte gonflée : t = 0.
        let t0 = swept_aabb_hit(
            Vector3::new(1.2, 65.0, 1.2),
            Vector3::new(2.0, 65.0, 1.2),
            min,
            max,
            0.3,
        )
        .unwrap();
        assert_eq!(t0, 0.0);
    }

    /// Le déplacement d'un tick du bouchon expose bien le segment balayé.
    #[test]
    fn positions_balayees_du_bouchon_mises_a_jour() {
        data();
        let world = empty_world();
        let mut f = FishingState::new(0, 0, 5);
        assert!(f.start_cast_from_player(Vector3::new(8.5, 70.0, 8.5), 0.0, 0.0));
        let start = f.bobber_pos;
        let vel_before = f.bobber_velocity;
        assert!(vel_before.x > 0.5);
        for _ in 0..3 {
            f.tick_with_owner_and_rod(&world, Some(Vector3::new(8.5, 70.0, 8.5)), true);
        }
        assert_ne!(f.bobber_pos, start);
        assert!(
            (f.bobber_pos - f.bobber_prev_pos).magnitude() > 0.1,
            "segment du dernier tick non nul"
        );
    }

}
