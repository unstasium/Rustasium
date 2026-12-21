// entity/xp_orb.rs — Orbes d'expérience (`ExperienceOrb`, 1.20.1).
//
// Modèle pur, sans `App` ni rendu. L'app tique les orbes, applique
// [`XpOrb::can_pickup`] au joueur, puis crédite `value` via
// `entity::experience::Experience::add_points`.
//
// Portage de `net.minecraft.world.entity.ExperienceOrb` (1.20.1) :
//   - gravité `-0.03` bloc/tick, traînée `0.98` (air) / `0.99` (eau) ;
//   - attraction : le joueur le plus proche dans un rayon de **8 blocs** est
//     visé ; le vecteur va du centre de l'orbe au **milieu des yeux** du
//     joueur (`player.getY() + getEyeHeight()/2`) et une impulsion
//     `normalize(v) × (1 − sqrt(d²)/8)² × 0.1` est ajoutée à la vélocité ;
//   - ramassage : le joueur ramasse les orbes dont l'AABB intersecte la sienne
//     gonflée de `(1.0, 0.5, 1.0)` (`Player.tick` →
//     `getEntitiesOfClass(ExperienceOrb.class, …)`) ;
//   - durée de vie : `age >= 6000` ticks (5 min) → `discard` ;
//   - dimensions `EntityType.EXPERIENCE_ORB` : 0.5 × 0.5.
//
// Valeurs d'XP des mobs : [`MobKind::xp`] porte déjà les bornes Vanilla de
// `Mob.getExperienceReward()` (monde/entité, table du registre). Le tirage
// aléatoire est fait par l'appelant via [`xp_for_mob_roll`] ; [`xp_for_mob`]
// renvoie la borne **haute** (valeur déterministe pratique pour les tests et
// l'affichage, jamais utilisée comme tirage Vanilla).
//
// Fusion : Vanilla ne fusionne qu'à l'émission (`ExperienceOrb.award` →
// `tryMergeToExisting` : même `value`, id congru à 40, boîte 1×1×1) et
// rafraîchit l'âge de l'orbe absorbée. Le modèle ne suit pas les ids ; sa
// fusion par proximité (`merge_orbs`) est donc une **simplification locale**
// explicitement non revendiquée comme Vanilla.

use cgmath::{InnerSpace, Point3, Vector3};

use crate::entity::rand_int;
use crate::entity::registry::MobKind;
use crate::physics::{self, Aabb, PlayerPhysics, EPSILON, PLAYER_EYE_HEIGHT};
use crate::world::chunk::BLOCK_WATER;
use crate::world::world::World;

/// Gravité par tick (`ExperienceOrb.tick`).
pub const XP_ORB_GRAVITY: f32 = 0.03;
/// Traînée dans l'air (`ExperienceOrb.tick` : `scale(0.98)`).
pub const XP_ORB_DRAG: f32 = 0.98;
/// Traînée dans l'eau (`ExperienceOrb.tick` : `scale(0.99)`).
pub const XP_ORB_WATER_DRAG: f32 = 0.99;
/// Rayon d'attraction du joueur (`ExperienceOrb.tick`, `getNearestPlayer(…, 8.0)`).
pub const XP_ORB_ATTRACTION_RADIUS: f32 = 8.0;
/// Rayon de ramassage horizontal (`Player.tick` : AABB gonflée de 1.0).
pub const XP_ORB_PICKUP_RADIUS: f32 = 1.0;
/// Gonflement vertical du ramassage (`Player.tick` : `inflate(1.0, 0.5, 1.0)`).
pub const XP_ORB_PICKUP_RADIUS_Y: f32 = 0.5;
/// Durée de vie en ticks (`ExperienceOrb` : `age >= 6000` → `discard`).
pub const XP_ORB_LIFETIME: i32 = 6000;
/// Dimensions `EntityType.EXPERIENCE_ORB` (0.5 × 0.5).
pub const XP_ORB_WIDTH: f32 = 0.5;
pub const XP_ORB_HEIGHT: f32 = 0.5;
/// Distance sous laquelle deux orbes sont considérés « à la même position »
/// et fusionnables (simplification locale, cf. doc de module).
pub const XP_ORB_MERGE_DISTANCE: f32 = 0.5;

/// Résultat d'un tick d'orbe.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum XpOrbTick {
    /// L'orbe est encore vivant.
    Alive,
    /// L'orbe a atteint 6000 ticks : l'app doit le retirer.
    Expired,
}

/// Une orbe d'expérience.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct XpOrb {
    /// Points d'expérience portés par l'orbe (`ExperienceOrb.value`).
    pub value: i32,
    /// Centre de la base de l'AABB (position Vanilla de l'entité).
    pub position: Vector3<f32>,
    /// `Entity.xo/yo/zo` : position au tick précédent (rendu interpolé).
    pub prev_position: Vector3<f32>,
    /// Vélocité en blocs/tick.
    pub velocity: Vector3<f32>,
    /// Ticks écoulés (`ExperienceOrb.age`).
    pub age: i32,
}

impl XpOrb {
    /// Orbe immobile à la position donnée (Vanilla `setPos` + valeur).
    pub fn new(value: i32, position: Vector3<f32>) -> Self {
        Self {
            value,
            position,
            prev_position: position,
            velocity: Vector3::new(0.0, 0.0, 0.0),
            age: 0,
        }
    }

    /// Orbe issue d'un mob (`ExperienceOrb.award` : position du mob, petite
    /// vitesse aléatoire). `rng` est le PRNG xorshift du moteur.
    ///
    /// Un mob à 0 XP (Allay, villageois…) produit `value == 0` : l'app ne doit
    /// pas créer d'orbe (`ExperienceOrb.award` sort immédiatement). Pour un
    /// montant quelconque (minage), préférer [`award`] qui découpe le total.
    pub fn from_mob(kind: MobKind, position: Vector3<f32>, rng: &mut u32) -> Self {
        let value = xp_for_mob_roll(kind, rng);
        Self::from_award(value, position, rng)
    }

    /// Orbe créée par le constructeur Vanilla `ExperienceOrb(level, x, y, z,
    /// value)` : vélocité `(rand × 0.4 − 0.2, rand × 0.4, rand × 0.4 − 0.2)`
    /// (l. 39 : `(nextDouble() * 0.2 − 0.1) * 2` et `nextDouble() * 0.2 * 2`).
    pub fn from_award(value: i32, position: Vector3<f32>, rng: &mut u32) -> Self {
        let mut orb = Self::new(value, position);
        orb.velocity = Vector3::new(
            (rand01(rng) * 0.2 - 0.1) * 2.0,
            rand01(rng) * 0.2 * 2.0,
            (rand01(rng) * 0.2 - 0.1) * 2.0,
        );
        orb
    }

    /// `ExperienceOrb.getIcon` : indice de sprite (0..10) dans la planche
    /// `experience_orb.png` (4 colonnes × 3 lignes de 16 px).
    pub fn icon(&self) -> u32 {
        icon_for_value(self.value)
    }

    /// AABB courante (`EntityType.EXPERIENCE_ORB` : 0.5 × 0.5).
    pub fn aabb(&self) -> Aabb {
        Aabb::new(
            Point3::new(self.position.x, self.position.y, self.position.z),
            XP_ORB_WIDTH,
            XP_ORB_HEIGHT,
        )
    }

    /// Vrai si l'orbe a dépassé sa durée de vie.
    pub fn expired(&self) -> bool {
        self.age >= XP_ORB_LIFETIME
    }

    /// Un tick de physique (1/20 s) — `ExperienceOrb.tick` (1.20.1).
    ///
    /// `player` est le joueur le plus proche (None : aucune attraction). Le
    /// monde sert uniquement à la collision et au test d'eau.
    pub fn tick(&mut self, world: &World, player: Option<&PlayerPhysics>) -> XpOrbTick {
        // `ExperienceOrb.tick` (l. 56) : `xo/yo/zo = getX/Y/Z()`.
        self.prev_position = self.position;
        self.age += 1;
        if self.expired() {
            return XpOrbTick::Expired;
        }

        self.velocity.y -= XP_ORB_GRAVITY;

        // Traînée avant le déplacement, comme `ExperienceOrb.tick`.
        let drag = if self.in_water(world) {
            XP_ORB_WATER_DRAG
        } else {
            XP_ORB_DRAG
        };
        self.velocity *= drag;

        self.move_and_collide(world);

        // Attraction Vanilla : joueur le plus proche à ≤ 8 blocs, impulsion
        // quadratique décroissante vers le milieu des yeux.
        if let Some(player) = player {
            let target = Vector3::new(
                player.position.x,
                player.position.y + PLAYER_EYE_HEIGHT / 2.0,
                player.position.z,
            );
            let delta = target - self.position;
            let dist2 = delta.magnitude2();
            if dist2 < XP_ORB_ATTRACTION_RADIUS * XP_ORB_ATTRACTION_RADIUS && dist2 > 1.0e-9 {
                let dist = dist2.sqrt();
                let pull = 1.0 - dist / XP_ORB_ATTRACTION_RADIUS;
                self.velocity += delta.normalize() * (pull * pull * 0.1);
            }
        }

        XpOrbTick::Alive
    }

    /// Le joueur peut-il ramasser cette orbe ? Reproduit l'AABB du joueur
    /// gonflée de `(1.0, 0.5, 1.0)` (`Player.tick`).
    pub fn can_pickup(&self, player: &PlayerPhysics) -> bool {
        let box_ = player.aabb();
        self.position.x >= box_.min.x - XP_ORB_PICKUP_RADIUS
            && self.position.x <= box_.max.x + XP_ORB_PICKUP_RADIUS
            && self.position.y >= box_.min.y - XP_ORB_PICKUP_RADIUS_Y
            && self.position.y <= box_.max.y + XP_ORB_PICKUP_RADIUS_Y
            && self.position.z >= box_.min.z - XP_ORB_PICKUP_RADIUS
            && self.position.z <= box_.max.z + XP_ORB_PICKUP_RADIUS
    }

    /// Deux orbes sont-elles assez proches pour fusionner (simplification
    /// locale, cf. doc de module) ?
    pub fn can_merge(&self, other: &XpOrb) -> bool {
        (self.position - other.position).magnitude() <= XP_ORB_MERGE_DISTANCE
    }

    /// Fusionne `other` dans `self` : somme saturante des valeurs, âge le plus
    /// ancien conservé (l'orbe fusionnée ne rajeunit pas). Renvoie faux si les
    /// positions sont trop éloignées.
    pub fn merge(&mut self, other: &XpOrb) -> bool {
        if !self.can_merge(other) {
            return false;
        }
        self.value = self.value.saturating_add(other.value);
        self.age = self.age.min(other.age);
        true
    }

    /// `ExperienceOrb.isInWater` (approché : bloc d'eau au centre, comme
    /// `ItemEntity`).
    fn in_water(&self, world: &World) -> bool {
        world.get_block_world(
            self.position.x.floor() as i32,
            self.position.y.floor() as i32,
            self.position.z.floor() as i32,
        ) == BLOCK_WATER
    }

    /// Déplacement + collisions axe par axe (Y → X → Z), même schéma que
    /// `ItemEntity`.
    fn move_and_collide(&mut self, world: &World) {
        let aabb = self.aabb();
        let dy = physics::sweep_axis(world, &aabb, self.velocity.y, 1);
        self.position.y += dy;

        let aabb = self.aabb();
        let dx = physics::sweep_axis(world, &aabb, self.velocity.x, 0);
        self.position.x += dx;

        let aabb = self.aabb();
        let dz = physics::sweep_axis(world, &aabb, self.velocity.z, 2);
        self.position.z += dz;

        if (dx - self.velocity.x).abs() > EPSILON {
            self.velocity.x = 0.0;
        }
        if (dz - self.velocity.z).abs() > EPSILON {
            self.velocity.z = 0.0;
        }
        if (dy - self.velocity.y).abs() > EPSILON {
            self.velocity.y = 0.0;
        }
    }
}

/// Fusionne en place toutes les orbes à la même position (distance
/// [`XP_ORB_MERGE_DISTANCE`]). Renvoie le nombre d'orbes retirées.
///
/// L'ordre est stable : l'orbe d'indice le plus petit absorbe les suivantes
/// (même résultat de valeur quel que soit l'ordre, l'âge étant le minimum).
pub fn merge_orbs(orbs: &mut Vec<XpOrb>) -> usize {
    let mut removed = 0;
    let mut i = 0;
    while i < orbs.len() {
        let mut j = i + 1;
        while j < orbs.len() {
            if orbs[i].can_merge(&orbs[j]) {
                let other = orbs[j];
                let _ = orbs[i].merge(&other);
                orbs.remove(j);
                removed += 1;
            } else {
                j += 1;
            }
        }
        i += 1;
    }
    removed
}

/// Bornes Vanilla d'XP d'un mob (`Mob.getExperienceReward`, registre).
pub fn xp_reward_range(kind: MobKind) -> (i32, i32) {
    kind.xp()
}

/// `ExperienceOrb.getIcon` : indice de sprite dans `experience_orb.png`.
///
/// Seuils exacts de `ExperienceOrb.getIcon` (1.20.1) : 2477, 1237, 617, 307,
/// 149, 73, 37, 17, 7 puis 3 (`value >= 3 ? 1 : 0`).
pub fn icon_for_value(value: i32) -> u32 {
    if value >= 2477 {
        10
    } else if value >= 1237 {
        9
    } else if value >= 617 {
        8
    } else if value >= 307 {
        7
    } else if value >= 149 {
        6
    } else if value >= 73 {
        5
    } else if value >= 37 {
        4
    } else if value >= 17 {
        3
    } else if value >= 7 {
        2
    } else if value >= 3 {
        1
    } else {
        0
    }
}

/// `ExperienceOrb.getExperienceValue` : plus gros palier ≤ `value`.
pub fn get_experience_value(value: i32) -> i32 {
    if value >= 2477 {
        2477
    } else if value >= 1237 {
        1237
    } else if value >= 617 {
        617
    } else if value >= 307 {
        307
    } else if value >= 149 {
        149
    } else if value >= 73 {
        73
    } else if value >= 37 {
        37
    } else if value >= 17 {
        17
    } else if value >= 7 {
        7
    } else if value >= 3 {
        3
    } else {
        1
    }
}

/// `ExperienceOrb.award` : découpe `value` en orbes de paliers Vanilla, toutes
/// à `position`. Le total des `value` rendues vaut exactement `value`.
pub fn award(value: i32, position: Vector3<f32>, rng: &mut u32) -> Vec<XpOrb> {
    let mut out = Vec::new();
    let mut remaining = value;
    while remaining > 0 {
        let chunk = get_experience_value(remaining);
        remaining -= chunk;
        out.push(XpOrb::from_award(chunk, position, rng));
    }
    out
}

thread_local! {
    /// Orbes vivantes — même schéma que `entity::projectile` : l'app prend la
    /// liste, la tique (attraction/ramassage) puis la rend
    /// (`app::gameplay::update_experience_orbs`). `main.rs` n'a pas de champ.
    static XP_ORBS: std::cell::RefCell<Vec<XpOrb>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

/// Accès mutable au registre (tests, rendu).
pub fn with_xp_orbs<R>(f: impl FnOnce(&mut Vec<XpOrb>) -> R) -> R {
    XP_ORBS.with(|slot| f(&mut slot.borrow_mut()))
}

/// Ajoute une orbe (`Level.addFreshEntity`).
pub fn spawn_xp_orb(orb: XpOrb) {
    XP_ORBS.with(|slot| slot.borrow_mut().push(orb));
}

/// Ajoute plusieurs orbes (résultat de [`award`]).
pub fn spawn_xp_orbs(orbs: impl IntoIterator<Item = XpOrb>) {
    XP_ORBS.with(|slot| slot.borrow_mut().extend(orbs));
}

/// Retire la liste du registre (l'app la tique puis la rend).
pub fn take_xp_orbs() -> Vec<XpOrb> {
    XP_ORBS.with(|slot| std::mem::take(&mut *slot.borrow_mut()))
}

/// Rend la liste tickée au registre.
pub fn put_xp_orbs(list: Vec<XpOrb>) {
    XP_ORBS.with(|slot| *slot.borrow_mut() = list);
}

/// Vide le registre (tests, changement de monde).
pub fn clear_xp_orbs() {
    XP_ORBS.with(|slot| slot.borrow_mut().clear());
}

/// Nombre d'orbes vivantes (F3, tests).
pub fn xp_orb_count() -> usize {
    XP_ORBS.with(|slot| slot.borrow().len())
}


/// Valeur d'XP déterministe d'un mob : borne **haute** de la plage Vanilla.
///
/// `Mob.getExperienceReward()` tire un entier dans `[min, max]` ; cette
/// fonction n'a pas de RNG et renvoie donc le maximum (tests, affichage). Pour
/// un vrai drop, utiliser [`xp_for_mob_roll`].
pub fn xp_for_mob(kind: MobKind) -> i32 {
    kind.xp().1
}

/// Tirage Vanilla de l'XP d'un mob : entier inclusif `[min, max]`.
pub fn xp_for_mob_roll(kind: MobKind, rng: &mut u32) -> i32 {
    let (min, max) = kind.xp();
    if max <= min {
        return min;
    }
    min + rand_int(rng, (max - min + 1) as u32) as i32
}

/// PRNG xorshift → `[0, 1)` (copie locale de `entity::rand01`, pour ne pas
/// dépendre d'un détail d'export de `entity::mod`).
fn rand01(rng: &mut u32) -> f32 {
    let mut x = *rng;
    x ^= x << 13;
    x ^= x >> 17;
    x ^= x << 5;
    *rng = x;
    ((x as f64) / (u32::MAX as f64 + 1.0)) as f32
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::chunk::{BLOCK_AIR, BLOCK_STONE};

    fn flat_world() -> World {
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
                world.set_block_world(x, 301, z, BLOCK_AIR);
                world.set_block_world(x, 302, z, BLOCK_AIR);
            }
        }
        world
    }

    /// Fusion d'orbes à la même position : valeurs additionnées, une seule
    /// orbe restante, âge le plus ancien conservé.
    #[test]
    fn merge_same_position_orbs() {
        let mut orbs = vec![
            XpOrb::new(3, Vector3::new(1.5, 64.0, 1.5)),
            XpOrb::new(7, Vector3::new(1.5, 64.0, 1.5)),
            XpOrb::new(17, Vector3::new(1.5, 64.0, 1.5)),
        ];
        orbs[1].age = 40;
        orbs[2].age = 10;
        assert_eq!(merge_orbs(&mut orbs), 2);
        assert_eq!(orbs.len(), 1);
        assert_eq!(orbs[0].value, 27);
        assert_eq!(orbs[0].age, 0, "âge minimum des trois");
        assert!(orbs[0].value == 3 + 7 + 17);
    }

    #[test]
    fn merge_rejects_distant_orb() {
        let mut a = XpOrb::new(5, Vector3::new(0.0, 64.0, 0.0));
        let b = XpOrb::new(5, Vector3::new(2.0, 64.0, 0.0));
        assert!(!a.can_merge(&b));
        assert!(!a.merge(&b));
        assert_eq!(a.value, 5);
    }

    /// Ramassage : rayon horizontal 1.0 autour de l'AABB du joueur, 0.5 en Y.
    #[test]
    fn pickup_radius_matches_vanilla_inflate() {
        let player = PlayerPhysics::new(Point3::new(0.0, 64.0, 0.0));
        // Joueur : x ∈ [-0.3, 0.3], y ∈ [64, 65.8], z ∈ [-0.3, 0.3].
        let near = XpOrb::new(3, Vector3::new(0.9, 64.0, 0.0));
        let far = XpOrb::new(3, Vector3::new(1.5, 64.0, 0.0));
        let high = XpOrb::new(3, Vector3::new(0.0, 66.4, 0.0));
        assert!(near.can_pickup(&player), "0.9 ≤ 0.3 + 1.0");
        assert!(!far.can_pickup(&player), "1.5 > 1.3");
        assert!(!high.can_pickup(&player), "66.4 > 65.8 + 0.5");
    }

    /// Attraction : à 5 blocs, l'impulsion va vers le joueur ; à 10 blocs
    /// (hors rayon 8), aucune attraction horizontale.
    #[test]
    fn attraction_points_toward_player_within_8_blocks() {
        let world = flat_world();
        let player = PlayerPhysics::new(Point3::new(5.0, 300.0, 0.0));
        let mut near = XpOrb::new(3, Vector3::new(0.0, 300.5, 0.0));
        near.tick(&world, Some(&player));
        assert!(
            near.velocity.x > 0.0,
            "l'orbe doit être attirée vers +X : {:?}",
            near.velocity
        );

        let mut far = XpOrb::new(3, Vector3::new(-10.0, 300.5, 0.0));
        let before = far.velocity.x;
        far.tick(&world, Some(&player));
        assert!(
            (far.velocity.x - before).abs() < 1e-6,
            "aucune attraction au-delà de 8 blocs : {:?}",
            far.velocity
        );
    }

    /// `age >= 6000` → `Expired` (5 minutes).
    #[test]
    fn despawns_at_6000_ticks() {
        let world = flat_world();
        let mut orb = XpOrb::new(3, Vector3::new(4.5, 300.5, 4.5));
        orb.age = XP_ORB_LIFETIME - 1;
        assert_eq!(orb.tick(&world, None), XpOrbTick::Expired);
        assert_eq!(orb.age, XP_ORB_LIFETIME);
        assert!(orb.expired());
    }

    /// Gravité/traînée : l'orbe tombe de 0.03 puis se stabilise, et ne panique
    /// pas en l'absence de chunk.
    #[test]
    fn falls_with_gravity_and_drag() {
        let world = World::with_seed(21);
        let mut orb = XpOrb::new(1, Vector3::new(0.5, 100.0, 0.5));
        let y0 = orb.position.y;
        for _ in 0..10 {
            assert_eq!(orb.tick(&world, None), XpOrbTick::Alive);
        }
        assert!(orb.position.y < y0, "l'orbe tombe");
        assert_eq!(orb.age, 10);
        // Vitesse après traînée : (v − 0.03) × 0.98, négative.
        assert!(orb.velocity.y < 0.0);
    }

    /// XP Vanilla depuis le registre des mobs (bornes `getExperienceReward`).
    #[test]
    fn mob_xp_values_come_from_registry() {
        assert_eq!(xp_reward_range(MobKind::Zombie), (5, 5));
        assert_eq!(xp_for_mob(MobKind::Zombie), 5);
        assert_eq!(xp_reward_range(MobKind::Cow), (1, 3));
        assert_eq!(xp_for_mob(MobKind::Cow), 3);
        assert_eq!(xp_reward_range(MobKind::EnderDragon), (12000, 12000));
        assert_eq!(xp_for_mob(MobKind::Allay), 0);

        let mut rng = 0x1234_5678u32;
        for _ in 0..200 {
            let xp = xp_for_mob_roll(MobKind::Cow, &mut rng);
            assert!((1..=3).contains(&xp), "tirage dans [1, 3] : {xp}");
        }
        assert_eq!(xp_for_mob_roll(MobKind::Zombie, &mut rng), 5);
    }

    /// `from_mob` : valeur ≥ 1 et vélocité du constructeur Vanilla
    /// (`ExperienceOrb` l. 39 : horizontal ∈ [−0.2, 0.2], Y ∈ [0, 0.4]).
    #[test]
    fn from_mob_sets_value_and_initial_velocity() {
        let mut rng = 42u32;
        let orb = XpOrb::from_mob(MobKind::Zombie, Vector3::new(1.0, 2.0, 3.0), &mut rng);
        assert_eq!(orb.value, 5);
        assert!((0.0..=0.4).contains(&orb.velocity.y));
        assert!(orb.velocity.x.abs() <= 0.2 + 1e-6);
        assert!(orb.velocity.z.abs() <= 0.2 + 1e-6);
        assert_eq!(orb.age, 0);
    }

    /// `ExperienceOrb.getIcon` : les 11 paliers Vanilla, bornes incluses.
    #[test]
    fn icon_follows_vanilla_value_thresholds() {
        let cases = [
            (0, 0),
            (2, 0),
            (3, 1),
            (6, 1),
            (7, 2),
            (16, 2),
            (17, 3),
            (36, 3),
            (37, 4),
            (72, 4),
            (73, 5),
            (148, 5),
            (149, 6),
            (306, 6),
            (307, 7),
            (616, 7),
            (617, 8),
            (1236, 8),
            (1237, 9),
            (2476, 9),
            (2477, 10),
            (100_000, 10),
        ];
        for (value, icon) in cases {
            assert_eq!(icon_for_value(value), icon, "value {value}");
        }
        assert_eq!(get_experience_value(2477), 2477);
        assert_eq!(get_experience_value(2), 1);
    }

    /// `ExperienceOrb.award` : le découpage conserve le total et produit les
    /// paliers Vanilla (3000 → 2477 + 307 + 149 + 37 + 17 + 7 + 3 + 1 + 1 + 1).
    #[test]
    fn award_splits_value_and_conserves_total() {
        let mut rng = 0xABC_DEF1u32;
        let orbs = award(3000, Vector3::new(4.5, 70.0, 4.5), &mut rng);
        assert_eq!(orbs.iter().map(|o| o.value).sum::<i32>(), 3000);
        assert_eq!(orbs[0].value, 2477);
        assert_eq!(award(0, Vector3::new(0.0, 0.0, 0.0), &mut rng).len(), 0);
        assert_eq!(award(1, Vector3::new(0.0, 0.0, 0.0), &mut rng)[0].value, 1);
    }

    /// Registre thread_local : spawn/take/put/clear, ordre stable.
    #[test]
    fn registry_roundtrip_is_stable() {
        clear_xp_orbs();
        spawn_xp_orbs(vec![
            XpOrb::new(3, Vector3::new(0.0, 64.0, 0.0)),
            XpOrb::new(7, Vector3::new(1.0, 64.0, 0.0)),
        ]);
        assert_eq!(xp_orb_count(), 2);
        let mut list = take_xp_orbs();
        assert_eq!(xp_orb_count(), 0);
        list[0].age = 5;
        put_xp_orbs(list);
        with_xp_orbs(|l| {
            assert_eq!(l.len(), 2);
            assert_eq!(l[0].value, 3);
            assert_eq!(l[0].age, 5);
            assert_eq!(l[1].value, 7);
        });
        clear_xp_orbs();
        assert_eq!(xp_orb_count(), 0);
    }
}
