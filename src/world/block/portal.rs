//! `PortalBlock` / activation du portail du Nether + `PortalForcer` (P7).
//!
//! Ports 1.20.1 :
//! - `world/level/portal/PortalShape.java` (`findEmptyPortalShape`,
//!   `calculateBottomLeft`, `calculateWidth`, `calculateHeight`,
//!   `createPortalBlocks`) ;
//! - `world/level/block/BaseFireBlock.java` (`getState`, `canBePlacedAt`,
//!   `isPortal`) : activation au briquet (obsidienne adjacente + cadre vide) ;
//! - `world/level/portal/PortalForcer.java` (`findPortalAround`,
//!   `createPortal` : spirale de 16, `canHostFrame`, cadre d'obsidienne
//!   2×3, plateforme de secours) ;
//! - `world/level/block/NetherPortalBlock.java` (`randomTick` : apparition de
//!   `ZombifiedPiglin` en Overworld sous `doMobSpawning`/difficulté) ;
//! - `world/entity/Entity.java` (`findDimensionEntryPoint`,
//!   `DimensionType.getTeleportationScale`, `getDimensionChangingDelay` =
//!   **300 ticks**).
//!
//! L'API est exposée pour le câblage côté app :
//! - activation : `try_ignite_portal(world, pos)` (pos = position du feu, le
//!   bloc d'air devant l'obsidienne cliquée),
//!   `try_ignite_portal_from_fire(world, pos)` (`BaseFireBlock.onPlace` :
//!   feu/feu d'âme déjà posé dans le cadre, propagation ou lave) ou
//!   `try_ignite_portal_click(world, clicked, face)` (pos = bloc cliqué) ;
//! - voyage : `portal_travel(&mut state, &mut from, &mut to, pos)` avec
//!   `PortalTravelState` (cooldown 300 ticks) ; le joueur est déplacé par
//!   l'appelant vers `PortalTravel::position` dans `to.dimension`.
//!
//! Les deux mondes doivent exister (`World::with_seed_and_dimension`) ; la
//! recherche/creation du portail d'arrivée génère les chunks nécessaires.

use cgmath::Point3;

use super::super::chunk::{Chunk, Face, BLOCK_AIR, CHUNK_SIZE_X, CHUNK_SIZE_Y, CHUNK_SIZE_Z};
use crate::world::gen::blocks::{BLOCK_NETHER_PORTAL, BLOCK_OBSIDIAN};
use crate::world::world::World;

/// Largeur/hauteur minimales et maximales du cadre (`PortalShape`).
pub const MIN_WIDTH: i32 = 2;
pub const MAX_WIDTH: i32 = 21;
pub const MIN_HEIGHT: i32 = 3;
pub const MAX_HEIGHT: i32 = 21;

/// `Entity.getDimensionChangingDelay()` : délai de réutilisation d'un portail.
pub const PORTAL_COOLDOWN_TICKS: i32 = 300;

/// Rayon de recherche d'un portail existant (`PortalForcer.SEARCH_RADIUS`) —
/// réduit à 16 quand la destination est le Nether (`findPortalAround`).
pub const SEARCH_RADIUS: i32 = 128;
/// `PortalForcer.CREATE_RADIUS` : rayon de la spirale de création.
pub const CREATE_RADIUS: i32 = 16;

/// Axe horizontal du portail (`NetherPortalBlock.AXIS`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PortalAxis {
    /// `axis=x` : la largeur du portail court le long de X.
    X,
    /// `axis=z` : la largeur du portail court le long de Z.
    Z,
}

impl PortalAxis {
    pub fn opposite(self) -> PortalAxis {
        match self {
            PortalAxis::X => PortalAxis::Z,
            PortalAxis::Z => PortalAxis::X,
        }
    }

    /// Nom de valeur de la propriété `axis`.
    pub fn property(self) -> &'static str {
        match self {
            PortalAxis::X => "x",
            PortalAxis::Z => "z",
        }
    }

    /// `Direction.get(POSITIVE, axis)` : pas unitaire le long de l'axe.
    pub fn step(self) -> (i32, i32, i32) {
        match self {
            PortalAxis::X => (1, 0, 0),
            PortalAxis::Z => (0, 0, 1),
        }
    }
}

/// ID du bloc `minecraft:nether_portal`.
pub fn portal_block_id() -> u16 {
    crate::minecraft_data::id_by_name("nether_portal").unwrap_or(BLOCK_NETHER_PORTAL)
}

/// ID du bloc `minecraft:obsidian` (matériau du cadre).
pub fn portal_frame_block() -> u16 {
    crate::minecraft_data::id_by_name("obsidian").unwrap_or(BLOCK_OBSIDIAN)
}

/// État `nether_portal[axis=…]` (défaut `axis=x`).
pub fn portal_state(axis: PortalAxis) -> u16 {
    crate::world::block::state_with(portal_block_id(), &[("axis", axis.property())])
        .unwrap_or_else(|| crate::world::block::default_state(portal_block_id()))
}

/// `NetherPortalBlock` : vrai si l'état est un bloc de portail.
pub fn is_portal_state(state: u16) -> bool {
    crate::world::block::block_of_state(state) == portal_block_id()
}

/// `NetherPortalBlock.randomTick` (1.20.1) : dans une dimension naturelle
/// (`natural()` vrai = Overworld), sous `doMobSpawning`, `nextInt(2000) <
/// difficulty.getId()` fait apparaître un `ZombifiedPiglin` au-dessus du bloc
/// non-portail sous la colonne de portail si `isValidSpawn` est vrai.
///
/// La position du portail (cellule du bloc de portail le plus bas) est mise en
/// file dans `World::pending_portal_spawns` ; l'app crée l'entité
/// (`App::spawn_pending_portal_spawns`) et applique son équipement de spawn
/// (`golden_sword`, `finalizeSpawn`). Écart documenté : `setPortalCooldown()`
/// n'a pas d'effet observable côté mobs (le moteur ne fait voyager que le
/// joueur), et les prédicats `isValidSpawn` spécifiques à certains blocs
/// (`always`/`never`/`ice`/`frosted_ice`) sont approchés par la liste
/// ci-dessous + `isFaceSturdy(UP)` + émission de lumière < 14 (règle par
/// défaut de `BlockBehaviour`).
pub fn random_tick(world: &mut World, pos: (i32, i32, i32), rng: &mut u32) {
    use crate::world::gen::dimension::Dimension;
    if !world.do_mob_spawning || world.dimension != Dimension::Overworld {
        return;
    }
    if !is_portal_state(world.get_state_world(pos.0, pos.1, pos.2)) {
        return;
    }
    if crate::entity::rand_int(rng, 2000) >= u32::from(world.difficulty.min(3)) {
        return;
    }
    let (mut x, _, mut z) = pos;
    let mut y = pos.1;
    // `while (level.getBlockState(pos).is(this)) pos = pos.below();`
    let min_y = -2048;
    while y > min_y && is_portal_state(world.get_state_world(x, y, z)) {
        y -= 1;
    }
    let below = world.get_state_world(x, y, z);
    if is_valid_spawn_state(below) {
        world
            .pending_portal_spawns
            .push((x as f64, (y + 1) as f64, z as f64));
    }
}

/// `BlockState.isValidSpawn` pour `EntityType.ZOMBIFIED_PIGLIN`
/// (`BlockBehaviour.Properties.isValidSpawn` par défaut + exceptions
/// `Blocks::always`/`Blocks::never` des blocs pleins concernés).
fn is_valid_spawn_state(state: u16) -> bool {
    let block = crate::world::block::block_of_state(state);
    if crate::minecraft_data::block_by_id(block).is_none() {
        return false;
    }
    let name = crate::minecraft_data::block_name(block);
    if matches!(
        name,
        "soul_sand" | "mud" | "redstone_lamp" | "carved_pumpkin" | "jack_o_lantern"
    ) {
        return true;
    }
    if name == "bedrock"
        || name == "barrier"
        || name == "glass"
        || name == "tinted_glass"
        || name.ends_with("_stained_glass")
        || name.ends_with("_trapdoor")
        || name == "scaffolding"
        || name == "chorus_flower"
    {
        return false;
    }
    let emit = crate::minecraft_data::block_by_id(block)
        .map(|info| info.emit_light)
        .unwrap_or(0);
    emit < 14
        && crate::world::gen::shape_update::is_face_sturdy(
            state,
            crate::world::gen::block_predicate::Dir::Up,
        )
}

/// Axe d'un état de portail (`None` si ce n'est pas un portail).
pub fn axis_of_state(state: u16) -> Option<PortalAxis> {
    if !is_portal_state(state) {
        return None;
    }
    match crate::world::block::property(state, "axis") {
        Some("z") => Some(PortalAxis::Z),
        _ => Some(PortalAxis::X),
    }
}

/// Vrai si le bloc est de l'obsidienne (`PortalShape.FRAME`).
fn is_frame_block(world: &World, x: i32, y: i32, z: i32) -> bool {
    crate::world::block::block_of_state(world.get_state_world(x, y, z)) == portal_frame_block()
}

/// `PortalShape.isEmpty` : air, feu ou portail.
fn is_empty(world: &World, x: i32, y: i32, z: i32) -> bool {
    let state = world.get_state_world(x, y, z);
    if crate::world::block::is_air_state(state) {
        return true;
    }
    let block = crate::world::block::block_of_state(state);
    let name = crate::minecraft_data::block_name(block);
    name == "fire" || name == "soul_fire" || is_portal_state(state)
}

/// `BlockState.canBeReplaced()` + fluide vide (`PortalForcer.canPortalReplaceBlock`).
fn can_replace_for_portal(world: &World, x: i32, y: i32, z: i32) -> bool {
    let state = world.get_state_world(x, y, z);
    let block = crate::world::block::block_of_state(state);
    crate::world::gen::tags::is_replaceable(block)
        && !crate::world::gen::blocks::is_fluid_block(block)
}

/// `BlockState.isSolid()` (colonnes de la spirale de création).
fn is_solid(world: &World, x: i32, y: i32, z: i32) -> bool {
    Chunk::is_solid(crate::world::block::block_of_state(
        world.get_state_world(x, y, z),
    ))
}

/// `Direction.WEST`/`SOUTH` : sens de parcours de la largeur dans `PortalShape`.
fn right_dir(axis: PortalAxis) -> (i32, i32, i32) {
    match axis {
        PortalAxis::X => (-1, 0, 0),
        PortalAxis::Z => (0, 0, 1),
    }
}

// ── Coordonnées verticales ─────────────────────────────────────────────────
//
// Le moteur stocke les chunks sur `CHUNK_SIZE_Y` niveaux **locaux** (0 =
// `minBuildHeight` de la dimension) ; le `World` et la physique utilisent ces
// y locaux. Dans le Nether (`min_y` Vanilla = 0) local == y Vanilla ; dans
// l'Overworld Vanilla `min_y = -64`, donc y local = y Vanilla + 64.

/// `getMinBuildHeight()` en coordonnées locales : 0 par construction.
const LOCAL_MIN_Y: i32 = 0;

/// `getMaxBuildHeight()` exclusif en coordonnées locales (`getGenDepth`).
fn local_height(dim: crate::world::gen::dimension::Dimension) -> i32 {
    // Source unique : `Dimension::height()` (Overworld 384, Nether 128,
    // End 256). Le chunk moteur a toujours `CHUNK_SIZE_Y` niveaux de stockage ;
    // seule la plage réellement générée/valide dépend de la dimension.
    dim.height()
}

/// `minBuildHeight` Vanilla d'une dimension (pour convertir le `clamp` de
/// `PortalForcer.createPortal`, exprimé en y Vanilla).
fn vanilla_min_y(dim: crate::world::gen::dimension::Dimension) -> i32 {
    // `Dimension::min_y()` : -64 Overworld, 0 Nether/End. `to_local_y` ajoute
    // donc +64 pour l'Overworld uniquement.
    dim.min_y()
}

/// `PortalShape` : cadre d'obsidienne vide, prêt à être rempli.
#[derive(Clone, Copy, Debug)]
pub struct PortalShape {
    /// Coin intérieur bas « droit » (`bottomLeft` de Java).
    pub bottom_left: (i32, i32, i32),
    pub axis: PortalAxis,
    pub width: i32,
    pub height: i32,
    /// Nombre de blocs de portail déjà présents dans le cadre.
    pub portal_blocks: i32,
}

impl PortalShape {
    /// `new PortalShape(level, pos, axis)`.
    pub fn find(world: &World, pos: (i32, i32, i32), axis: PortalAxis) -> PortalShape {
        let mut bottom_left = Self::calculate_bottom_left(world, pos, axis);
        let (width, height) = match bottom_left {
            Some(bl) => {
                let width = Self::calculate_width(world, bl, axis);
                let height = if width > 0 {
                    Self::calculate_height(world, bl, axis, width)
                } else {
                    0
                };
                (width, height)
            }
            None => {
                bottom_left = Some(pos);
                (1, 1)
            }
        };
        PortalShape {
            bottom_left: bottom_left.unwrap_or(pos),
            axis,
            width,
            height,
            portal_blocks: 0,
        }
    }

    /// `PortalShape.calculateBottomLeft`.
    fn calculate_bottom_left(
        world: &World,
        mut pos: (i32, i32, i32),
        axis: PortalAxis,
    ) -> Option<(i32, i32, i32)> {
        // Java : `for (i = Math.max(minBuildHeight, y - 21); y > i && isEmpty(below); y = below)`.
        // La borne est **fixe** (calculée depuis l'ordonnée d'origine), sinon
        // la descente ne s'arrête qu'au minBuildHeight.
        let min_y = LOCAL_MIN_Y.max(pos.1 - 21);
        while pos.1 > min_y && is_empty(world, pos.0, pos.1 - 1, pos.2) {
            pos.1 -= 1;
        }
        let (dx, _, dz) = right_dir(axis);
        let opposite = (-dx, 0, -dz);
        let j = get_distance_until_edge_above_frame(world, pos, opposite, axis) - 1;
        if j < 0 {
            None
        } else {
            Some((pos.0 + opposite.0 * j, pos.1, pos.2 + opposite.2 * j))
        }
    }

    /// `PortalShape.calculateWidth`.
    fn calculate_width(world: &World, bottom_left: (i32, i32, i32), axis: PortalAxis) -> i32 {
        let i = get_distance_until_edge_above_frame(world, bottom_left, right_dir(axis), axis);
        if (MIN_WIDTH..=MAX_WIDTH).contains(&i) {
            i
        } else {
            0
        }
    }

    /// `PortalShape.calculateHeight` (+ `hasTopFrame`).
    fn calculate_height(
        world: &World,
        bottom_left: (i32, i32, i32),
        axis: PortalAxis,
        width: i32,
    ) -> i32 {
        let mut shape = PortalShape {
            bottom_left,
            axis,
            width,
            height: 0,
            portal_blocks: 0,
        };
        let i = shape.get_distance_until_top(world);
        if (MIN_HEIGHT..=MAX_HEIGHT).contains(&i) && shape.has_top_frame(world, i) {
            i
        } else {
            0
        }
    }

    /// `PortalShape.hasTopFrame`.
    fn has_top_frame(&self, world: &World, height: i32) -> bool {
        let (rx, _, rz) = right_dir(self.axis);
        for i in 0..self.width {
            let p = (
                self.bottom_left.0 + rx * i,
                self.bottom_left.1 + height,
                self.bottom_left.2 + rz * i,
            );
            if !is_frame_block(world, p.0, p.1, p.2) {
                return false;
            }
        }
        true
    }

    /// `PortalShape.getDistanceUntilTop` (met à jour `portal_blocks`).
    fn get_distance_until_top(&mut self, world: &World) -> i32 {
        let (rx, _, rz) = right_dir(self.axis);
        for i in 0..MAX_HEIGHT {
            let side_a = (
                self.bottom_left.0 - rx,
                self.bottom_left.1 + i,
                self.bottom_left.2 - rz,
            );
            if !is_frame_block(world, side_a.0, side_a.1, side_a.2) {
                return i;
            }
            let side_b = (
                self.bottom_left.0 + rx * self.width,
                self.bottom_left.1 + i,
                self.bottom_left.2 + rz * self.width,
            );
            if !is_frame_block(world, side_b.0, side_b.1, side_b.2) {
                return i;
            }
            for j in 0..self.width {
                let p = (
                    self.bottom_left.0 + rx * j,
                    self.bottom_left.1 + i,
                    self.bottom_left.2 + rz * j,
                );
                if !is_empty(world, p.0, p.1, p.2) {
                    return i;
                }
                if is_portal_state(world.get_state_world(p.0, p.1, p.2)) {
                    self.portal_blocks += 1;
                }
            }
        }
        MAX_HEIGHT
    }

    /// `PortalShape.isValid`.
    pub fn is_valid(&self) -> bool {
        (MIN_WIDTH..=MAX_WIDTH).contains(&self.width)
            && (MIN_HEIGHT..=MAX_HEIGHT).contains(&self.height)
    }

    /// `PortalShape.createPortalBlocks` : remplit l'intérieur du cadre.
    pub fn create_portal_blocks(&self, world: &mut World) -> usize {
        let state = portal_state(self.axis);
        let (rx, _, rz) = right_dir(self.axis);
        let mut placed = 0usize;
        for h in 0..self.height {
            for w in 0..self.width {
                let x = self.bottom_left.0 + rx * w;
                let y = self.bottom_left.1 + h;
                let z = self.bottom_left.2 + rz * w;
                world.set_state_world(x, y, z, state);
                placed += 1;
            }
        }
        placed
    }
}

/// `PortalShape.getDistanceUntilEdgeAboveFrame`.
fn get_distance_until_edge_above_frame(
    world: &World,
    pos: (i32, i32, i32),
    dir: (i32, i32, i32),
    axis: PortalAxis,
) -> i32 {
    let _ = axis;
    for i in 0..=MAX_WIDTH {
        let p = (pos.0 + dir.0 * i, pos.1, pos.2 + dir.2 * i);
        if !is_empty(world, p.0, p.1, p.2) {
            if is_frame_block(world, p.0, p.1, p.2) {
                return i;
            }
            break;
        }
        if !is_frame_block(world, p.0, p.1 - 1, p.2) {
            break;
        }
    }
    0
}

/// `PortalShape.findEmptyPortalShape` : cadre valide **sans** bloc de portail,
/// en essayant l'axe demandé puis l'autre (comme Java).
pub fn find_empty_portal_shape(
    world: &World,
    pos: (i32, i32, i32),
    axis: PortalAxis,
) -> Option<PortalShape> {
    for candidate in [axis, axis.opposite()] {
        let shape = PortalShape::find(world, pos, candidate);
        if shape.is_valid() && shape.portal_blocks == 0 {
            return Some(shape);
        }
    }
    None
}

/// **Activation** : `BaseFireBlock.getState(level, pos)` — `pos` est la
/// position du bloc d'air devant l'obsidienne (là où le briquet pose le feu).
/// Remplit le cadre vide de blocs de portail et renvoie `true`.
///
/// Vanilla exige un bloc d'air à `pos` ; aucun feu n'est posé hors cadre
/// (l'API ne porte que les portails, comportement documenté).
pub fn try_ignite_portal(world: &mut World, pos: (i32, i32, i32)) -> bool {
    try_ignite_portal_at(world, pos, true)
}

/// Variante appelée par `BaseFireBlock.onPlace` : le feu vient d'être écrit
/// à `pos`, qui contient donc désormais `fire` ou `soul_fire` (et non plus de
/// l'air). `PortalShape.findEmptyPortalShape` accepte feu/feu d'âme comme
/// remplaçables (`is_empty`), exactement comme `BaseFireBlock.onPlace` qui
/// allume le cadre dès qu'un feu y est posé (propagation, lave, briquet).
pub fn try_ignite_portal_from_fire(world: &mut World, pos: (i32, i32, i32)) -> bool {
    let state = world.get_state_world(pos.0, pos.1, pos.2);
    let block = crate::world::block::block_of_state(state);
    if !(crate::world::block::is_air_state(state)
        || crate::world::block::fire::is_fire(block)
        || crate::world::block::fire::is_soul_fire(block))
    {
        return false;
    }
    try_ignite_portal_at(world, pos, false)
}

fn try_ignite_portal_at(world: &mut World, pos: (i32, i32, i32), require_air: bool) -> bool {
    use crate::world::gen::dimension::Dimension;
    // `BaseFireBlock.inPortalDimension` : seul l'Overworld et le Nether
    // allument un portail d'obsidienne (aucun portail dans l'End).
    if !matches!(world.dimension, Dimension::Overworld | Dimension::Nether) {
        return false;
    }
    if require_air
        && !crate::world::block::is_air_state(world.get_state_world(pos.0, pos.1, pos.2))
    {
        return false;
    }
    // `BaseFireBlock.canBePlacedAt` → `isPortal` : au moins une obsidienne
    // adjacente (les six voisins, comme Java).
    let has_obsidian = [
        (0, 0, -1),
        (0, 0, 1),
        (-1, 0, 0),
        (1, 0, 0),
        (0, -1, 0),
        (0, 1, 0),
    ]
    .iter()
    .any(|(dx, dy, dz)| is_frame_block(world, pos.0 + dx, pos.1 + dy, pos.2 + dz));
    if !has_obsidian {
        return false;
    }
    let Some(shape) = find_empty_portal_shape(world, pos, PortalAxis::X) else {
        return false;
    };
    shape.create_portal_blocks(world) > 0
}

/// **Activation par clic** : `clicked` est le bloc visé, `face` la face
/// cliquée ; la position du feu est `clicked + normale(face)` (comme
/// `FlintAndSteelItem.useOn`). `true` si un portail a été allumé.
pub fn try_ignite_portal_click(world: &mut World, clicked: (i32, i32, i32), face: Face) -> bool {
    let (fx, fy, fz) = face.normal();
    try_ignite_portal(world, (clicked.0 + fx, clicked.1 + fy, clicked.2 + fz))
}

/// Vrai si `item_id` est un briquet (`flint_and_steel`), item pur
/// (`ItemStack::new_item`, id de `items.json`).
pub fn is_flint_and_steel_item(item_id: u16) -> bool {
    crate::minecraft_data::item_name_by_id(item_id as u32) == Some("flint_and_steel")
}

/// État du voyage de portail (cooldown 300 ticks) — à porter par l'app
/// (joueur). `tick()` doit être appelé 20 fois par seconde.
#[derive(Clone, Copy, Debug, Default)]
pub struct PortalTravelState {
    cooldown: i32,
}

impl PortalTravelState {
    pub fn new() -> Self {
        Self { cooldown: 0 }
    }

    /// `Entity.portalCooldown` restant (ticks).
    pub fn cooldown(&self) -> i32 {
        self.cooldown
    }

    /// `Entity.isOnPortalCooldown()`.
    pub fn in_cooldown(&self) -> bool {
        self.cooldown > 0
    }

    /// `Entity.processPortalCooldown()` (un tick).
    pub fn tick(&mut self) {
        if self.cooldown > 0 {
            self.cooldown -= 1;
            if self.cooldown < 0 {
                self.cooldown = 0;
            }
        }
    }

    /// `Entity.setPortalCooldown()` : 300 ticks (`getDimensionChangingDelay`).
    pub fn mark_travelled(&mut self) {
        self.cooldown = PORTAL_COOLDOWN_TICKS;
    }
}

/// Résultat d'un voyage : position d'arrivée (pieds) et axe du portail.
#[derive(Clone, Copy, Debug)]
pub struct PortalTravel {
    pub position: Point3<f32>,
    pub axis: PortalAxis,
}

/// Rectangle intérieur d'un portail trouvé (`BlockUtil.FoundRectangle`).
#[derive(Clone, Copy, Debug)]
pub struct FoundRectangle {
    pub min_corner: (i32, i32, i32),
    pub width: i32,
    pub height: i32,
    pub axis: PortalAxis,
}

/// `BlockUtil.getLargestRectangleAround` restreint à un plan de portail :
/// depuis un bloc de portail, remonte/descend et parcourt l'axe pour trouver le
/// rectangle entier. `min_corner` est le coin de **plus petites coordonnées**
/// le long de `axis.step()` (même convention que `createPortal`).
pub fn portal_rectangle(world: &World, pos: (i32, i32, i32)) -> Option<FoundRectangle> {
    let state = world.get_state_world(pos.0, pos.1, pos.2);
    let axis = axis_of_state(state)?;
    let (dx, _, dz) = axis.step();
    // Descend jusqu'au bloc de portail le plus bas.
    let mut bottom = pos;
    while is_portal_state(world.get_state_world(bottom.0, bottom.1 - 1, bottom.2)) {
        bottom.1 -= 1;
    }
    // Va au fond du côté -axis.step() (plus petites coordonnées).
    let mut min = bottom;
    while is_portal_state(world.get_state_world(min.0 - dx, min.1, min.2 - dz)) {
        min.0 -= dx;
        min.2 -= dz;
    }
    let mut width = 1;
    while is_portal_state(world.get_state_world(min.0 + dx * width, min.1, min.2 + dz * width)) {
        width += 1;
    }
    let mut height = 1;
    while is_portal_state(world.get_state_world(min.0, min.1 + height, min.2)) {
        height += 1;
    }
    Some(FoundRectangle {
        min_corner: min,
        width,
        height,
        axis,
    })
}

/// Génère le voisinage d'un point (`rayon` chunks).
fn load_area(world: &mut World, x: i32, z: i32, radius_chunks: i32) {
    let cx = x.div_euclid(CHUNK_SIZE_X as i32);
    let cz = z.div_euclid(CHUNK_SIZE_Z as i32);
    for dx in -radius_chunks..=radius_chunks {
        for dz in -radius_chunks..=radius_chunks {
            world.get_or_create_chunk(cx + dx, cz + dz);
        }
    }
}

/// `PortalForcer.findPortalAround` : portail le plus proche de `target` dans
/// les chunks **chargés** (rayon `radius` blocs). La génération de chunks
/// distants est à la charge de `portal_travel` (repli « créer un portail »
/// quand rien n'est trouvé, approximation documentée : le POI manager Vanilla
/// charge les chunks de la zone).
pub fn find_closest_portal(
    world: &World,
    target: (i32, i32, i32),
    radius: i32,
) -> Option<FoundRectangle> {
    let mut best: Option<(i64, FoundRectangle)> = None;
    let r = radius.max(0);
    let min_y = LOCAL_MIN_Y;
    let max_y = local_height(world.dimension);
    let y_first = 1.max(min_y);
    let y_last = (max_y - 2).max(y_first);
    // Parcours des chunks chargés : un rayon entier de 128 blocs = 17×17
    // chunks potentiels, mais on ne lit que ceux présents dans le monde.
    let chunk_radius = (r / CHUNK_SIZE_X as i32) + 1;
    let (tx, ty, tz) = target;
    let tcx = tx.div_euclid(CHUNK_SIZE_X as i32);
    let tcz = tz.div_euclid(CHUNK_SIZE_Z as i32);
    // Chaque `(dcx, dcz)` produit une clé unique : aucun ensemble `seen`
    // n'est nécessaire (l'ancien `HashSet` allouait et hachait à chaque
    // recherche de portail pour des doublons impossibles).
    for dcx in -chunk_radius..=chunk_radius {
        for dcz in -chunk_radius..=chunk_radius {
            let key = (tcx + dcx, tcz + dcz);
            let Some(arc) = world.get_chunk(key.0, key.1) else {
                continue;
            };
            let Ok(chunk) = arc.lock() else { continue };
            for lx in 0..CHUNK_SIZE_X {
                for lz in 0..CHUNK_SIZE_Z {
                    let x = key.0 * CHUNK_SIZE_X as i32 + lx as i32;
                    let z = key.1 * CHUNK_SIZE_Z as i32 + lz as i32;
                    let ddx = (x - tx) as i64;
                    let ddz = (z - tz) as i64;
                    if ddx * ddx + ddz * ddz > (r as i64 + 1) * (r as i64 + 1) {
                        continue;
                    }
                    for ly in y_first..=y_last {
                        let state = chunk.get_state(lx, ly as usize, lz);
                        if !is_portal_state(state) {
                            continue;
                        }
                        let y = min_y + ly;
                        // Le rectangle est calculé hors du verrou de chunk :
                        // le bloc le plus proche est ensuite relu via `World`.
                        let dy = (y - ty).abs() as i64;
                        let dist = ddx * ddx + ddz * ddz + dy * dy;
                        if best.as_ref().map(|(d, _)| dist < *d).unwrap_or(true) {
                            best = Some((
                                dist,
                                FoundRectangle {
                                    min_corner: (x, y, z),
                                    width: 1,
                                    height: 1,
                                    axis: axis_of_state(state).unwrap_or(PortalAxis::X),
                                },
                            ));
                        }
                        break;
                    }
                }
            }
        }
    }
    let (_, provisional) = best?;
    // Rectangle complet (les blocs de portail sont contigus).
    Some(portal_rectangle(world, provisional.min_corner).unwrap_or(provisional))
}

/// `PortalForcer.canHostFrame` : un cadre 4 de haut × 3 de large peut être posé
/// ici (sol solide dessous, blocs remplaçables à l'intérieur).
fn can_host_frame(world: &World, pos: (i32, i32, i32), axis: PortalAxis, offset: i32) -> bool {
    // `direction` = étape positive de l'axe ; `clockwise` = perpendiculaire.
    let (dx, _, dz) = axis.step();
    let (cx, cz) = match axis {
        PortalAxis::X => (0, 1),
        PortalAxis::Z => (-1, 0),
    };
    for i in -1..3 {
        for j in -1..4 {
            let p = (
                pos.0 + dx * i + cx * offset,
                pos.1 + j,
                pos.2 + dz * i + cz * offset,
            );
            if j < 0 && !is_solid(world, p.0, p.1, p.2) {
                return false;
            }
            if j >= 0 && !can_replace_for_portal(world, p.0, p.1, p.2) {
                return false;
            }
        }
    }
    true
}

/// `PortalForcer.createPortal` (approximé sur : la bordure du monde et le
/// « au-dessus du toit » ; le reste est porté : spirale de 16, `canHostFrame`,
/// repli à `clamp(y, max(min_y+1, 70), max_y-10)`, cadre d'obsidienne 2×3 et
/// plateforme de secours).
pub fn create_portal(
    world: &mut World,
    target: (i32, i32, i32),
    axis: PortalAxis,
) -> Option<FoundRectangle> {
    let min_y = LOCAL_MIN_Y;
    let max_y = local_height(world.dimension) - 1;
    // Le voisinage doit être généré pour lire la spirale.
    load_area(world, target.0, target.2, 1);

    let direction = axis.step();
    let mut best: Option<(i64, (i32, i32, i32))> = None;
    let mut best_fallback: Option<(i64, (i32, i32, i32))> = None;
    let mut spiral: Vec<(i32, i32)> = Vec::new();
    spiral_around(target.0, target.2, CREATE_RADIUS, &mut spiral);
    'outer: for (x, z) in spiral {
        // Hauteur de surface (`MOTION_BLOCKING`) : premier y disponible en
        // partant du haut.
        let mut top = None;
        for y in (min_y + 1..=max_y - 2).rev() {
            if is_solid(world, x, y, z) || can_replace_for_portal(world, x, y, z) {
                top = Some(y);
                break;
            }
        }
        let Some(top) = top else { continue };
        let mut y = top.min(max_y - 1);
        while y >= min_y {
            if !can_replace_for_portal(world, x, y, z) {
                y -= 1;
                continue;
            }
            let mut l = y;
            while l > min_y && can_replace_for_portal(world, x, l - 1, z) {
                l -= 1;
            }
            if l + 4 > max_y {
                y = l - 1;
                continue;
            }
            let j1 = y - l;
            if !(j1 <= 0 || j1 >= 3) {
                y = l - 1;
                continue;
            }
            let pos = (x, l, z);
            let dist = ((x - target.0) as i64).pow(2) + ((z - target.2) as i64).pow(2);
            if can_host_frame(world, pos, axis, 0) {
                let with_neighbors =
                    can_host_frame(world, pos, axis, -1) && can_host_frame(world, pos, axis, 1);
                if with_neighbors && best.as_ref().map(|(d, _)| dist < *d).unwrap_or(true) {
                    best = Some((dist, pos));
                } else if with_neighbors {
                    // déjà un meilleur
                } else if best.is_none()
                    && best_fallback
                        .as_ref()
                        .map(|(d, _)| dist < *d)
                        .unwrap_or(true)
                {
                    best_fallback = Some((dist, pos));
                }
                if best.is_some() && dist == 0 {
                    break 'outer;
                }
            }
            y = l - 1;
        }
    }
    let chosen = best.or(best_fallback);
    let (base, with_platform) = match chosen {
        Some((_, pos)) => (pos, false),
        None => {
            // Repli Java : `clamp(y, max(minBuildHeight + 1, 70), maxBuild - 10)`
            // — les bornes sont exprimées en y Vanilla puis converties en y
            // local (Overworld : +64).
            let k1 = (min_y + 1).max(70 - vanilla_min_y(world.dimension));
            let i2 = max_y - 9;
            if i2 < k1 {
                return None;
            }
            ((target.0, target.1.clamp(k1, i2), target.2), true)
        }
    };
    let (dx, _, dz) = axis.step();
    let (cx, cz) = match axis {
        PortalAxis::X => (0, 1),
        PortalAxis::Z => (-1, 0),
    };
    let air = crate::world::block::default_state(BLOCK_AIR);
    if with_platform {
        // Chambre + plateforme de secours (`d0 == -1.0` Java) : Vanilla
        // `setBlockAndUpdate` écrase **tous** les blocs de la chambre
        // (remplaçables → air, sol → obsidienne), bedrock compris.
        for i3 in -1..2 {
            for j3 in 0..2 {
                for k3 in -1..3 {
                    let p = (
                        base.0 + j3 * dx + i3 * cx,
                        base.1 + k3,
                        base.2 + j3 * dz + i3 * cz,
                    );
                    let state = if k3 < 0 {
                        crate::world::block::default_state(portal_frame_block())
                    } else {
                        air
                    };
                    world.set_state_world(p.0, p.1, p.2, state);
                }
            }
        }
    }
    // Cadre d'obsidienne (`l1 == -1 || l1 == 2 || j2 == -1 || j2 == 3`).
    for l1 in -1..3 {
        for j2 in -1..4 {
            if l1 == -1 || l1 == 2 || j2 == -1 || j2 == 3 {
                let p = (base.0 + l1 * dx, base.1 + j2, base.2 + l1 * dz);
                world.set_state_world(
                    p.0,
                    p.1,
                    p.2,
                    crate::world::block::default_state(portal_frame_block()),
                );
            }
        }
    }
    // Blocs de portail 2×3 (`axis` = axe du cadre).
    let state = portal_state(axis);
    for k2 in 0..2 {
        for l2 in 0..3 {
            let p = (base.0 + k2 * dx, base.1 + l2, base.2 + k2 * dz);
            world.set_state_world(p.0, p.1, p.2, state);
        }
    }
    Some(FoundRectangle {
        min_corner: base,
        width: 2,
        height: 3,
        axis,
    })
}

/// `BlockPos.spiralAround(pos, radius, EAST, SOUTH)` (ordre de parcours Java).
///
/// Port fidèle de `BlockPos.spiralAround` : le curseur part de `pos + SOUTH`,
/// puis parcourt des segments dont la longueur vaut `leg / 2 + 1`, dans l'ordre
/// `EAST, SOUTH, WEST, NORTH` ; le premier point émis est `pos` lui-même.
fn spiral_around(x: i32, z: i32, radius: i32, out: &mut Vec<(i32, i32)>) {
    const DIRECTIONS: [(i32, i32); 4] = [(1, 0), (0, 1), (-1, 0), (0, -1)];
    let legs = 4 * radius;
    // `cursor = pos.mutable().move(SOUTH)`.
    let mut px = x;
    let mut pz = z + 1;
    let mut leg = -1i32;
    let mut leg_size = 0i32;
    let mut leg_index = 0i32;
    loop {
        let (dx, dz) = DIRECTIONS[((leg + 4) % 4) as usize];
        px += dx;
        pz += dz;
        if leg_index >= leg_size {
            if leg >= legs {
                break;
            }
            leg += 1;
            leg_index = 0;
            leg_size = leg / 2 + 1;
        }
        leg_index += 1;
        out.push((px, pz));
    }
}

/// Position d'arrivée dans un portail (`PortalShape.createPortalInfo`) :
/// pieds au coin intérieur bas, centré sur la largeur, `relative.y = 0` (le
/// joueur entre par le bas du portail) ; le regard est tourné par l'appelant.
pub fn travel_position(rect: &FoundRectangle) -> Point3<f32> {
    let (dx, _, dz) = rect.axis.step();
    let center = (rect.width - 1) as f32 / 2.0;
    Point3::new(
        rect.min_corner.0 as f32 + dx as f32 * center + 0.5,
        rect.min_corner.1 as f32,
        rect.min_corner.2 as f32 + dz as f32 * center + 0.5,
    )
}

// ─────────────────────── Portail de sortie de l'End (P8) ────────────────────

/// Ordonnée du bloc non-air le plus haut d'une colonne (`-1` si vide/chunk
/// absent) ; sert au `getHeightmapPos` de l'arrivée dans l'Overworld.
fn top_solid_y(world: &World, x: i32, z: i32) -> i32 {
    let key = (
        x.div_euclid(CHUNK_SIZE_X as i32),
        z.div_euclid(CHUNK_SIZE_Z as i32),
    );
    let lx = x.rem_euclid(CHUNK_SIZE_X as i32) as usize;
    let lz = z.rem_euclid(CHUNK_SIZE_Z as i32) as usize;
    let Some(arc) = world.chunks.get(&key) else {
        return -1;
    };
    let Ok(chunk) = arc.lock() else { return -1 };
    for y in (0..CHUNK_SIZE_Y).rev() {
        if chunk.get_block(lx, y, lz) != BLOCK_AIR {
            return y as i32;
        }
    }
    -1
}

/// `ServerLevel.END_SPAWN_POINT` : point d'arrivée dans l'End (plateforme
/// d'obsidienne).
pub const END_SPAWN_POINT: (i32, i32, i32) = (100, 50, 0);

/// ID du bloc `minecraft:end_portal` (portail de sortie, `EndPortalBlock`).
pub fn end_portal_block_id() -> u16 {
    crate::minecraft_data::id_by_name("end_portal")
        .unwrap_or(crate::world::gen::blocks::BLOCK_END_PORTAL)
}

/// `EndPortalBlock` : vrai si l'état est un bloc `end_portal`.
pub fn is_end_portal_state(state: u16) -> bool {
    crate::world::block::block_of_state(state) == end_portal_block_id()
}

/// Vrai si l'AABB `[min, max]` (joueur) intersecte un bloc `end_portal` : le
/// joueur est « dans » le portail de sortie de l'End.
///
/// `EndPortalBlock.SHAPE = Block.box(0, 6, 0, 16, 12, 16)` : seule la tranche
/// verticale `y + 6/16 .. y + 12/16` compte (`entityInside` +
/// `Shapes.joinIsNotEmpty`), pas le cube entier.
pub fn is_in_end_portal(world: &World, min: (f64, f64, f64), max: (f64, f64, f64)) -> bool {
    let x0 = min.0.floor() as i32;
    let y0 = min.1.floor() as i32;
    let z0 = min.2.floor() as i32;
    let x1 = max.0.floor() as i32;
    let y1 = max.1.floor() as i32;
    let z1 = max.2.floor() as i32;
    for x in x0..=x1 {
        for y in y0..=y1 {
            let shape_min_y = y as f64 + 6.0 / 16.0;
            let shape_max_y = y as f64 + 12.0 / 16.0;
            if max.1 <= shape_min_y || min.1 >= shape_max_y {
                continue;
            }
            for z in z0..=z1 {
                if is_end_portal_state(world.get_state_world(x, y, z)) {
                    return true;
                }
            }
        }
    }
    false
}

/// ID du bloc `minecraft:end_portal_frame` (`EndPortalFrameBlock`).
pub fn end_portal_frame_block_id() -> u16 {
    // Aucune constante `BLOCK_END_PORTAL_FRAME` dans `gen::blocks` ; `0` (air)
    // est un repli sûr si les données Prismarine ne sont pas chargées.
    crate::minecraft_data::id_by_name("end_portal_frame").unwrap_or(0)
}

/// `EndPortalFrameBlock` : vrai si l'état est un cadre de portail de l'End.
pub fn is_end_portal_frame_state(state: u16) -> bool {
    crate::world::block::block_of_state(state) == end_portal_frame_block_id()
}

/// `EndPortalFrameBlock.HAS_EYE` : le cadre contient déjà un œil.
pub fn end_portal_frame_has_eye(state: u16) -> bool {
    crate::world::block::property(state, "eye") == Some("true")
}

/// `EndPortalFrameBlock.getAnalogOutputSignal` (1.20.1, l. 53-55) :
/// `15` si le cadre porte un œil, `0` sinon (et `0` pour tout autre bloc).
///
/// Note d'intégration : `redstone/gate.rs::block_analog_output` (hors
/// périmètre de ce module) ne consulte pas encore cette sortie ; le comparateur
/// doit appeler ce helper pour les états `end_portal_frame`.
pub fn end_portal_frame_analog_output(state: u16) -> u8 {
    if is_end_portal_frame_state(state) && end_portal_frame_has_eye(state) {
        15
    } else {
        0
    }
}

/// Vrai pour l'item `minecraft:ender_eye`.
pub fn is_ender_eye_item(item_id: u16) -> bool {
    crate::minecraft_data::item_name_by_id(item_id as u32) == Some("ender_eye")
}

/// Résultat d'un clic avec un œil de l'Ender sur un cadre.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EndEyeInsert {
    /// Un œil a été inséré (le stack doit être décrémenté hors créatif).
    pub inserted: bool,
    /// Les 12 cadres ont un œil : le portail 3×3 vient d'être créé.
    pub activated: bool,
}

/// Centre du portail déduit d'un cadre. La valeur `facing` des cadres de
/// stronghold n'est pas uniformément orientée vers l'intérieur
/// (`north`/`south` regardent l'extérieur, `east`/`west` l'intérieur dans le
/// NBT 1.20.1) : on essaie donc les centres candidats à ±2 blocs et on retient
/// celui dont l'anneau complet de 12 cadres contient `pos`. Le résultat est
/// borné par la forme du portail, sans dépendre de `facing`.
pub fn end_portal_center_from_frame(
    world: &World,
    pos: (i32, i32, i32),
) -> Option<(i32, i32, i32)> {
    if !is_end_portal_frame_state(world.get_state_world(pos.0, pos.1, pos.2)) {
        return None;
    }
    for dx in -2..=2 {
        for dz in -2..=2 {
            let center = (pos.0 + dx, pos.1, pos.2 + dz);
            let ring = end_portal_frame_positions(center);
            if ring.contains(&pos)
                && ring
                    .iter()
                    .all(|(x, y, z)| is_end_portal_frame_state(world.get_state_world(*x, *y, *z)))
            {
                return Some(center);
            }
        }
    }
    None
}

/// Positions des 12 cadres du portail (`EndPortalShape` : anneau de 5×5 sans
/// les coins, intérieur 3×3 vide).
fn end_portal_frame_positions(center: (i32, i32, i32)) -> [(i32, i32, i32); 12] {
    let (cx, cy, cz) = center;
    [
        (cx - 1, cy, cz - 2),
        (cx, cy, cz - 2),
        (cx + 1, cy, cz - 2),
        (cx - 1, cy, cz + 2),
        (cx, cy, cz + 2),
        (cx + 1, cy, cz + 2),
        (cx - 2, cy, cz - 1),
        (cx - 2, cy, cz),
        (cx - 2, cy, cz + 1),
        (cx + 2, cy, cz - 1),
        (cx + 2, cy, cz),
        (cx + 2, cy, cz + 1),
    ]
}

/// Vérifie que les 12 cadres autour de `center` ont un œil ; si oui, pose les
/// neuf blocs `end_portal` de l'intérieur 3×3 (`EndPortalBlock`). Renvoie vrai
/// si le portail vient d'être (re)créé.
pub fn activate_end_portal(world: &mut World, center: (i32, i32, i32)) -> bool {
    for (x, y, z) in end_portal_frame_positions(center) {
        let state = world.get_state_world(x, y, z);
        if !is_end_portal_frame_state(state) || !end_portal_frame_has_eye(state) {
            return false;
        }
    }
    let portal = crate::world::block::default_state(end_portal_block_id());
    for dx in -1..=1 {
        for dz in -1..=1 {
            world.set_state_world(center.0 + dx, center.1, center.2 + dz, portal);
        }
    }
    true
}

/// `EndPortalFrameBlock.use` : insère un œil dans un cadre vide, puis active
/// le portail si les 12 cadres sont remplis. Le retrait est **impossible**
/// (Vanilla ne propose aucune interaction sur un cadre plein) : un cadre avec
/// `eye=true` n'est jamais modifié ici.
pub fn try_insert_end_eye(world: &mut World, pos: (i32, i32, i32)) -> EndEyeInsert {
    let state = world.get_state_world(pos.0, pos.1, pos.2);
    if !is_end_portal_frame_state(state) || end_portal_frame_has_eye(state) {
        return EndEyeInsert {
            inserted: false,
            activated: false,
        };
    }
    let Some(next) = crate::world::block::state_with_over(state, &[("eye", "true")]) else {
        return EndEyeInsert {
            inserted: false,
            activated: false,
        };
    };
    // `EnderEyeItem.useOn` : `Block.pushEntitiesUp(blockstate, blockstate1)`
    // avant `level.setBlock` (le cadre avec œil est plus haut de 3/16).
    crate::world::block::push_entities_up(world, pos, state, next);
    world.set_state_world(pos.0, pos.1, pos.2, next);
    let activated = end_portal_center_from_frame(world, pos)
        .map(|center| activate_end_portal(world, center))
        .unwrap_or(false);
    EndEyeInsert {
        inserted: true,
        activated,
    }
}

/// ID du bloc `minecraft:end_gateway` (`TheEndGatewayBlock`).
pub fn end_gateway_block_id() -> u16 {
    crate::minecraft_data::id_by_name("end_gateway")
        .unwrap_or(crate::world::gen::blocks::BLOCK_END_GATEWAY)
}

/// `TheEndGatewayBlock` : vrai si l'état est un bloc `end_gateway`.
pub fn is_end_gateway_state(state: u16) -> bool {
    crate::world::block::block_of_state(state) == end_gateway_block_id()
}

/// Affectation initiale de `TheEndGatewayBlockEntity.teleportCooldown` dans
/// `teleportEntity` (100 ticks). `triggerCooldown`, appelé à la fin de
/// `teleportEntity` et par `teleportTick` tous les 2400 ticks d'âge, repose
/// ensuite `40` (`end_gateway::COOLDOWN_TIME`) — comportement Java exact.
/// L'état réel vit dans `World::end_gateways`
/// (`world::block_entity::end_gateway::EndGatewayState`).
pub const END_GATEWAY_COOLDOWN_TICKS: i32 = 100;

/// Première position de bloc `end_gateway` intersectée par l'AABB du joueur.
pub fn end_gateway_at(
    world: &World,
    min: (f64, f64, f64),
    max: (f64, f64, f64),
) -> Option<(i32, i32, i32)> {
    let x0 = min.0.floor() as i32;
    let y0 = min.1.floor() as i32;
    let z0 = min.2.floor() as i32;
    let x1 = max.0.floor() as i32;
    let y1 = max.1.floor() as i32;
    let z1 = max.2.floor() as i32;
    for x in x0..=x1 {
        for y in y0..=y1 {
            for z in z0..=z1 {
                if is_end_gateway_state(world.get_state_world(x, y, z)) {
                    return Some((x, y, z));
                }
            }
        }
    }
    None
}

/// `TheEndGatewayBlockEntity.teleportEntity` côté niveau : téléporte une
/// entité (sans choix aléatoire ni cooldown de portail d'entité, laissés à
/// l'appelant) qui touche un `end_gateway`.
///
/// L'état `TheEndGatewayBlockEntity` vit dans `World::end_gateways`
/// (`world::block_entity::end_gateway::EndGatewayState` : âge, cooldown,
/// `exitPortal`, `exactTeleport`) :
/// - sortie connue (`end_gateway_return`, `exact = true`) : cible
///   `exitPortal` ; sinon `findExitPosition` (`find_exit_position`) ; la
///   position de téléportation est `(x + 0.5, y, z + 0.5)` (**y sans +0.5**) ;
/// - sortie différée (`exitPortal = None`, dimension End) : recherche/création
///   via `find_or_create_valid_teleport_pos` (`+10`), pose de l'île
///   `end_island` si `NeedsIsland`, puis pose d'une nouvelle passerelle
///   `knownExit(pos, false)` et mémorisation de `exitPortal` ;
/// - `teleportCooldown = 100` puis `triggerCooldown` (40) ; un cooldown actif
///   bloque (`None`).
///
/// Vanilla (`teleportToWithTicket(exit.x + 0.5, exit.y, exit.z + 0.5)`) ne
/// reconstruit **pas** la plateforme d'obsidienne (elle l'est à l'arrivée dans
/// l'End par `make_obsidian_platform`, cf. `session`).
pub fn end_gateway_travel(
    world: &mut World,
    min: (f64, f64, f64),
    max: (f64, f64, f64),
) -> Option<Point3<f32>> {
    let pos = end_gateway_at(world, min, max)?;
    let mut state = crate::world::block_entity::end_gateway::ensure_state(world, pos).clone();
    // Un pas de `teleportTick` (âge, décompte du cooldown) : le helper
    // n'ayant pas accès aux entités de l'app, chaque appel représente un tick
    // avec une entité dans le bloc.
    let cooling = state.is_cooling_down();
    state.age += 1;
    if cooling {
        state.teleport_cooldown = (state.teleport_cooldown - 1).max(0);
        world.end_gateways.insert(pos, state);
        return None;
    }
    let target =
        crate::world::block_entity::end_gateway::teleport_entity(world, pos, &mut state);
    if state.age % crate::world::block_entity::end_gateway::ATTENTION_INTERVAL == 0 {
        crate::world::block_entity::end_gateway::trigger_cooldown(&mut state);
    }
    world.end_gateways.insert(pos, state);
    target.map(|t| t.position)
}

/// `ServerLevel.makeObsidianPlatform(level)` : plateforme d'obsidienne 5×5 à
/// `END_SPAWN_POINT` (`y - 2`) et poche d'air de 5×5×3 au-dessus. Les chunks
/// nécessaires sont générés au besoin (`load_area`).
///
/// Appelée quand le joueur arrive dans l'End (Overworld → End).
pub fn make_obsidian_platform(world: &mut World) {
    let (i, y, k) = END_SPAWN_POINT;
    let j = y - 2;
    load_area(world, i, k, 1);
    let obsidian = crate::world::block::default_state(portal_frame_block());
    let air = crate::world::block::default_state(BLOCK_AIR);
    for dy in 1..=3 {
        for x in (i - 2)..=(i + 2) {
            for z in (k - 2)..=(k + 2) {
                world.set_block_world(x, j + dy, z, air);
            }
        }
    }
    for x in (i - 2)..=(i + 2) {
        for z in (k - 2)..=(k + 2) {
            world.set_block_world(x, j, z, obsidian);
        }
    }
}

/// **Voyage de sortie de l'End** (`Entity.findDimensionEntryPoint` :
/// `this.level() == END && target == OVERWORLD`) : le joueur réapparaît au
/// **spawn du monde** d'arrivée
/// (`getHeightmapPos(MOTION_BLOCKING_NO_LEAVES, getSharedSpawnPos())`), sans
/// portail à chercher. Le cooldown de 300 ticks est posé comme pour le Nether.
///
/// `spawn_xz` : `getSharedSpawnPos` du monde d'arrivée (`gen::find_spawn` pour
/// l'Overworld) ; `to` est généré autour du spawn si nécessaire.
pub fn end_portal_travel(
    state: &mut PortalTravelState,
    from: &World,
    to: &mut World,
    spawn_xz: (i32, i32),
) -> Option<PortalTravel> {
    if state.in_cooldown() {
        return None;
    }
    if from.dimension != crate::world::gen::dimension::Dimension::End {
        return None;
    }
    load_area(to, spawn_xz.0, spawn_xz.1, 1);
    // `getHeightmapPos` : premier y **disponible** au-dessus du bloc le plus
    // haut de la colonne.
    let y = top_solid_y(to, spawn_xz.0, spawn_xz.1) + 1;
    state.mark_travelled();
    Some(PortalTravel {
        position: Point3::new(spawn_xz.0 as f32 + 0.5, y as f32, spawn_xz.1 as f32 + 0.5),
        axis: PortalAxis::X,
    })
}

/// Ordonnée **locale moteur** de la cible d'un portail : conversion explicite
/// `y_local(from) → y_vanilla → y_local(to)` puis `clamp` au build height de la
/// destination. Overworld → Nether retire 64 ; Nether → Overworld ajoute 64.
pub fn portal_target_y(
    from: crate::world::gen::dimension::Dimension,
    to: crate::world::gen::dimension::Dimension,
    local_y: i32,
) -> i32 {
    let y_max = local_height(to) - 2;
    to.to_local_y(from.to_vanilla_y(local_y))
        .clamp(1, y_max.max(1))
}

/// **Voyage** : `Entity.findDimensionEntryPoint` + `PortalForcer`.
///
/// - coordonnées mises à l'échelle par la dimension de départ
///   (`÷8` vers le Nether, `×8` vers l'Overworld) ;
/// - **ordonnée convertie** par [`portal_target_y`] (y local moteur) ;
/// - recherche d'un portail existant autour de la cible (`findPortalAround` :
///   16 blocs si la destination est le Nether, 128 sinon) dans les chunks
///   **chargés** du monde d'arrivée ;
/// - sinon création (`createPortal` : cadre d'obsidienne 2×3 + plateforme) ;
/// - cooldown de 300 ticks (`getDimensionChangingDelay`) posé par l'appelant
///   via `PortalTravelState::mark_travelled` (`portal_travel` le pose).
///
/// Renvoie `None` si le cooldown n'est pas écoulé ou si aucun portail n'a pu
/// être créé (monde d'arrivée vide).
pub fn portal_travel(
    state: &mut PortalTravelState,
    from: &World,
    to: &mut World,
    pos: (f64, f64, f64),
) -> Option<PortalTravel> {
    if state.in_cooldown() {
        return None;
    }
    let scale = from.dimension.portal_scale();
    // **Y Java → moteur** : `getTeleportationScale` ne touche que X/Z ; Java
    // conserve l'ordonnée Vanilla de l'entité. Le moteur stocke la verticale en
    // y local (`y_vanilla - min_y`), donc Overworld → Nether retire 64 et
    // Nether → Overworld ajoute 64 (Nether/End : identité).
    let target_y = portal_target_y(from.dimension, to.dimension, pos.1.round() as i32);
    let target = (
        (pos.0 * scale).round() as i32,
        target_y,
        (pos.2 * scale).round() as i32,
    );
    // `findPortalAround` : 16 blocs vers le Nether, 128 sinon.
    let search_radius = if to.dimension == crate::world::gen::dimension::Dimension::Nether {
        16
    } else {
        SEARCH_RADIUS
    };
    let rect = match find_closest_portal(to, target, search_radius) {
        Some(rect) => rect,
        None => {
            // `ServerPlayer.getExitPortal` : crée un portail à la cible avec
            // l'axe du portail d'entrée (`portalEntrancePos`), X par défaut.
            let axis = entry_portal_axis(from, pos).unwrap_or(PortalAxis::X);
            create_portal(to, target, axis)?
        }
    };
    state.mark_travelled();
    Some(PortalTravel {
        position: travel_position(&rect),
        axis: rect.axis,
    })
}

/// Axe du portail d'obsidienne traversé (`portalEntrancePos` de Java) : on
/// cherche un rectangle de portail dans les trois blocs au-dessus des pieds.
fn entry_portal_axis(world: &World, pos: (f64, f64, f64)) -> Option<PortalAxis> {
    let bx = pos.0.floor() as i32;
    let by = pos.1.floor() as i32;
    let bz = pos.2.floor() as i32;
    for dy in 0..3 {
        if let Some(rect) = portal_rectangle(world, (bx, by + dy, bz)) {
            return Some(rect.axis);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::gen::dimension::Dimension;

    fn data() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
    }

    /// `BaseFireBlock.onPlace` : un feu déjà posé dans le cadre (propagation,
    /// lave, briquet) allume le portail via `try_ignite_portal_from_fire` et
    /// remplace le feu par les blocs de portail.
    #[test]
    fn ignition_depuis_un_feu_pose_dans_le_cadre() {
        data();
        let mut world = World::with_seed_and_dimension(1, Dimension::Overworld);
        world.get_or_create_chunk(0, 0);
        for y in 60..=64 {
            world.set_block_world(4, y, 4, portal_frame_block());
            world.set_block_world(7, y, 4, portal_frame_block());
        }
        for x in 4..=7 {
            world.set_block_world(x, 60, 4, portal_frame_block());
            world.set_block_world(x, 64, 4, portal_frame_block());
        }
        for y in 61..=63 {
            for x in 5..=6 {
                world.set_block_world(x, y, 4, crate::world::chunk::BLOCK_AIR);
            }
        }
        // Feu posé en bas du cadre (ex. propagation) : `onPlace` l'allume.
        let fire = crate::world::block::fire::fire_block();
        let pos = (5, 61, 4);
        let info = crate::physics::collision::interaction_outline_for_state(
            crate::world::block::default_state(fire),
        );
        assert!(info.is_some(), "contour du feu présent");
        let fire_state = crate::world::block::state_with(fire, &[("age", "0")]).unwrap();
        world.set_state_world_no_update(pos.0, pos.1, pos.2, fire_state);
        assert!(
            try_ignite_portal_from_fire(&mut world, pos),
            "le feu dans le cadre allume le portail"
        );
        for y in 61..=63 {
            for x in 5..=6 {
                assert!(
                    is_portal_state(world.get_state_world(x, y, 4)),
                    "portail en ({x},{y},4)"
                );
            }
        }
    }

    /// Un cadre d'obsidienne 2×3 allumé à la main : `try_ignite_portal`
    /// remplit l'intérieur puis refuse de recommencer (portail déjà présent).
    #[test]
    fn ignition_remplit_un_cadre_2x3() {
        data();
        let mut world = World::with_seed_and_dimension(1, Dimension::Overworld);
        world.get_or_create_chunk(0, 0);
        // Cadre en (4..7, 60..64, 4) : intérieur 2×3 en x=5..6, y=61..63.
        for y in 60..=64 {
            world.set_block_world(4, y, 4, portal_frame_block());
            world.set_block_world(7, y, 4, portal_frame_block());
        }
        for x in 4..=7 {
            world.set_block_world(x, 60, 4, portal_frame_block());
            world.set_block_world(x, 64, 4, portal_frame_block());
        }
        // L'intérieur est vidé (le terrain généré peut occuper y=61..63).
        for y in 61..=63 {
            for x in 5..=6 {
                world.set_block_world(x, y, 4, crate::world::chunk::BLOCK_AIR);
                assert!(crate::world::block::is_air_state(
                    world.get_state_world(x, y, 4)
                ));
            }
        }
        assert!(try_ignite_portal(&mut world, (5, 61, 4)), "activation");
        for y in 61..=63 {
            for x in 5..=6 {
                let state = world.get_state_world(x, y, 4);
                assert!(is_portal_state(state), "portail en ({x},{y},4)");
                assert_eq!(axis_of_state(state), Some(PortalAxis::X), "axe du cadre");
            }
        }
        // Le cadre existant n'est pas un « cadre vide » : seconde activation
        // refusée (le portail est complet).
        assert!(!try_ignite_portal(&mut world, (5, 61, 4)));
    }

    /// Cadre valide : largeur 21 × hauteur 21 (max) et refus d'un trou dans le
    /// cadre ou d'un mauvais matériau.
    #[test]
    fn cadre_invalide_refuse() {
        data();
        let mut world = World::with_seed_and_dimension(2, Dimension::Overworld);
        world.get_or_create_chunk(0, 0);
        // Trou dans le sol du cadre : l'activation échoue.
        for y in 60..=64 {
            world.set_block_world(4, y, 4, portal_frame_block());
            world.set_block_world(7, y, 4, portal_frame_block());
        }
        for x in 4..=7 {
            world.set_block_world(x, 64, 4, portal_frame_block());
        }
        for x in 5..=6 {
            world.set_block_world(x, 60, 4, portal_frame_block());
        }
        world.set_block_world(6, 60, 4, crate::world::chunk::BLOCK_STONE); // mauvais matériau
        assert!(
            !try_ignite_portal(&mut world, (5, 61, 4)),
            "sol non obsidienne"
        );

        // Mauvais matériau sur un montant.
        let mut w2 = World::with_seed_and_dimension(3, Dimension::Overworld);
        w2.get_or_create_chunk(0, 0);
        for y in 60..=64 {
            w2.set_block_world(4, y, 4, portal_frame_block());
            w2.set_block_world(7, y, 4, portal_frame_block());
        }
        for x in 4..=7 {
            w2.set_block_world(x, 60, 4, portal_frame_block());
            w2.set_block_world(x, 64, 4, portal_frame_block());
        }
        w2.set_block_world(4, 62, 4, crate::world::chunk::BLOCK_STONE);
        assert!(
            !try_ignite_portal(&mut w2, (5, 61, 4)),
            "montant non obsidienne"
        );
    }

    /// `PortalShape` accepte un cadre jusqu'à 21×21 : un cadre 21 de large et
    /// 21 de haut au-dessus du terrain est validé et rempli (21×21 blocs).
    #[test]
    fn cadre_maximal_21x21() {
        data();
        let mut world = World::with_seed_and_dimension(4, Dimension::Overworld);
        // Le cadre 21 de large en Z déborde du chunk (0, 0) : les trois chunks
        // nécessaires sont chargés.
        for cx in 0..=0 {
            for cz in -1..=1 {
                world.get_or_create_chunk(cx, cz);
            }
        }
        // Le cadre est construit à y=200 (au-dessus du terrain : les y du
        // moteur sont **locaux**, le sol de l'Overworld est vers 130) :
        // 21 de large en Z (axis=z, rightDir = SOUTH) et 21 de haut.
        let (x, y, z) = (8, 200, -8);
        for dz in -1..=21 {
            world.set_block_world(x, y - 1, z + dz, portal_frame_block());
            world.set_block_world(x, y + 21, z + dz, portal_frame_block());
        }
        for dy in 0..=21 {
            world.set_block_world(x, y + dy, z - 1, portal_frame_block());
            world.set_block_world(x, y + dy, z + 21, portal_frame_block());
        }
        assert!(
            try_ignite_portal(&mut world, (x, y + 1, z)),
            "activation 21×21"
        );
        let mut count = 0;
        for dy in 0..21 {
            for dz in 0..21 {
                if is_portal_state(world.get_state_world(x, y + dy, z + dz)) {
                    count += 1;
                }
            }
        }
        assert_eq!(count, 21 * 21, "portail complet");
    }

    /// **Coordonnées ÷8 / ×8** : `portal_travel` depuis l'Overworld cible
    /// (x/8, z/8) puis le retour multiplie par 8 (aller-retour ≈ identité) et
    /// le cooldown de 300 ticks bloque le second voyage immédiat.
    #[test]
    fn voyage_divise_par_8_et_multiplie_par_8() {
        data();
        let mut overworld = World::with_seed_and_dimension(42, Dimension::Overworld);
        let mut nether = World::with_seed_and_dimension(42, Dimension::Nether);
        overworld.get_or_create_chunk(0, 0);
        nether.get_or_create_chunk(0, 0);

        let mut state = PortalTravelState::new();
        let start = (800.0, 70.0, -1600.0);
        let travel = portal_travel(&mut state, &overworld, &mut nether, start).expect("voyage");
        assert!(state.in_cooldown(), "cooldown 300 ticks");
        assert_eq!(state.cooldown(), PORTAL_COOLDOWN_TICKS);
        // ÷8 : la cible est (100, y, -200), le portail créé est proche.
        assert!(
            (travel.position.x - 100.0).abs() < 40.0,
            "x/8 : {}",
            travel.position.x
        );
        assert!(
            (travel.position.z + 200.0).abs() < 40.0,
            "z/8 : {}",
            travel.position.z
        );
        // Le second voyage immédiat est bloqué par le cooldown.
        assert!(
            portal_travel(&mut state, &nether, &mut overworld, (100.0, 70.0, -200.0)).is_none()
        );
        // Après 300 ticks, le retour ×8 est possible.
        for _ in 0..PORTAL_COOLDOWN_TICKS {
            state.tick();
        }
        assert!(!state.in_cooldown());
        let back = portal_travel(&mut state, &nether, &mut overworld, (100.0, 70.0, -200.0))
            .expect("retour");
        assert!(
            (back.position.x - 800.0).abs() < 320.0,
            "x*8 : {}",
            back.position.x
        );
    }

    /// **Portail d'arrivée** : `create_portal` pose un cadre d'obsidienne 2×3
    /// allumé et une plateforme sous le portail ; un second appel à
    /// `find_closest_portal` retrouve le même portail.
    #[test]
    fn creation_puis_recherche_du_portail_d_arrivee() {
        data();
        let mut world = World::with_seed_and_dimension(7, Dimension::Nether);
        let rect = create_portal(&mut world, (32, 64, 32), PortalAxis::X).expect("portail créé");
        assert_eq!(rect.width, 2);
        assert_eq!(rect.height, 3);
        for dy in 0..3 {
            for dx in 0..2 {
                let state = world.get_state_world(
                    rect.min_corner.0 + dx,
                    rect.min_corner.1 + dy,
                    rect.min_corner.2,
                );
                assert!(is_portal_state(state), "bloc de portail");
            }
        }
        // Le sol sous le portail est de l'obsidienne (plateforme).
        let below = (rect.min_corner.0, rect.min_corner.1 - 1, rect.min_corner.2);
        assert_eq!(
            crate::world::block::block_of_state(world.get_state_world(below.0, below.1, below.2)),
            portal_frame_block(),
            "plateforme d'obsidienne"
        );
        let found = find_closest_portal(&world, (32, 64, 32), 128).expect("portail retrouvé");
        assert_eq!(found.min_corner, rect.min_corner);
        assert_eq!(found.width, 2);
        assert_eq!(found.height, 3);
    }

    /// **Portail de sortie de l'End** (P8) : la génération de l'End pose le
    /// podium (`end_portal` + bedrock) ; `is_in_end_portal` le détecte et
    /// `end_portal_travel` ramène à l'Overworld (spawn du monde, échelle ×1,
    /// cooldown 300 ticks).
    #[test]
    fn portail_de_sortie_de_l_end_ramene_a_l_overworld() {
        data();
        let mut end = World::with_seed_and_dimension(42, Dimension::End);
        let mut overworld = World::with_seed_and_dimension(42, Dimension::Overworld);
        end.get_or_create_chunk(0, 0);
        overworld.get_or_create_chunk(0, 0);
        // Le podium est à (0, 61..64, 0) pour la graine 42 (île à y=61) :
        // `end_portal` dans le disque de rayon 2.5 (sauf la colonne centrale,
        // de bedrock), bedrock dans l'anneau 2.5..3.5 et sous le podium.
        let portal_pos = (1, 61, 0);
        assert!(
            is_end_portal_state(end.get_state_world(portal_pos.0, portal_pos.1, portal_pos.2)),
            "end_portal dans le podium"
        );
        assert!(
            is_end_portal_state(end.get_state_world(2, 61, 1)),
            "end_portal (2,1)"
        );
        assert!(
            !is_end_portal_state(end.get_state_world(0, 64, 0)),
            "le centre est du bedrock (colonne)"
        );
        assert!(
            !is_end_portal_state(end.get_state_world(0, 61, 3)),
            "l'anneau extérieur est du bedrock"
        );
        // Joueur debout sur le bloc de portail (1, 61, 0) : AABB x 1.2..1.8.
        assert!(is_in_end_portal(&end, (1.2, 61.0, 0.2), (1.8, 62.8, 0.8)));
        assert!(!is_in_end_portal(&end, (1.2, 70.0, 0.2), (1.8, 71.8, 0.8)));
        // Voyage : le joueur réapparaît au spawn de l'Overworld (échelle ×1).
        let mut state = PortalTravelState::new();
        let travel = end_portal_travel(&mut state, &end, &mut overworld, (0, 0))
            .expect("voyage End → Overworld");
        assert!(state.in_cooldown(), "cooldown posé");
        assert_eq!(state.cooldown(), PORTAL_COOLDOWN_TICKS);
        assert!((travel.position.x - 0.5).abs() < 1e-3, "x spawn");
        assert!((travel.position.z - 0.5).abs() < 1e-3, "z spawn");
        assert!(
            travel.position.y > 0.0,
            "hauteur du spawn : {}",
            travel.position.y
        );
        // Le second voyage immédiat est bloqué par le cooldown.
        assert!(end_portal_travel(&mut state, &end, &mut overworld, (0, 0)).is_none());
        // Depuis l'Overworld, `end_portal_travel` refuse (réservé à l'End).
        let mut state2 = PortalTravelState::new();
        assert!(end_portal_travel(&mut state2, &overworld, &mut end, (0, 0)).is_none());
    }

    /// État d'un cadre de portail de l'End (`facing` + `eye`).
    fn frame_state(facing: &str, eye: bool) -> u16 {
        crate::world::block::state_with(
            end_portal_frame_block_id(),
            &[
                ("facing", facing),
                ("eye", if eye { "true" } else { "false" }),
            ],
        )
        .expect("end_portal_frame[facing,eye]")
    }

    /// Construit l'anneau de 12 cadres autour de `center`, tous sans œil.
    fn build_frame_ring(world: &mut World, center: (i32, i32, i32)) {
        let (cx, cy, cz) = center;
        for (x, y, z, facing) in [
            (cx - 1, cy, cz - 2, "north"),
            (cx, cy, cz - 2, "north"),
            (cx + 1, cy, cz - 2, "north"),
            (cx - 1, cy, cz + 2, "south"),
            (cx, cy, cz + 2, "south"),
            (cx + 1, cy, cz + 2, "south"),
            (cx - 2, cy, cz - 1, "east"),
            (cx - 2, cy, cz, "east"),
            (cx - 2, cy, cz + 1, "east"),
            (cx + 2, cy, cz - 1, "west"),
            (cx + 2, cy, cz, "west"),
            (cx + 2, cy, cz + 1, "west"),
        ] {
            world.set_state_world(x, y, z, frame_state(facing, false));
        }
        let air = crate::world::block::default_state(BLOCK_AIR);
        for dx in -1..=1 {
            for dz in -1..=1 {
                world.set_state_world(cx + dx, cy, cz + dz, air);
            }
        }
    }

    /// **Yeux de l'Ender** (`EndPortalFrameBlock.use`) : insertion dans un
    /// cadre vide, puis activation du portail 3×3 quand les 12 yeux sont là.
    /// Un cadre plein refuse toute modification (retrait interdit).
    #[test]
    fn yeux_du_cadre_puis_activation_du_portail() {
        data();
        let mut world = World::with_seed_and_dimension(7, Dimension::Overworld);
        world.get_or_create_chunk(0, 0);
        let center = (5, 200, 10);
        build_frame_ring(&mut world, center);

        // Premier œil : inséré, portail pas encore actif.
        let first = try_insert_end_eye(&mut world, (center.0 - 1, center.1, center.2 - 2));
        assert!(first.inserted);
        assert!(!first.activated);
        assert!(end_portal_frame_has_eye(world.get_state_world(
            center.0 - 1,
            center.1,
            center.2 - 2
        )));
        // `EnderEyeItem.useOn` : `Block.pushEntitiesUp` surépaissit le cadre
        // (yeux absents 13/16 → œil présent 1 bloc) : une demande est mise en file.
        let pushes = world.take_pending_entity_pushes();
        assert_eq!(pushes.len(), 1, "pushEntitiesUp du cadre de portail");
        assert!(pushes[0].displacement_for(&crate::physics::Aabb::new(
            Point3::new(center.0 as f32 - 0.5, center.1 as f32 + 0.9375, center.2 as f32 - 1.5),
            0.6,
            1.8,
        )).is_some());
        // Réinsertion sur un cadre plein : refusée, état inchangé.
        let again = try_insert_end_eye(&mut world, (center.0 - 1, center.1, center.2 - 2));
        assert!(!again.inserted && !again.activated);

        // Les 11 autres yeux : le dernier active les 9 blocs `end_portal`.
        let positions = end_portal_frame_positions(center);
        for pos in positions.iter().skip(1) {
            let r = try_insert_end_eye(&mut world, *pos);
            assert!(r.inserted, "œil en {pos:?}");
        }
        for dx in -1..=1 {
            for dz in -1..=1 {
                assert!(
                    is_end_portal_state(world.get_state_world(
                        center.0 + dx,
                        center.1,
                        center.2 + dz
                    )),
                    "end_portal 3×3 en ({dx},{dz})"
                );
            }
        }
        // Tous les cadres gardent leur œil.
        for pos in positions {
            assert!(end_portal_frame_has_eye(
                world.get_state_world(pos.0, pos.1, pos.2)
            ));
        }
    }

    /// Un anneau incomplet ne s'active pas ; un œil réinséré ne réactive pas un
    /// portail déjà complet (idempotent).
    #[test]
    fn portail_incomplet_non_active() {
        data();
        let mut world = World::with_seed_and_dimension(8, Dimension::Overworld);
        world.get_or_create_chunk(0, 0);
        let center = (5, 200, 10);
        build_frame_ring(&mut world, center);
        let positions = end_portal_frame_positions(center);
        for pos in positions.iter().take(11) {
            try_insert_end_eye(&mut world, *pos);
        }
        assert!(!activate_end_portal(&mut world, center), "11 yeux : rien");
        assert!(try_insert_end_eye(&mut world, positions[11]).activated);
        assert!(!try_insert_end_eye(&mut world, positions[11]).inserted);
    }

    /// **End gateway** : un joueur qui touche le bloc est téléporté vers la
    /// sortie exacte `end_gateway_return` (`END_SPAWN_POINT`). La plateforme
    /// n'est **pas** reconstruite par le gateway (Vanilla
    /// `TheEndGatewayBlockEntity.teleportEntity`) : une modification du joueur
    /// sur la plateforme survit au passage. Aucun gateway → aucun voyage.
    #[test]
    fn end_gateway_teleporte_vers_la_plateforme() {
        data();
        let mut world = World::with_seed_and_dimension(9, Dimension::End);
        world.get_or_create_chunk(0, 0);
        // Plateforme d'arrivée posée par le chargement de l'End, puis modifiée
        // par le joueur (bloc de terre à la place de l'obsidienne centrale).
        make_obsidian_platform(&mut world);
        let (sx, sy, sz) = END_SPAWN_POINT;
        world.set_block_world(sx, sy - 2, sz, crate::world::chunk::BLOCK_DIRT);
        let gateway = crate::world::block::default_state(end_gateway_block_id());
        world.set_state_world(8, 100, 8, gateway);
        // `end_gateway_return` : `setExitPosition([100, 50, 0], true)`.
        crate::world::block_entity::end_gateway::set_state(
            &mut world,
            (8, 100, 8),
            crate::world::block_entity::EndGatewayState {
                exit_portal: Some(END_SPAWN_POINT),
                exact_teleport: true,
                ..Default::default()
            },
        );
        // AABB du joueur qui chevauche le bloc.
        let travel = end_gateway_travel(&mut world, (8.2, 100.0, 8.2), (8.8, 101.8, 8.8))
            .expect("gateway touché");
        assert_eq!(
            travel,
            Point3::new(
                END_SPAWN_POINT.0 as f32 + 0.5,
                END_SPAWN_POINT.1 as f32,
                END_SPAWN_POINT.2 as f32 + 0.5
            )
        );
        assert_eq!(
            world.get_block_world(sx, sy - 2, sz),
            crate::world::chunk::BLOCK_DIRT,
            "le gateway ne reconstruit pas la plateforme"
        );
        // Cooldown posé par `teleportEntity` (100 puis triggerCooldown → 40) :
        // une seconde traversée immédiate est refusée.
        assert!(
            world
                .end_gateways
                .get(&(8, 100, 8))
                .is_some_and(|s| s.is_cooling_down()),
            "cooldown actif"
        );
        assert!(
            end_gateway_travel(&mut world, (8.2, 100.0, 8.2), (8.8, 101.8, 8.8)).is_none(),
            "gateway en cooldown"
        );
        // Loin de tout gateway : aucun voyage.
        assert!(end_gateway_travel(&mut world, (0.0, 10.0, 0.0), (1.0, 11.8, 1.0)).is_none());
    }

    /// **Plateforme d'arrivée** (`ServerLevel.makeObsidianPlatform`) : 5×5
    /// d'obsidienne à `END_SPAWN_POINT` (y-2) et poche d'air au-dessus.
    #[test]
    fn plateforme_d_arrivee_de_l_end() {
        data();
        let mut world = World::with_seed_and_dimension(42, Dimension::End);
        make_obsidian_platform(&mut world);
        let (x, y, z) = END_SPAWN_POINT;
        for dx in -2..=2 {
            for dz in -2..=2 {
                assert_eq!(
                    crate::world::block::block_of_state(world.get_state_world(
                        x + dx,
                        y - 2,
                        z + dz
                    )),
                    portal_frame_block(),
                    "obsidienne ({dx},{dz})"
                );
                for dy in 1..=3 {
                    assert!(
                        crate::world::block::is_air_state(world.get_state_world(
                            x + dx,
                            y - 2 + dy,
                            z + dz
                        )),
                        "air au-dessus ({dx},{dz})"
                    );
                }
            }
        }
    }

    /// **Y Java → moteur** : la cible d'un portail conserve l'ordonnée
    /// **Vanilla**, pas l'ordonnée locale de la dimension de départ.
    /// Overworld (local = Vanilla + 64) → Nether (local = Vanilla) retire 64 ;
    /// le retour ajoute 64.
    #[test]
    fn cible_du_portail_convertit_le_y_entre_dimensions() {
        use crate::world::gen::dimension::Dimension;
        // Overworld local 200 = Vanilla 136 → Nether local 136.
        assert_eq!(
            portal_target_y(Dimension::Overworld, Dimension::Nether, 200),
            136
        );
        // Nether local 100 = Vanilla 100 → Overworld local 164.
        assert_eq!(
            portal_target_y(Dimension::Nether, Dimension::Overworld, 100),
            164
        );
        // Nether ↔ Nether (aucun portail Vanilla, mais conversion neutre).
        assert_eq!(
            portal_target_y(Dimension::Nether, Dimension::Nether, 70),
            70
        );
        // End local = Vanilla (min_y = 0).
        assert_eq!(
            portal_target_y(Dimension::End, Dimension::Overworld, 50),
            114
        );
        // Clamp au build height de la destination (0..254 pour le Nether,
        // `DimensionType.height = 256`).
        assert_eq!(
            portal_target_y(Dimension::Overworld, Dimension::Nether, 383),
            254
        );
        assert_eq!(
            portal_target_y(Dimension::Overworld, Dimension::Nether, 0),
            1
        );
    }

    /// **Spirale de création** : ordre exact de `BlockPos.spiralAround(pos, r,
    /// EAST, SOUTH)` (centre, puis est, sud, ouest, nord…), pas une spirale
    /// antihoraire.
    #[test]
    fn spirale_exacte_comme_java() {
        let mut out = Vec::new();
        spiral_around(0, 0, 2, &mut out);
        assert_eq!(
            &out[..10],
            &[
                (0, 0),
                (1, 0),
                (1, 1),
                (0, 1),
                (-1, 1),
                (-1, 0),
                (-1, -1),
                (0, -1),
                (1, -1),
                (2, -1),
            ]
        );
        // Somme des segments 0..=8 : 1+1+2+2+3+3+4+4+5 = 25 points.
        assert_eq!(out.len(), 25, "spirale de rayon 2");
        let mut one = Vec::new();
        spiral_around(5, 7, 0, &mut one);
        assert_eq!(one, vec![(5, 7)], "rayon 0 : le centre seul");
    }

    /// **Allumage interdit dans l'End** (`BaseFireBlock.inPortalDimension` :
    /// Overworld/Nether seulement) : un cadre d'obsidienne valide y reste vide.
    #[test]
    fn allumage_refuse_dans_l_end() {
        data();
        let mut world = World::with_seed_and_dimension(11, Dimension::End);
        world.get_or_create_chunk(0, 0);
        for y in 60..=64 {
            world.set_block_world(4, y, 4, portal_frame_block());
            world.set_block_world(7, y, 4, portal_frame_block());
        }
        for x in 4..=7 {
            world.set_block_world(x, 60, 4, portal_frame_block());
            world.set_block_world(x, 64, 4, portal_frame_block());
        }
        for y in 61..=63 {
            for x in 5..=6 {
                world.set_block_world(x, y, 4, crate::world::chunk::BLOCK_AIR);
            }
        }
        assert!(
            !try_ignite_portal(&mut world, (5, 61, 4)),
            "pas de portail d'obsidienne dans l'End"
        );
        assert!(!is_portal_state(world.get_state_world(5, 61, 4)));
    }

    /// **Forme du portail de sortie** : `EndPortalBlock.SHAPE` ne couvre que
    /// `y + 6/16 .. y + 12/16` ; une AABB sous cette tranche ne déclenche pas
    /// le voyage.
    #[test]
    fn end_portal_ne_trigger_que_sur_sa_tranche() {
        data();
        let mut world = World::with_seed_and_dimension(42, Dimension::End);
        world.get_or_create_chunk(0, 0);
        // Le podium (graine 42) a un `end_portal` en (1, 61, 0).
        assert!(is_end_portal_state(world.get_state_world(1, 61, 0)));
        // AABB 61.0..61.3 : sous la tranche 61.375..61.75.
        assert!(!is_in_end_portal(
            &world,
            (1.2, 61.0, 0.2),
            (1.8, 61.3, 0.8)
        ));
        // AABB 61.3..61.8 : intersecte la tranche.
        assert!(is_in_end_portal(&world, (1.2, 61.3, 0.2), (1.8, 61.8, 0.8)));
    }

    /// `EndPortalFrameBlock.getAnalogOutputSignal` : 15 si œil, 0 sinon /
    /// autre bloc.
    #[test]
    fn end_portal_frame_analog_output_matches_vanilla() {
        data();
        let with_eye = frame_state("north", true);
        let without_eye = frame_state("north", false);
        assert_eq!(end_portal_frame_analog_output(with_eye), 15);
        assert_eq!(end_portal_frame_analog_output(without_eye), 0);
        assert_eq!(end_portal_frame_analog_output(0), 0);
    }

    #[test]
    fn random_tick_portail_fait_apparaitre_un_piglin_zombifie_overworld() {
        data();
        let mut world = World::with_seed(42);
        world.get_or_create_chunk(0, 0);
        let obsidian = crate::minecraft_data::id_by_name("obsidian").unwrap();
        world.set_state_world_no_update(8, 64, 8, crate::world::block::default_state(obsidian));
        world.set_state_world_no_update(8, 65, 8, portal_state(PortalAxis::X));
        world.set_state_world_no_update(8, 66, 8, portal_state(PortalAxis::X));
        world.do_mob_spawning = true;
        world.difficulty = 3;
        let mut rng = 12345u32;
        for _ in 0..20_000 {
            random_tick(&mut world, (8, 65, 8), &mut rng);
            if !world.pending_portal_spawns.is_empty() {
                break;
            }
        }
        assert_eq!(world.pending_portal_spawns, vec![(8.0, 65.0, 8.0)]);
    }

    #[test]
    fn random_tick_portail_respecte_paix_do_mob_spawning_et_dimension() {
        data();
        let obsidian = crate::minecraft_data::id_by_name("obsidian").unwrap();
        let mut setup = |dimension: Dimension| {
            let mut world = World::with_seed_and_dimension(42, dimension);
            world.get_or_create_chunk(0, 0);
            world.set_state_world_no_update(
                8,
                64,
                8,
                crate::world::block::default_state(obsidian),
            );
            world.set_state_world_no_update(8, 65, 8, portal_state(PortalAxis::X));
            world.do_mob_spawning = true;
            world.difficulty = 3;
            world
        };
        // Paisible : jamais de spawn, même avec doMobSpawning.
        let mut peaceful = setup(Dimension::Overworld);
        peaceful.difficulty = 0;
        let mut rng = 1u32;
        for _ in 0..3000 {
            random_tick(&mut peaceful, (8, 65, 8), &mut rng);
        }
        assert!(peaceful.pending_portal_spawns.is_empty());
        // Règle doMobSpawning désactivée.
        let mut no_rule = setup(Dimension::Overworld);
        no_rule.do_mob_spawning = false;
        let mut rng = 1u32;
        for _ in 0..3000 {
            random_tick(&mut no_rule, (8, 65, 8), &mut rng);
        }
        assert!(no_rule.pending_portal_spawns.is_empty());
        // Nether : `dimensionType().natural()` faux, aucun spawn.
        let mut nether = setup(Dimension::Nether);
        let mut rng = 1u32;
        for _ in 0..3000 {
            random_tick(&mut nether, (8, 65, 8), &mut rng);
        }
        assert!(nether.pending_portal_spawns.is_empty());
    }
}
