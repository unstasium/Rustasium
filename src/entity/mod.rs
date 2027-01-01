// entity/mod.rs - Entités du moteur :
//   - `ItemEntity` (items au sol, portage fidèle de `ItemEntity.java`) ;
//   - `mob` (P5a) : mobs vivants (physique + IA à buts) ;
//   - `ai` (P5d) : buts Vanilla par espèce (`goals_for`, 1.20.1) + fragments
//     de comportements (creeper, enderman, slime, araignée, mouton, poissons) ;
//   - `registry` : registre des mobs (dimensions, vitesse, PV, catégorie) ;
//   - `spawn` : apparition/disparition naturelles (caps Vanilla simplifiés) ;
//   - `pathfinding` (P5b) : A* borné (grille de nœuds, évitement de chute) et
//     suivi de chemin lissé (`Path`/`PathNavigation`) ;
//   - `drops` (P5b) : tables de butin des mobs (Vanilla 1.20.1) ;
//   - `breeding` (P5c léger) : blé, love mode, bébés (échelle 0.5) ;
//   - `health` (P5b) : [`PlayerHealth`], API de vie du joueur à câbler par
//     l'app (cf. doc de `health.rs` et `app::mobs`) ;
//   - `hunger` (lot faim) : `FoodData`, faim/saturation/exhaustion Vanilla
//     (`FoodData.java`) + table des aliments (`Foods.java`).
//
// Portage fidèle de `net.minecraft.world.entity.item.ItemEntity` (Minecraft Java 1.20.1) :
//   - gravité -0.04 / tick, poussée des courants d'eau/lave
//     (`Entity.updateInWaterStateAndDoFluidPushing` via
//     `physics::fluid::do_fluid_pushing`), nage/dérive de l'eau (`×0,99`,
//     `+0,0005` vertical si `vy < 0,06`, condition
//     `fluidHeight > eyeHeight - 0,11111111`) et de la lave (`×0,95`),
//     drag Y 0.98, friction horizontale au sol = friction_bloc * 0.98,
//     rebond amorti (deltaY * -0.5) au contact du sol ;
//   - `pickupDelay` par défaut de 10 ticks (0.5 s), décrémenté à chaque tick ;
//   - durée de vie 6000 ticks (5 min) ;
//   - hitbox 0.25 x 0.25 (EntityType.ITEM) ;
//   - apparition : `Block.popResource` (position bloc + 0.5 ± 0.25, y - hauteur/2,
//     vélocité aléatoire ~ ±0.1 en X/Z, +0.2 en Y) ;
//   - **fusion des piles voisines** (`ItemEntity.tick` :
//     `tickCount % (flag ? 2 : 40) == 0` quand la position a changé de bloc,
//     sinon 40 → `mergeWithNeighbours` / `tryToMerge` / `areMergable` / `merge`) :
//     même id d'item, même méta, total ≤ `maxStackSize`, fusion dans la pile qui
//     a le plus gros compte (à égalité la seconde absorbe la première),
//     `pickupDelay = max`, `age = min`, la pile vidée est retirée ;
//   - ramassage : `ItemEntity.playerTouch` lorsque l'AABB du joueur, gonflée (1.0, 0.5, 1.0),
//     intersecte celle de l'item et que `pickupDelay == 0` ;
//   - **dégâts** : `Entity.remainingFireTicks` (`Fire` NBT, défaut -1) —
//     brûlure `1,0` `in_fire` toutes les 20 ticks hors lave, `clearFire` dans
//     l'eau, `lavaHurt` (`4,0` + 15 s de feu), `BaseFireBlock.entityInside`
//     (`+1` tick / 8 s au passage par 0, `1,0`/`2,0` `in_fire`), `CactusBlock.
//     entityInside` (`1,0` `cactus`) et immunité au feu des objets
//     `ancient_debris`/`netherite_*` (`Item.isFireResistant`) ;
//     `ItemEntity.hurt` (`health` 5, troncature, `discard` à ≤ 0) ;
//   - explosions : `hurt_by_explosion` (étoile du Nether immunisée), appliqué
//     par l'app.
//
// Écarts documentés : `thrower` est modélisé par [`ItemOwner`] (joueur local
// ou mob : uid/espèce/bébé/UUID Java) pour les déclencheurs d'advancement
// `thrown_item_picked_up_by_player`/`_by_entity` et `Thrower` NBT ; `target`
// (`Owner` NBT, UUID Java de la cible de fusion/ramassage de `tryToMerge` et
// `playerTouch`) est porté par [`ItemEntity::target`] : seul le joueur dont
// l'UUID correspond peut ramasser une pile ciblée, et deux piles ne fusionnent
// que si leurs `target` sont égaux (`Objects.equals`) ;
// `noPhysics`/`moveTowardsClosestSpace` (entité coincée dans un bloc) et le
// compteur `tickCount` persisté (Vanilla ne le sauvegarde pas non plus) restent
// hors périmètre ; les sons `entity.generic.burn` de `lavaHurt` ne sont pas
// émis par ce module (aucune file de sons sur `ItemEntity`).

use crate::entity::registry::MobKind;
use crate::minecraft_data::ItemMeta;
use crate::physics::{self, Aabb, EPSILON};
use crate::world::world::World;
use cgmath::{Point3, Vector3};

pub mod ai;
pub mod armor_stand;
pub mod attributes;
pub mod boss;
pub mod breath;
pub mod breeding;
pub mod damage_source;
pub mod decoration;
pub mod drops;
pub mod effect;
pub mod enchant_effects;
pub mod experience;
pub mod falling_block;
pub mod health;
pub mod hunger;
pub mod leash;
pub mod lightning;
pub mod mob;
pub mod pathfinding;
pub mod registry;
pub mod shoulder;
pub mod sleep;
pub mod spawn;
pub mod villager;
pub mod xp_orb;

pub use health::PlayerHealth;

/// `Entity.ENTITY_COUNTER` (`Entity.java` 1.20.1) : compteur global d'IDs
/// runtime d'entités. `Entity.getId()` renvoie `++ENTITY_COUNTER` (jamais 0,
/// non persisté en NBT : réattribué à chaque chargement comme Vanilla).
static NEXT_ENTITY_ID: std::sync::atomic::AtomicI32 =
    std::sync::atomic::AtomicI32::new(1);

/// Alloue l'ID runtime suivant (`Entity.getId()`), strictement positif.
#[inline]
pub fn next_entity_id() -> i32 {
    NEXT_ENTITY_ID.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

/// Réserve un ID déjà attribué (import/restauration) : le compteur global ne
/// le réattribuera plus.
pub fn reserve_entity_id(id: i32) {
    if id > 0 {
        NEXT_ENTITY_ID.fetch_max(id.saturating_add(1), std::sync::atomic::Ordering::Relaxed);
    }
}

/// Dimensions Vanilla de l'entité item (`EntityType.ITEM`).
pub const ITEM_WIDTH: f32 = 0.25;
pub const ITEM_HEIGHT: f32 = 0.25;

/// Durée de vie en ticks avant disparition (`ItemEntity.LIFETIME`).
pub const LIFETIME: i32 = 6000;
/// Délai de ramassage par défaut (`setDefaultPickUpDelay`).
pub const DEFAULT_PICKUP_DELAY: i32 = 10;

const GRAVITY: f32 = 0.04;
const DRAG_Y: f32 = 0.98;
/// Friction de l'air (aucun contact).
const AIR_FRICTION: f32 = 0.98;

/// Une pile d'items posée au sol.
///
/// `meta` porte les métadonnées Java (`Enchantments`, `display.Name`,
/// `Damage`, `Trim`, `RepairCost`, `Unbreakable`) de la pile. Il n'est pas
/// `Copy` (contrairement au reste de l'entité) : les appelants qui dupliquent
/// une pile doivent utiliser [`ItemEntity::clone`].
#[derive(Clone)]
pub struct ItemEntity {
    /// ID officiel d'item (`items.json`, registre distinct des blocs) :
    /// identité réelle du drop (`coal` = 762, `diamond` = 764…).
    pub item_id: u16,
    /// ID de bloc utilisé pour le **rendu au sol** et le ramassage : bloc
    /// homonyme quand il existe, sinon équivalent visuel documenté
    /// (cf. `app::gameplay::item_render_block`). Jamais 0 pour un drop valide.
    pub block_id: u16,
    pub count: u32,
    /// Centre de la base de l'AABB (position Vanilla de l'entité).
    pub position: Vector3<f32>,
    /// `Entity.xo/yo/zo` : position au début du tick précédent, pour
    /// l'interpolation de rendu (`Mth.lerp(partialTick, prev, current)`).
    pub prev_position: Vector3<f32>,
    pub velocity: Vector3<f32>,
    pub on_ground: bool,
    pub age: i32,
    pub pickup_delay: i32,
    /// Décalage de phase pour la rotation/« bob » visuel (0..2π).
    pub bob_offs: f32,
    /// Rotation Y visuelle en degrés.
    pub yaw: f32,
    /// UUID Java d'origine pour les items importés ; `None` pour un drop natif.
    pub java_uuid: Option<[i32; 4]>,
    /// Métadonnées Java de la pile (`tag` de l'`ItemStack`), préservées à
    /// l'import et réécrites à l'export (`ItemMeta::write_to_nbt`).
    pub meta: Option<ItemMeta>,
    /// `Entity.tickCount` (non persisté en Vanilla) : cadence la fusion
    /// (`ItemEntity.tick` l. 137-143).
    pub tick_count: i32,
    /// Fusion à tester après le tick courant (`tickCount % i == 0` et pile
    /// fusionnable) — consommé par [`ItemEntity::merge_with_neighbours`].
    pub merge_check: bool,
    /// `ItemEntity.health` (défaut 5, `Short` en NBT) : une explosion
    /// (`ItemEntity.hurt`) le réduit et détruit la pile à ≤ 0.
    pub health: i32,
    /// `Entity.wasTouchingWater` (`isInWater()`) tel que mis à jour par
    /// `updateInWaterStateAndDoWaterCurrentPushing` au tick précédent :
    /// utilisé par `Dolphin.ALLOWED_ITEMS` (`PlayWithItemsGoal`).
    pub touching_water: bool,
    /// `Entity.remainingFireTicks` (défaut `-getFireImmuneTicks()` = `-1` :
    /// une valeur positive signifie « en feu »). Mis à jour par le tick
    /// (`Entity.baseTick` + `BaseFireBlock.entityInside` + `lavaHurt`) ; brûle
    /// la pile au rythme de `ItemEntity.hurt`.
    pub remaining_fire_ticks: i32,
    /// `ItemEntity.thrower` (`getOwner`) : expéditeur du lâcher/ jet pour les
    /// déclencheurs `thrown_item_picked_up_by_player`/`_by_entity` et le NBT
    /// `Thrower` ; `None` pour un drop naturel (bloc, butin, mort).
    pub owner: Option<ItemOwner>,
    /// `ItemEntity.target` (NBT `Owner`, UUID Java de 4 entiers) : cible
    /// autorisée au ramassage (`playerTouch` : `target == null ||
    /// target.equals(player.getUUID())`) et clé de fusion (`tryToMerge` :
    /// `Objects.equals(this.target, other.target)`). Renseigné par `/give`
    /// et les récompenses d'advancement (chute au sol), `None` sinon.
    pub target: Option<[i32; 4]>,
}

/// Expéditeur d'une `ItemEntity` (`ItemEntity.thrower`/`getOwner`, 1.20.1) :
/// `null` pour un bloc/butin lâché par le monde, le joueur local pour un
/// lâcher `Player.drop(..., true)`/fermeture d'inventaire, ou le mob pour
/// `BehaviorUtils.throwItem` (Allay, Piglin, Sniper…). L'entité référencée
/// est résolue à la demande dans `App::mobs` par `uid` ; l'UUID Java et
/// l'espèce/drapeau bébé permettent de reconstruire un instantané si elle a
/// disparu entre-temps.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ItemOwner {
    Player,
    Mob {
        uid: u64,
        kind: MobKind,
        baby: bool,
        java_uuid: Option<[i32; 4]>,
    },
}

/// `ItemEntity` : vie initiale (Vanilla `private int health = 5`).
pub const ITEM_DEFAULT_HEALTH: i32 = 5;

/// Marge horizontale de recherche de voisins de fusion
/// (`ItemEntity.mergeWithNeighbours` : `getBoundingBox().inflate(0.5D, 0.0D, 0.5D)`).
pub const MERGE_INFLATE: f32 = 0.5;
/// Période de fusion quand la pile n'a pas changé de bloc (`tickCount % 40`).
pub const MERGE_INTERVAL_IDLE: i32 = 40;
/// Période de fusion quand la pile a changé de bloc (`tickCount % 2`).
pub const MERGE_INTERVAL_MOVING: i32 = 2;
/// `ItemEntity.getEyeHeight() - 0.11111111F` pour la hauteur d'entité 0.25
/// (`0.25 × 0.85 - 0.11111111`, seuil d'immersion eau/lave).
pub const FLUID_EYE_THRESHOLD: f32 = ITEM_HEIGHT * 0.85 - 0.111_111_11;
/// Durée de vie/sentinelles : valeurs Java de `age`/`pickupDelay`.
pub const INFINITE_LIFETIME: i32 = -32768;
pub const INFINITE_PICKUP_DELAY: i32 = 32767;

/// UUID Java (version 4) déterministe depuis le PRNG de l'entité.
pub(crate) fn new_java_uuid(rng: &mut u32) -> [i32; 4] {
    let mut next = |rng: &mut u32| {
        let mut x = *rng;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        *rng = x;
        x
    };
    let n1 = next(rng) as u64;
    let n2 = next(rng) as u64;
    let n3 = next(rng) as u64;
    let n4 = next(rng) as u64;
    let msb = ((n1 << 32) | n2) & 0xFFFF_FFFF_FFFF_0FFF | 0x4000;
    let lsb = ((n3 << 32) | n4) & 0x3FFF_FFFF_FFFF_FFFF | 0x8000_0000_0000_0000;
    [
        (msb >> 32) as i32,
        msb as i32,
        (lsb >> 32) as i32,
        lsb as i32,
    ]
}

impl ItemEntity {
    /// Crée une entité item comme `Block.popResource` (vélocité par défaut).
    /// `rng` : PRNG xorshift léger (état muté). `block_id` sert d'id d'item
    /// (drops de blocs) et d'id de rendu.
    pub fn spawn(block_id: u16, count: u32, bx: i32, by: i32, bz: i32, rng: &mut u32) -> Self {
        Self::spawn_item(block_id, block_id, count, bx, by, bz, rng)
    }

    /// Crée une entité item à partir d'un **id d'item** (`items.json`) et de
    /// l'id de bloc utilisé pour le rendu au sol (cf. `block_id`).
    pub fn spawn_item(
        item_id: u16,
        block_id: u16,
        count: u32,
        bx: i32,
        by: i32,
        bz: i32,
        rng: &mut u32,
    ) -> Self {
        let jitter = |rng: &mut u32| rand01(rng) * 0.5 - 0.25;
        let pos = Vector3::new(
            bx as f32 + 0.5 + jitter(rng),
            by as f32 + 0.5 + jitter(rng) - ITEM_HEIGHT / 2.0,
            bz as f32 + 0.5 + jitter(rng),
        );
        let vel = Vector3::new(rand01(rng) * 0.2 - 0.1, 0.2, rand01(rng) * 0.2 - 0.1);
        Self {
            item_id,
            block_id,
            count,
            position: pos,
            prev_position: pos,
            velocity: vel,
            on_ground: false,
            age: 0,
            pickup_delay: DEFAULT_PICKUP_DELAY,
            bob_offs: rand01(rng) * std::f32::consts::TAU,
            yaw: rand01(rng) * 360.0,
            // Tout item peut être exporté dans un monde Java : UUID stable.
            java_uuid: Some(new_java_uuid(rng)),
            meta: None,
            tick_count: 0,
            merge_check: false,
            health: ITEM_DEFAULT_HEALTH,
            touching_water: false,
            remaining_fire_ticks: -1,
            owner: None,
            target: None,
        }
    }

    /// `ItemEntity.fireImmune()` (`Item.isFireResistant()` + `Entity.fireImmune`)
    /// : blocs/objets du Nether résistants au feu (`ancient_debris`,
    /// `netherite_*`, cf. `Items.java` 1.20.1) ne brûlent jamais.
    pub fn is_fire_immune(&self) -> bool {
        crate::minecraft_data::item_name_by_id(self.item_id as u32)
            .is_some_and(|n| n == "ancient_debris" || n.starts_with("netherite_"))
    }

    /// `Entity.isOnFire()`.
    pub fn is_on_fire(&self) -> bool {
        self.remaining_fire_ticks > 0
    }

    /// `Entity.setSecondsOnFire` : `remainingFireTicks` ne peut que monter
    /// (`if (remainingFireTicks < i) remainingFireTicks = i`).
    pub fn set_seconds_on_fire(&mut self, seconds: i32) {
        let ticks = seconds * 20;
        if self.remaining_fire_ticks < ticks {
            self.remaining_fire_ticks = ticks;
        }
    }

    /// `Entity.clearFire()` : le feu s'arrête (`remainingFireTicks = -1` pour
    /// une entité non immunisée, comme après le `move` Vanilla).
    pub fn clear_fire(&mut self) {
        self.remaining_fire_ticks = -1;
    }

    /// `ItemEntity.hurt(sourceNonExplosion, damage)` : troncature
    /// `(int)(health - damage)` et destruction de la pile (`discard` ≈
    /// `count = 0`) dès que `health <= 0`. L'étoile du Nether n'est immunisée
    /// que contre les explosions (`hurt_by_explosion`).
    fn hurt_item(&mut self, damage: f32) -> bool {
        if self.count == 0 {
            return false;
        }
        self.health = (self.health as f32 - damage) as i32;
        if self.health <= 0 {
            self.count = 0;
        }
        true
    }

    /// `Entity.baseTick` : décrément/brûlure de `remainingFireTicks` puis
    /// `lavaHurt()` (`4,0` dégâts + 15 s de feu, immunisé au feu).
    fn tick_fire_and_lava(&mut self, water_touching: bool, in_lava: bool) {
        // `updateInWaterStateAndDoWaterCurrentPushing` : `clearFire()` quand
        // l'entité touche l'eau.
        if water_touching {
            self.clear_fire();
        }
        if self.remaining_fire_ticks > 0 {
            if self.is_fire_immune() {
                self.remaining_fire_ticks -= 4;
                if self.remaining_fire_ticks < 0 {
                    self.remaining_fire_ticks = -1;
                }
            } else {
                if self.remaining_fire_ticks % 20 == 0 && !in_lava {
                    self.hurt_item(1.0);
                }
                self.remaining_fire_ticks -= 1;
            }
        }
        if in_lava && !self.is_fire_immune() {
            self.set_seconds_on_fire(15);
            self.hurt_item(4.0);
        }
    }

    /// `Entity.checkInsideBlocks` pour une pile d'objets : blocs de feu
    /// (`BaseFireBlock.entityInside` : `remainingFireTicks += 1`, 8 s au
    /// passage par 0, dégâts `1,0` / `2,0` `in_fire`) et cactus (1,0 dégât
    /// `cactus`). Renvoie vrai si une cellule touchée est du feu, du feu des
    /// âmes ou de la lave (garde le compteur de feu > 0 côté Vanilla).
    fn entity_inside_blocks(&mut self, world: &World) -> bool {
        let aabb = self.aabb();
        let x0 = (aabb.min.x as f64 + 1.0e-7).floor() as i32;
        let y0 = (aabb.min.y as f64 + 1.0e-7).floor() as i32;
        let z0 = (aabb.min.z as f64 + 1.0e-7).floor() as i32;
        let x1 = (aabb.max.x as f64 - 1.0e-7).floor() as i32;
        let y1 = (aabb.max.y as f64 - 1.0e-7).floor() as i32;
        let z1 = (aabb.max.z as f64 - 1.0e-7).floor() as i32;
        let mut hot = false;
        let mut honey = false;
        for x in x0..=x1 {
            for y in y0..=y1 {
                for z in z0..=z1 {
                    let state = world.get_state_world(x, y, z);
                    if state == 0 {
                        continue;
                    }
                    use crate::world::block::environment as env;
                    let flags = env::inside_state_flags(state);
                    if flags & env::INSIDE_FIRE != 0 {
                        let block = crate::world::block::block_of_state(state);
                        let name = crate::minecraft_data::block_name(block);
                        hot = true;
                        if !self.is_fire_immune() {
                            self.remaining_fire_ticks += 1;
                            if self.remaining_fire_ticks == 0 {
                                self.set_seconds_on_fire(8);
                            }
                        }
                        let damage = if name == "soul_fire" { 2.0 } else { 1.0 };
                        if !self.is_fire_immune() {
                            self.hurt_item(damage);
                        }
                    }
                    if flags & env::INSIDE_CACTUS != 0 {
                        self.hurt_item(1.0);
                    }
                    if flags & env::INSIDE_LAVA != 0 {
                        hot = true;
                    }
                    if flags & env::INSIDE_HONEY != 0
                        && env::honey_slide_is_sliding_down(
                            (x, y, z),
                            [self.position.x, self.position.y, self.position.z],
                            self.velocity.y,
                            self.on_ground,
                            ITEM_WIDTH,
                        )
                    {
                        honey = true;
                    }
                }
            }
        }
        if honey {
            let mut fall = 0.0;
            crate::world::block::environment::honey_slide_movement(
                &mut self.velocity,
                &mut fall,
            );
        }
        hot
    }

    /// AABB de l'entité à sa position courante.
    pub fn aabb(&self) -> Aabb {
        Aabb {
            min: Point3::new(
                self.position.x - ITEM_WIDTH / 2.0,
                self.position.y,
                self.position.z - ITEM_WIDTH / 2.0,
            ),
            max: Point3::new(
                self.position.x + ITEM_WIDTH / 2.0,
                self.position.y + ITEM_HEIGHT,
                self.position.z + ITEM_WIDTH / 2.0,
            ),
        }
    }

    /// `ItemEntity.hurt(DamageSource.explosion, montant)` (l. 253-272) :
    /// l'étoile du Nether est immunisée contre les explosions, les autres piles
    /// perdent `(int)(health - damage)` (troncature Java) et sont retirées par
    /// l'appelant quand `health <= 0` (`discard`). Retourne `true` si la pile a
    /// été affectée.
    pub fn hurt_by_explosion(&mut self, damage: f32) -> bool {
        if self.count == 0 {
            return false;
        }
        if crate::minecraft_data::item_name_by_id(self.item_id as u32)
            == Some("nether_star")
        {
            return false;
        }
        self.health = (self.health as f32 - damage) as i32;
        true
    }

    /// `ItemEntity.isMergable` (l. 193-196) : de nouveau fusionnable.
    pub fn is_mergable(&self) -> bool {
        let max_stack = crate::minecraft_data::item_max_stack(self.item_id) as u32;
        self.count > 0
            && self.pickup_delay != INFINITE_PICKUP_DELAY
            && self.age != INFINITE_LIFETIME
            && self.age < LIFETIME
            && self.count < max_stack
    }

    /// `ItemEntity.areMergable(stackA, stackB)` (l. 213-224) : même item,
    /// total ≤ taille de pile maximale, métadonnées identiques (`None` des
    /// deux côtés ou `Some` égaux, équivalent de `hasTag`/`tag.equals`).
    pub fn are_mergable(a: &Self, b: &Self) -> bool {
        if a.item_id != b.item_id {
            return false;
        }
        let max_stack = crate::minecraft_data::item_max_stack(a.item_id) as u32;
        if a.count + b.count > max_stack {
            return false;
        }
        a.meta == b.meta
    }

    /// `ItemEntity.playerTouch` : `this.pickupDelay == 0 && (this.target ==
    /// null || this.target.equals(player.getUUID()))`. `player_uuid` est
    /// l'UUID Java du joueur local (`None` si inconnu : seule une pile sans
    /// cible est alors ramassable).
    pub fn can_be_picked_up_by(&self, player_uuid: Option<[i32; 4]>) -> bool {
        self.pickup_delay == 0 && (self.target.is_none() || self.target == player_uuid)
    }

    /// `ItemEntity.setTarget(UUID)`.
    pub fn set_target(&mut self, target: Option<[i32; 4]>) {
        self.target = target;
    }

    /// Un tick de physique (1/20 s) — traduction de `ItemEntity.tick()` (partie serveur).
    pub fn tick(&mut self, world: &World) {
        // `Entity.tick` : `tickCount++` en tête de tick (avant le décompte du
        // délai de ramassage et la fusion).
        self.tick_count = self.tick_count.wrapping_add(1);
        if self.pickup_delay > 0 && self.pickup_delay != INFINITE_PICKUP_DELAY {
            self.pickup_delay -= 1;
        }
        // `ItemEntity.tick` (l. 105-107) : `xo/yo/zo = getX/Y/Z()` au début du
        // tick, après `super.tick()` et le compte à rebours de ramassage.
        self.prev_position = self.position;

        // `Entity.updateInWaterStateAndDoFluidPushing` (Entity.baseTick) :
        // poussée des courants d'eau/lave avant le déplacement.
        let ultra_warm =
            world.dimension == crate::world::gen::dimension::Dimension::Nether;
        let aabb = self.aabb();
        let (water, lava) = physics::fluid::do_fluid_pushing(
            world,
            &aabb,
            &mut self.velocity,
            ultra_warm,
            false,
        );

        // `Entity.updateInWaterStateAndDoWaterCurrentPushing` : `wasTouchingWater`
        // (booléen `touching` de `updateFluidHeightAndDoFluidPushing`).
        self.touching_water = water.touching;
        // `Entity.baseTick` : `clearFire()` dans l'eau, brûlure (1 dégât
        // `in_fire` toutes les 20 ticks) et `lavaHurt()` (4,0 dégâts + 15 s
        // de feu, immunisé au feu).
        let in_lava = lava.height > 0.0 || lava.touching;
        self.tick_fire_and_lava(water.touching, in_lava);
        // `ItemEntity.tick` (l. 109-117) : nage/dérive dans l'eau ou la lave,
        // sinon gravité. Le seuil est `fluidHeight > getEyeHeight() - 0.11111111`.
        if water.height > FLUID_EYE_THRESHOLD as f64 {
            // `setUnderwaterMovement` : ×0.99, +0.0005 vertical si vy < 0.06.
            self.velocity.x *= 0.99;
            if self.velocity.y < 0.06 {
                self.velocity.y += 0.0005;
            }
            self.velocity.z *= 0.99;
        } else if lava.height > FLUID_EYE_THRESHOLD as f64 {
            // `setUnderLavaMovement` : ×0.95, +0.0005 vertical si vy < 0.06.
            self.velocity.x *= 0.95;
            if self.velocity.y < 0.06 {
                self.velocity.y += 0.0005;
            }
            self.velocity.z *= 0.95;
        } else {
            self.velocity.y -= GRAVITY;
        }

        // Déplacement + résolution de collision axe par axe (Y → X → Z).
        let (_dy, _dx, _dz, on_ground) = self.move_and_collide(world);
        self.on_ground = on_ground;
        // `Entity.move` → `tryCheckInsideBlocks` : feu (`BaseFireBlock`) et
        // cactus (`CactusBlock.entityInside`). Sans feu/lave sous l'AABB et
        // hors feu, `remainingFireTicks` revient à `-1` (`getFireImmuneTicks`).
        let hot = self.entity_inside_blocks(world);
        if !hot && self.remaining_fire_ticks <= 0 {
            self.remaining_fire_ticks = -1;
        }

        // `Entity.checkInsideBlocks` → `BubbleColumnBlock.entityInside` : les
        // piles d'objets montent (soul sand) ou descendent (magma) dans une
        // colonne de bulles, comme Vanilla.
        {
            let aabb = self.aabb();
            let min = (
                (aabb.min.x as f64 + 1.0e-7).floor() as i32,
                (aabb.min.y as f64 + 1.0e-7).floor() as i32,
                (aabb.min.z as f64 + 1.0e-7).floor() as i32,
            );
            let max = (
                (aabb.max.x as f64 - 1.0e-7).floor() as i32,
                (aabb.max.y as f64 - 1.0e-7).floor() as i32,
                (aabb.max.z as f64 - 1.0e-7).floor() as i32,
            );
            let _ = crate::world::block::bubble_column::apply_columns_in_box(
                world,
                min,
                max,
                &mut self.velocity,
            );
        }

        // Friction après déplacement : `ItemEntity.tick` lit
        // `getBlockPosBelowThatAffectsMyMovement().getBlock().getFriction()`
        // (glace 0,98, glace bleue 0,989, slime 0,8, défaut 0,6).
        let f = if on_ground {
            crate::world::block::friction_below(
                world,
                self.position.x,
                self.position.y,
                self.position.z,
            ) * 0.98
        } else {
            AIR_FRICTION
        };
        self.velocity.x *= f;
        self.velocity.z *= f;
        self.velocity.y *= DRAG_Y;
        if on_ground && self.velocity.y < 0.0 {
            self.velocity.y *= -0.5; // rebond amorti
        }

        // `ItemEntity.tick` (l. 137-143) : fusion programmée quand le compte
        // de ticks atteint la période (2 si la pile a changé de bloc, sinon
        // 40) et que la pile est fusionnable. La fusion elle-même a lieu dans
        // [`ItemEntity::merge_with_neighbours`] avec les autres piles.
        let moved_block = self.prev_position.x.floor() != self.position.x.floor()
            || self.prev_position.y.floor() != self.position.y.floor()
            || self.prev_position.z.floor() != self.position.z.floor();
        let interval = if moved_block {
            MERGE_INTERVAL_MOVING
        } else {
            MERGE_INTERVAL_IDLE
        };
        if self.tick_count % interval == 0 && self.is_mergable() {
            self.merge_check = true;
        }

        if self.age != INFINITE_LIFETIME {
            self.age += 1;
        }
    }

    /// `ItemEntity.mergeWithNeighbours` (l. 182-191) : fusionne les piles
    /// marquées `merge_check` avec leurs voisines (AABB gonflée de 0,5 en X/Z,
    /// pas en Y) selon `tryToMerge`/`merge` (l. 203-245). Les piles vidées ont
    /// `count == 0` et doivent être retirées par l'appelant.
    ///
    /// **Accélération moteur** : au-delà de [`MERGE_GRID_THRESHOLD`] piles, les
    /// candidates sont indexées dans une grille spatiale 1×1 (table ouverte
    /// thread-local, listes chaînées triées par index croissant) au lieu de
    /// parcourir les `n` piles pour chacune. L'ordre exact des candidats `j`
    /// (croissant) et donc le résultat des fusions multi-piles restent
    /// identiques à la version naïve (vérifié par test et bench reproductible).
    pub fn merge_with_neighbours(items: &mut [Self]) {
        if items.len() < MERGE_GRID_THRESHOLD {
            Self::merge_with_neighbours_naive(items);
            return;
        }
        thread_local! {
            static GRID: std::cell::RefCell<MergeGrid> =
                std::cell::RefCell::new(MergeGrid::default());
        }
        GRID.with(|cell| {
            let mut grid = cell.borrow_mut();
            grid.build(items);
            let n = items.len();
            for i in 0..n {
                if items[i].count == 0 || !items[i].merge_check {
                    continue;
                }
                items[i].merge_check = false;
                if !items[i].is_mergable() {
                    continue;
                }
                let p = items[i].position;
                let min_x = p.x - (ITEM_WIDTH * 0.5 + MERGE_INFLATE + ITEM_WIDTH * 0.5);
                let max_x = p.x + (ITEM_WIDTH * 0.5 + MERGE_INFLATE + ITEM_WIDTH * 0.5);
                let min_z = p.z - (ITEM_WIDTH * 0.5 + MERGE_INFLATE + ITEM_WIDTH * 0.5);
                let max_z = p.z + (ITEM_WIDTH * 0.5 + MERGE_INFLATE + ITEM_WIDTH * 0.5);
                grid.query(min_x, max_x, min_z, max_z);
                let bb = items[i].aabb();
                let mmin_x = bb.min.x - MERGE_INFLATE;
                let mmax_x = bb.max.x + MERGE_INFLATE;
                let mmin_z = bb.min.z - MERGE_INFLATE;
                let mmax_z = bb.max.z + MERGE_INFLATE;
                for k in 0..grid.candidates.len() {
                    let j = grid.candidates[k];
                    if j == i || items[j].count == 0 || !items[j].is_mergable() {
                        continue;
                    }
                    let other = items[j].aabb();
                    if other.max.x < mmin_x
                        || other.min.x > mmax_x
                        || other.max.z < mmin_z
                        || other.min.z > mmax_z
                        || other.max.y < bb.min.y
                        || other.min.y > bb.max.y
                    {
                        continue;
                    }
                    if items[i].target != items[j].target
                        || !Self::are_mergable(&items[i], &items[j])
                    {
                        continue;
                    }
                    Self::merge_pair(items, i, j);
                    if items[i].count == 0 {
                        break;
                    }
                }
            }
            grid.clear();
        });
    }

    /// Version naïve historique (référence des tests et bench avant/après).
    pub fn merge_with_neighbours_naive(items: &mut [Self]) {
        let n = items.len();
        for i in 0..n {
            if items[i].count == 0 || !items[i].merge_check {
                continue;
            }
            items[i].merge_check = false;
            if !items[i].is_mergable() {
                continue;
            }
            let bb = items[i].aabb();
            let min_x = bb.min.x - MERGE_INFLATE;
            let max_x = bb.max.x + MERGE_INFLATE;
            let min_z = bb.min.z - MERGE_INFLATE;
            let max_z = bb.max.z + MERGE_INFLATE;
            for j in 0..n {
                if j == i || items[j].count == 0 || !items[j].is_mergable() {
                    continue;
                }
                let other = items[j].aabb();
                if other.max.x < min_x
                    || other.min.x > max_x
                    || other.max.z < min_z
                    || other.min.z > max_z
                    || other.max.y < bb.min.y
                    || other.min.y > bb.max.y
                {
                    continue;
                }
                if items[i].target != items[j].target
                    || !Self::are_mergable(&items[i], &items[j])
                {
                    continue;
                }
                Self::merge_pair(items, i, j);
                if items[i].count == 0 {
                    break;
                }
            }
        }
    }

    /// `tryToMerge` : la pile au plus gros compte absorbe l'autre (à égalité,
    /// `itemstack1.getCount() < itemstack.getCount()` est faux → `j` absorbe `i`).
    fn merge_pair(items: &mut [Self], i: usize, j: usize) {
        let (primary, secondary) = if items[j].count < items[i].count {
            (i, j)
        } else {
            (j, i)
        };
        let max_stack =
            crate::minecraft_data::item_max_stack(items[primary].item_id) as u32;
        let moved = max_stack
            .min(crate::inventory::MAX_STACK as u32)
            .saturating_sub(items[primary].count)
            .min(items[secondary].count);
        items[primary].count += moved;
        items[secondary].count -= moved;
        items[primary].pickup_delay =
            items[primary].pickup_delay.max(items[secondary].pickup_delay);
        items[primary].age = items[primary].age.min(items[secondary].age);
    }

    /// Vrai si l'entité doit disparaître (`age >= 6000`).
    pub fn expired(&self) -> bool {
        self.age >= LIFETIME
    }

    /// Déplace l'AABB et résout les collisions ; renvoie (dy, dx, dz, on_ground).
    fn move_and_collide(&mut self, world: &World) -> (f32, f32, f32, bool) {
        let mut on_ground = false;

        // Y
        let aabb = self.aabb();
        let dy = physics::sweep_axis(world, &aabb, self.velocity.y, 1);
        self.position.y += dy;
        if self.velocity.y < 0.0 && dy > self.velocity.y + EPSILON {
            on_ground = true;
        }

        // X
        let aabb = self.aabb();
        let dx = physics::sweep_axis(world, &aabb, self.velocity.x, 0);
        self.position.x += dx;

        // Z
        let aabb = self.aabb();
        let dz = physics::sweep_axis(world, &aabb, self.velocity.z, 2);
        self.position.z += dz;

        // Annule les composantes bloquées.
        if (dx - self.velocity.x).abs() > EPSILON {
            self.velocity.x = 0.0;
        }
        if (dz - self.velocity.z).abs() > EPSILON {
            self.velocity.z = 0.0;
        }
        if (dy - self.velocity.y).abs() > EPSILON {
            self.velocity.y = 0.0;
        }

        (dy, dx, dz, on_ground)
    }

    /// Vrai si l'entité est dans l'eau (test simple).
    pub fn in_water(&self, world: &World) -> bool {
        let b = world.get_state_world(
            self.position.x.floor() as i32,
            self.position.y.floor() as i32,
            self.position.z.floor() as i32,
        );
        crate::world::fluid::is_water_state(b)
            || crate::world::block::bubble_column::is_bubble_column_state(b)
    }

    /// Rotation visuelle (équivalent `getSpin`).
    pub fn spin(&self, partial: f32) -> f32 {
        (self.age as f32 + partial) / 20.0 + self.bob_offs
    }
}

/// PRNG xorshift → [0,1) (division en f64 : jamais 1.0, comme `nextFloat`).
pub fn rand01(rng: &mut u32) -> f32 {
    let mut x = *rng;
    x ^= x << 13;
    x ^= x >> 17;
    x ^= x << 5;
    *rng = x;
    ((x as f64) / (u32::MAX as f64 + 1.0)) as f32
}

/// RNG entier → [0, n).
pub fn rand_int(rng: &mut u32, n: u32) -> u32 {
    (rand01(rng) * n as f32) as u32
}

/// Tirage gaussien centré réduit (Box-Muller, un tirage par appel). Utilisé
/// pour les vitesses de particules Vanilla (`random.nextGaussian() * 0.02`) ;
/// le `RandomSource` Java n'est pas reproduit bit à bit (écart documenté).
pub fn next_gaussian(rng: &mut u32) -> f32 {
    let u1 = rand01(rng).max(1e-7);
    let u2 = rand01(rng);
    (-2.0 * u1.ln()).sqrt() * (std::f32::consts::TAU * u2).cos()
}

/// Seuil (nombre de piles) au-dessus duquel [`ItemEntity::merge_with_neighbours`]
/// construit la grille spatiale ; en deçà, le coût de construction dépasserait
/// le parcours naïf (petites quantités de drops).
pub const MERGE_GRID_THRESHOLD: usize = 32;

/// Grille spatiale réutilisable de la fusion des piles (cellules 1×1 en X/Z,
/// une liste chaînée par cellule dans une table ouverte). Les indices sont
/// insérés en ordre décroissant pour que chaque liste soit croissante ; la
/// requête collecte les 9 cellules voisines puis trie les rares candidats,
/// ce qui reproduit l'ordre croissant de `for j in 0..n`.
#[derive(Default)]
struct MergeGrid {
    keys: Vec<u64>,
    heads: Vec<i32>,
    used_slots: Vec<usize>,
    next: Vec<i32>,
    candidates: Vec<usize>,
}

impl MergeGrid {
    fn slot_key(cx: i32, cz: i32) -> u64 {
        ((cx as u32 as u64) << 32) | (cz as u32 as u64)
    }

    fn hash(key: u64) -> usize {
        let mut h = key.wrapping_mul(0x9E37_79B9_7F4A_7C15);
        h ^= h >> 29;
        h = h.wrapping_mul(0xBF58_476D_1CE4_E5B9);
        (h ^ (h >> 32)) as usize
    }

    fn build(&mut self, items: &[ItemEntity]) {
        let n = items.len();
        let mut cap = 16usize;
        while cap < n.saturating_mul(2) {
            cap <<= 1;
        }
        if self.heads.len() < cap || self.candidates.capacity() < 64 {
            self.heads = vec![-1; cap];
            self.keys = vec![0; cap];
            self.used_slots.clear();
            self.candidates = Vec::with_capacity(64);
        }
        self.next.clear();
        self.next.resize(n, -1);
        let mask = self.heads.len() - 1;
        for idx in (0..n).rev() {
            let it = &items[idx];
            if it.count == 0
                || !it.is_mergable()
            {
                continue;
            }
            let cx = it.position.x.floor() as i32;
            let cz = it.position.z.floor() as i32;
            let key = Self::slot_key(cx, cz);
            let mut slot = Self::hash(key) & mask;
            loop {
                let head = self.heads[slot];
                if head == -1 {
                    self.keys[slot] = key;
                    self.heads[slot] = idx as i32;
                    self.used_slots.push(slot);
                    break;
                }
                if self.keys[slot] == key {
                    self.next[idx] = head;
                    self.heads[slot] = idx as i32;
                    break;
                }
                slot = (slot + 1) & mask;
            }
        }
    }

    fn query(&mut self, min_x: f32, max_x: f32, min_z: f32, max_z: f32) {
        self.candidates.clear();
        let cx0 = min_x.floor() as i32;
        let cx1 = max_x.floor() as i32;
        let cz0 = min_z.floor() as i32;
        let cz1 = max_z.floor() as i32;
        let mask = self.heads.len() - 1;
        for cx in cx0..=cx1 {
            for cz in cz0..=cz1 {
                let key = Self::slot_key(cx, cz);
                let mut slot = Self::hash(key) & mask;
                loop {
                    let head = self.heads[slot];
                    if head == -1 {
                        break;
                    }
                    if self.keys[slot] == key {
                        let mut idx = head;
                        while idx != -1 {
                            self.candidates.push(idx as usize);
                            idx = self.next[idx as usize];
                        }
                        break;
                    }
                    slot = (slot + 1) & mask;
                }
            }
        }
        self.candidates.sort_unstable();
    }

    fn clear(&mut self) {
        for &slot in &self.used_slots {
            self.heads[slot] = -1;
        }
        self.used_slots.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `Entity.getId()` : compteur global positif, distinct entre mobs et
    /// wagonnets, jamais réattribué après `reserve_entity_id`.
    #[test]
    fn ids_entite_globaux_positifs_et_distincts() {
        let a = next_entity_id();
        let b = next_entity_id();
        assert!(a > 0 && b > a);
        let mut rng = 7u32;
        let mut m1 = mob::Mob::new(
            registry::MobKind::Phantom,
            cgmath::Vector3::new(0.0, 70.0, 0.0),
            &mut rng,
        );
        let mut m2 = mob::Mob::new(
            registry::MobKind::Witch,
            cgmath::Vector3::new(1.0, 70.0, 0.0),
            &mut rng,
        );
        assert_eq!((m1.entity_id, m2.entity_id), (0, 0), "pas d'ID avant le monde");
        m1.ensure_entity_id();
        m2.ensure_entity_id();
        let c1 = crate::world::vehicle::Minecart::new(
            crate::world::vehicle::MinecartKind::Rideable,
            cgmath::Vector3::new(0.0, 70.0, 0.0),
        );
        let c2 = crate::world::vehicle::Minecart::new(
            crate::world::vehicle::MinecartKind::Rideable,
            cgmath::Vector3::new(0.0, 70.0, 0.0),
        );
        assert!(m1.entity_id > b && m2.entity_id > m1.entity_id);
        assert!(c1.entity_id > i64::from(m2.entity_id));
        assert!(c2.entity_id > c1.entity_id);
        reserve_entity_id(m2.entity_id.saturating_add(500));
        assert!(next_entity_id() > m2.entity_id.saturating_add(500));
        // Un `Mob::new` isolé garde 0 ; `ensure_entity_id` (appelé par
        // `App::update_mobs`) alloue un ID global unique, jamais réattribué.
        let mut phantom = mob::Mob::new(
            registry::MobKind::Phantom,
            cgmath::Vector3::new(0.0, 70.0, 0.0),
            &mut rng,
        );
        assert_eq!(phantom.entity_id, 0);
        phantom.ensure_entity_id();
        assert!(phantom.entity_id > 0);
        let id = phantom.entity_id;
        phantom.ensure_entity_id();
        assert_eq!(phantom.entity_id, id, "ID stable");
        assert_eq!(
            phantom.render_visuals().animation.phantom_flap_tick_offset,
            phantom.entity_id.wrapping_mul(3) as f32
        );
        let mut witch = mob::Mob::new(
            registry::MobKind::Witch,
            cgmath::Vector3::new(0.0, 70.0, 0.0),
            &mut rng,
        );
        witch.ensure_entity_id();
        assert_ne!(witch.entity_id, phantom.entity_id);
        assert_eq!(
            witch.render_visuals().animation.witch_nose_tick_factor,
            (witch.entity_id.rem_euclid(10)) as f32 * 0.01
        );
    }

    #[test]
    fn spawn_matches_pop_resource_velocity() {
        let mut rng = 12345u32;
        let it = ItemEntity::spawn(1, 3, 4, 70, -2, &mut rng);
        // position ≈ bloc + 0.5 ± 0.25, y = bloc + 0.5 ± 0.25 - 0.125
        assert!((it.position.x - 4.5).abs() <= 0.25 + 1e-4);
        assert!((it.position.z + 1.5).abs() <= 0.25 + 1e-4);
        assert!((it.position.y - (70.5 - 0.125)).abs() <= 0.25 + 1e-4);
        // vélocité verticale initiale = 0.2
        assert!((it.velocity.y - 0.2).abs() < 1e-6);
        // délai de ramassage par défaut
        assert_eq!(it.pickup_delay, DEFAULT_PICKUP_DELAY);
    }

    #[test]
    fn spawn_item_keeps_item_and_render_ids() {
        let mut rng = 99u32;
        let it = ItemEntity::spawn_item(762, 68, 2, 1, 2, 3, &mut rng);
        assert_eq!(it.item_id, 762); // coal (items.json)
        assert_eq!(it.block_id, 68); // coal_block (rendu/ramassage)
        assert_eq!(it.count, 2);
        assert_eq!(it.pickup_delay, DEFAULT_PICKUP_DELAY);
    }

    #[test]
    fn rand01_is_half_open_interval() {
        let mut rng = 7u32;
        for _ in 0..10_000 {
            let r = rand01(&mut rng);
            assert!((0.0..1.0).contains(&r));
        }
        // Cas limite : sortie xorshift = u32::MAX ne doit pas donner 1.0.
        let mut rng = u32::MAX;
        let _ = rand01(&mut rng);
        assert!(rand01(&mut rng) < 1.0);
    }

    #[test]
    fn tick_memorise_la_position_precedente_pour_le_rendu() {
        let world = World::new();
        let mut rng = 7u32;
        let mut it = ItemEntity::spawn(1, 1, 0, 100, 0, &mut rng);
        let before = it.position;
        it.tick(&world);
        // `ItemEntity.tick` (l. 105-107) : `xo/yo/zo = getX/Y/Z()`.
        assert_eq!(it.prev_position, before);
        assert_ne!(it.position, before, "la gravité déplace la pile");
    }

    #[test]
    fn falls_under_gravity_and_decrements_pickup_delay() {
        let world = World::new();
        let mut rng = 7u32;
        let mut it = ItemEntity::spawn(1, 1, 0, 100, 0, &mut rng);
        let y0 = it.position.y;
        // Le drop part vers le haut (vy = 0.2) puis retombe sous l'effet de la gravité.
        for _ in 0..30 {
            it.tick(&world);
        }
        assert!(it.position.y < y0);
        assert_eq!(it.age, 30);
        assert_eq!(it.pickup_delay, 0); // décrémenté jusqu'à 0 puis figé
    }
    /// `BubbleColumnBlock.entityInside` sur une pile d'objets : une colonne
    /// de sable des âmes la fait monter, une colonne de magma la fait
    /// descendre (comme `ItemEntity` → `Entity.move` → `checkInsideBlocks`).
    #[test]
    fn item_entity_suit_les_colonnes_de_bulles() {
        use crate::world::block::bubble_column::bubble_column_state;
        use crate::world::chunk::Chunk;
        use std::sync::{Arc, Mutex};
        assert!(crate::minecraft_data::init());
        let water = crate::world::fluid::fluid_source_state(
            crate::world::fluid::FluidKind::Water,
        );
        let mut setup = |drag: bool| {
            let mut world = World::with_seed(3);
            world
                .chunks
                .insert((0, 0), Arc::new(Mutex::new(Chunk::new(0, 0))));
            world.set_state_world_no_update(0, 100, 0, bubble_column_state(drag));
            world.set_state_world_no_update(0, 101, 0, water);
            world
        };
        let mut rng = 11u32;
        let mut item = ItemEntity::spawn(1, 1, 0, 100, 0, &mut rng);
        item.position = Vector3::new(0.5, 100.1, 0.5);
        item.velocity = Vector3::new(0.0, 0.0, 0.0);
        item.pickup_delay = 32767;
        let world = setup(false);
        let y0 = item.position.y;
        for _ in 0..40 {
            item.tick(&world);
        }
        assert!(
            item.position.y > y0 + 0.2,
            "la pile monte dans la colonne ({y0} → {})",
            item.position.y
        );

        let mut rng = 11u32;
        let mut item = ItemEntity::spawn(1, 1, 0, 100, 0, &mut rng);
        item.position = Vector3::new(0.5, 100.1, 0.5);
        item.velocity = Vector3::new(0.0, 0.0, 0.0);
        item.pickup_delay = 32767;
        let world = setup(true);
        let y0 = item.position.y;
        for _ in 0..40 {
            item.tick(&world);
        }
        assert!(
            item.position.y < y0 - 0.5,
            "la pile descend au-dessus du magma ({y0} → {})",
            item.position.y
        );
    }


    /// `ItemEntity.mergeWithNeighbours`/`tryToMerge`/`merge` : même item et
    /// même méta, fusion dans la plus grosse pile, plafond de pile respecté,
    /// `pickupDelay = max` et `age = min`, pile vidée à `count == 0`.
    #[test]
    fn item_entity_fusion_neighbors_fidele_vanilla() {
        assert!(crate::minecraft_data::init());
        let stone = crate::minecraft_data::id_by_name("stone")
            .and_then(crate::minecraft_data::item_for_block)
            .expect("item stone");
        let mut rng = 17u32;
        let mut a = ItemEntity::spawn_item(stone, stone, 30, 0, 100, 0, &mut rng);
        let mut b = ItemEntity::spawn_item(stone, stone, 20, 0, 100, 0, &mut rng);
        a.position = Vector3::new(0.5, 100.0, 0.5);
        b.position = Vector3::new(0.75, 100.0, 0.5);
        a.prev_position = a.position;
        b.prev_position = b.position;
        a.pickup_delay = 5;
        b.pickup_delay = 12;
        a.age = 40;
        b.age = 7;
        a.merge_check = true;
        b.merge_check = true;
        let mut items = vec![a, b];
        ItemEntity::merge_with_neighbours(&mut items);
        assert_eq!(items[0].count, 50);
        assert_eq!(items[1].count, 0);
        assert_eq!(items[0].pickup_delay, 12);
        assert_eq!(items[0].age, 7);

        // À égalité de compte, la seconde pile absorbe la première
        // (`itemstack1.getCount() < itemstack.getCount()` est faux).
        let mut c = ItemEntity::spawn_item(stone, stone, 20, 0, 100, 0, &mut rng);
        let mut d = ItemEntity::spawn_item(stone, stone, 20, 0, 100, 0, &mut rng);
        c.position = Vector3::new(0.5, 100.0, 0.5);
        d.position = Vector3::new(0.6, 100.0, 0.5);
        c.merge_check = true;
        d.merge_check = true;
        let mut items = vec![c, d];
        ItemEntity::merge_with_neighbours(&mut items);
        assert_eq!(items[0].count, 0);
        assert_eq!(items[1].count, 40);

        // Au-delà de la marge 0,5 ou de la taille de pile : pas de fusion.
        let mut e = ItemEntity::spawn_item(stone, stone, 40, 0, 100, 0, &mut rng);
        let mut f = ItemEntity::spawn_item(stone, stone, 40, 0, 100, 0, &mut rng);
        e.position = Vector3::new(0.5, 100.0, 0.5);
        f.position = Vector3::new(0.6, 100.0, 0.5);
        e.merge_check = true;
        f.merge_check = true;
        assert!(ItemEntity::are_mergable(&e, &f) == false);
        let mut items = vec![e, f];
        ItemEntity::merge_with_neighbours(&mut items);
        assert_eq!(items.iter().map(|i| i.count).sum::<u32>(), 80);

        // Métadonnées différentes : jamais fusionnées.
        let mut g = ItemEntity::spawn_item(stone, stone, 2, 0, 100, 0, &mut rng);
        let mut h = ItemEntity::spawn_item(stone, stone, 2, 0, 100, 0, &mut rng);
        g.position = Vector3::new(0.5, 100.0, 0.5);
        h.position = Vector3::new(0.55, 100.0, 0.5);
        g.meta = Some(crate::minecraft_data::ItemMeta {
            custom_name: Some("A".into()),
            ..Default::default()
        });
        h.meta = Some(crate::minecraft_data::ItemMeta {
            custom_name: Some("B".into()),
            ..Default::default()
        });
        g.merge_check = true;
        h.merge_check = true;
        let mut items = vec![g, h];
        ItemEntity::merge_with_neighbours(&mut items);
        assert_eq!(items[0].count, 2);
        assert_eq!(items[1].count, 2);

        // Hors de la marge horizontale (0,5) : pas de fusion.
        let mut i1 = ItemEntity::spawn_item(stone, stone, 2, 0, 100, 0, &mut rng);
        let mut i2 = ItemEntity::spawn_item(stone, stone, 2, 0, 100, 0, &mut rng);
        i1.position = Vector3::new(0.0, 100.0, 0.0);
        i2.position = Vector3::new(2.0, 100.0, 0.0);
        i1.merge_check = true;
        i2.merge_check = true;
        let mut items = vec![i1, i2];
        ItemEntity::merge_with_neighbours(&mut items);
        assert_eq!(items[0].count, 2);
        assert_eq!(items[1].count, 2);
    }

    /// `ItemEntity.target` : seules les piles de même `target` fusionnent
    /// (`tryToMerge` : `Objects.equals(this.target, other.target)`) et
    /// `playerTouch` refuse le ramassage si la cible ne correspond pas au
    /// joueur (`target == null || target.equals(player.getUUID())`).
    #[test]
    fn item_entity_target_filtre_ramassage_et_fusion() {
        assert!(crate::minecraft_data::init());
        let stone = crate::minecraft_data::id_by_name("stone")
            .and_then(crate::minecraft_data::item_for_block)
            .expect("item stone");
        let mut rng = 17u32;
        let mut a = ItemEntity::spawn_item(stone, stone, 1, 0, 100, 0, &mut rng);
        let player = [1, 2, 3, 4];
        let other = [9, 8, 7, 6];
        // Sans cible : ramassable par n'importe quel joueur, délai respecté.
        a.pickup_delay = 0;
        assert!(a.can_be_picked_up_by(Some(player)));
        assert!(a.can_be_picked_up_by(None));
        a.pickup_delay = 5;
        assert!(!a.can_be_picked_up_by(Some(player)));
        a.pickup_delay = 0;
        // Cible : seul l'UUID exact peut ramasser.
        a.set_target(Some(player));
        assert!(a.can_be_picked_up_by(Some(player)));
        assert!(!a.can_be_picked_up_by(Some(other)));
        assert!(!a.can_be_picked_up_by(None));

        // Fusion : cibles différentes → jamais fusionnées (petit lot naïf).
        let mut b = ItemEntity::spawn_item(stone, stone, 1, 0, 100, 0, &mut rng);
        let mut c = ItemEntity::spawn_item(stone, stone, 1, 0, 100, 0, &mut rng);
        for it in [&mut b, &mut c] {
            it.position = Vector3::new(0.5, 100.0, 0.5);
            it.merge_check = true;
        }
        b.target = Some(player);
        c.target = Some(other);
        let mut items = vec![b, c];
        ItemEntity::merge_with_neighbours(&mut items);
        assert_eq!(items[0].count, 1);
        assert_eq!(items[1].count, 1);
        // Même cible (et cible nulle des deux côtés) → fusion.
        items[1].target = Some(player);
        items[0].merge_check = true;
        items[1].merge_check = true;
        ItemEntity::merge_with_neighbours(&mut items);
        assert_eq!(items.iter().map(|i| i.count).sum::<u32>(), 2);
        assert_eq!(
            items.iter().find(|i| i.count == 2).unwrap().target,
            Some(player)
        );

        // Chemin grille (≥ 32 piles) : aucune fusion entre cibles distinctes,
        // fusion complète par cible, y compris mélangées et adjacentes.
        let mut many = Vec::new();
        for i in 0..40u32 {
            let mut it = ItemEntity::spawn_item(stone, stone, 1, 0, 100, 0, &mut rng);
            it.position = Vector3::new(0.5 + (i % 2) as f32 * 0.01, 100.0, 0.5);
            it.target = if i % 2 == 0 { Some(player) } else { Some(other) };
            it.merge_check = true;
            many.push(it);
        }
        ItemEntity::merge_with_neighbours(&mut many);
        let mut counts = std::collections::BTreeMap::new();
        for it in many.iter().filter(|i| i.count > 0) {
            *counts.entry(it.target).or_insert(0u32) += it.count;
        }
        assert_eq!(counts.get(&Some(player)), Some(&20));
        assert_eq!(counts.get(&Some(other)), Some(&20));
        assert!(
            many.iter().filter(|i| i.count > 0).all(|i| {
                // Chaque pile restante ne contient que sa propre cible.
                i.target == Some(player) || i.target == Some(other)
            })
        );
    }

    /// `ItemEntity.tick` : `tickCount` avance, la fusion est demandée à
    /// `tickCount % 40 == 0` à l'arrêt (pile fusionnable uniquement).
    #[test]
    fn item_entity_programme_la_fusion_tous_les_40_ticks() {
        use crate::world::chunk::{BLOCK_STONE, Chunk};
        use std::sync::{Arc, Mutex};
        assert!(crate::minecraft_data::init());
        let stone = crate::minecraft_data::id_by_name("stone")
            .and_then(crate::minecraft_data::item_for_block)
            .expect("item stone");
        let mut world = World::with_seed(5);
        world
            .chunks
            .insert((0, 0), Arc::new(Mutex::new(Chunk::new(0, 0))));
        world.set_block_world(0, 99, 0, BLOCK_STONE);
        let mut rng = 3u32;
        let mut it = ItemEntity::spawn_item(stone, stone, 10, 0, 100, 0, &mut rng);
        it.position = Vector3::new(0.5, 100.0, 0.5);
        it.prev_position = it.position;
        it.velocity = Vector3::new(0.0, 0.0, 0.0);
        it.tick_count = 39;
        it.tick(&world);
        assert_eq!(it.tick_count, 40);
        assert!(it.merge_check, "fusion demandée au 40e tick à l'arrêt");
        it.merge_check = false;
        it.tick_count = 41;
        it.tick(&world);
        assert!(!it.merge_check, "rien avant le prochain multiple de 40");

        // Pile déjà pleine (64) : jamais fusionnable.
        let mut full = ItemEntity::spawn_item(stone, stone, 64, 0, 100, 0, &mut rng);
        full.position = it.position;
        full.prev_position = full.position;
        full.velocity = Vector3::new(0.0, 0.0, 0.0);
        full.tick_count = 39;
        full.tick(&world);
        assert!(!full.is_mergable());
        assert!(!full.merge_check);
    }

    /// Eau/lave (`setUnderwaterMovement`/`setUnderLavaMovement`) : une pile
    /// immergée ne subit plus la gravité et dérive vers le haut (`+0,0005`
    /// tant que `vy < 0,06`).
    #[test]
    fn item_entity_flotte_et_derive_dans_l_eau_et_la_lave() {
        use crate::world::chunk::Chunk;
        use crate::world::fluid::{fluid_source_state, FluidKind};
        use std::sync::{Arc, Mutex};
        let mut setup = |kind: FluidKind| {
            let mut world = World::with_seed(5);
            world
                .chunks
                .insert((0, 0), Arc::new(Mutex::new(Chunk::new(0, 0))));
            let state = fluid_source_state(kind);
            for y in 100..=104 {
                for x in 0..3 {
                    for z in 0..3 {
                        world.set_state_world_no_update(x, y, z, state);
                    }
                }
            }
            world
        };
        for kind in [FluidKind::Water, FluidKind::Lava] {
            let world = setup(kind);
            let mut rng = 21u32;
            let mut it = ItemEntity::spawn(1, 1, 0, 100, 0, &mut rng);
            it.position = Vector3::new(1.5, 101.0, 1.5);
            it.prev_position = it.position;
            it.velocity = Vector3::new(0.0, 0.0, 0.0);
            it.pickup_delay = INFINITE_PICKUP_DELAY;
            let y0 = it.position.y;
            for _ in 0..10 {
                it.tick(&world);
            }
            assert!(
                it.velocity.y > 0.0 && it.position.y >= y0,
                "{kind:?}: la pile immergée ne coule pas ({y0} → {}, vy {})",
                it.position.y,
                it.velocity.y
            );
        }
    }

    /// `ItemEntity.hurt` : la vie par défaut est 5, une explosion la réduit
    /// par troncature `(int)(health - damage)` et l'étoile du Nether y est
    /// immunisée (`Items.NETHER_STAR` + `DamageTypeTags.IS_EXPLOSION`).
    #[test]
    fn item_entity_health_explosion_et_immunite_nether_star() {
        assert!(crate::minecraft_data::init());
        let stone = crate::minecraft_data::id_by_name("stone")
            .and_then(crate::minecraft_data::item_for_block)
            .expect("item stone");
        let star = crate::minecraft_data::item_id_by_name("nether_star")
            .and_then(|id| u16::try_from(id).ok())
            .expect("nether_star");
        let mut rng = 41u32;
        let mut it = ItemEntity::spawn_item(stone, stone, 1, 0, 100, 0, &mut rng);
        assert_eq!(it.health, ITEM_DEFAULT_HEALTH);
        assert!(it.hurt_by_explosion(2.0));
        assert_eq!(it.health, 3);
        assert!(it.hurt_by_explosion(4.0));
        assert!(it.health <= 0, "destruction de la pile à vie ≤ 0");

        let mut star_item = ItemEntity::spawn_item(star, 0, 1, 0, 100, 0, &mut rng);
        assert!(!star_item.hurt_by_explosion(99.0));
        assert_eq!(star_item.health, ITEM_DEFAULT_HEALTH);
    }

    fn item_test_world(block: u16) -> World {
        use crate::world::chunk::Chunk;
        use std::sync::{Arc, Mutex};
        let mut world = World::with_seed(9);
        world
            .chunks
            .insert((0, 0), Arc::new(Mutex::new(Chunk::new(0, 0))));
        let stone = crate::minecraft_data::id_by_name("stone").unwrap();
        for x in 0..4 {
            for z in 0..4 {
                world.set_block_world(x, 99, z, stone);
                world.set_block_world(x, 100, z, 0);
            }
        }
        if block != 0 {
            world.set_block_world(1, 100, 1, block);
        }
        world
    }

    /// `CactusBlock.entityInside` : 1,0 dégât `cactus` par tick (pas de
    /// fenêtre d'invulnérabilité sur `ItemEntity`) → pile de vie 5 détruite en
    /// 5 ticks (`health <= 0`, `count = 0`).
    #[test]
    fn item_brûle_et_est_détruit_par_fire_lave_et_cactus() {
        assert!(crate::minecraft_data::init());
        let stone_item = crate::minecraft_data::id_by_name("stone")
            .and_then(crate::minecraft_data::item_for_block)
            .expect("item stone");
        let cactus = crate::minecraft_data::id_by_name("cactus").unwrap();
        let fire = crate::minecraft_data::id_by_name("fire").unwrap();
        let mut rng = 77u32;
        let spawn_at = |rng: &mut u32| {
            let mut it = ItemEntity::spawn_item(stone_item, stone_item, 1, 0, 100, 0, rng);
            it.position = Vector3::new(1.5, 100.0, 1.5);
            it.prev_position = it.position;
            it.velocity = Vector3::new(0.0, 0.0, 0.0);
            it.pickup_delay = INFINITE_PICKUP_DELAY;
            it
        };
        // Cactus : 1 dégât par tick, détruit au 5e tick.
        let world = item_test_world(cactus);
        let mut it = spawn_at(&mut rng);
        it.tick(&world);
        assert_eq!(it.health, 4, "1 dégât cactus au premier tick");
        for _ in 0..3 {
            it.tick(&world);
        }
        assert_eq!(it.health, 1, "4 ticks de cactus : 5 → 1");
        assert!(it.count > 0);
        it.tick(&world);
        assert!(it.health <= 0 && it.count == 0, "détruit au 5e tick");

        // Feu : `BaseFireBlock` (1,0/tick) + 8 s au passage par 0 → détruit.
        let world = item_test_world(fire);
        let mut it = spawn_at(&mut rng);
        it.tick(&world);
        assert_eq!(it.health, 4, "feu : -1 PV au premier tick");
        assert!(it.remaining_fire_ticks > 0, "en feu");
        for _ in 0..4 {
            it.tick(&world);
        }
        assert!(it.health <= 0 && it.count == 0, "détruit par le feu");

        // Lave : `lavaHurt` 4,0 + feu 15 s → détruit au 2e tick.
        let lava = crate::world::fluid::fluid_source_state(
            crate::world::fluid::FluidKind::Lava,
        );
        let mut world = item_test_world(0);
        world.set_state_world_no_update(1, 100, 1, lava);
        let mut it = spawn_at(&mut rng);
        it.tick(&world);
        assert_eq!(it.health, 1, "lavaHurt 4,0");
        assert!(it.remaining_fire_ticks >= 300);
        it.tick(&world);
        assert!(it.health <= 0 && it.count == 0);

        // Eau : éteint le feu.
        let water = crate::world::fluid::fluid_source_state(
            crate::world::fluid::FluidKind::Water,
        );
        let mut world = item_test_world(0);
        world.set_state_world_no_update(1, 100, 1, water);
        let mut it = spawn_at(&mut rng);
        it.set_seconds_on_fire(5);
        it.tick(&world);
        assert!(!it.is_on_fire(), "l'eau éteint la pile");
        assert_eq!(it.health, ITEM_DEFAULT_HEALTH);
    }

    /// `Item.isFireResistant` : `ancient_debris` et `netherite_*` survivent au
    /// feu et à la lave (`lavaHurt`/`BaseFireBlock` ignorent les immunisés).
    #[test]
    fn item_resistant_au_feu_survit_lave_et_fire() {
        assert!(crate::minecraft_data::init());
        let debris = crate::minecraft_data::item_id_by_name("ancient_debris")
            .and_then(|id| u16::try_from(id).ok())
            .expect("ancient_debris");
        let ingot = crate::minecraft_data::item_id_by_name("netherite_ingot")
            .and_then(|id| u16::try_from(id).ok())
            .expect("netherite_ingot");
        let fire = crate::minecraft_data::id_by_name("fire").unwrap();
        let world = item_test_world(fire);
        let mut rng = 91u32;
        for item in [debris, ingot] {
            let mut it = ItemEntity::spawn_item(item, 0, 1, 0, 100, 0, &mut rng);
            it.position = Vector3::new(1.5, 100.0, 1.5);
            it.prev_position = it.position;
            it.velocity = Vector3::new(0.0, 0.0, 0.0);
            it.pickup_delay = INFINITE_PICKUP_DELAY;
            assert!(it.is_fire_immune());
            for _ in 0..10 {
                it.tick(&world);
            }
            assert_eq!(it.health, ITEM_DEFAULT_HEALTH, "immunisé au feu");
            assert!(it.count > 0);
            assert!(!it.is_on_fire());
        }
    }

    /// Grille spatiale vs naïve : résultat identique (ordre des candidats,
    /// fusions multi-piles, pile pleine, méta, réutilisation entre appels).
    #[test]
    fn fusion_grille_equivaut_a_la_version_naive() {
        assert!(crate::minecraft_data::init());
        let stone = crate::minecraft_data::id_by_name("stone")
            .and_then(crate::minecraft_data::item_for_block)
            .expect("item stone");
        let dirt = crate::minecraft_data::id_by_name("dirt")
            .and_then(crate::minecraft_data::item_for_block)
            .expect("item dirt");
        let build = || {
            let mut rng = 0x1234_5678u32;
            let mut items = Vec::new();
            // Cluster dense dans quelques blocs + dispersion : dépasse le seuil
            // de grille et exerce à la fois les rafales et les cellules vides.
            for n in 0..260usize {
                let (x, z) = if n % 3 == 0 {
                    ((n % 5) as f32 * 0.15, ((n / 5) % 4) as f32 * 0.15)
                } else {
                    ((n * 37 % 173) as f32 * 0.07, (n * 53 % 197) as f32 * 0.07)
                };
                let id = if n % 4 == 0 { dirt } else { stone };
                let count = 1 + (n as u32 * 7) % 15;
                let mut it = ItemEntity::spawn_item(id, id, count, 0, 100, 0, &mut rng);
                it.position = Vector3::new(x, 100.0 + ((n % 7) as f32) * 0.01, z);
                it.prev_position = it.position;
                it.pickup_delay = (n as i32 % 20).max(0);
                it.age = (n as i32 * 3) % 500;
                it.merge_check = n % 2 == 0 || n % 11 == 0;
                if n % 13 == 0 {
                    it.meta = Some(crate::minecraft_data::ItemMeta {
                        custom_name: Some(format!("lot-{}", n % 3)),
                        ..Default::default()
                    });
                }
                items.push(it);
            }
            items
        };
        let mut a = build();
        let mut b = build();
        ItemEntity::merge_with_neighbours_naive(&mut a);
        ItemEntity::merge_with_neighbours(&mut b);
        let snap = |v: &[ItemEntity]| -> Vec<(u32, i32, i32, bool)> {
            v.iter()
                .map(|i| (i.count, i.pickup_delay, i.age, i.merge_check))
                .collect()
        };
        assert_eq!(snap(&a), snap(&b));
        // deuxième appel (grille réutilisée, aucun état résiduel).
        let mut a2 = build();
        let mut b2 = build();
        ItemEntity::merge_with_neighbours_naive(&mut a2);
        ItemEntity::merge_with_neighbours(&mut b2);
        assert_eq!(snap(&a2), snap(&b2));
    }

    /// **Mesure reproductible** (`#[ignore]`) : fusion de 2 000 piles (naïve
    /// O(n²) vs grille spatiale).
    /// `cargo test --bin minecraft_rs --profile test bench_fusion_items -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn bench_fusion_items() {
        assert!(crate::minecraft_data::init());
        let stone = crate::minecraft_data::id_by_name("stone")
            .and_then(crate::minecraft_data::item_for_block)
            .expect("item stone");
        let build = || {
            let mut rng = 7u32;
            let mut items = Vec::with_capacity(2000);
            for n in 0..2000usize {
                let mut it = ItemEntity::spawn_item(stone, stone, 1 + (n as u32 % 20), 0, 100, 0, &mut rng);
                it.position = Vector3::new(
                    ((n * 37) % 160) as f32 * 0.25,
                    100.0,
                    ((n * 53) % 160) as f32 * 0.25,
                );
                it.prev_position = it.position;
                it.merge_check = true;
                items.push(it);
            }
            items
        };
        let mut naive_min = f64::MAX;
        let mut grid_min = f64::MAX;
        for _ in 0..3 {
            let mut items = build();
            let t = std::time::Instant::now();
            ItemEntity::merge_with_neighbours_naive(&mut items);
            naive_min = naive_min.min(t.elapsed().as_secs_f64() * 1000.0);
            let mut items = build();
            let t = std::time::Instant::now();
            ItemEntity::merge_with_neighbours(&mut items);
            grid_min = grid_min.min(t.elapsed().as_secs_f64() * 1000.0);
        }
        println!(
            "fusion 2000 piles : naïve {naive_min:.3} ms → grille {grid_min:.3} ms (×{:.2})",
            naive_min / grid_min.max(1e-9)
        );
        assert!(grid_min < naive_min);
    }
}
