// entity/ai/entity_view.rs — Vue d'entités par tick pour le ciblage Vanilla 1.20.1.
//
// Source de vérité :
//   - `mcp_reborn/src/main/java/net/minecraft/world/entity/Mob.java`
//     (`getTarget`/`setTarget`, `getBoundingBox`, `getEyeY`) ;
//   - `net/minecraft/world/entity/LivingEntity.java` (`isAlive`,
//     `canBeSeenByAnyone`, `canBeSeenAsEnemy`, `getEyeY`, `getVisibilityPercent`) ;
//   - `net/minecraft/world/entity/player/Player.java` (`canBeSeenAsEnemy`).
//
// Le tick d'un `Mob` du moteur ne voit ni les autres mobs ni le joueur (seul
// `tick_ctx` reçoit `Option<&PlayerPhysics>`). `EntityView` est le **snapshot
// par tick** de toutes les entités vivantes (joueur + `App::mobs`), capturé
// par `app/mobs.rs` avant la boucle des ticks ; les buts de ciblage le lisent
// en lecture seule. Les références de cible (`AiState::target`, buts) sont des
// [`EntityId`] **stables** (uid du mob ou `EntityId::PLAYER`) et non des
// indices de slice : le snapshot porte seulement `index` pour convertir un
// coup de mêlée (`MobAttack.target`) en indice `App::mobs` du tick courant.
//
// Écarts documentés :
//   - pas de `Team` ni de `ServerPlayer` : le joueur est un unique snapshot
//     `EntityId::PLAYER` ;
//   - `EntitySnapshot::can_be_seen_as_enemy` reprend la « targetable » de
//     l'app (spectateur exclu, créatif poursuivi) ; Vanilla exclut aussi le
//     créatif via `Player.canBeSeenAsEnemy` (`abilities.invulnerable`) ;
//   - l'état `isInWater` d'une entité est calculé à la capture via le monde
//     (approximation pieds/mi-hauteur de `Mob::in_water`).

use std::sync::atomic::{AtomicU64, Ordering};

use cgmath::{InnerSpace, Point3, Vector3};

use crate::entity::registry::MobKind;
use crate::physics::collision::Aabb;
use crate::physics::player::PlayerPhysics;
use crate::physics::{PLAYER_HEIGHT, PLAYER_WIDTH};
use crate::world::world::World;

/// Identifiant stable d'une entité participante au ciblage.
///
/// `0` est réservé au joueur (`EntityId::PLAYER`) ; les mobs reçoivent un uid
/// strictement positif alloué à la construction (`Mob::uid`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct EntityId(pub u64);

impl EntityId {
    /// Le joueur unique du moteur (mono-joueur).
    pub const PLAYER: Self = Self(0);

    #[inline]
    pub const fn mob(uid: u64) -> Self {
        Self(uid)
    }

    #[inline]
    pub const fn is_player(self) -> bool {
        self.0 == Self::PLAYER.0
    }
}

/// Compteur global d'uids de mobs (démarre à 1 : `0` = joueur).
static NEXT_MOB_UID: AtomicU64 = AtomicU64::new(1);

/// Alloue un uid stable de mob.
pub fn next_mob_uid() -> u64 {
    NEXT_MOB_UID.fetch_add(1, Ordering::Relaxed)
}

/// Snapshot d'une entité vivante (joueur ou mob) pour un tick.
#[derive(Clone, Debug, PartialEq)]
pub struct EntitySnapshot {
    pub id: EntityId,
    /// Indice dans `App::mobs` au moment de la capture (`None` pour le joueur
    /// ou un snapshot de test sans indice). Utilisé uniquement pour convertir
    /// un coup de mêlée en `MobAttack.target`.
    pub index: Option<usize>,
    /// `None` = joueur ; `Some(kind)` = mob du registre.
    pub kind: Option<MobKind>,
    pub position: Vector3<f32>,
    /// Largeur de l'AABB (`Entity.getBbWidth`).
    pub width: f32,
    /// Hauteur de l'AABB (`Entity.getBbHeight`).
    pub height: f32,
    /// `getEyeY() - getY()`.
    pub eye_height: f32,
    pub velocity: Vector3<f32>,
    pub on_ground: bool,
    pub alive: bool,
    pub baby: bool,
    pub in_water: bool,
    pub tame: bool,
    pub sitting: bool,
    /// `Entity.isShiftKeyDown()` (joueur accroupi).
    pub sneaking: bool,
    /// `LivingEntity.isInvisible()` (effet Invisibilité).
    pub invisible: bool,
    /// `IronGolem.isPlayerCreated()`.
    pub player_created: bool,
    /// `Mob.getTarget()` au moment de la capture (vérification des alertes).
    pub target: Option<EntityId>,
    /// `Villager.getPlayerReputation` (uniquement pour un villageois).
    pub player_reputation: Option<i32>,
}

impl EntitySnapshot {
    #[inline]
    pub fn is_player(&self) -> bool {
        self.kind.is_none()
    }

    #[inline]
    pub fn eye_position(&self) -> Vector3<f32> {
        Vector3::new(
            self.position.x,
            self.position.y + self.eye_height,
            self.position.z,
        )
    }

    /// AABB du snapshot (`Entity.getBoundingBox`).
    pub fn aabb(&self) -> Aabb {
        Aabb::new(
            Point3::new(self.position.x, self.position.y, self.position.z),
            self.width,
            self.height,
        )
    }

    /// AABB gonflée de `(dx, dy, dz)`.
    pub fn inflated_aabb(&self, dx: f32, dy: f32, dz: f32) -> Aabb {
        let a = self.aabb();
        Aabb {
            min: Point3::new(a.min.x - dx, a.min.y - dy, a.min.z - dz),
            max: Point3::new(a.max.x + dx, a.max.y + dy, a.max.z + dz),
        }
    }

    #[inline]
    pub fn distance_sq_to(&self, other: &EntitySnapshot) -> f32 {
        (other.position - self.position).magnitude2()
    }

    /// `LivingEntity.canBeSeenByAnyone()` : vivant et non spectateur (aucun
    /// spectateur dans le snapshot : le joueur spectateur est omis par l'app).
    #[inline]
    pub fn can_be_seen_by_anyone(&self) -> bool {
        self.alive
    }

    /// `LivingEntity.canBeSeenAsEnemy()` : vulnérable et visible. Le snapshot
    /// ne porte pas d'invulnérabilité (seul le mode créatif du joueur, déjà
    /// filtré côté app, serait concerné — cf. doc de module).
    #[inline]
    pub fn can_be_seen_as_enemy(&self) -> bool {
        self.can_be_seen_by_anyone()
    }
}

/// Snapshot d'un mob (pour `capture` et le contexte mono-mob des tests).
pub fn snapshot_mob(mob: &crate::entity::mob::Mob, index: Option<usize>, world: Option<&World>) -> EntitySnapshot {
    let eye = mob.eye_position();
    let in_water = world.map(|w| mob.in_water(w)).unwrap_or(false);
    EntitySnapshot {
        id: EntityId::mob(mob.uid),
        index,
        kind: Some(mob.kind),
        position: mob.position,
        width: mob.width(),
        height: mob.height(),
        eye_height: eye.y - mob.position.y,
        velocity: mob.velocity,
        on_ground: mob.on_ground,
        alive: mob.is_alive(),
        baby: mob.baby,
        in_water,
        tame: mob.tame,
        sitting: mob.sitting,
        sneaking: false,
        invisible: crate::entity::effect::is_invisible(&mob.effects),
        player_created: mob.is_player_created(),
        target: mob.ai.target,
        player_reputation: mob
            .villager
            .as_ref()
            .map(|v| v.current_player_reputation()),
    }
}

/// Snapshot du joueur (`EntityId::PLAYER`).
pub fn snapshot_player(player: &PlayerPhysics) -> EntitySnapshot {
    let aabb = player.aabb();
    EntitySnapshot {
        id: EntityId::PLAYER,
        index: None,
        kind: None,
        position: Vector3::new(player.position.x, player.position.y, player.position.z),
        width: PLAYER_WIDTH,
        height: aabb.max.y - aabb.min.y,
        eye_height: player.eye_height(),
        velocity: player.velocity,
        on_ground: player.on_ground,
        alive: true,
        baby: false,
        in_water: player.in_water,
        tame: false,
        sitting: false,
        sneaking: player.sneaking,
        invisible: false,
        player_created: false,
        target: None,
        player_reputation: None,
    }
}

/// Vue immuable des entités d'un tick + difficulté du monde (`Difficulty` :
/// 0 Peaceful, 1 Easy, 2 Normal, 3 Hard).
#[derive(Clone, Debug, Default)]
pub struct EntityView {
    entities: Vec<EntitySnapshot>,
    pub difficulty: i32,
}

impl EntityView {
    pub fn new(entities: Vec<EntitySnapshot>, difficulty: i32) -> Self {
        Self {
            entities,
            difficulty,
        }
    }

    /// Capture le snapshot du tick : joueur (s'il est ciblable) + tous les
    /// mobs de `mobs` (avec leur indice `App::mobs`).
    pub fn capture(
        mobs: &[crate::entity::mob::Mob],
        player: Option<&PlayerPhysics>,
        world: Option<&World>,
        difficulty: i32,
    ) -> Self {
        let mut entities = Vec::with_capacity(mobs.len() + usize::from(player.is_some()));
        if let Some(p) = player {
            entities.push(snapshot_player(p));
        }
        for (index, mob) in mobs.iter().enumerate() {
            entities.push(snapshot_mob(mob, Some(index), world));
        }
        Self {
            entities,
            difficulty,
        }
    }

    /// Vue mono-mob utilisée quand `Mob::tick_ctx` est appelé sans snapshot
    /// d'app (tests, mobs isolés) : joueur (si fourni, ciblable) + le mob
    /// lui-même.
    pub fn single_mob(
        mob: &crate::entity::mob::Mob,
        player: Option<&PlayerPhysics>,
        world: Option<&World>,
        difficulty: i32,
    ) -> Self {
        let mut entities = Vec::with_capacity(2);
        if let Some(p) = player {
            entities.push(snapshot_player(p));
        }
        entities.push(snapshot_mob(mob, None, world));
        Self {
            entities,
            difficulty,
        }
    }

    #[inline]
    pub fn entities(&self) -> &[EntitySnapshot] {
        &self.entities
    }

    #[inline]
    pub fn find(&self, id: EntityId) -> Option<&EntitySnapshot> {
        self.entities.iter().find(|e| e.id == id)
    }

    #[inline]
    pub fn player(&self) -> Option<&EntitySnapshot> {
        self.find(EntityId::PLAYER)
    }

    /// Vrai si l'entité `kind` est un sous-type Java de `class_kind` (même
    /// classe ou sous-classe dans la hiérarchie Vanilla). Utilisé par
    /// `HurtByTargetGoal.alertOthers` (`getEntitiesOfClass(this.getClass())`)
    /// et par les classes de cible (`Raider`, `Animal`, ...).
    pub fn contains_entity(&self, id: EntityId) -> bool {
        self.find(id).is_some()
    }
}

/// Vrai si les AABB se chevauchent (strict, comme `AABB.intersects`).
#[inline]
pub fn aabb_intersects(a: &Aabb, b: &Aabb) -> bool {
    a.min.x < b.max.x
        && a.max.x > b.min.x
        && a.min.y < b.max.y
        && a.max.y > b.min.y
        && a.min.z < b.max.z
        && a.max.z > b.min.z
}
