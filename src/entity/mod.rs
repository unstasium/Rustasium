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
//   - gravité -0.04 / tick, drag Y 0.98, friction horizontale au sol = friction_bloc * 0.98,
//     rebond amorti (deltaY * -0.5) au contact du sol ;
//   - `pickupDelay` par défaut de 10 ticks (0.5 s), décrémenté à chaque tick ;
//   - durée de vie 6000 ticks (5 min) ;
//   - hitbox 0.25 x 0.25 (EntityType.ITEM) ;
//   - apparition : `Block.popResource` (position bloc + 0.5 ± 0.25, y - hauteur/2,
//     vélocité aléatoire ~ ±0.1 en X/Z, +0.2 en Y) ;
//   - ramassage : `ItemEntity.playerTouch` lorsque l'AABB du joueur, gonflée (1.0, 0.5, 1.0),
//     intersecte celle de l'item et que `pickupDelay == 0`.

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
}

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
        }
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

    /// Un tick de physique (1/20 s) — traduction de `ItemEntity.tick()` (partie serveur).
    pub fn tick(&mut self, world: &World) {
        if self.pickup_delay > 0 && self.pickup_delay != 32767 {
            self.pickup_delay -= 1;
        }
        // `ItemEntity.tick` (l. 105-107) : `xo/yo/zo = getX/Y/Z()` au début du
        // tick, après `super.tick()` et le compte à rebours de ramassage.
        self.prev_position = self.position;

        // Gravité (l'eau/lave n'est pas traitée finement ici).
        self.velocity.y -= GRAVITY;

        // Déplacement + résolution de collision axe par axe (Y → X → Z).
        let (_dy, _dx, _dz, on_ground) = self.move_and_collide(world);
        self.on_ground = on_ground;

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

        if self.age != -32768 {
            self.age += 1;
        }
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

#[cfg(test)]
mod tests {
    use super::*;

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

}
