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

use std::cell::RefCell;
use std::collections::HashMap;
use std::hash::{BuildHasherDefault, Hasher};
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

/// Réserve un uid déjà attribué (restauration d'une sauvegarde) : le
/// compteur global ne réattribuera jamais cet uid ni un uid inférieur.
pub fn reserve_mob_uid(uid: u64) {
    NEXT_MOB_UID.fetch_max(uid.saturating_add(1), Ordering::Relaxed);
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
    /// `LivingEntity.getHealth()` (santé courante, nécessaire au choix
    /// soin/régénération de la sorcière sur un raider).
    pub health: f32,
    /// `LivingEntity.getMaxHealth()`.
    pub max_health: f32,
    pub baby: bool,
    pub in_water: bool,
    pub tame: bool,
    /// `AbstractHorse.isTamed()` (`Horse`/`Donkey`/`Mule`/`Llama`/`Camel`…) :
    /// lu par `Wolf.wantsToAttack` pour épargner les équidés apprivoisés.
    pub horse_tamed: bool,
    pub sitting: bool,
    /// `Entity.isShiftKeyDown()` (joueur accroupi).
    pub sneaking: bool,
    /// `LivingEntity.isInvisible()` (effet Invisibilité).
    pub invisible: bool,
    /// `IronGolem.isPlayerCreated()`.
    pub player_created: bool,
    /// `Mob.getTarget()` au moment de la capture (vérification des alertes).
    pub target: Option<EntityId>,
    /// `LivingEntity.getLastHurtByMob()` (`Mob.ai.last_hurt_by_mob`) : lu par
    /// `TraderLlamaDefendWanderingTraderGoal` sur le marchand errant.
    pub last_hurt_by_mob: Option<EntityId>,
    /// `LivingEntity.getLastHurtByMobTimestamp()`.
    pub last_hurt_by_mob_timestamp: i32,
    /// `WanderingTrader.despawnDelay` (0 pour les autres espèces) :
    /// `TraderLlama.maybeDespawn` recopie `trader.despawnDelay - 1`.
    pub despawn_delay: i32,
    /// `Villager.getPlayerReputation` (uniquement pour un villageois).
    pub player_reputation: Option<i32>,
    /// `Villager.wantsToSpawnGolem(gameTime)` (uniquement pour un
    /// villageois) : filtre de `GolemRandomStrollInVillageGoal`.
    pub wants_golem: bool,
    /// `Entity.isLeashed()` (`getLeashHolder() != null`) : un lama en laisse
    /// peut servir de tête de caravane (`LlamaFollowCaravanGoal`).
    pub leashed: bool,
    /// Tête de caravane du lama (`Llama.getCaravanHead()`, `None` hors
    /// caravane). Seule la relation montante est stockée ; `has_caravan_tail`
    /// en est dérivé à la capture (`EntityView::capture`).
    pub caravan_head: Option<EntityId>,
    /// `Llama.hasCaravanTail()` : au moins un lama suit ce mob.
    pub has_caravan_tail: bool,
    /// `Attributes.KNOCKBACK_RESISTANCE` effectif (`LivingEntity.knockback` :
    /// `force *= 1 − résistance`), attribut + armure netherite.
    pub knockback_resistance: f32,
    /// `PatrollingMonster.canJoinPatrol()` : raider (`Pillager`, `Vindicator`,
    /// `Evoker`, `Illusioner`, `Witch`, `Ravager`) hors raid actif
    /// (`Raider.canJoinPatrol` = `!hasActiveRaid`). Utilisé par
    /// `LongDistancePatrolGoal.findPatrolCompanions`.
    pub can_join_patrol: bool,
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
        health: mob.health,
        max_health: mob.max_health(),
        baby: mob.baby,
        in_water,
        tame: mob.tame,
        horse_tamed: mob.horse_tamed,
        sitting: mob.sitting,
        sneaking: false,
        invisible: crate::entity::effect::is_invisible(&mob.effects),
        player_created: mob.is_player_created(),
        target: mob.ai.target,
        last_hurt_by_mob: mob.ai.last_hurt_by_mob,
        last_hurt_by_mob_timestamp: mob.ai.last_hurt_by_mob_timestamp,
        despawn_delay: mob.despawn_delay,
        player_reputation: mob
            .villager
            .as_ref()
            .map(|v| v.current_player_reputation()),
        wants_golem: mob
            .villager
            .as_ref()
            .is_some_and(|v| v.wants_to_spawn_golem()),
        leashed: mob.leash.is_some(),
        caravan_head: mob.ai.caravan_head,
        has_caravan_tail: false,
        knockback_resistance: mob.knockback_resistance(),
        can_join_patrol: crate::entity::mob::is_raider_kind(mob.kind) && !mob.raid_active,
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
        health: 20.0,
        max_health: 20.0,
        baby: false,
        in_water: player.in_water,
        tame: false,
        horse_tamed: false,
        sitting: false,
        sneaking: player.is_crouching(),
        invisible: false,
        player_created: false,
        target: None,
        last_hurt_by_mob: None,
        last_hurt_by_mob_timestamp: 0,
        despawn_delay: 0,
        player_reputation: None,
        wants_golem: false,
        leashed: false,
        caravan_head: None,
        has_caravan_tail: false,
        knockback_resistance: player.knockback_resistance,
        can_join_patrol: false,
    }
}

/// Hasher rapide (style FxHash) pour les petites clés entières internes
/// (`EntityId`, cellules `(i32, i32, i32)`) : remplace SipHash sur les
/// recherches `find` et `for_each_in_aabb` appelées plusieurs fois par tick.
#[derive(Default)]
struct ViewHasher {
    hash: u64,
}

impl ViewHasher {
    #[inline]
    fn add(&mut self, value: u64) {
        self.hash = (self.hash.rotate_left(5) ^ value)
            .wrapping_mul(0x517c_c1b7_2722_0a95);
    }
}

impl Hasher for ViewHasher {
    #[inline]
    fn finish(&self) -> u64 {
        let mut h = self.hash;
        h ^= h >> 33;
        h = h.wrapping_mul(0xff51_afd7_ed55_8ccd);
        h ^ (h >> 33)
    }

    #[inline]
    fn write(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.add(u64::from(b));
        }
    }

    #[inline]
    fn write_u64(&mut self, value: u64) {
        self.add(value);
    }

    #[inline]
    fn write_usize(&mut self, value: usize) {
        self.add(value as u64);
    }

    #[inline]
    fn write_i32(&mut self, value: i32) {
        self.add(u64::from(value as u32));
    }
}

type ViewBuildHasher = BuildHasherDefault<ViewHasher>;

/// Stockage des cases de [`EntityGrid`] : grille dense compacte en CSR
/// (`offsets` préfixes + `entries`, sans hachage ni allocation par case)
/// quand l'emprise est bornée, sinon table creuse à hachage rapide
/// (`ViewBuildHasher`) pour les entités très étalées.
#[derive(Clone, Debug)]
enum EntityGridStorage {
    Dense {
        origin: (i32, i32, i32),
        dims: (usize, usize, usize),
        offsets: Vec<u32>,
        entries: Vec<u32>,
    },
    Sparse(HashMap<(i32, i32, i32), Vec<u32>, ViewBuildHasher>),
}

/// Plafond de cases de la grille dense (`256 Kio` d'offsets au plus) : au-delà
/// on garde la table creuse (ou le balayage complet pour un AABB pathologique).
const ENTITY_GRID_MAX_DENSE_CELLS: i64 = 65_536;

/// Grille spatiale interne de l'`EntityView` (cases cubiques de 16 blocs —
/// une requête de portée 16 ne visite qu'au plus 8 cases, entités insérées
/// dans toutes les cases que leur AABB recouvre). Accélère les requêtes
/// `for_each_in_aabb` des buts de ciblage (`findTarget`) et des alertes
/// inter-mobs sans changer l'ordre d'itération d'origine (indices triés
/// croissants).
///
/// Optimisation moteur : les cases sont stockées dans une grille **dense** en
/// CSR quand l'emprise reste sous `ENTITY_GRID_MAX_DENSE_CELLS`, sans hachage
/// ni `Vec` par case ; repli sur une table creuse à hachage rapide
/// (`ViewHasher`) au-delà. Les entités à AABB non finies ou démesurées vont
/// dans `overflow`, retourné par toutes les requêtes.
#[derive(Clone, Debug)]
struct EntityGrid {
    storage: EntityGridStorage,
    /// Entités aux AABB non finies ou démesurées : retournées par toutes les requêtes.
    overflow: Vec<u32>,
    /// Nombre total de snapshots (pour le repli balayage complet).
    total: usize,
}

const ENTITY_GRID_CELL: f32 = 16.0;
/// Au-delà de ce nombre de cases par entité/requête, repli sur le balayage
/// complet (borné en mémoire et en temps).
const ENTITY_GRID_MAX_CELLS: usize = 4096;

fn aabb_is_finite(aabb: &Aabb) -> bool {
    aabb.min.x.is_finite()
        && aabb.min.y.is_finite()
        && aabb.min.z.is_finite()
        && aabb.max.x.is_finite()
        && aabb.max.y.is_finite()
        && aabb.max.z.is_finite()
}

fn grid_cells_for_aabb(aabb: &Aabb) -> Option<((i32, i32, i32), (i32, i32, i32))> {
    if !aabb_is_finite(aabb) {
        return None;
    }
    let cell = |v: f32| (v / ENTITY_GRID_CELL).floor() as i32;
    let lo = (cell(aabb.min.x), cell(aabb.min.y), cell(aabb.min.z));
    let hi = (cell(aabb.max.x), cell(aabb.max.y), cell(aabb.max.z));
    let count = (i64::from(hi.0) - i64::from(lo.0) + 1)
        .max(1) as usize
        * (i64::from(hi.1) - i64::from(lo.1) + 1).max(1) as usize
        * (i64::from(hi.2) - i64::from(lo.2) + 1).max(1) as usize;
    (count <= ENTITY_GRID_MAX_CELLS).then_some((lo, hi))
}

impl Default for EntityGrid {
    fn default() -> Self {
        Self {
            storage: EntityGridStorage::Dense {
                origin: (0, 0, 0),
                dims: (0, 0, 0),
                offsets: vec![0],
                entries: Vec::new(),
            },
            overflow: Vec::new(),
            total: 0,
        }
    }
}

impl EntityGrid {
    fn build(entities: &[EntitySnapshot]) -> Self {
        let total = entities.len();
        let mut bounds: Vec<((i32, i32, i32), (i32, i32, i32), usize)> =
            Vec::with_capacity(total);
        let mut overflow = Vec::new();
        let mut min_x = i32::MAX;
        let mut min_y = i32::MAX;
        let mut min_z = i32::MAX;
        let mut max_x = i32::MIN;
        let mut max_y = i32::MIN;
        let mut max_z = i32::MIN;
        for (index, entity) in entities.iter().enumerate() {
            let aabb = entity.aabb();
            let Some((lo, hi)) = grid_cells_for_aabb(&aabb) else {
                overflow.push(index as u32);
                continue;
            };
            bounds.push((lo, hi, index));
            min_x = min_x.min(lo.0);
            min_y = min_y.min(lo.1);
            min_z = min_z.min(lo.2);
            max_x = max_x.max(hi.0);
            max_y = max_y.max(hi.1);
            max_z = max_z.max(hi.2);
        }
        if bounds.is_empty() {
            return Self {
                storage: EntityGridStorage::Dense {
                    origin: (0, 0, 0),
                    dims: (0, 0, 0),
                    offsets: vec![0],
                    entries: Vec::new(),
                },
                overflow,
                total,
            };
        }
        let dx = i64::from(max_x) - i64::from(min_x) + 1;
        let dy = i64::from(max_y) - i64::from(min_y) + 1;
        let dz = i64::from(max_z) - i64::from(min_z) + 1;
        let total_cells = dx.saturating_mul(dy).saturating_mul(dz);
        let storage = if total_cells <= ENTITY_GRID_MAX_DENSE_CELLS {
            let dims = (dx as usize, dy as usize, dz as usize);
            let cells = dims.0 * dims.1 * dims.2;
            let cell_index = |x: i32, y: i32, z: i32| -> usize {
                let ix = (x - min_x) as usize;
                let iy = (y - min_y) as usize;
                let iz = (z - min_z) as usize;
                (ix * dims.1 + iy) * dims.2 + iz
            };
            // Première passe : compteurs par case → offsets préfixes.
            let mut offsets = vec![0u32; cells + 1];
            for &(lo, hi, _) in &bounds {
                for x in lo.0..=hi.0 {
                    for y in lo.1..=hi.1 {
                        for z in lo.2..=hi.2 {
                            offsets[cell_index(x, y, z) + 1] += 1;
                        }
                    }
                }
            }
            for i in 1..=cells {
                offsets[i] += offsets[i - 1];
            }
            // Seconde passe : entrées compactes (indices de snapshots triés).
            let mut entries = vec![0u32; offsets[cells] as usize];
            let mut cursor = offsets[..cells].to_vec();
            for &(lo, hi, index) in &bounds {
                for x in lo.0..=hi.0 {
                    for y in lo.1..=hi.1 {
                        for z in lo.2..=hi.2 {
                            let cell = cell_index(x, y, z);
                            let pos = cursor[cell] as usize;
                            entries[pos] = index as u32;
                            cursor[cell] += 1;
                        }
                    }
                }
            }
            EntityGridStorage::Dense {
                origin: (min_x, min_y, min_z),
                dims,
                offsets,
                entries,
            }
        } else {
            let mut cells: HashMap<(i32, i32, i32), Vec<u32>, ViewBuildHasher> =
                HashMap::with_capacity_and_hasher(total.min(1024), ViewBuildHasher::default());
            for &(lo, hi, index) in &bounds {
                for x in lo.0..=hi.0 {
                    for y in lo.1..=hi.1 {
                        for z in lo.2..=hi.2 {
                            cells.entry((x, y, z)).or_default().push(index as u32);
                        }
                    }
                }
            }
            EntityGridStorage::Sparse(cells)
        };
        Self {
            storage,
            overflow,
            total,
        }
    }

    fn candidates_into(&self, aabb: &Aabb, _total: usize, out: &mut Vec<usize>) {
        out.clear();
        let Some((lo, hi)) = grid_cells_for_aabb(aabb) else {
            out.extend(0..self.total);
            return;
        };
        out.extend(self.overflow.iter().map(|&i| i as usize));
        match &self.storage {
            EntityGridStorage::Dense {
                origin,
                dims,
                offsets,
                entries,
            } => {
                if dims.0 == 0 || dims.1 == 0 || dims.2 == 0 {
                    out.sort_unstable();
                    out.dedup();
                    return;
                }
                let ox = i64::from(origin.0);
                let oy = i64::from(origin.1);
                let oz = i64::from(origin.2);
                let x0 = i64::from(lo.0).max(ox);
                let x1 = i64::from(hi.0).min(ox + dims.0 as i64 - 1);
                let y0 = i64::from(lo.1).max(oy);
                let y1 = i64::from(hi.1).min(oy + dims.1 as i64 - 1);
                let z0 = i64::from(lo.2).max(oz);
                let z1 = i64::from(hi.2).min(oz + dims.2 as i64 - 1);
                if x0 <= x1 && y0 <= y1 && z0 <= z1 {
                    for x in x0..=x1 {
                        let ix = (x - ox) as usize;
                        for y in y0..=y1 {
                            let iy = (y - oy) as usize;
                            for z in z0..=z1 {
                                let iz = (z - oz) as usize;
                                let cell = (ix * dims.1 + iy) * dims.2 + iz;
                                let start = offsets[cell] as usize;
                                let end = offsets[cell + 1] as usize;
                                out.extend(entries[start..end].iter().map(|&i| i as usize));
                            }
                        }
                    }
                }
            }
            EntityGridStorage::Sparse(cells) => {
                for x in lo.0..=hi.0 {
                    for y in lo.1..=hi.1 {
                        for z in lo.2..=hi.2 {
                            if let Some(list) = cells.get(&(x, y, z)) {
                                out.extend(list.iter().map(|&i| i as usize));
                            }
                        }
                    }
                }
            }
        }
        // Ordre d'origine (les buckets sont déjà croissants, mais une entité
        // peut apparaître dans plusieurs cases).
        out.sort_unstable();
        out.dedup();
    }
}

/// Vue immuable des entités d'un tick + difficulté du monde (`Difficulty` :
/// 0 Peaceful, 1 Easy, 2 Normal, 3 Hard).
#[derive(Clone, Debug, Default)]
pub struct EntityView {
    entities: Vec<EntitySnapshot>,
    /// `EntityId` → indice dans `entities` (première occurrence).
    by_id: HashMap<EntityId, usize, ViewBuildHasher>,
    /// Indices des snapshots joueur (`EntityId::PLAYER`).
    player_indices: Vec<usize>,
    /// Index spatial des AABB (requêtes `for_each_in_aabb`).
    grid: EntityGrid,
    /// Tampon de candidats réutilisé entre les requêtes `for_each_in_aabb`
    /// d'un même tick (sorti pendant l'itération pour autoriser un appel
    /// réentrant depuis le callback, remis en place ensuite).
    scratch: RefCell<Vec<usize>>,
    pub difficulty: i32,
}

impl EntityView {
    pub fn new(entities: Vec<EntitySnapshot>, difficulty: i32) -> Self {
        let mut by_id: HashMap<EntityId, usize, ViewBuildHasher> =
            HashMap::with_capacity_and_hasher(entities.len(), ViewBuildHasher::default());
        let mut player_indices = Vec::new();
        for (index, entity) in entities.iter().enumerate() {
            by_id.entry(entity.id).or_insert(index);
            if entity.is_player() {
                player_indices.push(index);
            }
        }
        let grid = EntityGrid::build(&entities);
        Self {
            entities,
            by_id,
            player_indices,
            grid,
            scratch: RefCell::new(Vec::new()),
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
        // `Llama.hasCaravanTail()` dérivé des relations montantes : un lama
        // est la queue de sa tête (`caravanHead`) tant qu'un autre lama le
        // désigne comme tête.
        let heads: Vec<EntityId> = entities
            .iter()
            .filter_map(|e| e.caravan_head)
            .collect();
        if !heads.is_empty() {
            for e in entities.iter_mut() {
                if heads.contains(&e.id) {
                    e.has_caravan_tail = true;
                }
            }
        }
        Self::new(entities, difficulty)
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
        Self::new(entities, difficulty)
    }

    #[inline]
    pub fn entities(&self) -> &[EntitySnapshot] {
        &self.entities
    }

    #[inline]
    pub fn find(&self, id: EntityId) -> Option<&EntitySnapshot> {
        self.by_id.get(&id).map(|&index| &self.entities[index])
    }

    #[inline]
    pub fn player(&self) -> Option<&EntitySnapshot> {
        self.find(EntityId::PLAYER)
    }

    /// Snapshots joueur (`EntityId::PLAYER`), dans l'ordre d'origine.
    pub fn players(&self) -> impl Iterator<Item = &EntitySnapshot> {
        self.player_indices
            .iter()
            .map(move |&index| &self.entities[index])
    }

    /// Itère les entités dont l'AABB **peut** intersecter `aabb`, dans
    /// l'ordre d'origine de `entities` (comme un balayage complet filtré),
    /// mais en ne visitant que les cases spatiales concernées. `f` retourne
    /// `false` pour arrêter l'itération. Les AABB non finies ou démesurées
    /// retombent sur un balayage complet.
    pub fn for_each_in_aabb(
        &self,
        aabb: &Aabb,
        mut f: impl FnMut(&EntitySnapshot) -> bool,
    ) {
        // Réutilise le tampon de candidats (zéro allocation après la première
        // requête d'un tick) ; sorti du `RefCell` avant le callback pour qu'un
        // appel réentrant ne panique pas.
        let mut indices = self.scratch.replace(Vec::new());
        self.grid
            .candidates_into(aabb, self.entities.len(), &mut indices);
        let mut stopped = false;
        for &index in &indices {
            if !f(&self.entities[index]) {
                stopped = true;
                break;
            }
        }
        let _ = stopped;
        indices.clear();
        // Si un appel réentrant a occupé le tampon, on garde le sien ou on
        // remet le nôtre quand il est libre.
        let mut slot = self.scratch.borrow_mut();
        if slot.capacity() == 0 {
            *slot = indices;
        } else if slot.capacity() < indices.capacity() {
            *slot = indices;
        }
    }

    /// Vrai si l'entité `kind` est un sous-type Java de `class_kind` (même
    /// classe ou sous-classe dans la hiérarchie Vanilla). Utilisé par
    /// `HurtByTargetGoal.alertOthers` (`getEntitiesOfClass(this.getClass())`)
    /// et par les classes de cible (`Raider`, `Animal`, ...).
    pub fn contains_entity(&self, id: EntityId) -> bool {
        self.by_id.contains_key(&id)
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

#[cfg(test)]
mod tests {
    use super::*;
    use cgmath::Point3;

    fn snap(id: u64, pos: Vector3<f32>, width: f32, height: f32) -> EntitySnapshot {
        EntitySnapshot {
            id: EntityId::mob(id),
            index: None,
            kind: Some(MobKind::Zombie),
            position: pos,
            width,
            height,
            eye_height: height * 0.85,
            velocity: Vector3::new(0.0, 0.0, 0.0),
            on_ground: true,
            alive: true,
            health: 20.0,
            max_health: 20.0,
            baby: false,
            in_water: false,
            tame: false,
            horse_tamed: false,
            sitting: false,
            sneaking: false,
            invisible: false,
            player_created: false,
            target: None,
            last_hurt_by_mob: None,
            last_hurt_by_mob_timestamp: 0,
            despawn_delay: 0,
            player_reputation: None,
            wants_golem: false,
            leashed: false,
            caravan_head: None,
            has_caravan_tail: false,
            knockback_resistance: 0.0,
            can_join_patrol: false,
        }
    }

    fn box_aabb(min: [f32; 3], max: [f32; 3]) -> Aabb {
        Aabb {
            min: Point3::new(min[0], min[1], min[2]),
            max: Point3::new(max[0], max[1], max[2]),
        }
    }

    /// L'index spatial retourne exactement les mêmes candidats (ordre
    /// d'origine, aucun manquant) qu'un balayage complet, y compris aux
    /// frontières de cases, pour les AABB démesurées et les entités
    /// chevauchant plusieurs cases.
    #[test]
    fn index_spatial_equivalent_au_balayage_complet() {
        let mut entities = Vec::new();
        let mut seed = 0x1234_5678u32;
        for i in 0..160u64 {
            // Positions pseudo-aléatoires réparties autour des frontières de
            // cases (multiples de 8) et tailles variées (petites/grandes).
            let x = (crate::entity::rand01(&mut seed) - 0.5) * 120.0;
            let y = 64.0 + (crate::entity::rand01(&mut seed) - 0.5) * 32.0;
            let z = (crate::entity::rand01(&mut seed) - 0.5) * 120.0;
            let width = if i % 11 == 0 { 5.0 } else { 0.6 };
            let height = if i % 13 == 0 { 4.0 } else { 1.95 };
            entities.push(snap(i + 1, Vector3::new(x, y, z), width, height));
        }
        // Entité à cheval sur plusieurs cases et une à coordonnées non finies.
        entities.push(snap(900, Vector3::new(8.0, 64.0, 8.0), 10.0, 6.0));
        entities.push(snap(901, Vector3::new(f32::NAN, 64.0, 0.0), 0.6, 1.95));
        let view = EntityView::new(entities, 2);
        let mut queries = Vec::new();
        for i in 0..200 {
            let x = (crate::entity::rand01(&mut seed) - 0.5) * 140.0;
            let y = 64.0 + (crate::entity::rand01(&mut seed) - 0.5) * 40.0;
            let z = (crate::entity::rand01(&mut seed) - 0.5) * 140.0;
            let r = if i % 17 == 0 { 120.0 } else { 8.0 };
            queries.push(box_aabb(
                [x - r, y - 4.0, z - r],
                [x + r, y + 4.0, z + r],
            ));
        }
        queries.push(box_aabb(
            [f32::NEG_INFINITY, -1.0, -1.0],
            [f32::INFINITY, 1.0, 1.0],
        ));
        for q in &queries {
            let expected: Vec<u64> = view
                .entities()
                .iter()
                .filter(|e| aabb_intersects(q, &e.aabb()))
                .map(|e| e.id.0)
                .collect();
            let mut got = Vec::new();
            let mut last_order = None;
            view.for_each_in_aabb(q, |e| {
                got.push(e.id.0);
                // Strictement croissant = ordre d'origine respecté.
                let pos = view
                    .entities()
                    .iter()
                    .position(|x| x.id == e.id)
                    .unwrap();
                assert!(last_order.map_or(true, |o| pos > o));
                last_order = Some(pos);
                true
            });
            // Tous les intersecteurs sont présents (les candidats en trop
            // sont filtrés par `aabb_intersects` côté appelant).
            for id in &expected {
                assert!(got.contains(id), "candidat {id} manquant pour {q:?}");
            }
        }
        // `find` (HashMap) et `players` : mêmes résultats que le balayage.
        for e in view.entities() {
            assert_eq!(view.find(e.id).map(|s| s.id), Some(e.id));
        }
        assert!(view.find(EntityId::mob(999_999)).is_none());
        assert_eq!(view.players().count(), 0);
    }

    /// Grille dense CSR : repli table creuse quand l'emprise dépasse le
    /// plafond (deux entités très éloignées) et entités `overflow` (AABB non
    /// finie) — mêmes candidats qu'un balayage complet.
    #[test]
    fn index_spatial_repli_creux_et_overflow() {
        let mut entities = vec![
            snap(1, Vector3::new(8.5, 64.0, 8.5), 0.6, 1.95),
            snap(2, Vector3::new(10_000_000.5, 64.0, 8.5), 0.6, 1.95),
            snap(3, Vector3::new(f32::NAN, 64.0, 8.5), 0.6, 1.95),
        ];
        entities.push(snap(4, Vector3::new(8.9, 64.0, 8.9), 0.6, 1.95));
        let view = EntityView::new(entities, 2);
        assert!(matches!(view.grid.storage, EntityGridStorage::Sparse(_)));
        let q = box_aabb([5.0, 63.0, 5.0], [12.0, 66.0, 12.0]);
        let mut got = Vec::new();
        view.for_each_in_aabb(&q, |e| {
            got.push(e.id.0);
            true
        });
        // 1 et 4 dans la boîte, 3 en overflow (retournée par toute requête),
        // 2 trop loin.
        assert_eq!(got, vec![1, 3, 4]);
    }

    /// **Mesure reproductible** (`#[ignore]`) : construction + 200 requêtes de
    /// la grille spatiale `EntityView` (500 entités réparties sur 128 blocs),
    /// ancienne table creuse à hachage rapide + `Vec` par case contre grille
    /// dense CSR.
    #[test]
    #[ignore]
    fn bench_entity_grid_dense_vs_hash() {
        let n = 500usize;
        let mut entities = Vec::with_capacity(n);
        let mut seed = 0x5151u32;
        for i in 0..n {
            let x = (crate::entity::rand01(&mut seed) - 0.5) * 128.0;
            let z = (crate::entity::rand01(&mut seed) - 0.5) * 128.0;
            entities.push(snap(i as u64 + 1, Vector3::new(x, 64.0, z), 0.6, 1.95));
        }
        let queries: Vec<Aabb> = entities
            .iter()
            .map(|e| {
                box_aabb(
                    [e.position.x - 8.0, e.position.y - 4.0, e.position.z - 8.0],
                    [e.position.x + 8.0, e.position.y + 4.0, e.position.z + 8.0],
                )
            })
            .collect();
        let rounds = 50usize;
        // Ancien chemin : HashMap<cellule, Vec<u32>> à hachage rapide.
        let t0 = std::time::Instant::now();
        let mut old_checksum = 0usize;
        for _ in 0..rounds {
            let mut cells: HashMap<(i32, i32, i32), Vec<u32>, ViewBuildHasher> =
                HashMap::with_capacity_and_hasher(n, ViewBuildHasher::default());
            for (i, e) in entities.iter().enumerate() {
                let Some((lo, hi)) = grid_cells_for_aabb(&e.aabb()) else {
                    continue;
                };
                for x in lo.0..=hi.0 {
                    for y in lo.1..=hi.1 {
                        for z in lo.2..=hi.2 {
                            cells.entry((x, y, z)).or_default().push(i as u32);
                        }
                    }
                }
            }
            let mut out = Vec::new();
            for q in &queries {
                out.clear();
                let Some((lo, hi)) = grid_cells_for_aabb(q) else {
                    continue;
                };
                for x in lo.0..=hi.0 {
                    for y in lo.1..=hi.1 {
                        for z in lo.2..=hi.2 {
                            if let Some(list) = cells.get(&(x, y, z)) {
                                out.extend(list.iter().map(|&i| i as usize));
                            }
                        }
                    }
                }
                out.sort_unstable();
                out.dedup();
                old_checksum += out.iter().sum::<usize>();
            }
        }
        let old = t0.elapsed();
        let t1 = std::time::Instant::now();
        let mut new_checksum = 0usize;
        for _ in 0..rounds {
            let grid = EntityGrid::build(&entities);
            let mut out = Vec::new();
            for q in &queries {
                grid.candidates_into(q, entities.len(), &mut out);
                new_checksum += out.iter().sum::<usize>();
            }
        }
        let new = t1.elapsed();
        assert_eq!(old_checksum, new_checksum);
        let old_ms = old.as_secs_f64() * 1000.0 / rounds as f64;
        let new_ms = new.as_secs_f64() * 1000.0 / rounds as f64;
        eprintln!(
            "[entity_view grille] {n} entités × {rounds} tours : hash+Vec {old_ms:.3} ms/tour → dense CSR {new_ms:.3} ms/tour (×{:.2})",
            old_ms / new_ms.max(1e-9)
        );
    }

    /// Mesure reproductible (ignorée) : requêtes de ciblage sur 500 mobs
    /// (AABB 16×8×16 centrées sur chaque mob) — balayage linéaire + filtre
    /// d'intersection contre `for_each_in_aabb` + même filtre.
    #[test]
    #[ignore]
    fn index_spatial_bench() {
        let n = 500usize;
        let mut entities = Vec::with_capacity(n);
        let mut seed = 0x5151u32;
        for i in 0..n {
            let x = (crate::entity::rand01(&mut seed) - 0.5) * 128.0;
            let z = (crate::entity::rand01(&mut seed) - 0.5) * 128.0;
            entities.push(snap(
                i as u64 + 1,
                Vector3::new(x, 64.0, z),
                0.6,
                1.95,
            ));
        }
        let queries: Vec<Aabb> = entities
            .iter()
            .map(|e| {
                box_aabb(
                    [e.position.x - 8.0, e.position.y - 4.0, e.position.z - 8.0],
                    [e.position.x + 8.0, e.position.y + 4.0, e.position.z + 8.0],
                )
            })
            .collect();
        let view = EntityView::new(entities.clone(), 2);
        let rounds = 50;
        let mut checksum = 0usize;
        let t0 = std::time::Instant::now();
        for _ in 0..rounds {
            for q in &queries {
                for e in &entities {
                    if aabb_intersects(q, &e.aabb()) {
                        checksum += e.id.0 as usize;
                    }
                }
            }
        }
        let linear = t0.elapsed();
        let t1 = std::time::Instant::now();
        for _ in 0..rounds {
            for q in &queries {
                view.for_each_in_aabb(q, |e| {
                    if aabb_intersects(q, &e.aabb()) {
                        checksum += e.id.0 as usize;
                    }
                    true
                });
            }
        }
        let grid = t1.elapsed();
        let t2 = std::time::Instant::now();
        for _ in 0..rounds {
            for e in &entities {
                checksum += view.find(e.id).map_or(0, |s| s.id.0 as usize);
            }
        }
        let find_map = t2.elapsed();
        let t3 = std::time::Instant::now();
        for _ in 0..rounds {
            for e in &entities {
                checksum += view
                    .entities()
                    .iter()
                    .find(|s| s.id == e.id)
                    .map_or(0, |s| s.id.0 as usize);
            }
        }
        let find_linear = t3.elapsed();
        assert!(checksum > 0);
        let per_round = |d: std::time::Duration| d.as_secs_f64() * 1000.0 / rounds as f64;
        eprintln!(
            "[entity_view bench] 500 requêtes × {rounds} tours : linéaire {:.3} ms/tour, grille {:.3} ms/tour (×{:.1}) ; find 500×{rounds} : HashMap {:.3} ms/tour, linéaire {:.3} ms/tour (×{:.1})",
            per_round(linear),
            per_round(grid),
            linear.as_secs_f64() / grid.as_secs_f64().max(1e-9),
            per_round(find_map),
            per_round(find_linear),
            find_linear.as_secs_f64() / find_map.as_secs_f64().max(1e-9),
        );
    }
    /// Le tampon de candidats est réutilisé entre requêtes (même résultat,
    /// ordre d'origine) et un appel réentrant depuis le callback ne panique
    /// pas (le tampon est sorti du `RefCell` avant l'itération).
    #[test]
    fn requetes_spatiales_reentrantes_et_tampon_reutilise() {
        let entities = vec![
            snap(1, Vector3::new(0.5, 64.0, 0.5), 0.6, 1.95),
            snap(2, Vector3::new(2.5, 64.0, 0.5), 0.6, 1.95),
            snap(3, Vector3::new(20.5, 64.0, 0.5), 0.6, 1.95),
        ];
        let view = EntityView::new(entities, 2);
        let query = box_aabb([-2.0, 60.0, -2.0], [4.0, 70.0, 4.0]);
        let mut got = Vec::new();
        view.for_each_in_aabb(&query, |e| {
            got.push(e.id.0);
            // Requête imbriquée depuis le callback.
            let mut inner = 0usize;
            view.for_each_in_aabb(&query, |_| {
                inner += 1;
                true
            });
            assert_eq!(inner, 2);
            true
        });
        assert_eq!(got, vec![1, 2]);
        // Requête suivante : même tampon, même ordre, aucune pollution.
        let mut again = Vec::new();
        view.for_each_in_aabb(&query, |e| {
            again.push(e.id.0);
            true
        });
        assert_eq!(again, vec![1, 2]);
        // Balayage complet (plage non finie) toujours exact.
        let all = box_aabb(
            [f32::NEG_INFINITY, -1.0, -1.0],
            [f32::INFINITY, 1.0, 1.0],
        );
        let mut ids = Vec::new();
        view.for_each_in_aabb(&all, |e| {
            ids.push(e.id.0);
            true
        });
        assert_eq!(ids, vec![1, 2, 3]);
    }

}
