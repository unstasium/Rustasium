// entity/decoration.rs - Entités décoratives : cadres d'objet et tableaux.
//
// Portage **monde** (état, sérialisation, interactions) de :
//   - `world/entity/decoration/ItemFrame.java`, `GlowItemFrame.java` ;
//   - `world/entity/decoration/Painting.java`, `HangingEntity.java`,
//     `PaintingVariant.java`, `PaintingVariants.java`.
//
// Le rendu correspondant vit dans `render::entity::decoration` : ce module ne
// contient que l'état monde (position, direction, item/variante, UUID) et les
// règles Vanilla testables sans GPU :
//   - `ItemFrame.setDirection`/`recalculateBoundingBox` pour la position ;
//   - `ItemFrame.interact` (insertion, rotation 0..7, retrait) ;
//   - `Painting.create` : variantes de **surface maximale** qui tiennent dans
//     l'espace mural, tirage déterministe dans cette liste ;
//   - support solide (`HangingEntity.survives`) et suppression si le bloc
//     support disparaît.
//
// Les coordonnées Y sont celles du moteur (0..383) ; la conversion vers le
// monde Java (`−64`) est faite dans `world::java_entity`.

use crate::inventory::ItemStack;
use crate::world::chunk::Face;
use cgmath::Vector3;

/// Épaisseur d'un cadre/tableau (0.5/16 = 1/32 bloc de chaque côté).
pub const HANGING_HALF_THICKNESS: f32 = 0.03125;
/// Demi-extension d'un cadre d'objet (12 px / 32).
pub const FRAME_HALF_EXTENT: f32 = 0.375;

/// Boîte englobante axis-aligned (coordonnées monde).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Aabb {
    pub min: [f32; 3],
    pub max: [f32; 3],
}

impl Aabb {
    pub fn intersects(&self, other: &Aabb) -> bool {
        self.min[0] <= other.max[0]
            && self.max[0] >= other.min[0]
            && self.min[1] <= other.max[1]
            && self.max[1] >= other.min[1]
            && self.min[2] <= other.max[2]
            && self.max[2] >= other.min[2]
    }
}

/// Intersection rayon/AABB (slab method). Retourne la distance d'entrée.
pub fn ray_aabb(
    origin: [f32; 3],
    direction: [f32; 3],
    max_distance: f32,
    aabb: &Aabb,
) -> Option<f32> {
    let mut t_min = 0.0f32;
    let mut t_max = max_distance;
    for axis in 0..3 {
        let d = direction[axis];
        let o = origin[axis];
        if d.abs() < 1.0e-8 {
            if o < aabb.min[axis] || o > aabb.max[axis] {
                return None;
            }
            continue;
        }
        let inv = 1.0 / d;
        let mut t1 = (aabb.min[axis] - o) * inv;
        let mut t2 = (aabb.max[axis] - o) * inv;
        if t1 > t2 {
            std::mem::swap(&mut t1, &mut t2);
        }
        t_min = t_min.max(t1);
        t_max = t_max.min(t2);
        if t_min > t_max {
            return None;
        }
    }
    (t_min <= t_max).then_some(t_min)
}

/// `Direction.get3DDataValue()` (DOWN 0, UP 1, NORTH 2, SOUTH 3, WEST 4, EAST 5).
pub fn face_3d_data(face: Face) -> i8 {
    match face {
        Face::Down => 0,
        Face::Up => 1,
        Face::North => 2,
        Face::South => 3,
        Face::West => 4,
        Face::East => 5,
    }
}

/// `Direction.from3DDataValue` (valeur inconnue → SOUTH, défaut Vanilla).
pub fn face_from_3d_data(value: i8) -> Face {
    match value {
        0 => Face::Down,
        1 => Face::Up,
        2 => Face::North,
        4 => Face::West,
        5 => Face::East,
        _ => Face::South,
    }
}

/// `Direction.get2DDataValue()` (SOUTH 0, WEST 1, NORTH 2, EAST 3).
pub fn face_2d_data(face: Face) -> i8 {
    match face {
        Face::South => 0,
        Face::West => 1,
        Face::North => 2,
        Face::East => 3,
        Face::Down | Face::Up => 0,
    }
}

/// `Direction.from2DDataValue` (valeur inconnue → SOUTH).
pub fn face_from_2d_data(value: i8) -> Face {
    match value.rem_euclid(4) {
        1 => Face::West,
        2 => Face::North,
        3 => Face::East,
        _ => Face::South,
    }
}

fn step(face: Face) -> (i32, i32, i32) {
    face.normal()
}

/// `getCounterClockWise()` (NORTH→WEST, SOUTH→EAST, WEST→SOUTH, EAST→NORTH).
fn counter_clockwise(face: Face) -> (i32, i32, i32) {
    match face {
        Face::North => (-1, 0, 0),
        Face::South => (1, 0, 0),
        Face::West => (0, 0, 1),
        Face::East => (0, 0, -1),
        Face::Down | Face::Up => (0, 0, 0),
    }
}

/// Position de l'entité `ItemFrame` (`ItemFrame.recalculateBoundingBox`) :
/// centre du bloc support `tile`, décalé de `−0.46875` le long de la normale.
pub fn item_frame_position(tile: [i32; 3], direction: Face) -> Vector3<f32> {
    let (dx, dy, dz) = step(direction);
    Vector3::new(
        tile[0] as f32 + 0.5 - dx as f32 * 0.46875,
        tile[1] as f32 + 0.5 - dy as f32 * 0.46875,
        tile[2] as f32 + 0.5 - dz as f32 * 0.46875,
    )
}

/// Position de l'entité `Painting` (`HangingEntity.recalculateBoundingBox`).
/// Les dimensions paires (`% 32 == 0` en pixels) décalent d'un demi-bloc le
/// long de la direction antihoraire et/ou vers le haut.
pub fn painting_position(
    tile: [i32; 3],
    direction: Face,
    width: u16,
    height: u16,
) -> Vector3<f32> {
    let (dx, dy, dz) = step(direction);
    let (ccw_x, _, ccw_z) = counter_clockwise(direction);
    let offs_w = if width % 32 == 0 { 0.5 } else { 0.0 };
    let offs_h = if height % 32 == 0 { 0.5 } else { 0.0 };
    Vector3::new(
        tile[0] as f32 + 0.5 - dx as f32 * 0.46875 + ccw_x as f32 * offs_w,
        tile[1] as f32 + 0.5 - dy as f32 * 0.46875 + offs_h,
        tile[2] as f32 + 0.5 - dz as f32 * 0.46875 + ccw_z as f32 * offs_w,
    )
}

/// Un cadre d'objet (`item_frame` / `glow_item_frame`).
#[derive(Clone, Debug, PartialEq)]
pub struct ItemFrame {
    /// `BlockPos` de l'entité (`HangingEntity.pos`), Y moteur.
    pub tile: [i32; 3],
    pub direction: Face,
    /// `ItemRotation` 0..7 (Vanilla normalise par `& 7`).
    pub rotation: u8,
    pub item: ItemStack,
    /// `ItemDropChance` (Vanilla 1.0 par défaut).
    pub drop_chance: f32,
    pub glow: bool,
    pub invisible: bool,
    pub fixed: bool,
    pub uuid: Option<[i32; 4]>,
    /// `Entity.getId()` runtime (`MapItemSavedData.frameMarkers` /
    /// `MapFrame.entityId`). Non persisté comme Vanilla : `0` tant que le
    /// cadre n'est pas entré dans le monde, alloué par [`Self::ensure_entity_id`].
    pub entity_id: i32,
    /// NBT `Item` d'origine (métadonnées inconnues préservées à l'export).
    pub item_raw: Option<mc_anvil::nbt::Tag>,
}

impl ItemFrame {
    pub fn new(tile: [i32; 3], direction: Face, glow: bool, uuid: Option<[i32; 4]>) -> Self {
        Self {
            tile,
            direction,
            rotation: 0,
            item: ItemStack::EMPTY,
            drop_chance: 1.0,
            glow,
            invisible: false,
            fixed: false,
            uuid,
            entity_id: 0,
            item_raw: None,
        }
    }

    /// Alloue l'ID runtime global (`Entity.getId()`) au premier passage dans
    /// le monde, comme `Mob::ensure_entity_id` ; sans effet s'il est déjà posé.
    pub fn ensure_entity_id(&mut self) {
        if self.entity_id == 0 {
            self.entity_id = crate::entity::next_entity_id();
        }
    }

    /// Identifiant d'entité Java (`ItemFrame.getType()`).
    pub fn entity_id(&self) -> &'static str {
        if self.glow {
            "minecraft:glow_item_frame"
        } else {
            "minecraft:item_frame"
        }
    }

    /// Item à rendre au sol quand le cadre est cassé/retiré.
    pub fn frame_item_id(&self) -> u16 {
        let name = if self.glow {
            "glow_item_frame"
        } else {
            "item_frame"
        };
        crate::minecraft_data::item_id_by_name(name)
            .and_then(|id| u16::try_from(id).ok())
            .unwrap_or(0)
    }

    /// `ItemFrame.setRotation` : `rotation & 7`.
    pub fn set_rotation(&mut self, rotation: u8) {
        self.rotation = rotation & 7;
    }

    pub fn rotate(&mut self) -> u8 {
        self.set_rotation(self.rotation.wrapping_add(1));
        self.rotation
    }

    /// `ItemFrame.interact` : remplit un cadre vide (la pile est copiée avec
    /// `count = 1`) ; ne fait rien si déjà rempli.
    pub fn insert_item(&mut self, stack: ItemStack) -> bool {
        if !self.item.is_empty() || stack.is_empty() {
            return false;
        }
        let mut one = stack;
        one.count = 1;
        self.item = one;
        self.item_raw = None;
        true
    }

    /// Retire l'item (dégâts ou casse du support, pas clic droit). `None` si
    /// le cadre est vide.
    pub fn take_item(&mut self) -> Option<ItemStack> {
        if self.item.is_empty() {
            return None;
        }
        let mut stack = self.item;
        stack.count = 1;
        self.item = ItemStack::EMPTY;
        self.item_raw = None;
        Some(stack)
    }

    /// Lit les métadonnées de la pile exposée depuis le NBT `tag` préservé
    /// (`ItemFrame.item_raw`, compound `Item`). `None` si le cadre est vide ou
    /// si la pile n'a aucune métadonnée connue.
    pub fn item_meta(&self) -> Option<crate::minecraft_data::ItemMeta> {
        let raw = self.item_raw.as_ref()?;
        let tag = raw.get("tag").unwrap_or(raw);
        if tag.as_compound().is_none() {
            return None;
        }
        let meta = crate::minecraft_data::ItemMeta::from_nbt(tag);
        (!meta.is_empty()).then_some(meta)
    }

    /// Écrit les métadonnées de la pile dans le NBT `tag` préservé, sans
    /// toucher aux autres champs (`map`, `id`, `Count`…). Le `ItemStack` du
    /// moteur ne porte pas la métadonnée : le NBT est la source de vérité,
    /// comme pour une pile importée d'un monde Java.
    pub fn set_item_meta(&mut self, meta: &crate::minecraft_data::ItemMeta) {
        use mc_anvil::nbt::Tag;
        if meta.is_empty() || self.item.is_empty() {
            return;
        }
        let mut outer = match self.item_raw.clone() {
            Some(raw @ Tag::Compound(_)) => raw,
            _ => Tag::Compound(Vec::new()),
        };
        // `ItemStack.save` : `id`/`Count` du compound racine. Nécessaire pour
        // que `item_stack_nbt` conserve le `tag` à l'export Java.
        if outer.get("id").is_none() {
            let name = if self.item.item {
                crate::minecraft_data::item_name_by_id(self.item.id as u32)
            } else {
                Some(crate::minecraft_data::block_name(self.item.id))
            };
            if let Some(name) = name {
                outer.set("id", Tag::String(format!("minecraft:{name}")));
            }
        }
        outer.set("Count", Tag::Byte(self.item.count.min(127) as i8));
        let mut stack_tag = match outer.get("tag") {
            Some(tag) if tag.as_compound().is_some() => tag.clone(),
            _ => Tag::Compound(Vec::new()),
        };
        meta.write_to_nbt(&mut stack_tag);
        outer.set("tag", stack_tag);
        self.item_raw = Some(outer);
    }

    pub fn position(&self) -> Vector3<f32> {
        item_frame_position(self.tile, self.direction)
    }

    /// Bloc support (`pos.relative(direction.getOpposite())`).
    pub fn support(&self) -> [i32; 3] {
        let (dx, dy, dz) = step(self.direction);
        [self.tile[0] - dx, self.tile[1] - dy, self.tile[2] - dz]
    }

    /// AABB de sélection (12×12×1 px autour de la position).
    pub fn aabb(&self) -> Aabb {
        let p = self.position();
        let (dx, dy, dz) = step(self.direction);
        // Axes locaux : la normale de face est `direction`.
        let (right, up) = basis(self.direction);
        let mut min = [f32::INFINITY; 3];
        let mut max = [f32::NEG_INFINITY; 3];
        for &sx in &[-FRAME_HALF_EXTENT, FRAME_HALF_EXTENT] {
            for &sy in &[-FRAME_HALF_EXTENT, FRAME_HALF_EXTENT] {
                for &sz in &[-HANGING_HALF_THICKNESS, 0.0] {
                    let x = p.x + right[0] * sx + up[0] * sy + dx as f32 * sz;
                    let y = p.y + right[1] * sx + up[1] * sy + dy as f32 * sz;
                    let z = p.z + right[2] * sx + up[2] * sy + dz as f32 * sz;
                    min = [min[0].min(x), min[1].min(y), min[2].min(z)];
                    max = [max[0].max(x), max[1].max(y), max[2].max(z)];
                }
            }
        }
        // Épaisseur minimale sur un axe pour un rayon parallèle à la face.
        for axis in 0..3 {
            if (max[axis] - min[axis]).abs() < 0.001 {
                min[axis] -= 0.001;
                max[axis] += 0.001;
            }
        }
        Aabb { min, max }
    }
}

/// Un tableau (`Painting`). La variante porte ses dimensions en pixels
/// (`PaintingVariant.getWidth/Height`, 16 px/bloc).
#[derive(Clone, Debug, PartialEq)]
pub struct Painting {
    pub tile: [i32; 3],
    pub direction: Face,
    pub variant: String,
    pub width: u16,
    pub height: u16,
    pub uuid: Option<[i32; 4]>,
}

impl Painting {
    pub fn new(
        tile: [i32; 3],
        direction: Face,
        variant: &str,
        uuid: Option<[i32; 4]>,
    ) -> Option<Self> {
        let (width, height) = crate::render::entity::decoration::variant_pixels(variant)?;
        Some(Self {
            tile,
            direction,
            variant: variant.to_string(),
            width,
            height,
            uuid,
        })
    }

    pub fn entity_id(&self) -> &'static str {
        "minecraft:painting"
    }

    pub fn position(&self) -> Vector3<f32> {
        painting_position(self.tile, self.direction, self.width, self.height)
    }

    pub fn support(&self) -> [i32; 3] {
        let (dx, dy, dz) = step(self.direction);
        [self.tile[0] - dx, self.tile[1] - dy, self.tile[2] - dz]
    }

    /// Cellules occupées par le tableau dans le plan mural (coin bas-gauche
    /// inclus), à partir du bloc ancre `tile`.
    pub fn covered_cells(&self) -> Vec<[i32; 3]> {
        let (ccw_x, _, ccw_z) = counter_clockwise(self.direction);
        let tiles_x = (self.width / 16).max(1) as i32;
        let tiles_y = (self.height / 16).max(1) as i32;
        let x0 = -(tiles_x - 1) / 2;
        let y0 = -(tiles_y - 1) / 2;
        let mut out = Vec::with_capacity((tiles_x * tiles_y) as usize);
        for dy in 0..tiles_y {
            for dx in 0..tiles_x {
                out.push([
                    self.tile[0] + ccw_x * (x0 + dx),
                    self.tile[1] + y0 + dy,
                    self.tile[2] + ccw_z * (x0 + dx),
                ]);
            }
        }
        out
    }

    pub fn aabb(&self) -> Aabb {
        let p = self.position();
        let (dx, dy, dz) = step(self.direction);
        let (right, up) = basis(self.direction);
        let hw = self.width as f32 / 32.0;
        let hh = self.height as f32 / 32.0;
        let mut min = [f32::INFINITY; 3];
        let mut max = [f32::NEG_INFINITY; 3];
        for &sx in &[-hw, hw] {
            for &sy in &[-hh, hh] {
                for &sz in &[-HANGING_HALF_THICKNESS, HANGING_HALF_THICKNESS] {
                    let x = p.x + right[0] * sx + up[0] * sy + dx as f32 * sz;
                    let y = p.y + right[1] * sx + up[1] * sy + dy as f32 * sz;
                    let z = p.z + right[2] * sx + up[2] * sy + dz as f32 * sz;
                    min = [min[0].min(x), min[1].min(y), min[2].min(z)];
                    max = [max[0].max(x), max[1].max(y), max[2].max(z)];
                }
            }
        }
        Aabb { min, max }
    }

    pub fn ray_hit(&self, origin: [f32; 3], direction: [f32; 3], max: f32) -> Option<f32> {
        ray_aabb(origin, direction, max, &self.aabb())
    }
}

/// Base locale `(right, up)` d'une face, cohérente avec `ItemFrameRenderer`
/// (rotations Y puis X de Vanilla).
fn basis(face: Face) -> ([f32; 3], [f32; 3]) {
    // Modèle local : +X droite, +Y haut. La rotation appliquée par le renderer
    // est Ry(180 − yaw) ; pour SOUTH (yaw 0) elle inverse X.
    let (xrot, yaw): (f32, f32) = match face {
        Face::South => (0.0, 0.0),
        Face::West => (0.0, 90.0),
        Face::North => (0.0, 180.0),
        Face::East => (0.0, 270.0),
        Face::Up => (-90.0, 0.0),
        Face::Down => (90.0, 0.0),
    };

    let ry = (180.0 - yaw).to_radians();
    let rx = xrot.to_radians();
    let right = [ry.cos(), 0.0, -ry.sin()];
    let up = [
        ry.sin() * rx.sin(),
        rx.cos(),
        ry.cos() * rx.sin(),
    ];
    (right, up)
}

/// Entité décorative complète.
#[derive(Clone, Debug, PartialEq)]
pub enum Decoration {
    Frame(ItemFrame),
    Painting(Painting),
}

impl Decoration {
    pub fn entity_id(&self) -> &'static str {
        match self {
            Decoration::Frame(frame) => frame.entity_id(),
            Decoration::Painting(painting) => painting.entity_id(),
        }
    }

    pub fn uuid(&self) -> Option<[i32; 4]> {
        match self {
            Decoration::Frame(frame) => frame.uuid,
            Decoration::Painting(painting) => painting.uuid,
        }
    }

    pub fn set_uuid(&mut self, uuid: [i32; 4]) {
        match self {
            Decoration::Frame(frame) => frame.uuid = Some(uuid),
            Decoration::Painting(painting) => painting.uuid = Some(uuid),
        }
    }

    pub fn position(&self) -> Vector3<f32> {
        match self {
            Decoration::Frame(frame) => frame.position(),
            Decoration::Painting(painting) => painting.position(),
        }
    }

    pub fn direction(&self) -> Face {
        match self {
            Decoration::Frame(frame) => frame.direction,
            Decoration::Painting(painting) => painting.direction,
        }
    }

    pub fn tile(&self) -> [i32; 3] {
        match self {
            Decoration::Frame(frame) => frame.tile,
            Decoration::Painting(painting) => painting.tile,
        }
    }

    pub fn support(&self) -> [i32; 3] {
        match self {
            Decoration::Frame(frame) => frame.support(),
            Decoration::Painting(painting) => painting.support(),
        }
    }

    pub fn aabb(&self) -> Aabb {
        match self {
            Decoration::Frame(frame) => frame.aabb(),
            Decoration::Painting(painting) => painting.aabb(),
        }
    }

    /// Le bloc support est-il encore solide ? `None` si la position sort du
    /// monde (l'appelant décide alors de retirer l'entité).
    pub fn support_is_solid(&self, world: &crate::world::world::World) -> bool {
        let (dx, dy, dz) = step(self.direction());
        let cells: Vec<[i32; 3]> = match self {
            Decoration::Frame(_) => vec![[
                self.support()[0],
                self.support()[1],
                self.support()[2],
            ]],
            Decoration::Painting(painting) => painting
                .covered_cells()
                .into_iter()
                .map(|c| [c[0] - dx, c[1] - dy, c[2] - dz])
                .collect(),
        };
        cells.iter().all(|[x, y, z]| {
            crate::world::chunk::Chunk::is_solid(world.get_block_world(*x, *y, *z))
        })
    }

    /// Cette décoration est-elle accrochée au bloc `block` (n'importe quelle
    /// cellule de support pour un tableau) ?
    pub fn is_supported_by(&self, block: [i32; 3]) -> bool {
        let (dx, dy, dz) = step(self.direction());
        match self {
            Decoration::Frame(_) => self.support() == block,
            Decoration::Painting(painting) => painting
                .covered_cells()
                .into_iter()
                .any(|c| [c[0] - dx, c[1] - dy, c[2] - dz] == block),
        }
    }

    /// Intersection du rayon caméra avec l'AABB de l'entité.
    pub fn ray_hit(&self, origin: [f32; 3], direction: [f32; 3], max: f32) -> Option<f32> {
        ray_aabb(origin, direction, max, &self.aabb())
    }
}

/// `HangingEntity.survives` pour un cadre : bloc support solide, cellule
/// avant sans collision, aucune autre décoration dans le même volume.
pub fn item_frame_fits(
    world: &crate::world::world::World,
    tile: [i32; 3],
    direction: Face,
    existing: &[Decoration],
) -> bool {
    let (dx, dy, dz) = step(direction);
    let support = [tile[0] - dx, tile[1] - dy, tile[2] - dz];
    if !crate::world::chunk::Chunk::is_solid(world.get_block_world(support[0], support[1], support[2]))
    {
        return false;
    }
    if !space_is_free(world, tile) {
        return false;
    }
    let frame = ItemFrame::new(tile, direction, false, None);
    let aabb = frame.aabb();
    !existing.iter().any(|other| other.aabb().intersects(&aabb))
}

/// `Painting.create` : support mural solide derrière chaque cellule, espace
/// avant libre, pas de chevauchement avec une autre décoration.
pub fn painting_fits(
    world: &crate::world::world::World,
    tile: [i32; 3],
    direction: Face,
    width: u16,
    height: u16,
    existing: &[Decoration],
) -> bool {
    if tile[1] < 0 || tile[1] + (height as i32) / 16 > crate::world::chunk::CHUNK_SIZE_Y as i32 {
        return false;
    }
    let painting = Painting {
        tile,
        direction,
        variant: "kebab".to_string(),
        width,
        height,
        uuid: None,
    };
    let (dx, dy, dz) = step(direction);
    for cell in painting.covered_cells() {
        if cell[1] < 0 || cell[1] >= crate::world::chunk::CHUNK_SIZE_Y as i32 {
            return false;
        }
        if !space_is_free(world, cell) {
            return false;
        }
        let support = [cell[0] - dx, cell[1] - dy, cell[2] - dz];
        if !crate::world::chunk::Chunk::is_solid(
            world.get_block_world(support[0], support[1], support[2]),
        ) {
            return false;
        }
    }
    let aabb = painting.aabb();
    !existing.iter().any(|other| other.aabb().intersects(&aabb))
}

/// `Level.noCollision` : aucun état de collision dans la cellule.
fn space_is_free(world: &crate::world::world::World, cell: [i32; 3]) -> bool {
    let state = world.get_state_world(cell[0], cell[1], cell[2]);
    crate::physics::collision::block_collision_boxes_for_state(state).is_empty()
}

/// `PaintingVariantTags.PLACEABLE` (`PaintingVariantTagsProvider`) : les
/// variantes que `Painting.create` peut tirer. `earth`/`wind`/`water`/`fire`
/// existent au registre mais ne sont **pas** dans le tag, donc jamais posées.
const PAINTING_PLACEABLE: [&str; 26] = [
    "kebab",
    "aztec",
    "alban",
    "aztec2",
    "bomb",
    "plant",
    "wasteland",
    "pool",
    "courbet",
    "sea",
    "sunset",
    "creebet",
    "wanderer",
    "graham",
    "match",
    "bust",
    "stage",
    "void",
    "skull_and_roses",
    "wither",
    "fighters",
    "pointer",
    "pigscene",
    "burning_skull",
    "skeleton",
    "donkey_kong",
];

/// `Painting.create` : variantes de **surface maximale** qui tiennent.
///
/// `fits(width, height)` doit vérifier le support mural, l'espace libre et
/// l'absence de chevauchement. Le tirage est déterministe avec `rng` (xorshift
/// du moteur), comme `Util.getRandomSafe`.
pub fn pick_painting_variant(
    fits: impl Fn(u16, u16) -> bool,
    rng: &mut u32,
) -> Option<(&'static str, u16, u16)> {
    let mut candidates: Vec<(&'static str, u16, u16)> = crate::render::entity::decoration::VARIANTS
        .iter()
        .filter(|name| PAINTING_PLACEABLE.contains(*name))
        .filter_map(|name| {
            let (w, h) = crate::render::entity::decoration::variant_pixels(name)?;
            fits(w, h).then_some((*name, w, h))
        })
        .collect();
    if candidates.is_empty() {
        return None;
    }
    let max_area = candidates
        .iter()
        .map(|(_, w, h)| (*w as u32) * (*h as u32))
        .max()
        .unwrap_or(0);
    candidates.retain(|(_, w, h)| (*w as u32) * (*h as u32) >= max_area);
    let index = ((crate::entity::rand01(rng) * candidates.len() as f32) as usize)
        .min(candidates.len() - 1);
    Some(candidates[index])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(direction: Face) -> ItemFrame {
        ItemFrame::new([4, 70, 4], direction, false, None)
    }

    /// `ItemFrame.setDirection` : position à 0.46875 du centre, orientations
    /// horizontales et verticales.
    #[test]
    fn position_cadre_par_direction() {
        let south = item_frame_position([0, 64, 0], Face::South);
        assert!((south.x - 0.5).abs() < 1e-6);
        assert!((south.y - 64.5).abs() < 1e-6);
        assert!((south.z - 0.03125).abs() < 1e-6);
        let north = item_frame_position([0, 64, 0], Face::North);
        assert!((north.z - 0.96875).abs() < 1e-6);
        let up = item_frame_position([0, 64, 0], Face::Up);
        assert!((up.y - 64.03125).abs() < 1e-6);
        let down = item_frame_position([0, 64, 0], Face::Down);
        assert!((down.y - 64.96875).abs() < 1e-6);
    }

    /// Rotation : 0..7 puis retour à 0.
    #[test]
    fn rotation_modulo_huit() {
        let mut f = frame(Face::South);
        for expected in 1..=8u8 {
            assert_eq!(f.rotate(), expected & 7);
        }
        f.set_rotation(255);
        assert_eq!(f.rotation, 7);
    }

    /// Insertion/retrait : un seul item, retour au rotation 0 au retrait.
    #[test]
    fn insertion_et_retrait_item() {
        let mut f = frame(Face::South);
        let stack = ItemStack {
            id: crate::minecraft_data::item_id_by_name("diamond").unwrap_or(1) as u16,
            count: 3,
            item: true,
            ..Default::default()
        };
        assert!(f.insert_item(stack));
        assert_eq!(f.item.count, 1, "ItemFrame.setItem copie 1 item");
        assert!(!f.insert_item(stack), "cadre déjà rempli");
        f.set_rotation(5);
        let taken = f.take_item().expect("item retiré");
        assert_eq!(taken.count, 1);
        assert!(f.item.is_empty());
        assert_eq!(f.rotation, 5, "setItem ne change pas la rotation");
        assert!(f.take_item().is_none());
        assert!(f.item_meta().is_none(), "le retrait efface la métadonnée");
    }

    /// Métadonnées de la pile exposée : écrites dans le NBT `tag` préservé
    /// (enchantements → `ItemStack.hasFoil`), relues à l'identique.
    #[test]
    fn metadonnees_item_du_cadre() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let mut f = frame(Face::South);
        assert!(f.item_meta().is_none(), "cadre vide");
        assert!(f.insert_item(ItemStack {
            id: crate::minecraft_data::item_id_by_name("diamond_sword").unwrap_or(1) as u16,
            count: 1,
            item: true,
            ..Default::default()
        }));
        let mut meta = crate::minecraft_data::ItemMeta::default();
        meta.enchantments
            .push(crate::minecraft_data::EnchantmentInstance::new("sharpness", 5));
        f.set_item_meta(&meta);
        let read = f.item_meta().expect("métadonnée relue");
        assert_eq!(read.enchantments, meta.enchantments);
        assert!(crate::render::entity::glint::is_foil(
            Some("diamond_sword"),
            f.item_meta().as_ref()
        ));
        // Le compound racine porte `id`/`Count` pour l'export Java.
        let raw = f.item_raw.as_ref().unwrap();
        assert_eq!(raw.get("id").and_then(|t| t.as_str()), Some("minecraft:diamond_sword"));
        assert_eq!(raw.get("Count").and_then(|t| t.as_i8()), Some(1));
        // Un item ordinaire n'a pas de métadonnée.
        let ordinary = ItemFrame::new([0, 0, 0], Face::South, false, None);
        assert!(ordinary.item_meta().is_none());
    }

    /// `Painting.create` : seules les variantes de surface maximale tiennent ;
    /// le tirage est déterministe.
    #[test]
    fn choix_variante_surface_maximale_et_deterministe() {
        // Espace 2×2 blocs : les variantes 32×32 et 16×16 tiennent, 64×48 non.
        let fits = |w: u16, h: u16| w <= 32 && h <= 32;
        let mut rng = 0x1234_5678;
        let first = pick_painting_variant(fits, &mut rng).unwrap();
        assert_eq!((first.1, first.2), (32, 32));
        let mut rng2 = 0x1234_5678;
        let second = pick_painting_variant(fits, &mut rng2).unwrap();
        assert_eq!(first, second);

        // Aucune variante ne tient.
        assert!(pick_painting_variant(|_, _| false, &mut 1).is_none());
    }

    /// Tableau 4×3 : cellules couvertes centrées, support = bloc derrière.
    #[test]
    fn cellules_tableau_et_support() {
        let painting = Painting::new([0, 64, 0], Face::South, "donkey_kong", None).unwrap();
        assert_eq!(painting.support(), [0, 64, -1]);
        let cells = painting.covered_cells();
        assert_eq!(cells.len(), 12);
        // Largeur 4 paire : moitié de part et d'autre de l'ancre.
        assert!(cells.contains(&[-1, 63, 0]));
        assert!(cells.contains(&[2, 65, 0]));
    }

    /// Rayon : cadre et tableau sont touchés dans leur plan, pas derrière.
    #[test]
    fn rayon_touche_la_decoration() {
        let painting = Painting::new([0, 64, 0], Face::South, "kebab", None).unwrap();
        let aabb = painting.aabb();
        assert!(aabb.min[2] < 0.1 && aabb.max[2] > 0.0);
        let hit = painting.ray_hit([0.5, 64.5, 3.0], [0.0, 0.0, -1.0], 5.0);
        assert!(hit.is_some(), "le rayon doit toucher le tableau");
        assert!(painting
            .ray_hit([0.5, 64.5, 3.0], [0.0, 0.0, 1.0], 5.0)
            .is_none());
    }

    /// NB : la sérialisation NBT aller-retour est testée dans
    /// `world::java_entity::tests` (le module monde ne dépend pas d'Anvil).
    /// `ItemFrame.getId()` : ID runtime positif, stable, distinct entre cadres.
    #[test]
    fn id_runtime_de_cadre() {
        let mut a = frame(Face::South);
        let mut b = frame(Face::North);
        assert_eq!(a.entity_id, 0, "pas d'ID hors monde");
        a.ensure_entity_id();
        b.ensure_entity_id();
        assert!(a.entity_id > 0 && b.entity_id > 0);
        assert_ne!(a.entity_id, b.entity_id);
        let id = a.entity_id;
        a.ensure_entity_id();
        assert_eq!(a.entity_id, id, "ID stable");
    }

    #[test]
    fn identifiants_java() {
        let frame = ItemFrame::new([0, 0, 0], Face::South, true, None);
        assert_eq!(frame.entity_id(), "minecraft:glow_item_frame");
        assert_eq!(face_3d_data(Face::East), 5);
        assert_eq!(face_from_3d_data(5), Face::East);
        assert_eq!(face_2d_data(Face::North), 2);
        assert_eq!(face_from_2d_data(2), Face::North);
    }
}
