// entity/falling_block.rs — Blocs qui tombent (`FallingBlockEntity`, 1.20.1).
//
// Modèle pur, sans `App` ni rendu : la physique suffit à décider quand le
// bloc doit être posé. L'appelant (`app::gameplay::update_falling_blocks`)
// consomme [`FallingBlockOutcome`] :
//   - `Falling`   : rien à faire ;
//   - `Landed`    : [`landing_action`] décide `Place`
//                   (`World::set_state_world(x, y, z, état)` + `discard`,
//                   Vanilla `setBlockAndUpdate`) ou `Break` (`discard` +
//                   `spawnAtLocation(block)`, destination non remplaçable) ;
//   - `Removed`   : simplement retirer l'entité.
//
// L'apparition est planifiée par [`schedule_fall_check`] (Vanilla
// `FallingBlock.updateShape`/`onPlace` → `scheduleTick(delay 2, 5 pour l'œuf
// de dragon)`) puis réalisée par [`can_fall`] + [`start_fall`]. Le registre
// thread_local [`spawn_falling_block`]/[`take_falling_blocks`] évite d'étendre
// `App` (`main.rs` hors périmètre de ce lot), comme `entity::projectile`.
//
// Portage de `net.minecraft.world.entity.item.FallingBlockEntity` (1.20.1) :
//   - gravité `-0.04` bloc/tick, traînée `0.98` sur les trois axes
//     (`FallingBlockEntity.tick` : `setDeltaMovement(add(0, -0.04, 0))` puis
//     `scale(0.98)`) → vitesse verticale asymptotique `-1.96` ;
//   - au contact du sol, le bloc est posé à `blockPosition()` et l'entité est
//     retirée (`onGround()` → `level.setBlockAndUpdate(blockpos, blockState)`
//     puis `discard()`) ; le cas poudre de béton (`ConcretePowderBlock`) est
//     laissé à l'app (`Block::onLand`), il n'entre pas dans ce modèle ;
//   - durée de vie : `time > 600` → `discard()` ;
//   - chute hors de la hauteur de construction : Vanilla retire l'entité quand
//     `time > 100` et que `blockPosition()` sort de
//     `[getMinBuildHeight, getMaxBuildHeight]` **et** que le chunk est chargé ;
//   - dimensions `EntityType.FALLING_BLOCK` : 0.98 × 0.98.
//
// Placements : Vanilla `FallingBlockEntity.tick` ne pose le bloc que si la
// cible est remplaçable (`blockstate.canBeReplaced(DirectionalPlaceContext)`)
// **et** que le dessous n'est pas libre (`!FallingBlock.isFree(below)`), sinon
// il retire l'entité et jette l'item du bloc (`spawnAtLocation`). C'est
// [`landing_action`]`::Place` / `::Break`, appliqué par l'app.
// [`landing_target_is_replaceable`] expose le tag `BlockTags.REPLACEABLE`
// (via `world::gen::tags::is_replaceable`).
//
// Enclumes (`BlockTags.ANVIL`) : `AnvilBlock.falling` pose
// `setHurtsEntities(2.0, 40)` au départ de la chute (`start_fall`), l'impact
// s'use selon `0.05 + ceil(fallDistance − 1) × 0.05` en conservant `facing`
// (`anvil_degrades_on_impact`/`apply_anvil_damage`) et `damaged_anvil` passe
// `cancelDrop` (détruite sans item) ; l'app joue `levelEvent` 1031/1029.
//
// Blocs suspects : `BrushableBlock` implémente `Fallable` et
// `BrushableBlock.tick` appelle `FallingBlockEntity.fall` puis
// `disableDrop()` (`cancelDrop = true`). [`can_fall`]/[`start_fall`] les
// acceptent comme les `FallingBlock` (sans changer [`is_falling_block`]),
// [`FallingBlock::disable_drop`] pose `cancel_drop` et `start_fall` oublie
// leur block entity ; à l'atterrissage, l'app les retire sans poser ni lâcher
// d'item et joue `onBrokenAfterFall` (casse, `GameEvent.BLOCK_DESTROY`).

use cgmath::{Point3, Vector3};

use crate::physics::{self, Aabb, EPSILON};
use crate::world::world::World;

/// Gravité par tick (`FallingBlockEntity.tick`).
pub const FALLING_BLOCK_GRAVITY: f32 = 0.04;
/// Traînée par tick (`FallingBlockEntity.tick`, `scale(0.98)`).
pub const FALLING_BLOCK_DRAG: f32 = 0.98;
/// Vitesse verticale asymptotique de la formule Vanilla :
/// `0.04 × 0.98 / (1 − 0.98)` (négative en chute).
pub const FALLING_BLOCK_TERMINAL_VELOCITY: f32 = -1.96;
/// Durée de vie (`time > 600` → `discard`).
pub const FALLING_BLOCK_LIFETIME: i32 = 600;
/// Âge minimal avant le contrôle « hors du monde » Vanilla (`time > 100`).
pub const VOID_CHECK_AGE: i32 = 100;
/// Dimensions `EntityType.FALLING_BLOCK` (0.98 × 0.98).
pub const FALLING_BLOCK_WIDTH: f32 = 0.98;
pub const FALLING_BLOCK_HEIGHT: f32 = 0.98;
/// `AnvilBlock.falling` : `setHurtsEntities(2.0F, 40)`.
pub const ANVIL_FALL_DAMAGE_PER_DISTANCE: f32 = 2.0;
/// `AnvilBlock.falling` : `setHurtsEntities(2.0F, 40)`.
pub const ANVIL_FALL_DAMAGE_MAX: i32 = 40;

/// Résultat d'un tick de bloc tombant.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FallingBlockOutcome {
    /// Le bloc est encore en l'air.
    Falling,
    /// Le bloc s'est posé : l'app doit écrire `block_id` en `(x, y, z)` et
    /// retirer l'entité (Vanilla `setBlockAndUpdate` + `discard`).
    Landed {
        block_id: u16,
        x: i32,
        y: i32,
        z: i32,
    },
    /// Entité retirée (âge > 600 ou chute hors de la hauteur du monde).
    Removed,
}

/// Un bloc en chute (sable, gravier, béton en poudre…).
///
/// `position` suit la convention des entités du moteur : centre de la base de
/// l'AABB (la position Vanilla de l'entité).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FallingBlock {
    /// ID de bloc (niveau bloc) à reposer à l'atterrissage.
    pub block_id: u16,
    /// État complet au moment de la chute (`FallingBlockEntity.blockState`) :
    /// préserve orientation/propriétés (pointed_dripstone, anvil…).
    pub block_state: u16,
    /// Centre de la base de l'AABB.
    pub position: Vector3<f32>,
    /// `Entity.xo/yo/zo` : position au tick précédent, pour le rendu
    /// (`Mth.lerp(partialTick, prev, current)`).
    pub prev_position: Vector3<f32>,
    /// Vélocité en blocs/tick.
    pub velocity: Vector3<f32>,
    /// Nombre de ticks écoulés (`FallingBlockEntity.time`).
    pub age: i32,
    /// `Entity.fallDistance` accumulée pendant la chute (pour
    /// `FallingBlockEntity.causeFallDamage`).
    pub fall_distance: f32,
    /// `FallingBlockEntity.hurtEntities` (`setHurtsEntities`).
    pub hurts_entities: bool,
    /// `FallingBlockEntity.fallDamagePerDistance`.
    pub fall_damage_per_distance: f32,
    /// `FallingBlockEntity.fallDamageMax` (40 par défaut).
    pub fall_damage_max: i32,
    /// `FallingBlockEntity.cancelDrop` : posé par [`FallingBlock::disable_drop`]
    /// (`BrushableBlock.tick`). À l'atterrissage, l'entité est retirée sans
    /// poser le bloc ni lâcher d'item (`onBrokenAfterFall`).
    pub cancel_drop: bool,
}

impl FallingBlock {
    /// Nouveau bloc tombant, immobile. Vanilla `FallingBlockEntity.fall`
    /// part avec la vélocité passée (souvent nulle).
    pub fn new(block_id: u16, position: Vector3<f32>) -> Self {
        let block_state = crate::world::block::default_state(block_id);
        Self::from_state_at(block_state, block_id, position)
    }

    /// Nouveau bloc tombant depuis un **état** de bloc complet (état par
    /// défaut déduit si `block_state` inconnu).
    pub fn from_state(block_state: u16, position: Vector3<f32>) -> Self {
        let block_id = crate::world::block::block_of_state(block_state);
        Self::from_state_at(block_state, block_id, position)
    }

    fn from_state_at(block_state: u16, block_id: u16, position: Vector3<f32>) -> Self {
        Self {
            block_id,
            block_state,
            position,
            prev_position: position,
            velocity: Vector3::new(0.0, 0.0, 0.0),
            age: 0,
            fall_distance: 0.0,
            hurts_entities: false,
            fall_damage_per_distance: 0.0,
            fall_damage_max: 40,
            cancel_drop: false,
        }
    }

    /// `FallingBlockEntity.disableDrop()` : `cancelDrop = true` (les blocs
    /// suspects se brisent à l'atterrissage au lieu de se poser).
    pub fn disable_drop(&mut self) {
        self.cancel_drop = true;
    }

    /// Variante depuis une position de bloc (centre X/Z, base Y).
    pub fn from_block(block_id: u16, x: i32, y: i32, z: i32) -> Self {
        Self::new(
            block_id,
            Vector3::new(x as f32 + 0.5, y as f32, z as f32 + 0.5),
        )
    }

    /// Variante depuis un état de bloc et une position de bloc.
    pub fn from_state_block(block_state: u16, x: i32, y: i32, z: i32) -> Self {
        Self::from_state(
            block_state,
            Vector3::new(x as f32 + 0.5, y as f32, z as f32 + 0.5),
        )
    }

    /// `FallingBlockEntity.setHurtsEntities(fallDamagePerDistance, fallDamageMax)`.
    pub fn set_hurts_entities(&mut self, fall_damage_per_distance: f32, fall_damage_max: i32) {
        self.hurts_entities = true;
        self.fall_damage_per_distance = fall_damage_per_distance;
        self.fall_damage_max = fall_damage_max;
    }

    /// `FallingBlockEntity.causeFallDamage` (branche `BlockTags.ANVIL`) :
    /// `i = ceil(fallDistance − 1)` ; condition
    /// `random.nextFloat() < 0.05 + i × 0.05` (seulement si `f > 0.0F`).
    /// Le tirage est fourni par l'appelant (`roll` dans `[0, 1)`) pour rester
    /// déterministe et sur le PRNG de jeu.
    pub fn anvil_degrades_on_impact(&self, damage: f32, roll: f32) -> bool {
        if damage <= 0.0 || !is_anvil_block(self.block_id) {
            return false;
        }
        let i = (self.fall_distance - 1.0).ceil() as i32;
        i >= 0 && roll < 0.05 + i as f32 * 0.05
    }

    /// `AnvilBlock.damage(blockState)` appliqué à l'état du bloc tombant
    /// (`FallingBlockEntity.causeFallDamage`). `anvil` → `chipped_anvil` →
    /// `damaged_anvil` (même `facing`) ; sur `damaged_anvil`, `cancelDrop`
    /// passe à vrai (l'enclume est détruite à l'atterrissage, sans item) et
    /// `block_state` reste l'état courant, comme Vanilla. Renvoie vrai si une
    /// transition a eu lieu (y compris la destruction).
    pub fn apply_anvil_damage(&mut self) -> bool {
        use crate::container::anvil::{damage_anvil, AnvilDamage};
        if self.cancel_drop {
            return false;
        }
        let name = crate::minecraft_data::block_name(self.block_id);
        let next_name = match damage_anvil(name) {
            AnvilDamage::Chipped => "chipped_anvil",
            AnvilDamage::Damaged => "damaged_anvil",
            AnvilDamage::Broken => {
                self.cancel_drop = true;
                return true;
            }
            AnvilDamage::NotAnvil => return false,
        };
        let Some(target) = crate::minecraft_data::id_by_name(next_name) else {
            return false;
        };
        let facing =
            crate::world::block::property(self.block_state, "facing").unwrap_or("north");
        let next_state = crate::world::block::state_with(target, &[("facing", facing)])
            .unwrap_or_else(|| crate::world::block::default_state(target));
        self.block_id = target;
        self.block_state = next_state;
        true
    }

    /// `FallingBlockEntity.causeFallDamage` : `i = ceil(fallDistance − 1)` ;
    /// `min(floor(i × perDistance), max)` ; 0 si `i < 0` ou non blessant.
    pub fn impact_damage(&self) -> f32 {
        if !self.hurts_entities {
            return 0.0;
        }
        let i = (self.fall_distance - 1.0).ceil() as i32;
        if i < 0 {
            return 0.0;
        }
        let raw = (i as f32) * self.fall_damage_per_distance;
        raw.floor().min(self.fall_damage_max as f32).max(0.0)
    }

    /// AABB courante (`EntityType.FALLING_BLOCK` : 0.98 × 0.98).
    pub fn aabb(&self) -> Aabb {
        Aabb::new(
            Point3::new(self.position.x, self.position.y, self.position.z),
            FALLING_BLOCK_WIDTH,
            FALLING_BLOCK_HEIGHT,
        )
    }

    /// Position de bloc Vanilla `blockPosition()` : plancher de la position.
    pub fn block_pos(&self) -> (i32, i32, i32) {
        (
            self.position.x.floor() as i32,
            self.position.y.floor() as i32,
            self.position.z.floor() as i32,
        )
    }

    /// Vrai si l'entité a dépassé sa durée de vie (`time > 600`).
    pub fn expired(&self) -> bool {
        self.age > FALLING_BLOCK_LIFETIME
    }

    /// Un tick de chute (1/20 s) — `FallingBlockEntity.tick` (1.20.1).
    ///
    /// Le monde est emprunté en lecture seule : l'atterrissage est **signalé**
    /// par [`FallingBlockOutcome::Landed`], l'écriture du bloc reste à l'app.
    pub fn tick(&mut self, world: &World) -> FallingBlockOutcome {
        // `ClientLevel.tickNonPassenger` → `Entity.setOldPosAndRot` :
        // `xo/yo/zo` avant le tick (le serveur les pose au constructeur).
        self.prev_position = self.position;
        self.age += 1;

        // `time > 600` → discard.
        if self.expired() {
            return FallingBlockOutcome::Removed;
        }

        // Gravité puis déplacement ; la traînée est appliquée après le
        // déplacement, dans l'ordre du code Vanilla.
        self.velocity.y =
            (self.velocity.y - FALLING_BLOCK_GRAVITY).max(FALLING_BLOCK_TERMINAL_VELOCITY);
        let (on_ground, dy) = self.move_and_collide(world);
        if !on_ground && dy < 0.0 {
            self.fall_distance += -dy;
        }
        // `Entity.move` → `tryCheckInsideBlocks` → `HoneyBlock.entityInside`
        // (`doSlideMovement`, sans effets : `FallingBlockEntity` n'est pas une
        // entité à effets de glissement Vanilla).
        let aabb = self.aabb();
        crate::world::block::environment::entity_inside_honey_slide(
            world,
            [aabb.min.x, aabb.min.y, aabb.min.z],
            [aabb.max.x, aabb.max.y, aabb.max.z],
            [self.position.x, self.position.y, self.position.z],
            on_ground,
            FALLING_BLOCK_WIDTH,
            &mut self.velocity,
            Some(&mut self.fall_distance),
        );

        if on_ground {
            let (x, y, z) = self.block_pos();
            return FallingBlockOutcome::Landed {
                block_id: self.block_id,
                x,
                y,
                z,
            };
        }

        // `FallingBlockEntity.tick` : une poudre de béton qui entre dans l'eau
        // (`flag1`) solidifie immédiatement dans la case d'eau, même sans
        // contact avec le sol.
        if crate::world::block::concrete_powder::is_concrete_powder(self.block_id) {
            let (x, y, z) = self.block_pos();
            let here = world.get_state_world(x, y, z);
            if crate::world::block::concrete_powder::is_water_state(here) {
                return FallingBlockOutcome::Landed {
                    block_id: self.block_id,
                    x,
                    y,
                    z,
                };
            }
        }

        self.velocity *= FALLING_BLOCK_DRAG;

        // Chute hors de la hauteur de construction (`time > 100`, chunk
        // chargé) — Vanilla `FallingBlockEntity.tick`.
        if self.age > VOID_CHECK_AGE {
            let (x, y, z) = self.block_pos();
            let min_y = world.dimension.min_y();
            let max_y = min_y + world.dimension.height();
            let loaded = world
                .get_chunk(
                    x.div_euclid(crate::world::chunk::CHUNK_SIZE_X as i32),
                    z.div_euclid(crate::world::chunk::CHUNK_SIZE_Z as i32),
                )
                .is_some();
            if loaded && (y <= min_y || y > max_y) {
                return FallingBlockOutcome::Removed;
            }
        }

        FallingBlockOutcome::Falling
    }

    /// Déplacement + collisions axe par axe (Y → X → Z), même schéma que
    /// `ItemEntity`/`Projectile`. Renvoie `(contact vertical bloquant, dy)`.
    fn move_and_collide(&mut self, world: &World) -> (bool, f32) {
        let mut on_ground = false;

        let aabb = self.aabb();
        let dy = physics::sweep_axis(world, &aabb, self.velocity.y, 1);
        self.position.y += dy;
        if self.velocity.y < 0.0 && dy > self.velocity.y + EPSILON {
            on_ground = true;
        }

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

        (on_ground, dy)
    }
}

/// `BlockTags.REPLACEABLE` (air, eau, lave, herbe, neige…).
///
/// Vanilla teste cette propriété (`blockstate.canBeReplaced(...)`) avant de
/// poser (l. 146) ; ce helper sert donc aussi bien au modèle qu'aux appelants
/// qui veulent décider de l'écrasement (protection de zone, fluidlog). Il
/// renvoie `false` pour un chunk non chargé (air hors limites = `BLOCK_AIR`
/// côté `World`, mais ce n'est pas une destination fiable).
pub fn landing_target_is_replaceable(world: &World, x: i32, y: i32, z: i32) -> bool {
    let loaded = world
        .get_chunk(
            x.div_euclid(crate::world::chunk::CHUNK_SIZE_X as i32),
            z.div_euclid(crate::world::chunk::CHUNK_SIZE_Z as i32),
        )
        .is_some();
    if !loaded {
        return false;
    }
    let block = world.get_block_world(x, y, z);
    crate::world::gen::tags::is_replaceable(block)
}

// ── Branchement app : blocs « Fallable » et planification ───────────────────

/// Décision d'atterrissage Vanilla (`FallingBlockEntity.tick`, l. 146-190).
///
/// `flag2 = blockstate.canBeReplaced(...)`, `flag3 = FallingBlock.isFree(below)`
/// et `flag4 = blockState.canSurvive(...) && !flag3`. Le moteur n'a pas de
/// `canSurvive` par état pour le sable/gravier (toujours vrai) : `Place` si la
/// cible est remplaçable **et** que le dessous n'est pas libre, `Break` sinon
/// (le bloc casse et donne son item, `spawnAtLocation(block)`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FallingBlockLanding {
    /// `setBlockAndUpdate(blockpos, blockState)` + `discard`.
    Place,
    /// `discard` + `spawnAtLocation(block)` (destination non remplaçable ou
    /// dessous libre).
    Break,
}

/// `FallingBlock.isFree(state)` : air, feu, liquide ou `canBeReplaced`.
pub fn is_free_block(block_id: u16) -> bool {
    crate::world::gen::tags::is_replaceable(block_id)
}

/// Le bloc est-il une sous-classe Vanilla de `FallingBlock` ?
///
/// `SandBlock` (sable, sable rouge), `GravelBlock`, `ConcretePowderBlock`,
/// `AnvilBlock` (anvil/chipped/damaged) et `DragonEggBlock`. Les sables/graviers
/// suspects sont des `BrushableBlock` en 1.20.1 : ce ne sont pas des
/// `FallingBlock`, mais ils implémentent `Fallable` et passent par
/// [`is_fallable`]/[`can_fall`]/[`start_fall`] (voir [`FallingBlock::cancel_drop`]).
pub fn is_falling_block(block_id: u16) -> bool {
    let name = crate::minecraft_data::block_name(block_id);
    matches!(
        name,
        "sand"
            | "red_sand"
            | "gravel"
            | "dragon_egg"
            | "anvil"
            | "chipped_anvil"
            | "damaged_anvil"
    ) || name.ends_with("_concrete_powder")
}

/// `BlockTags.ANVIL` (`anvil`, `chipped_anvil`, `damaged_anvil`) : enclume
/// blessante à la chute (`AnvilBlock.falling` → `setHurtsEntities(2, 40)`),
/// usure à l'impact et sons `levelEvent 1031`/`1029`.
pub fn is_anvil_block(block_id: u16) -> bool {
    matches!(
        crate::minecraft_data::block_name(block_id),
        "anvil" | "chipped_anvil" | "damaged_anvil"
    )
}

/// Le bloc tombe-t-il par la planification générique (`FallingBlock` ou
/// `BrushableBlock`/`Fallable`) ?
pub fn is_fallable(block_id: u16) -> bool {
    is_falling_block(block_id)
        || crate::world::block_entity::brushable::is_brushable_block(block_id)
}

/// `getDelayAfterPlace()` : 2 ticks par défaut (blocs suspects
/// `BrushableBlock.TICK_DELAY` : 2), 5 pour l'œuf de dragon
/// (`DragonEggBlock.getDelayAfterPlace`).
pub fn fall_delay(block_id: u16) -> u32 {
    if crate::minecraft_data::block_name(block_id) == "dragon_egg" {
        5
    } else {
        2
    }
}

/// `FallingBlock.tick` : `isFree(below) && y >= getMinBuildHeight()` ;
/// `BrushableBlock.tick` applique la même condition dans son tick planifié.
pub fn can_fall(world: &World, x: i32, y: i32, z: i32) -> bool {
    if y < world.dimension.min_y() {
        return false;
    }
    let block = world.get_block_world(x, y, z);
    is_fallable(block) && is_free_block(world.get_block_world(x, y - 1, z))
}

/// `FallingBlockEntity.fall(level, pos, state)` : retire le bloc source
/// (`setBlock(pos, fluidState.createLegacyBlock())`, ici de l'air) et renvoie
/// l'entité. `None` si le bloc ne peut pas tomber. Pour un `BrushableBlock`,
/// la block entity source est oubliée (`setBlock` la retire) et
/// `disableDrop()` est appliqué (`cancelDrop = true`).
pub fn start_fall(world: &mut World, x: i32, y: i32, z: i32) -> Option<FallingBlock> {
    if !can_fall(world, x, y, z) {
        return None;
    }
    let block_id = world.get_block_world(x, y, z);
    let brushable = crate::world::block_entity::brushable::is_brushable_block(block_id);
    let state = world.get_state_world(x, y, z);
    world.set_block_world(x, y, z, crate::world::chunk::BLOCK_AIR);
    if brushable {
        crate::world::block_entity::forget((x, y, z));
    }
    let mut entity = FallingBlock::from_state(
        state,
        Vector3::new(x as f32 + 0.5, y as f32, z as f32 + 0.5),
    );
    entity.block_id = block_id;
    if brushable {
        entity.disable_drop();
    }
    // `AnvilBlock.falling(FallingBlockEntity)` : `setHurtsEntities(2.0F, 40)`.
    if is_anvil_block(block_id) {
        entity.set_hurts_entities(ANVIL_FALL_DAMAGE_PER_DISTANCE, ANVIL_FALL_DAMAGE_MAX);
    }
    Some(entity)
}

/// Action d'atterrissage Vanilla pour la position cible de [`FallingBlock::tick`].
pub fn landing_action(world: &World, x: i32, y: i32, z: i32) -> FallingBlockLanding {
    let replaceable = landing_target_is_replaceable(world, x, y, z);
    let free_below = is_free_block(world.get_block_world(x, y - 1, z));
    if replaceable && !free_below {
        FallingBlockLanding::Place
    } else {
        FallingBlockLanding::Break
    }
}

/// Vérification de chute en attente (Vanilla `scheduleTick(pos, this, delay)`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PendingFall {
    pub pos: (i32, i32, i32),
    /// Ticks restants avant le contrôle.
    pub delay: u32,
}

thread_local! {
    /// Blocs en chute vivants (même schéma que `entity::projectile`) : l'app
    /// prend la liste, la tique puis la rend (`app::gameplay::
    /// update_falling_blocks`). `main.rs` n'a pas de champ dédié.
    static FALLING_BLOCKS: std::cell::RefCell<Vec<FallingBlock>> =
        const { std::cell::RefCell::new(Vec::new()) };
    /// Contrôles `FallingBlock.tick` planifiés (delay 2 / 5).
    static PENDING_FALLS: std::cell::RefCell<Vec<PendingFall>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

/// Accès mutable au registre des blocs tombants (tests, rendu).
pub fn with_falling_blocks<R>(f: impl FnOnce(&mut Vec<FallingBlock>) -> R) -> R {
    FALLING_BLOCKS.with(|slot| f(&mut slot.borrow_mut()))
}

/// Ajoute un bloc tombant (`Level.addFreshEntity`).
pub fn spawn_falling_block(block: FallingBlock) {
    FALLING_BLOCKS.with(|slot| slot.borrow_mut().push(block));
}

/// Retire la liste du registre (l'app la tique puis la rend).
pub fn take_falling_blocks() -> Vec<FallingBlock> {
    FALLING_BLOCKS.with(|slot| std::mem::take(&mut *slot.borrow_mut()))
}

/// Rend la liste tickée au registre.
pub fn put_falling_blocks(list: Vec<FallingBlock>) {
    FALLING_BLOCKS.with(|slot| *slot.borrow_mut() = list);
}

/// Vide registre + vérifications planifiées (tests, changement de monde).
pub fn clear_falling_blocks() {
    FALLING_BLOCKS.with(|slot| slot.borrow_mut().clear());
    PENDING_FALLS.with(|slot| slot.borrow_mut().clear());
}

/// Nombre de blocs tombants vivants (F3, tests).
pub fn falling_block_count() -> usize {
    FALLING_BLOCKS.with(|slot| slot.borrow().len())
}

/// Planifie un contrôle de chute (`FallingBlock.updateShape` → `scheduleTick`).
/// Dédupliqué par position : le délai le plus court gagne.
pub fn schedule_fall_check(x: i32, y: i32, z: i32, delay: u32) {
    PENDING_FALLS.with(|slot| {
        let mut list = slot.borrow_mut();
        if let Some(entry) = list.iter_mut().find(|p| p.pos == (x, y, z)) {
            entry.delay = entry.delay.min(delay);
        } else {
            list.push(PendingFall {
                pos: (x, y, z),
                delay,
            });
        }
    });
}

/// Avance les contrôles planifiés d'un tick et renvoie les positions échues
/// (l'app appelle ensuite [`can_fall`] + [`start_fall`]).
pub fn take_due_fall_checks() -> Vec<(i32, i32, i32)> {
    PENDING_FALLS.with(|slot| {
        let mut list = slot.borrow_mut();
        let mut due = Vec::new();
        list.retain_mut(|p| {
            if p.delay <= 1 {
                due.push(p.pos);
                false
            } else {
                p.delay -= 1;
                true
            }
        });
        due
    })
}

/// Nombre de contrôles de chute planifiés (tests).
pub fn pending_fall_count() -> usize {
    PENDING_FALLS.with(|slot| slot.borrow().len())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::minecraft_data;
    use crate::world::chunk::{BLOCK_AIR, BLOCK_SAND, BLOCK_STONE, BLOCK_WATER};
    use crate::world::gen::tags::is_replaceable;

    fn data() {
        assert!(minecraft_data::init(), "données de blocs absentes");
    }

    /// Sol de pierre à y = 299 sur 32 × 32, air au-dessus.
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

    /// `FallingBlockEntity` mémorise `xo/yo/zo` avant chaque tick
    /// (`ClientLevel.tickNonPassenger` → `setOldPosAndRot`).
    #[test]
    fn tick_memorise_la_position_precedente() {
        data();
        let world = flat_world();
        let mut sand = FallingBlock::from_block(BLOCK_SAND, 4, 310, 6);
        let before = sand.position;
        assert_eq!(sand.tick(&world), FallingBlockOutcome::Falling);
        assert_eq!(sand.prev_position, before);
        assert!(sand.position.y < before.y);
    }

    /// `FallingBlockEntity.tick` : gravité 0.04, traînée 0.98, atterrissage
    /// sur la pierre à `blockPosition()` = (4, 300, 6).
    #[test]
    fn sand_falls_and_lands_on_stone() {
        data();
        let world = flat_world();
        let mut sand = FallingBlock::from_block(BLOCK_SAND, 4, 310, 6);
        let mut outcome = FallingBlockOutcome::Falling;
        for _ in 0..200 {
            outcome = sand.tick(&world);
            if outcome != FallingBlockOutcome::Falling {
                break;
            }
        }
        assert_eq!(
            outcome,
            FallingBlockOutcome::Landed {
                block_id: BLOCK_SAND,
                x: 4,
                y: 300,
                z: 6,
            }
        );
        assert!(
            (sand.position.y - 300.0).abs() < 1e-3,
            "base posée sur le dessus du bloc de pierre : {}",
            sand.position.y
        );
        assert!(
            (sand.position.x - 4.5).abs() < 1e-5 && (sand.position.z - 6.5).abs() < 1e-5,
            "X/Z conservés : {:?}",
            sand.position
        );
        // La cible est de l'air : le tag REPLACEABLE le confirme.
        assert!(landing_target_is_replaceable(&world, 4, 300, 6));
        assert!(is_replaceable(world.get_block_world(4, 300, 6)));
        assert!(
            !is_replaceable(BLOCK_STONE),
            "la pierre n'est pas remplaçable"
        );
    }

    /// Une colonne d'eau au-dessus du sol : le bloc traverse l'eau (pas de
    /// collision) et s'arrête sur la pierre ; la destination (eau) est
    /// remplaçable — Vanilla l'écrase avec `setBlockAndUpdate`.
    #[test]
    fn water_column_is_replaced_at_landing() {
        data();
        let mut world = flat_world();
        for y in 300..=305 {
            world.set_block_world(10, y, 10, BLOCK_WATER);
        }
        // Un chunk non chargé à cette position ? Non : monde plat 0..31.
        let mut sand = FallingBlock::from_block(BLOCK_SAND, 10, 306, 10);
        let mut landed = None;
        for _ in 0..200 {
            match sand.tick(&world) {
                FallingBlockOutcome::Landed { x, y, z, .. } => {
                    landed = Some((x, y, z));
                    break;
                }
                FallingBlockOutcome::Removed => panic!("le sable ne doit pas être retiré"),
                FallingBlockOutcome::Falling => {}
            }
        }
        assert_eq!(landed, Some((10, 300, 10)));
        assert_eq!(world.get_block_world(10, 300, 10), BLOCK_WATER);
        assert!(
            landing_target_is_replaceable(&world, 10, 300, 10),
            "l'eau est remplaçable"
        );
    }

    /// Durée de vie : `time > 600` → `Removed` (aucun bloc posé).
    #[test]
    fn expires_after_600_ticks_in_the_void() {
        let world = World::with_seed(21);
        // Position dans un chunk jamais chargé : la physique ne touche rien et
        // le contrôle de vide ne s'applique pas (chunk non chargé).
        let mut block = FallingBlock::new(BLOCK_SAND, Vector3::new(0.5, 400.0, 0.5));
        // Vélocité nulle : sans chunk, `sweep_axis` ne rencontre rien, mais la
        // gravité finit par faire sortir de la hauteur au-delà de l'âge 100.
        let mut outcome = FallingBlockOutcome::Falling;
        for _ in 0..=FALLING_BLOCK_LIFETIME {
            outcome = block.tick(&world);
            if outcome == FallingBlockOutcome::Removed {
                break;
            }
        }
        assert_eq!(block.age, FALLING_BLOCK_LIFETIME + 1);
        assert_eq!(outcome, FallingBlockOutcome::Removed);
        assert!(block.expired());
    }

    /// Chute hors du monde : après 100 ticks, un chunk chargé et `y` sous
    /// `Dimension::min_y()` retire l'entité.
    #[test]
    fn below_build_height_is_removed() {
        let mut world = World::with_seed(21);
        world.get_or_create_chunk(0, 0);
        let mut block = FallingBlock::new(BLOCK_SAND, Vector3::new(8.5, -70.0, 8.5));
        block.age = VOID_CHECK_AGE; // le prochain tick porte l'âge à 101
        assert_eq!(block.tick(&world), FallingBlockOutcome::Removed);
    }

    /// Ticks répétés après atterrissage et positions extrêmes : aucune panique.
    #[test]
    fn no_panic_on_repeated_ticks_and_edges() {
        let world = flat_world();
        let mut block = FallingBlock::from_block(BLOCK_SAND, -5, 302, 40);
        for _ in 0..50 {
            let _ = block.tick(&world);
        }
        let mut deep = FallingBlock::new(BLOCK_SAND, Vector3::new(-1.0e6, -1.0e6, 1.0e6));
        for _ in 0..10 {
            let _ = deep.tick(&world);
        }
    }

    /// `FallingBlock.tick` → `can_fall`/`start_fall` : le bloc source devient
    /// de l'air et l'entité part du centre du bloc (`fall()` : x+0.5, y, z+0.5).
    #[test]
    fn start_fall_removes_the_source_and_spawns_at_block_center() {
        data();
        let mut world = flat_world();
        world.set_block_world(4, 303, 6, BLOCK_SAND);
        assert!(can_fall(&world, 4, 303, 6));
        let entity = start_fall(&mut world, 4, 303, 6).expect("le sable tombe");
        assert_eq!(world.get_block_world(4, 303, 6), BLOCK_AIR);
        assert_eq!(entity.block_id, BLOCK_SAND);
        assert_eq!(entity.position, Vector3::new(4.5, 303.0, 6.5));
        // Plus rien à faire tomber à cette position.
        assert!(!can_fall(&world, 4, 303, 6));
        assert!(start_fall(&mut world, 4, 303, 6).is_none());
    }

    /// La pierre ne tombe pas ; posé sur un support, le sable non plus.
    #[test]
    fn supported_or_non_fallable_blocks_do_not_fall() {
        data();
        let mut world = flat_world();
        world.set_block_world(4, 300, 6, BLOCK_SAND);
        assert!(!can_fall(&world, 4, 300, 6), "pierre en dessous");
        world.set_block_world(4, 301, 6, BLOCK_STONE);
        assert!(!can_fall(&world, 4, 301, 6), "la pierre n'est pas Fallable");
        assert!(is_falling_block(crate::minecraft_data::id_by_name("gravel").unwrap()));
        assert!(!is_falling_block(BLOCK_STONE));
        assert_eq!(
            fall_delay(crate::minecraft_data::id_by_name("dragon_egg").unwrap()),
            5
        );
        assert_eq!(fall_delay(BLOCK_SAND), 2);
    }

    /// `landing_action` : `Place` sur une cible remplaçable avec support,
    /// `Break` sur un bloc non remplaçable et `Break` si le dessous est libre
    /// (`flag3 = isFree(below)`).
    #[test]
    fn landing_action_places_or_breaks() {
        data();
        let mut world = flat_world();
        // (4, 300) air au-dessus de la pierre → Place.
        world.set_block_world(4, 300, 6, BLOCK_AIR);
        assert_eq!(landing_action(&world, 4, 300, 6), FallingBlockLanding::Place);
        // Cible en pierre → Break.
        world.set_block_world(4, 300, 6, BLOCK_STONE);
        assert_eq!(landing_action(&world, 4, 300, 6), FallingBlockLanding::Break);
        // Cible remplaçable mais dessous libre → Break (Vanilla flag3).
        world.set_block_world(4, 302, 6, BLOCK_AIR);
        world.set_block_world(4, 301, 6, BLOCK_AIR);
        assert_eq!(landing_action(&world, 4, 302, 6), FallingBlockLanding::Break);
    }

    /// `BrushableBlock` (`Fallable`) : `suspicious_sand`/`suspicious_gravel`
    /// ne sont pas des `FallingBlock` mais tombent par [`is_fallable`] ;
    /// `start_fall` oublie la block entity, conserve `dusted` dans l'état de
    /// l'entité et pose `cancel_drop` (`disableDrop`).
    #[test]
    fn brushable_blocks_fall_with_cancel_drop_and_forget_block_entity() {
        data();
        let _guard = crate::world::block_entity::test_lock();
        crate::world::block_entity::clear_registry();
        clear_falling_blocks();
        for (i, name) in ["suspicious_sand", "suspicious_gravel"].iter().enumerate() {
            let block = minecraft_data::id_by_name(name).unwrap();
            assert!(!is_falling_block(block), "{name} n'est pas un FallingBlock");
            assert!(is_fallable(block), "{name} est Fallable");
            let mut world = flat_world();
            let dusted = crate::world::block::state_with(block, &[("dusted", "2")]).unwrap();
            let (x, z) = (4 + i as i32, 6);
            world.set_state_world(x, 303, z, dusted);
            crate::world::block_entity::store(
                (x, 303, z),
                crate::world::block_entity::BlockEntity::Brushable(
                    crate::world::block_entity::brushable::BrushableState::new(),
                ),
            );
            assert!(can_fall(&world, x, 303, z), "{name} sans support tombe");
            let mut entity = start_fall(&mut world, x, 303, z).expect("chute");
            assert_eq!(entity.block_id, block);
            assert_eq!(entity.block_state, dusted, "dusted conservé");
            assert!(entity.cancel_drop, "disableDrop() : brise à l'atterrissage");
            assert!(crate::world::block::is_air_state(world.get_state_world(x, 303, z)));
            assert!(
                crate::world::block_entity::get((x, 303, z)).is_none(),
                "block entity source oubliée"
            );
            let mut landed = None;
            for _ in 0..200 {
                if let FallingBlockOutcome::Landed { x, y, z, .. } = entity.tick(&world) {
                    landed = Some((x, y, z));
                    break;
                }
            }
            assert_eq!(landed, Some((x, 300, z)), "{name} atterrit sur la pierre");
        }
        crate::world::block_entity::clear_registry();
        clear_falling_blocks();
    }

    /// `schedule_fall_check` déduplique par position (délai minimal) et
    /// `take_due_fall_checks` sert après le délai Vanilla (2 ticks).
    /// `AnvilBlock.falling` : une enclume qui tombe blesse (`2.0`, max 40),
    /// s'use à l'impact selon `0.05 + i × 0.05` en conservant `facing`, et
    /// `damaged_anvil` → destruction (`cancelDrop`, état inchangé comme Vanilla).
    #[test]
    fn anvil_falling_hurts_degrades_keeps_facing_and_breaks_cancel_drop() {
        data();
        let mut world = flat_world();
        let anvil = minecraft_data::id_by_name("anvil").unwrap();
        let chipped = minecraft_data::id_by_name("chipped_anvil").unwrap();
        let damaged = minecraft_data::id_by_name("damaged_anvil").unwrap();
        let state = crate::world::block::state_with(anvil, &[("facing", "east")]).unwrap();
        world.set_state_world(4, 302, 6, state);
        let mut entity = start_fall(&mut world, 4, 302, 6).expect("l'enclume tombe");
        assert!(is_anvil_block(anvil));
        assert!(!is_anvil_block(BLOCK_SAND));
        assert!(entity.hurts_entities, "AnvilBlock.falling : setHurtsEntities");
        assert_eq!(entity.fall_damage_per_distance, ANVIL_FALL_DAMAGE_PER_DISTANCE);
        assert_eq!(entity.fall_damage_max, ANVIL_FALL_DAMAGE_MAX);

        // `i = ceil(fallDistance - 1)` : fallDistance 2 → i = 1 → seuil 0,10.
        entity.fall_distance = 2.0;
        assert!(!entity.anvil_degrades_on_impact(0.0, 0.0), "dégâts nuls");
        assert!(entity.anvil_degrades_on_impact(2.0, 0.099));
        assert!(!entity.anvil_degrades_on_impact(2.0, 0.10));
        let sand = FallingBlock::from_block(BLOCK_SAND, 4, 303, 6);
        assert!(!sand.anvil_degrades_on_impact(2.0, 0.0), "pas une enclume");

        assert!(entity.apply_anvil_damage());
        assert_eq!(entity.block_id, chipped);
        assert_eq!(
            crate::world::block::property(entity.block_state, "facing"),
            Some("east")
        );
        assert!(entity.apply_anvil_damage());
        assert_eq!(entity.block_id, damaged);
        assert_eq!(
            crate::world::block::property(entity.block_state, "facing"),
            Some("east")
        );
        assert!(!entity.cancel_drop);
        assert!(entity.apply_anvil_damage());
        assert!(entity.cancel_drop, "damaged_anvil → null → cancelDrop");
        assert_eq!(entity.block_id, damaged, "blockState reste l'état courant");
        assert!(!entity.apply_anvil_damage(), "déjà détruite");
    }

    #[test]
    fn fall_checks_are_deduplicated_and_delayed() {
        clear_falling_blocks();
        schedule_fall_check(1, 2, 3, 5);
        schedule_fall_check(1, 2, 3, 2);
        assert_eq!(pending_fall_count(), 1);
        assert!(take_due_fall_checks().is_empty(), "tick 1 : délai 2 → 1");
        assert_eq!(take_due_fall_checks(), vec![(1, 2, 3)], "tick 2 : échu");
        assert_eq!(pending_fall_count(), 0);
        // Registre : ordre stable, put/take.
        spawn_falling_block(FallingBlock::from_block(BLOCK_SAND, 1, 80, 1));
        spawn_falling_block(FallingBlock::from_block(BLOCK_SAND, 2, 80, 2));
        assert_eq!(falling_block_count(), 2);
        let mut list = take_falling_blocks();
        assert_eq!(list[0].position.x, 1.5);
        list[1].age = 9;
        put_falling_blocks(list);
        with_falling_blocks(|l| assert_eq!(l[1].age, 9));
        clear_falling_blocks();
        assert_eq!(falling_block_count(), 0);
    }
}
