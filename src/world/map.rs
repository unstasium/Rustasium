//! Cartes remplies (`filled_map`) : `MapItemSavedData`, `MapColor` et mise à
//! jour du contenu.
//!
//! Portage fidèle de Minecraft Java 1.20.1 :
//!   - `world/level/saveddata/maps/MapItemSavedData.java` (128×128 `colors`,
//!     échelle 0..4, verrou, dimension, centre, décorations, `updateColor`,
//!     `setColor`, `scaled`, `locked`, sérialisation NBT `map_<id>.dat`) ;
//!   - `world/item/MapItem.java` (`update` : échantillonnage des blocs par
//!     échelle, `MapColor.Brightness`, fluides, bande de 16 colonnes/tick) ;
//!   - `world/level/material/MapColor.java` (table des 64 couleurs, RGB exact,
//!     `getPackedId`, `getColorFromPackedId`) ;
//!   - `world/level/block/state/BlockBehaviour.java` `getMapColor`.
//!
//! Le registre est **global** (comme `block_entity`), avec un compteur
//! d'identifiants type `MapIndex` (`data/idcounts.dat`). Les cartes sont
//! sérialisées/désérialisées au format Java (`data/map_<id>.dat`, NBT gzip) :
//! `App::finish_world_load` appelle `load_world_maps` à l'ouverture (lecture
//! seule pour un monde Java) et `App::save_world` appelle `save_world_maps`
//! pour un monde natif.
//!
//! Les marqueurs `banners` / `frames` sont sérialisés et rechargés au format
//! Java (`MapBanner`, `MapFrame`) ; `tick_carried_by` crée/supprime les
//! décorations joueur et `tick_framed_by` fait de même pour les cartes
//! exposées dans un cadre. Les bannières posées (`BannerBlockEntity`) sont
//! câblées : clic droit d'une carte remplie sur une bannière
//! (`MapItem.useOn` → `toggle_banner`, via `MapBanner::from_world`) et
//! `checkBanners` pendant `MapItem.update` (`check_banners_at_world`) retirent
//! ou suivent les marqueurs quand la bannière change/disparaît (couleur, nom
//! personnalisé, démolition). Le nom personnalisé de la bannière est conservé
//! (block entity, item, NBT Java et `banners` de la carte).
//! Le rendu (cadres + main 1ʳᵉ personne) vit dans `render::entity::decoration`
//! et `render::hand`/`render::draw`.

use std::collections::{BTreeMap, HashMap};
use std::path::Path;
use std::sync::{Mutex, OnceLock};

use crate::world::chunk::{CHUNK_SIZE_X, CHUNK_SIZE_Y, CHUNK_SIZE_Z};
use crate::world::dimension_key::DimensionKey;
use crate::world::world::World;

/// `MapItemSavedData.MAP_SIZE` / `IMAGE_WIDTH`.
pub const MAP_SIZE: usize = 128;
/// Nombre de pixels d'une carte (`16384`).
pub const MAP_PIXELS: usize = MAP_SIZE * MAP_SIZE;
/// `MapItemSavedData.MAX_SCALE`.
pub const MAX_SCALE: u8 = 4;
/// `MapItemSavedData.TRACKED_DECORATION_LIMIT`.
pub const TRACKED_DECORATION_LIMIT: usize = 256;
/// `MapItem.DEFAULT_MAP_COLOR` (`0xFFFFFFFFFF436666` tronqué en ARGB).
pub const DEFAULT_MAP_COLOR: i32 = -12173266;

// ─────────────────────────────── MapColor ────────────────────────────────────

/// `MapColor.Brightness` (id + modificateur RGB).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Brightness {
    Low = 0,
    Normal = 1,
    High = 2,
    Lowest = 3,
}

impl Brightness {
    pub fn id(self) -> u8 {
        self as u8
    }

    pub fn modifier(self) -> u32 {
        match self {
            Brightness::Low => 180,
            Brightness::Normal => 220,
            Brightness::High => 255,
            Brightness::Lowest => 135,
        }
    }

    /// `MapColor.Brightness.byIdUnsafe` (index borné).
    pub fn by_id(id: u8) -> Self {
        match id & 3 {
            0 => Brightness::Low,
            1 => Brightness::Normal,
            2 => Brightness::High,
            _ => Brightness::Lowest,
        }
    }
}

/// Couleurs de carte (`MapColor.MATERIAL_COLORS`, index = `MapColor.id`).
pub const MAP_COLOR_RGB: [u32; 64] = [
    0x000000, 0x7FB238, 0xF7E9A3, 0xC7C7C7, 0xFF0000, 0xA0A0FF, 0xA7A7A7, 0x007C00,
    0xFFFFFF, 0xA4A8B8, 0x976D4D, 0x707070, 0x4040FF, 0x8F7748, 0xFFFCF5, 0xD87F33,
    0xB24CD8, 0x6699D8, 0xE5E533, 0x7FCC19, 0xF27FA5, 0x4C4C4C, 0x999999, 0x4C7F99,
    0x7F3FB2, 0x334CB2, 0x664C33, 0x667F33, 0x993333, 0x191919, 0xFAEE4D, 0x5CDBD5,
    0x4A80FF, 0x00D93A, 0x815631, 0x700200, 0xD1B1A1, 0x9F5224, 0x95576C, 0x706C8A,
    0xBA8524, 0x677535, 0xA04D4E, 0x392923, 0x876B62, 0x575C5C, 0x7A4958, 0x4C3E5C,
    0x4C3223, 0x4C522A, 0x8E3C2E, 0x251610, 0xBD3031, 0x943F61, 0x5C191D, 0x167E86,
    0x3A8E8C, 0x562C3E, 0x14B485, 0x646464, 0xD8AF93, 0x7FA796, 0x000000, 0x000000,
];

/// `MapColor.getPackedId` : `id << 2 | brightness.id`.
pub fn packed_id(color: u8, brightness: Brightness) -> u8 {
    (color << 2) | (brightness.id() & 3)
}

/// `MapColor.Brightness` d'un id packé.
pub fn brightness_of_packed(packed: u8) -> Brightness {
    Brightness::by_id(packed & 3)
}

/// `MapColor.id` d'un id packé.
pub fn color_id_of_packed(packed: u8) -> u8 {
    (packed & 0xFF) >> 2
}

/// `MapColor.calculateRGBColor` : ARGB (octet de poids faible = rouge, comme
/// `DynamicTexture.setPixelRGBA`). `NONE` reste transparent (0).
pub fn calculate_rgb_color(color: u8, brightness: Brightness) -> u32 {
    if color == 0 {
        return 0;
    }
    let rgb = MAP_COLOR_RGB[usize::from(color.min(63))];
    let modifier = brightness.modifier();
    let r = (rgb >> 16 & 255) * modifier / 255;
    let g = (rgb >> 8 & 255) * modifier / 255;
    let b = (rgb & 255) * modifier / 255;
    0xFF00_0000 | (b << 16) | (g << 8) | r
}

/// `MapColor.getColorFromPackedId` (ARGB).
pub fn color_from_packed_id(packed: u8) -> u32 {
    calculate_rgb_color(color_id_of_packed(packed), brightness_of_packed(packed))
}

/// Tint `[r, g, b, a]` 0..1 d'un id packé (pour les quads du renderer).
pub fn tint_from_packed_id(packed: u8) -> [f32; 4] {
    let argb = color_from_packed_id(packed);
    [
        (argb & 0xFF) as f32 / 255.0,
        ((argb >> 8) & 0xFF) as f32 / 255.0,
        ((argb >> 16) & 0xFF) as f32 / 255.0,
        ((argb >> 24) & 0xFF) as f32 / 255.0,
    ]
}

/// Couleur de carte d'un bloc (`BlockState.getMapColor`) : (couleur Y, couleur
/// latérale). Les journaux (`RotatedPillarBlock`) et les lits utilisent la
/// seconde selon l'état.
fn block_map_colors(name: &str) -> (u8, u8) {
    static TABLE: OnceLock<HashMap<&'static str, (u8, u8)>> = OnceLock::new();
    let table = TABLE.get_or_init(|| {
        let mut map = HashMap::with_capacity(BLOCK_MAP_COLORS.len());
        for &(n, c, s) in BLOCK_MAP_COLORS {
            map.insert(n, (c, s));
        }
        map
    });
    table.get(name).copied().unwrap_or((0, 0))
}

/// Table `(base, latérale)` indexée par id de bloc, construite une fois
/// (`block_name` + HashMap de noms évités à chaque échantillonnage de carte).
fn map_colors_by_block() -> &'static [(u8, u8)] {
    static TABLE: OnceLock<Vec<(u8, u8)>> = OnceLock::new();
    TABLE.get_or_init(|| {
        (0..crate::minecraft_data::block_count())
            .map(|id| {
                let name = crate::minecraft_data::block_name(id as u16);
                block_map_colors(name)
            })
            .collect()
    })
}

/// Calcul direct de `BlockState.getMapColor` (repli et construction de la
/// table dense par état).
fn map_color_of_state_slow(state: u16) -> u8 {
    let block = crate::world::block::block_of_state(state);
    let (base, side) = map_colors_by_block()
        .get(usize::from(block))
        .copied()
        .unwrap_or_else(|| block_map_colors(crate::minecraft_data::block_name(block)));
    if side != base {
        if let Some(axis) = crate::world::block::property(state, "axis") {
            if axis == "x" || axis == "z" {
                return side;
            }
        }
        if let Some(part) = crate::world::block::property(state, "part") {
            if part == "head" {
                return side;
            }
        }
    }
    base
}

/// Table dense `état → couleur de carte`, construite une fois après
/// chargement du registre : `MapItem.update` échantillonne plusieurs milliers
/// de voxels par mise à jour (cellules 16×16 à l'échelle 4).
static STATE_MAP_COLOR_TABLE: OnceLock<Box<[u8]>> = OnceLock::new();

/// `BlockState.getMapColor` : couleur (id `MapColor`) d'un état du moteur.
#[inline]
pub fn map_color_of_state(state: u16) -> u8 {
    if crate::world::block::is_installed() {
        let table = STATE_MAP_COLOR_TABLE.get_or_init(|| {
            (0..crate::world::block::state_count())
                .map(|s| map_color_of_state_slow(s as u16))
                .collect()
        });
        if let Some(&color) = table.get(state as usize) {
            return color;
        }
    }
    map_color_of_state_slow(state)
}

// ─────────────────────────── Décorations ────────────────────────────────────

/// `MapDecoration.Type` (ordre = icône Vanilla).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MapDecorationType {
    Player,
    Frame,
    RedMarker,
    BlueMarker,
    TargetX,
    TargetPoint,
    PlayerOffMap,
    PlayerOffLimits,
    Mansion,
    Monument,
    BannerWhite,
    BannerOrange,
    BannerMagenta,
    BannerLightBlue,
    BannerYellow,
    BannerLime,
    BannerPink,
    BannerGray,
    BannerLightGray,
    BannerCyan,
    BannerPurple,
    BannerBlue,
    BannerBrown,
    BannerGreen,
    BannerRed,
    BannerBlack,
    RedX,
}

impl MapDecorationType {
    pub const ALL: [MapDecorationType; 27] = [
        MapDecorationType::Player,
        MapDecorationType::Frame,
        MapDecorationType::RedMarker,
        MapDecorationType::BlueMarker,
        MapDecorationType::TargetX,
        MapDecorationType::TargetPoint,
        MapDecorationType::PlayerOffMap,
        MapDecorationType::PlayerOffLimits,
        MapDecorationType::Mansion,
        MapDecorationType::Monument,
        MapDecorationType::BannerWhite,
        MapDecorationType::BannerOrange,
        MapDecorationType::BannerMagenta,
        MapDecorationType::BannerLightBlue,
        MapDecorationType::BannerYellow,
        MapDecorationType::BannerLime,
        MapDecorationType::BannerPink,
        MapDecorationType::BannerGray,
        MapDecorationType::BannerLightGray,
        MapDecorationType::BannerCyan,
        MapDecorationType::BannerPurple,
        MapDecorationType::BannerBlue,
        MapDecorationType::BannerBrown,
        MapDecorationType::BannerGreen,
        MapDecorationType::BannerRed,
        MapDecorationType::BannerBlack,
        MapDecorationType::RedX,
    ];

    /// `Type.icon` = ordinal.
    pub fn icon(self) -> u8 {
        self as u8
    }

    /// `Type.byIcon` (index borné).
    pub fn by_icon(icon: i8) -> Self {
        let index = icon.clamp(0, Self::ALL.len() as i8 - 1) as usize;
        Self::ALL[index]
    }

    /// `Type.isRenderedOnFrame` (1.20.1) : `PLAYER`, `RED_MARKER` et
    /// `BLUE_MARKER` ne sont **pas** rendus sur un cadre ; `TARGET_X` et
    /// `TARGET_POINT` le sont.
    pub fn rendered_on_frame(self) -> bool {
        matches!(
            self,
            MapDecorationType::Frame
                | MapDecorationType::TargetX
                | MapDecorationType::TargetPoint
                | MapDecorationType::Mansion
                | MapDecorationType::Monument
                | MapDecorationType::RedX
        ) || matches!(
            self,
            MapDecorationType::BannerWhite
                | MapDecorationType::BannerOrange
                | MapDecorationType::BannerMagenta
                | MapDecorationType::BannerLightBlue
                | MapDecorationType::BannerYellow
                | MapDecorationType::BannerLime
                | MapDecorationType::BannerPink
                | MapDecorationType::BannerGray
                | MapDecorationType::BannerLightGray
                | MapDecorationType::BannerCyan
                | MapDecorationType::BannerPurple
                | MapDecorationType::BannerBlue
                | MapDecorationType::BannerBrown
                | MapDecorationType::BannerGreen
                | MapDecorationType::BannerRed
                | MapDecorationType::BannerBlack
        )
    }

    /// `Type.shouldTrackCount` (`TRACKED_DECORATION_LIMIT`).
    pub fn should_track_count(self) -> bool {
        !matches!(
            self,
            MapDecorationType::TargetX
                | MapDecorationType::TargetPoint
                | MapDecorationType::Mansion
                | MapDecorationType::Monument
                | MapDecorationType::RedX
        )
    }

    /// Nom JSON de `MapDecoration.Type` (minuscules, ex. `red_x`, `mansion`)
    /// utilisé par `ExplorationMapFunction`.
    pub fn by_name(name: &str) -> Option<Self> {
        Some(match name {
            "player" => Self::Player,
            "frame" => Self::Frame,
            "red_marker" => Self::RedMarker,
            "blue_marker" => Self::BlueMarker,
            "target_x" => Self::TargetX,
            "target_point" => Self::TargetPoint,
            "player_off_map" => Self::PlayerOffMap,
            "player_off_limits" => Self::PlayerOffLimits,
            "mansion" => Self::Mansion,
            "monument" => Self::Monument,
            "red_x" => Self::RedX,
            _ => return None,
        })
    }

    /// `Type.mapColor` si `hasMapColor` (mansion/monument).
    pub fn map_color(self) -> Option<i32> {
        match self {
            MapDecorationType::Mansion => Some(5393476),
            MapDecorationType::Monument => Some(3830373),
            _ => None,
        }
    }
}

/// `MapDecoration` : icône, position carte (`-128..127`), rotation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MapDecoration {
    pub kind: MapDecorationType,
    pub x: i8,
    pub y: i8,
    pub rot: i8,
    pub name: Option<String>,
}

// ─────────────────────── Icônes (textures/map/map_icons.png) ────────────────

/// Nombre d'icônes par ligne de `map_icons.png` : `MapRenderer` calcule
/// `icon % 16` / `icon / 16` sur une grille de 16×16 sprites de 16 px.
pub const MAP_ICON_COLUMNS: u8 = 16;
/// Côté d'une icône dans `map_icons.png` (16×16 sprites).
pub const MAP_ICON_SIZE: f32 = 16.0;
/// Échelle `MapRenderer` : `scale(4.0, 4.0, 3.0)` puis quad `-1..1`.
pub const MAP_ICON_SCALE: f32 = 4.0;
/// Décalage `MapRenderer` : `translate(-0.125, 0.125, 0)`.
pub const MAP_ICON_OFFSET: f32 = 0.125;

/// `MapRenderer.MapInstance.draw` : rectangle UV (0..1) de l'icône `icon` dans
/// `textures/map/map_icons.png` (`f1/f2/f3/f4`). Les icônes 0..15 sont sur la
/// première ligne, 16..26 sur la deuxième (grille 16 colonnes).
pub fn icon_uv(icon: u8) -> [f32; 4] {
    let col = f32::from(icon % MAP_ICON_COLUMNS) / 16.0;
    let row = f32::from(icon / MAP_ICON_COLUMNS) / 16.0;
    [
        col,
        row,
        (f32::from(icon % MAP_ICON_COLUMNS) + 1.0) / 16.0,
        (f32::from(icon / MAP_ICON_COLUMNS) + 1.0) / 16.0,
    ]
}

/// Ancre d'une décoration en coordonnées carte (0..128), identique à
/// `MapRenderer` : `x / 2 + 64`, `y / 2 + 64`.
pub fn decoration_anchor(decoration: &MapDecoration) -> (f32, f32) {
    (
        f32::from(decoration.x) / 2.0 + 64.0,
        f32::from(decoration.y) / 2.0 + 64.0,
    )
}

/// `MapRenderer` : rotation Z de l'icône (`rot * 360 / 16`).
pub fn decoration_rotation_deg(decoration: &MapDecoration) -> f32 {
    f32::from(decoration.rot) * 360.0 / 16.0
}

/// Quad d'une décoration dans le repère carte (0..128), avec les UV 0..1 dans
/// `map_icons.png`. Reproduit exactement :
/// `T(anchor) · Rz(rot·360/16) · S(4,4,3) · T(-0.125, 0.125)` appliqué aux
/// sommets `(-1,1) (1,1) (1,-1) (-1,-1)`.
pub fn decoration_icon_quad(decoration: &MapDecoration) -> ([[f32; 3]; 4], [[f32; 2]; 4]) {
    let (px, py) = decoration_anchor(decoration);
    let angle = decoration_rotation_deg(decoration).to_radians();
    let (sin, cos) = angle.sin_cos();
    let local = [(-1.0f32, 1.0f32), (1.0, 1.0), (1.0, -1.0), (-1.0, -1.0)];
    let mut corners = [[0.0f32; 3]; 4];
    for (index, (vx, vy)) in local.iter().enumerate() {
        let sx = (vx - MAP_ICON_OFFSET) * MAP_ICON_SCALE;
        let sy = (vy + MAP_ICON_OFFSET) * MAP_ICON_SCALE;
        corners[index] = [px + sx * cos - sy * sin, py + sx * sin + sy * cos, 0.0];
    }
    let [u0, v0, u1, v1] = icon_uv(decoration.kind.icon());
    let uvs = [[u0, v0], [u1, v0], [u1, v1], [u0, v1]];
    (corners, uvs)
}

// ─────────────────────────── MapBanner / MapFrame ───────────────────────────

fn tag_block_pos(tag: Option<&mc_anvil::nbt::Tag>) -> Option<[i32; 3]> {
    use mc_anvil::nbt::Tag;
    let tag = tag?;
    let Tag::Compound(_) = tag else {
        return None;
    };
    Some([
        tag_i32(tag.get("X"))?,
        tag_i32(tag.get("Y"))?,
        tag_i32(tag.get("Z"))?,
    ])
}

fn block_pos_tag(pos: [i32; 3]) -> mc_anvil::nbt::Tag {
    use mc_anvil::nbt::Tag;
    Tag::Compound(vec![
        ("X".to_string(), Tag::Int(pos[0])),
        ("Y".to_string(), Tag::Int(pos[1])),
        ("Z".to_string(), Tag::Int(pos[2])),
    ])
}

/// `MapDecoration.Type` d'une couleur de bannière (`MapBanner.getDecoration`).
pub fn banner_decoration_for_color(color: &str) -> MapDecorationType {
    match color {
        "orange" => MapDecorationType::BannerOrange,
        "magenta" => MapDecorationType::BannerMagenta,
        "light_blue" => MapDecorationType::BannerLightBlue,
        "yellow" => MapDecorationType::BannerYellow,
        "lime" => MapDecorationType::BannerLime,
        "pink" => MapDecorationType::BannerPink,
        "gray" => MapDecorationType::BannerGray,
        "light_gray" => MapDecorationType::BannerLightGray,
        "cyan" => MapDecorationType::BannerCyan,
        "purple" => MapDecorationType::BannerPurple,
        "blue" => MapDecorationType::BannerBlue,
        "brown" => MapDecorationType::BannerBrown,
        "green" => MapDecorationType::BannerGreen,
        "red" => MapDecorationType::BannerRed,
        "black" => MapDecorationType::BannerBlack,
        _ => MapDecorationType::BannerWhite,
    }
}

/// `MapBanner` : marqueur de bannière d'une carte (NBT `banners`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MapBanner {
    pub pos: [i32; 3],
    /// `DyeColor.getName()` (`white`, `light_blue`, …).
    pub color: String,
    /// Composant JSON sérialisé (`Name`), conservé tel quel.
    pub name: Option<String>,
}

impl MapBanner {
    pub fn new(pos: [i32; 3], color: impl Into<String>, name: Option<String>) -> Self {
        Self {
            pos,
            color: color.into(),
            name,
        }
    }

    /// `MapBanner.load`.
    pub fn load(tag: &mc_anvil::nbt::Tag) -> Option<Self> {
        let pos = tag_block_pos(tag.get("Pos"))?;
        let color = tag
            .get("Color")
            .and_then(|t| t.as_str())
            .unwrap_or("white")
            .to_string();
        let name = tag.get("Name").and_then(|t| t.as_str()).map(str::to_string);
        Some(Self { pos, color, name })
    }

    /// `MapBanner.save`.
    pub fn to_nbt(&self) -> mc_anvil::nbt::Tag {
        use mc_anvil::nbt::Tag;
        let mut entries = vec![
            ("Pos".to_string(), block_pos_tag(self.pos)),
            ("Color".to_string(), Tag::String(self.color.clone())),
        ];
        if let Some(name) = &self.name {
            entries.push(("Name".to_string(), Tag::String(name.clone())));
        }
        Tag::Compound(entries)
    }

    pub fn decoration_type(&self) -> MapDecorationType {
        banner_decoration_for_color(&self.color)
    }

    /// `MapBanner.getId()`.
    pub fn id(&self) -> String {
        format!("banner-{},{},{}", self.pos[0], self.pos[1], self.pos[2])
    }

    /// `MapBanner.fromWorld` : lit la bannière du block entity à `pos`
    /// (`getBaseColor` + `getCustomName` s'il est nommé). `None` si le block
    /// entity n'est pas une bannière. Le registre des block entities est
    /// global au moteur, d'où le paramètre `World` conservé pour la signature.
    pub fn from_world(_world: &World, pos: [i32; 3]) -> Option<Self> {
        let state = crate::world::block_entity::banner::state_at((pos[0], pos[1], pos[2]))?;
        let color = crate::container::loom::dye_name(state.base_color).to_string();
        let name = state
            .custom_name
            .as_deref()
            .map(crate::minecraft_data::component_json_text);
        Some(Self { pos, color, name })
    }
}

/// `MapFrame` : marqueur de carte exposée dans un cadre (NBT `frames`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MapFrame {
    pub pos: [i32; 3],
    pub rotation: i32,
    pub entity_id: i32,
}

impl MapFrame {
    pub fn new(pos: [i32; 3], rotation: i32, entity_id: i32) -> Self {
        Self {
            pos,
            rotation,
            entity_id,
        }
    }

    /// `MapFrame.load`.
    pub fn load(tag: &mc_anvil::nbt::Tag) -> Option<Self> {
        Some(Self {
            pos: tag_block_pos(tag.get("Pos"))?,
            rotation: tag_i32(tag.get("Rotation")).unwrap_or(0),
            entity_id: tag_i32(tag.get("EntityId")).unwrap_or(0),
        })
    }

    /// `MapFrame.save`.
    pub fn to_nbt(&self) -> mc_anvil::nbt::Tag {
        use mc_anvil::nbt::Tag;
        Tag::Compound(vec![
            ("Pos".to_string(), block_pos_tag(self.pos)),
            ("Rotation".to_string(), Tag::Int(self.rotation)),
            ("EntityId".to_string(), Tag::Int(self.entity_id)),
        ])
    }

    /// `MapFrame.getId()` : `frameId(this.pos)` (`frame-x,y,z`), **pas** l'id
    /// d'entité (la décoration, elle, utilise `frame-<entityId>`).
    pub fn id(&self) -> String {
        Self::frame_id(self.pos)
    }

    /// `MapFrame.frameId(BlockPos)` (`frame-x,y,z`).
    pub fn frame_id(pos: [i32; 3]) -> String {
        format!("frame-{},{},{}", pos[0], pos[1], pos[2])
    }
}

// ─────────────────────────── MapItemSavedData ───────────────────────────────

/// `MapItemSavedData` : contenu et métadonnées d'une carte.
#[derive(Clone, Debug)]
pub struct MapItemSavedData {
    pub center_x: i32,
    pub center_z: i32,
    pub dimension: DimensionKey,
    pub scale: u8,
    pub locked: bool,
    pub tracking_position: bool,
    pub unlimited_tracking: bool,
    /// `colors` (128×128, id packé `MapColor`).
    pub colors: Vec<u8>,
    pub decorations: BTreeMap<String, MapDecoration>,
    pub tracked_decoration_count: usize,
    /// `bannerMarkers` (`MapItemSavedData`).
    pub banner_markers: BTreeMap<String, MapBanner>,
    /// `frameMarkers` (`MapItemSavedData`).
    pub frame_markers: BTreeMap<String, MapFrame>,
    /// Compteur `HoldingPlayer.step` (bande de colonnes mise à jour).
    pub step: u32,
}

impl Default for MapItemSavedData {
    fn default() -> Self {
        Self {
            center_x: 0,
            center_z: 0,
            dimension: DimensionKey::OVERWORLD,
            scale: 0,
            locked: false,
            tracking_position: true,
            unlimited_tracking: false,
            colors: vec![0; MAP_PIXELS],
            decorations: BTreeMap::new(),
            tracked_decoration_count: 0,
            banner_markers: BTreeMap::new(),
            frame_markers: BTreeMap::new(),
            step: 0,
        }
    }
}

impl MapItemSavedData {
    fn new(
        center_x: i32,
        center_z: i32,
        scale: u8,
        tracking_position: bool,
        unlimited_tracking: bool,
        locked: bool,
        dimension: DimensionKey,
    ) -> Self {
        Self {
            center_x,
            center_z,
            dimension,
            scale: scale.min(MAX_SCALE),
            locked,
            tracking_position,
            unlimited_tracking,
            colors: vec![0; MAP_PIXELS],
            decorations: BTreeMap::new(),
            tracked_decoration_count: 0,
            banner_markers: BTreeMap::new(),
            frame_markers: BTreeMap::new(),
            step: 0,
        }
    }

    /// `MapItemSavedData.createFresh` : centre aligné sur la grille de
    /// `128 * (1 << scale)` blocs.
    pub fn create_fresh(
        x: f64,
        z: f64,
        scale: u8,
        tracking_position: bool,
        unlimited_tracking: bool,
        dimension: DimensionKey,
    ) -> Self {
        let scale = scale.min(MAX_SCALE);
        let i = 128 * (1 << scale);
        let j = ((x + 64.0) / i as f64).floor() as i32;
        let k = ((z + 64.0) / i as f64).floor() as i32;
        let l = j * i + i / 2 - 64;
        let m = k * i + i / 2 - 64;
        Self::new(
            l,
            m,
            scale,
            tracking_position,
            unlimited_tracking,
            false,
            dimension,
        )
    }

    /// `MapItemSavedData.scaled` : nouvelle carte au centre réaligné.
    pub fn scaled(&self, delta: i32) -> Self {
        Self::create_fresh(
            self.center_x as f64,
            self.center_z as f64,
            (i32::from(self.scale) + delta).clamp(0, i32::from(MAX_SCALE)) as u8,
            self.tracking_position,
            self.unlimited_tracking,
            self.dimension,
        )
    }

    /// `MapItemSavedData.locked` : copie verrouillée (couleurs + décorations).
    pub fn locked_copy(&self) -> Self {
        let mut map = Self::new(
            self.center_x,
            self.center_z,
            self.scale,
            self.tracking_position,
            self.unlimited_tracking,
            true,
            self.dimension,
        );
        map.colors.copy_from_slice(&self.colors);
        map.decorations = self.decorations.clone();
        map.tracked_decoration_count = self.tracked_decoration_count;
        // `locked()` copie `bannerMarkers` mais **pas** `frameMarkers` (les
        // cadres sont retirés d'une carte verrouillée, comme en Vanilla).
        map.banner_markers = self.banner_markers.clone();
        map
    }

    /// `MapItemSavedData.updateColor` : `true` si le pixel a changé.
    pub fn update_color(&mut self, x: i32, y: i32, color: u8) -> bool {
        if !(0..MAP_SIZE as i32).contains(&x) || !(0..MAP_SIZE as i32).contains(&y) {
            return false;
        }
        let index = x as usize + y as usize * MAP_SIZE;
        if self.colors[index] != color {
            self.colors[index] = color;
            true
        } else {
            false
        }
    }

    /// `MapItemSavedData.setColor`.
    pub fn set_color(&mut self, x: i32, y: i32, color: u8) {
        if (0..MAP_SIZE as i32).contains(&x) && (0..MAP_SIZE as i32).contains(&y) {
            self.colors[x as usize + y as usize * MAP_SIZE] = color;
        }
    }

    /// `MapItemSavedData.colors[x + y*128]` (id packé).
    pub fn get_packed_color(&self, x: i32, y: i32) -> u8 {
        if !(0..MAP_SIZE as i32).contains(&x) || !(0..MAP_SIZE as i32).contains(&y) {
            return 0;
        }
        self.colors[x as usize + y as usize * MAP_SIZE]
    }

    /// `MapRenderer.MapInstance.updateTexture` : couleur ARGB d'un pixel.
    pub fn get_color(&self, x: i32, y: i32) -> u32 {
        color_from_packed_id(self.get_packed_color(x, y))
    }

    /// `MapItemSavedData.addDecoration` (projection monde → carte).
    #[allow(clippy::too_many_arguments)]
    pub fn add_decoration(
        &mut self,
        kind: MapDecorationType,
        id: &str,
        world_x: f64,
        world_z: f64,
        y_rot: f64,
    ) {
        self.add_decoration_named(kind, id, world_x, world_z, y_rot, None);
    }

    /// `MapItemSavedData.addDecoration` avec le nom du marqueur
    /// (`Component` : `MapBanner.getName` pour une bannière, `None` sinon).
    #[allow(clippy::too_many_arguments)]
    pub fn add_decoration_named(
        &mut self,
        kind: MapDecorationType,
        id: &str,
        world_x: f64,
        world_z: f64,
        y_rot: f64,
        name: Option<String>,
    ) {
        let i = 1u32 << self.scale;
        let f = ((world_x - f64::from(self.center_x)) / f64::from(i)) as f32;
        let f1 = ((world_z - f64::from(self.center_z)) / f64::from(i)) as f32;
        let mut b0 = ((f * 2.0 + 0.5) as i32) as i8;
        let mut b1 = ((f1 * 2.0 + 0.5) as i32) as i8;
        let mut rot = y_rot;
        let mut kind = kind;
        let b2;
        if f >= -63.0 && f1 >= -63.0 && f <= 63.0 && f1 <= 63.0 {
            rot += if rot < 0.0 { -8.0 } else { 8.0 };
            b2 = (rot * 16.0 / 360.0) as i32 as i8;
        } else {
            if kind != MapDecorationType::Player {
                self.remove_decoration(id);
                return;
            }
            if f.abs() < 320.0 && f1.abs() < 320.0 {
                kind = MapDecorationType::PlayerOffMap;
            } else {
                if !self.unlimited_tracking {
                    self.remove_decoration(id);
                    return;
                }
                kind = MapDecorationType::PlayerOffLimits;
            }
            b2 = 0;
            if f <= -63.0 {
                b0 = -128;
            }
            if f1 <= -63.0 {
                b1 = -128;
            }
            if f >= 63.0 {
                b0 = 127;
            }
            if f1 >= 63.0 {
                b1 = 127;
            }
        }
        self.insert_decoration(
            id,
            MapDecoration {
                kind,
                x: b0,
                y: b1,
                rot: b2,
                name,
            },
        );
    }

    fn insert_decoration(&mut self, id: &str, decoration: MapDecoration) {
        let old = self.decorations.insert(id.to_string(), decoration.clone());
        if old.as_ref() != Some(&decoration) {
            if old.as_ref().is_some_and(|d| d.kind.should_track_count()) {
                self.tracked_decoration_count =
                    self.tracked_decoration_count.saturating_sub(1);
            }
            if decoration.kind.should_track_count() {
                self.tracked_decoration_count += 1;
            }
        }
    }

    /// `MapItemSavedData.removeDecoration`.
    pub fn remove_decoration(&mut self, id: &str) {
        if let Some(d) = self.decorations.remove(id) {
            if d.kind.should_track_count() {
                self.tracked_decoration_count =
                    self.tracked_decoration_count.saturating_sub(1);
            }
        }
    }

    /// `MapItemSavedData.isTrackedCountOverLimit`.
    pub fn is_tracked_count_over_limit(&self, limit: usize) -> bool {
        self.tracked_decoration_count >= limit
    }

    /// `MapItemSavedData.tickCarriedBy` (partie joueur, hors cadres/bannières).
    pub fn tick_carried_by(
        &mut self,
        player_name: &str,
        x: f64,
        z: f64,
        y_rot: f64,
        dimension: DimensionKey,
    ) {
        // `MapItem.inventoryTick` appelle `tickCarriedBy` même sur une carte
        // verrouillée ; seul `update` (couleurs) est conditionné par `locked`.
        if self.tracking_position && dimension == self.dimension {
            self.add_decoration(MapDecorationType::Player, player_name, x, z, y_rot);
        } else {
            self.remove_decoration(player_name);
        }
    }

    /// `MapItemSavedData.tickCarriedBy` — partie carte `isFramed()` : crée la
    /// décoration `FRAME` et met à jour `frameMarkers`.
    ///
    /// Vanilla identifie le cadre par `ItemFrame.getId()` (entier d'entité) ;
    /// le port n'a pas de compteur d'entité global, l'appelant fournit donc un
    /// identifiant stable (dérivé de l'UUID du cadre côté gameplay).
    pub fn tick_framed_by(
        &mut self,
        entity_id: i32,
        pos: [i32; 3],
        rotation_deg: i32,
        _dimension: DimensionKey,
    ) {
        // `tickCarriedBy` n'exige que `trackingPosition` pour les cadres :
        // contrairement aux décorations joueur, aucune comparaison de
        // dimension n'est faite (`addDecoration(FRAME, ...)`).
        if !self.tracking_position {
            return;
        }
        let frame_key = MapFrame::frame_id(pos);
        if let Some(previous) = self.frame_markers.get(&frame_key) {
            if previous.entity_id != entity_id {
                self.remove_decoration(&format!("frame-{}", previous.entity_id));
            }
        }
        self.add_decoration(
            MapDecorationType::Frame,
            &format!("frame-{entity_id}"),
            f64::from(pos[0]),
            f64::from(pos[2]),
            f64::from(rotation_deg),
        );
        self.frame_markers
            .insert(frame_key, MapFrame::new(pos, rotation_deg, entity_id));
    }

    /// `MapItemSavedData.removedFromFrame` : retire la décoration et le
    /// marqueur du cadre.
    pub fn removed_from_frame(&mut self, pos: [i32; 3], entity_id: i32) {
        self.remove_decoration(&format!("frame-{entity_id}"));
        self.frame_markers.remove(&MapFrame::frame_id(pos));
    }

    /// `MapItemSavedData.toggleBanner` : ajoute ou retire un marqueur de
    /// bannière (borné à 63 blocs/échelle et `TRACKED_DECORATION_LIMIT`).
    pub fn toggle_banner(&mut self, banner: MapBanner) -> bool {
        let x = f64::from(banner.pos[0]) + 0.5;
        let z = f64::from(banner.pos[2]) + 0.5;
        let scale = 1i32 << self.scale;
        let dx = (x - f64::from(self.center_x)) / f64::from(scale);
        let dz = (z - f64::from(self.center_z)) / f64::from(scale);
        if !(-63.0..=63.0).contains(&dx) || !(-63.0..=63.0).contains(&dz) {
            return false;
        }
        let id = banner.id();
        if let Some(existing) = self.banner_markers.get(&id) {
            if existing == &banner {
                self.banner_markers.remove(&id);
                self.remove_decoration(&id);
                return true;
            }
        }
        if self.is_tracked_count_over_limit(TRACKED_DECORATION_LIMIT) {
            return false;
        }
        let decoration = banner.decoration_type();
        let name = banner.name.clone();
        self.banner_markers.insert(id.clone(), banner);
        self.add_decoration_named(decoration, &id, x, z, 180.0, name);
        true
    }

    /// `MapItemSavedData.checkBanners` avec lecture du monde : pour chaque
    /// marqueur de la colonne `(x, z)`, relit la bannière réelle
    /// (`MapBanner::from_world`) et retire le marqueur/décor si elle a changé
    /// ou disparu.
    pub fn check_banners_at_world(&mut self, world: &World, x: i32, z: i32) {
        if self.banner_markers.is_empty() {
            return;
        }
        let stale: Vec<String> = self
            .banner_markers
            .values()
            .filter(|banner| banner.pos[0] == x && banner.pos[2] == z)
            .filter(|banner| {
                let current = MapBanner::from_world(world, banner.pos);
                current.as_ref() != Some(*banner)
            })
            .map(MapBanner::id)
            .collect();
        for id in stale {
            self.banner_markers.remove(&id);
            self.remove_decoration(&id);
        }
    }

    /// `MapItemSavedData.checkBanners` : retire les marqueurs d'une colonne
    /// dont la bannière monde a disparu ou changé (`current` = état actuel).
    pub fn check_banners_at(&mut self, x: i32, z: i32, current: Option<&MapBanner>) {
        let stale: Vec<String> = self
            .banner_markers
            .values()
            .filter(|banner| banner.pos[0] == x && banner.pos[2] == z)
            .filter(|banner| current != Some(*banner))
            .map(MapBanner::id)
            .collect();
        for id in stale {
            self.banner_markers.remove(&id);
            self.remove_decoration(&id);
        }
    }

    /// `MapItem.update` : échantillonne la bande de colonnes
    /// `step & 15` autour du joueur. Retourne `true` si un pixel a changé.
    pub fn update(&mut self, world: &World, player_x: f64, player_z: f64) -> bool {
        if world.dimension_key != self.dimension {
            return false;
        }
        let i = 1i32 << self.scale;
        let j = self.center_x;
        let k = self.center_z;
        // `Mth.floor(player.getX() - centerX) / i + 64` : `floor` puis division
        // entière Java (tronquée vers zéro, comme Rust `i32 / i32`).
        let l = ((player_x - f64::from(j)).floor() as i32) / i + 64;
        let i1 = ((player_z - f64::from(k)).floor() as i32) / i + 64;
        let mut j1 = 128 / i;
        if world.dimension == crate::world::gen::dimension::Dimension::Nether {
            j1 /= 2;
        }
        if j1 <= 0 {
            return false;
        }
        self.step = self.step.wrapping_add(1);
        let step = self.step;
        let mut changed = false;

        // Vanilla force la colonne suivante dès qu'une colonne a changé
        // (`flag |= updateColor(...)`), même hors de la bande `step & 15`.
        let mut flag = false;
        for k1 in l - j1 + 1..l + j1 {
            if (k1 & 15) != (step as i32 & 15) && !flag {
                continue;
            }
            flag = false;
            let mut d0 = 0.0f64;
            let mut column_changed = false;
            for l1 in i1 - j1 - 1..i1 + j1 {
                // `MapItem.update` teste `k1 >= 0 && l1 >= -1 && k1 < 128 &&
                // l1 < 128` : la colonne `l1 = -1` est échantillonnée (elle
                // alimente `d0`/le damier) mais jamais écrite.
                if !(0..MAP_SIZE as i32).contains(&k1) || !(-1..MAP_SIZE as i32).contains(&l1) {
                    continue;
                }
                let i2 = (k1 - l).pow(2) + (l1 - i1).pow(2);
                let flag1 = i2 > (j1 - 2) * (j1 - 2);
                let j2 = (j / i + k1 - 64) * i;
                let k2 = (k / i + l1 - 64) * i;
                // `MapItem.update` appelle `checkBanners(level, x, z)` pour
                // chaque colonne de bloc échantillonnée (hors Nether, où le
                // motif est synthétique) tant que le chunk est chargé.
                if world.dimension != crate::world::gen::dimension::Dimension::Nether
                    && !self.banner_markers.is_empty()
                    && world
                        .get_chunk(
                            j2.div_euclid(CHUNK_SIZE_X as i32),
                            k2.div_euclid(CHUNK_SIZE_Z as i32),
                        )
                        .is_some()
                {
                    for dx in 0..i {
                        for dz in 0..i {
                            self.check_banners_at_world(world, j2 + dx, k2 + dz);
                        }
                    }
                }
                let Some((color, d1_cell, fluid_cells)) = sample_cell(world, j2, k2, i)
                else {
                    continue;
                };
                // `d1` Java est la moyenne des hauteurs de la cellule
                // (`sum(k3) / (i*i)`) ; `sample_cell` la fournit déjà.
                let d1 = d1_cell;
                let brightness = if color == 12 {
                    // `MapColor.WATER` : `l2` (nombre moyen de blocs de fluide
                    // traversés, dénominateur `i*i`) + damier.
                    let d2 = f64::from(fluid_cells) * 0.1
                        + f64::from((k1 + l1) & 1) * 0.2;
                    if d2 < 0.5 {
                        Brightness::High
                    } else if d2 > 0.9 {
                        Brightness::Low
                    } else {
                        Brightness::Normal
                    }
                } else {
                    let d3 = (d1 - d0) * 4.0 / f64::from(i + 4)
                        + (f64::from((k1 + l1) & 1) - 0.5) * 0.4;
                    if d3 > 0.6 {
                        Brightness::High
                    } else if d3 < -0.6 {
                        Brightness::Low
                    } else {
                        Brightness::Normal
                    }
                };
                d0 = d1;
                if l1 >= 0 && i2 < j1 * j1 && (!flag1 || (k1 + l1 & 1) != 0) {
                    let pixel_changed =
                        self.update_color(k1, l1, packed_id(color, brightness));
                    column_changed |= pixel_changed;
                    changed |= pixel_changed;
                }
            }
            flag |= column_changed;
        }
        changed
    }

    /// Sérialise au format Java `data/map_<id>.dat` (compound sans racine).
    pub fn to_nbt(&self) -> mc_anvil::nbt::Tag {
        use mc_anvil::nbt::Tag;
        let mut entries: Vec<(String, Tag)> = vec![
            (
                "dimension".to_string(),
                Tag::String(self.dimension.as_str().to_string()),
            ),
            ("xCenter".to_string(), Tag::Int(self.center_x)),
            ("zCenter".to_string(), Tag::Int(self.center_z)),
            ("scale".to_string(), Tag::Byte(self.scale as i8)),
            ("colors".to_string(), Tag::ByteArray(self.colors.clone())),
            (
                "trackingPosition".to_string(),
                Tag::Byte(i8::from(self.tracking_position)),
            ),
            (
                "unlimitedTracking".to_string(),
                Tag::Byte(i8::from(self.unlimited_tracking)),
            ),
            ("locked".to_string(), Tag::Byte(i8::from(self.locked))),
            (
                "banners".to_string(),
                Tag::List {
                    elem_type: 10,
                    items: self
                        .banner_markers
                        .values()
                        .map(MapBanner::to_nbt)
                        .collect(),
                },
            ),
            (
                "frames".to_string(),
                Tag::List {
                    elem_type: 10,
                    items: self.frame_markers.values().map(MapFrame::to_nbt).collect(),
                },
            ),
        ];
        entries.sort_by(|a, b| a.0.cmp(&b.0));
        Tag::Compound(entries)
    }

    /// `MapItemSavedData.load` (tolérant : champs absents → défauts Java).
    pub fn from_nbt(tag: &mc_anvil::nbt::Tag) -> Option<Self> {
        use mc_anvil::nbt::Tag;
        if !matches!(tag, Tag::Compound(_)) {
            return None;
        }
        let dimension = match tag.get("dimension") {
            Some(Tag::String(s)) => DimensionKey::parse(s).unwrap_or(DimensionKey::OVERWORLD),
            // Ancien format : `dimension` compound `{value: "..."}`.
            Some(Tag::Compound(_)) => tag
                .get("dimension")
                .and_then(|d| d.get("value"))
                .and_then(|v| v.as_str())
                .and_then(DimensionKey::parse)
                .unwrap_or(DimensionKey::OVERWORLD),
            _ => DimensionKey::OVERWORLD,
        };
        let center_x = tag_i32(tag.get("xCenter")).unwrap_or(0);
        let center_z = tag_i32(tag.get("zCenter")).unwrap_or(0);
        let scale = tag_i32(tag.get("scale"))
            .unwrap_or(0)
            .clamp(0, i32::from(MAX_SCALE)) as u8;
        let tracking_position = tag
            .get("trackingPosition")
            .and_then(tag_bool)
            .unwrap_or(true);
        let unlimited_tracking = tag
            .get("unlimitedTracking")
            .and_then(tag_bool)
            .unwrap_or(false);
        let locked = tag.get("locked").and_then(tag_bool).unwrap_or(false);
        let mut map = Self::new(
            center_x,
            center_z,
            scale,
            tracking_position,
            unlimited_tracking,
            locked,
            dimension,
        );
        if let Some(Tag::ByteArray(bytes)) = tag.get("colors") {
            if bytes.len() == MAP_PIXELS {
                map.colors.copy_from_slice(bytes);
            }
        }
        if let Some(Tag::List { items, .. }) = tag.get("banners") {
            for item in items {
                let Some(banner) = MapBanner::load(item) else {
                    continue;
                };
                let id = banner.id();
                let kind = banner.decoration_type();
                let name = banner.name.clone();
                let (x, z) = (f64::from(banner.pos[0]), f64::from(banner.pos[2]));
                map.banner_markers.insert(id.clone(), banner);
                map.add_decoration_named(kind, &id, x, z, 180.0, name);
            }
        }
        if let Some(Tag::List { items, .. }) = tag.get("frames") {
            for item in items {
                let Some(frame) = MapFrame::load(item) else {
                    continue;
                };
                map.frame_markers.insert(frame.id(), frame.clone());
                map.add_decoration(
                    MapDecorationType::Frame,
                    &format!("frame-{}", frame.entity_id),
                    f64::from(frame.pos[0]),
                    f64::from(frame.pos[2]),
                    f64::from(frame.rotation),
                );
            }
        }
        Some(map)
    }
}

fn tag_i32(tag: Option<&mc_anvil::nbt::Tag>) -> Option<i32> {
    match tag? {
        mc_anvil::nbt::Tag::Byte(v) => Some(i32::from(*v)),
        mc_anvil::nbt::Tag::Short(v) => Some(i32::from(*v)),
        mc_anvil::nbt::Tag::Int(v) => Some(*v),
        mc_anvil::nbt::Tag::Long(v) => Some(*v as i32),
        _ => None,
    }
}

fn tag_bool(tag: &mc_anvil::nbt::Tag) -> Option<bool> {
    match tag {
        mc_anvil::nbt::Tag::Byte(v) => Some(*v != 0),
        _ => None,
    }
}

// ─────────────────────────── Échantillonnage ────────────────────────────────

/// Cellule échantillonnée : couleur dominante (`MapColor.id`), accumulateur de
/// hauteur `d1` de `MapItem.update` et nombre de blocs de fluide `l2` (moyenné
/// plus tard par `i*i`).
///
/// Performance : la cellule `i×i` (i = 1, 2, 4, 8 ou 16, alignée sur `i` et
/// donc contenue dans un seul chunk) verrouille le chunk **une seule fois**
/// et réutilise la section haute + la base `bedrock`, au lieu de reprendre le
/// verrou, le scan des 24 sections et la résolution du registre par colonne
/// (comportement et résultat identiques à `sample_column` par bloc).
/// État par défaut de `minecraft:bedrock`, résolu une seule fois (l'ancien
/// chemin refaisait `id_by_name` + `default_state` à chaque cellule, soit 256
/// recherches de chaîne pour une cellule d'échelle 4).
fn bedrock_state() -> u16 {
    static BEDROCK: OnceLock<u16> = OnceLock::new();
    *BEDROCK.get_or_init(|| {
        crate::minecraft_data::id_by_name("bedrock")
            .map(crate::world::block::default_state)
            .unwrap_or(0)
    })
}

fn sample_cell(world: &World, base_x: i32, base_z: i32, i: i32) -> Option<(u8, f64, i32)> {
    // `dimensionType().hasCeiling()` (Nether) : `MapItem.update` n'échantillonne
    // pas le terrain mais un motif déterministe dirt/stone (`d1 = 100`).
    if world.dimension == crate::world::gen::dimension::Dimension::Nether {
        let mut i3 = base_x.wrapping_add(base_z.wrapping_mul(231871));
        i3 = i3
            .wrapping_mul(i3)
            .wrapping_mul(31287121)
            .wrapping_add(i3.wrapping_mul(11));
        let color = if (i3 >> 20) & 1 == 0 { 10 } else { 11 };
        return Some((color, 100.0, 0));
    }
    let chunk_x = base_x.div_euclid(CHUNK_SIZE_X as i32);
    let chunk_z = base_z.div_euclid(CHUNK_SIZE_Z as i32);
    let Some(chunk_arc) = world.get_chunk(chunk_x, chunk_z) else {
        return Some((0, 0.0, 0));
    };
    let Ok(chunk) = chunk_arc.lock() else {
        return Some((0, 0.0, 0));
    };
    let bedrock = bedrock_state();
    let top_section = top_non_empty_section(&chunk);
    // Multiset Java : ordre d'insertion conservé, tableau fixe 64 couleurs.
    let mut counts = [0u32; 64];
    let mut order = [0u8; 64];
    let mut order_len = 0usize;
    let mut d1 = 0.0f64;
    let mut fluid_cells = 0i32;
    let n = (i * i).max(1);
    for dx in 0..i {
        let lx = (base_x + dx).rem_euclid(CHUNK_SIZE_X as i32) as usize;
        for dz in 0..i {
            let lz = (base_z + dz).rem_euclid(CHUNK_SIZE_Z as i32) as usize;
            let (color, height, fluid) =
                sample_column_in_chunk(&chunk, world, lx, lz, top_section, bedrock);
            // Java : `d1 += (double)k3 / (double)(i * i)` **par bloc**.
            d1 += f64::from(height) / f64::from(i * i);
            fluid_cells += fluid;
            let c = usize::from(color.min(63));
            if counts[c] == 0 {
                order[order_len] = c as u8;
                order_len += 1;
            }
            counts[c] += 1;
        }
    }
    let mut best = (0u8, 0u32);
    for &c in &order[..order_len] {
        let count = counts[usize::from(c)];
        if count > best.1 {
            best = (c, count);
        }
    }
    // `l2 /= i * i` : division **entière** unique après la somme des cellules.
    Some((best.0, d1, fluid_cells / n))
}

/// Section non vide la plus haute d'un chunk (`Heightmap` borne supérieure),
/// calculée une fois par cellule plutôt qu'une fois par colonne.
fn top_non_empty_section(chunk: &crate::world::chunk::Chunk) -> Option<usize> {
    let sections = CHUNK_SIZE_Y / 16;
    (0..sections).rev().find(|&sy| !chunk.section_is_empty(sy))
}

/// État de fluide d'un bloc au sens `BlockState.getFluidState()` : eau/lave,
/// `waterlogged=true` (`SimpleWaterloggedBlock`) et plantes aquatiques dont le
/// `getFluidState` Vanilla renvoie une source d'eau sans propriété
/// `waterlogged`.
fn fluid_kind_at_slow(state: u16) -> Option<crate::world::fluid::FluidKind> {
    use crate::world::fluid::FluidKind;
    if let Some(kind) = crate::world::fluid::fluid_of_state_or_waterlogged(state) {
        return Some(kind);
    }
    match crate::minecraft_data::block_name(crate::world::block::block_of_state(state)) {
        "seagrass" | "tall_seagrass" | "kelp" | "kelp_plant" | "bubble_column" => {
            Some(FluidKind::Water)
        }
        _ => None,
    }
}

/// Table dense `état → fluide de carte` (0 aucun, 1 eau, 2 lave) : l'ancien
/// chemin refaisait `fluid_of_state_or_waterlogged` puis `block_name` à chaque
/// voxel de la colonne d'eau descendante.
static STATE_MAP_FLUID_TABLE: OnceLock<Box<[u8]>> = OnceLock::new();

#[inline]
fn fluid_kind_at(state: u16) -> Option<crate::world::fluid::FluidKind> {
    use crate::world::fluid::FluidKind;
    if crate::world::block::is_installed() {
        let table = STATE_MAP_FLUID_TABLE.get_or_init(|| {
            (0..crate::world::block::state_count())
                .map(|s| match fluid_kind_at_slow(s as u16) {
                    Some(FluidKind::Water) => 1,
                    Some(FluidKind::Lava) => 2,
                    None => 0,
                })
                .collect()
        });
        if let Some(&code) = table.get(state as usize) {
            return match code {
                1 => Some(FluidKind::Water),
                2 => Some(FluidKind::Lava),
                _ => None,
            };
        }
    }
    fluid_kind_at_slow(state)
}

/// `BlockState.isFaceSturdy(level, pos, Direction.UP)` (approximation exacte
/// sur la forme de collision) : la face supérieure de la forme couvre-t-elle
/// tout le carré 1×1 ? Vanilla teste la `getBlockSupportShape` (la forme de
/// collision) contre `SupportType.FULL`.
fn is_face_sturdy_up(state: u16) -> bool {
    let block = crate::world::block::block_of_state(state);
    let boxes = crate::minecraft_data::block_by_id(block)
        .and_then(|info| info.state_boxes(state))
        .or_else(|| crate::minecraft_data::collision_boxes(block));
    let Some(boxes) = boxes else {
        return false;
    };
    // Cas fréquent (une seule boîte) : calcul direct sans allocation ni tri.
    if boxes.len() == 1 {
        let b = boxes[0];
        if b[4] < 1.0 - 1e-5 {
            return false;
        }
        let x0 = b[0].max(0.0);
        let z0 = b[2].max(0.0);
        let x1 = b[3].min(1.0);
        let z1 = b[5].min(1.0);
        let area = (x1 - x0).max(0.0) * (z1 - z0).max(0.0);
        return area >= 1.0 - 1e-4;
    }
    // Rectangles de la face du haut (boîtes dont `y1 == 1`), dans [0,1]².
    let mut rects: Vec<(f32, f32, f32, f32)> = Vec::new();
    for b in boxes {
        if b[4] < 1.0 - 1e-5 {
            continue;
        }
        rects.push((
            b[0].max(0.0),
            b[2].max(0.0),
            b[3].min(1.0),
            b[5].min(1.0),
        ));
    }
    if rects.is_empty() {
        return false;
    }
    // Union des rectangles : couverture complète de [0,1]².
    let mut xs = vec![0.0f32, 1.0f32];
    let mut zs = vec![0.0f32, 1.0f32];
    for &(x0, z0, x1, z1) in &rects {
        xs.push(x0);
        xs.push(x1);
        zs.push(z0);
        zs.push(z1);
    }
    xs.sort_by(f32::total_cmp);
    zs.sort_by(f32::total_cmp);
    xs.dedup();
    zs.dedup();
    let mut area = 0.0f32;
    for wx in xs.windows(2) {
        for wz in zs.windows(2) {
            let cx = (wx[0] + wx[1]) * 0.5;
            let cz = (wz[0] + wz[1]) * 0.5;
            if rects
                .iter()
                .any(|&(x0, z0, x1, z1)| cx >= x0 && cx <= x1 && cz >= z0 && cz <= z1)
            {
                area += (wx[1] - wx[0]) * (wz[1] - wz[0]);
            }
        }
    }
    area >= 1.0 - 1e-4
}

/// Colonne échantillonnée (`MapItem.update`) : couleur finale du bloc, hauteur
/// Vanilla `k3` et compteur de fluide `l2`.
fn sample_column(world: &World, x: i32, z: i32) -> (u8, i32, i32) {
    let chunk_x = x.div_euclid(CHUNK_SIZE_X as i32);
    let chunk_z = z.div_euclid(CHUNK_SIZE_Z as i32);
    let lx = x.rem_euclid(CHUNK_SIZE_X as i32) as usize;
    let lz = z.rem_euclid(CHUNK_SIZE_Z as i32) as usize;
    let Some(chunk_arc) = world.get_chunk(chunk_x, chunk_z) else {
        return (0, 0, 0);
    };
    let Ok(chunk) = chunk_arc.lock() else {
        return (0, 0, 0);
    };
    let bedrock = bedrock_state();
    let top_section = top_non_empty_section(&chunk);
    sample_column_in_chunk(&chunk, world, lx, lz, top_section, bedrock)
}

/// `sample_column` sur un chunk **déjà verrouillé** (chemin chaud de
/// `sample_cell` : un seul verrou pour `i*i` colonnes).
fn sample_column_in_chunk(
    chunk: &crate::world::chunk::Chunk,
    world: &World,
    lx: usize,
    lz: usize,
    top_section: Option<usize>,
    bedrock: u16,
) -> (u8, i32, i32) {
    let min_y = world.dimension.min_y();
    // Le chunk est indexé en y **local** (0 = minBuildHeight).
    const MIN_LOCAL_Y: i32 = 0;

    let Some(top_section) = top_section else {
        // Colonne vide : `getHeight` = minY, `k3 = minY + 1`, bloc bedrock
        // (Vanilla ne saute **pas** les chunks vides : `LevelChunk.isEmpty()`
        // renvoie toujours `false`).
        return (map_color_of_state(bedrock), min_y + 1, 0);
    };

    // Descend jusqu'au premier bloc au `MapColor` non `NONE` (borné à minY),
    // en partant du haut de la section (les blocs d'air au-dessus sont sautés
    // par la condition `mapColor == NONE`).
    let mut y = ((top_section + 1) * 16 - 1) as i32;
    let mut highest_non_air: Option<i32> = None;
    let mut state;
    loop {
        state = chunk.get_state(lx, y as usize, lz);
        if state != 0 && highest_non_air.is_none() {
            highest_non_air = Some(y);
        }
        if map_color_of_state(state) != 0 || y <= MIN_LOCAL_Y {
            break;
        }
        y -= 1;
    }
    // `MapItem.update` : `k3 = heightmap + 1`, puis si `k3 <= minY + 1`
    // (colonne vide **ou** unique bloc non-air à minY, cas du bedrock) il
    // prend directement `Blocks.BEDROCK` avec `k3 = minY + 1`. Sinon, un
    // bloc non-air au `MapColor` `NONE` fait s'arrêter la descente à minY
    // (couleur `NONE`, hauteur minY).
    if highest_non_air.is_none() || highest_non_air == Some(MIN_LOCAL_Y) {
        return (map_color_of_state(bedrock), min_y + 1, 0);
    }

    let mut color = map_color_of_state(state);
    let mut fluid_count = 0i32;
    if y > MIN_LOCAL_Y {
        if let Some(kind) = fluid_kind_at(state) {
            // Boucle `l2` de Vanilla : elle lit le bloc **sous** la surface,
            // compte un bloc par lecture (y compris le premier bloc non fluide
            // qui arrête la descente) et s'arrête à minY. Un bloc waterloggé
            // compte donc comme du fluide.
            let mut l3 = y - 1;
            loop {
                let below = chunk.get_state(lx, l3 as usize, lz);
                fluid_count += 1;
                l3 -= 1;
                if !(l3 > MIN_LOCAL_Y && fluid_kind_at(below).is_some()) {
                    break;
                }
            }
            // `getCorrectStateForFluidBlock` : si le bloc n'a pas de face
            // supérieure pleine, on prend le bloc *legacy* du fluide (eau →
            // `MapColor.WATER`) ; sinon on garde la couleur du bloc hôte
            // (ex. dalle haute / feuilles waterloggées).
            if !is_face_sturdy_up(state) {
                color = map_color_of_state(crate::world::block::default_state(kind.block()));
            }
        }
    }

    (color, world.dimension.to_vanilla_y(y), fluid_count)
}

// ─────────────────────────── Registre ───────────────────────────────────────

/// Registre global des cartes (équivalent `DimensionDataStorage` + `MapIndex`).
#[derive(Debug, Default)]
pub struct MapRegistry {
    maps: BTreeMap<i32, MapItemSavedData>,
    next_id: i32,
}

impl MapRegistry {
    pub fn get(&self, id: i32) -> Option<&MapItemSavedData> {
        self.maps.get(&id)
    }

    pub fn get_mut(&mut self, id: i32) -> Option<&mut MapItemSavedData> {
        self.maps.get_mut(&id)
    }

    /// `ServerLevel.getFreeMapId` (`MapIndex.getFreeAuxValueForMap`).
    pub fn free_id(&mut self) -> i32 {
        let id = self.next_id.max(0);
        self.next_id = id.saturating_add(1);
        id
    }

    /// Enregistre une carte sous un id donné (remplace l'existante).
    pub fn insert(&mut self, id: i32, data: MapItemSavedData) {
        self.next_id = self.next_id.max(id.saturating_add(1));
        self.maps.insert(id, data);
    }

    /// Crée une carte fraîche (`MapItem.createAndStoreSavedData`).
    pub fn create_fresh(
        &mut self,
        x: f64,
        z: f64,
        scale: u8,
        tracking_position: bool,
        unlimited_tracking: bool,
        dimension: DimensionKey,
    ) -> i32 {
        let id = self.free_id();
        let data = MapItemSavedData::create_fresh(
            x,
            z,
            scale,
            tracking_position,
            unlimited_tracking,
            dimension,
        );
        self.maps.insert(id, data);
        id
    }

    /// `MapItem.scaleMap` : nouvelle carte zoomée sous un nouvel id.
    pub fn scale_map(&mut self, id: i32, delta: i32) -> Option<i32> {
        let scaled = self.maps.get(&id)?.scaled(delta);
        let new_id = self.free_id();
        self.maps.insert(new_id, scaled);
        Some(new_id)
    }

    /// `MapItem.lockMap` : nouvelle carte verrouillée sous un nouvel id.
    pub fn lock_map(&mut self, id: i32) -> Option<i32> {
        let locked = self.maps.get(&id)?.locked_copy();
        let new_id = self.free_id();
        self.maps.insert(new_id, locked);
        Some(new_id)
    }

    /// Nombre de cartes.
    pub fn len(&self) -> usize {
        self.maps.len()
    }

    pub fn is_empty(&self) -> bool {
        self.maps.is_empty()
    }

    pub fn clear(&mut self) {
        self.maps.clear();
        self.next_id = 0;
    }

    /// Charge `data/map_<id>.dat` + `data/idcounts.dat` d'un monde.
    pub fn load_dir(&mut self, world_dir: &Path) -> usize {
        use mc_anvil::nbt;
        let data_dir = world_dir.join("data");
        let mut loaded = 0;
        let Ok(entries) = std::fs::read_dir(&data_dir) else {
            return 0;
        };
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            let Some(rest) = name.strip_prefix("map_") else {
                continue;
            };
            let Some(id_text) = rest.strip_suffix(".dat") else {
                continue;
            };
            let Ok(id) = id_text.parse::<i32>() else {
                continue;
            };
            let Ok(bytes) = std::fs::read(entry.path()) else {
                continue;
            };
            let Ok(root) = nbt::read_gzip(&bytes) else {
                continue;
            };
            if let Some(data) = MapItemSavedData::from_nbt(&root.tag) {
                self.insert(id, data);
                loaded += 1;
            }
        }
        let idcounts = data_dir.join("idcounts.dat");
        if let Ok(bytes) = std::fs::read(idcounts) {
            if let Ok(root) = nbt::read_gzip(&bytes) {
                if let Some(value) = tag_i32(root.tag.get("map")) {
                    // `MapIndex` stocke le dernier id distribué.
                    self.next_id = self.next_id.max(value.saturating_add(1));
                }
            }
        }
        loaded
    }

    /// Écrit `data/map_<id>.dat` et `data/idcounts.dat` (format Java).
    ///
    /// Aucun fichier n'est créé si le registre est vide (comme Vanilla, qui
    /// n'écrit `idcounts.dat` qu'après la première carte).
    pub fn save_dir(&self, world_dir: &Path) -> std::io::Result<usize> {
        use mc_anvil::nbt;
        if self.maps.is_empty() {
            return Ok(0);
        }
        let data_dir = world_dir.join("data");
        std::fs::create_dir_all(&data_dir)?;
        let mut written = 0;
        for (&id, data) in &self.maps {
            let root = nbt::Root::new(data.to_nbt());
            let bytes = nbt::write_gzip(&root)
                .map_err(|e| std::io::Error::new(std::io::ErrorKind::Other, e))?;
            std::fs::write(data_dir.join(format!("map_{id}.dat")), bytes)?;
            written += 1;
        }
        let idcounts = nbt::Root::new(nbt::Tag::Compound(vec![(
            "map".to_string(),
            nbt::Tag::Int(self.next_id.saturating_sub(1)),
        )]));
        let bytes =
            nbt::write_gzip(&idcounts).map_err(|e| std::io::Error::new(std::io::ErrorKind::Other, e))?;
        std::fs::write(data_dir.join("idcounts.dat"), bytes)?;
        Ok(written)
    }
}

static REGISTRY: OnceLock<Mutex<MapRegistry>> = OnceLock::new();

fn registry() -> &'static Mutex<MapRegistry> {
    REGISTRY.get_or_init(|| Mutex::new(MapRegistry::default()))
}

/// Accès au registre global (verrou court).
pub fn with_registry<R>(f: impl FnOnce(&mut MapRegistry) -> R) -> R
where
    R: Default,
{
    match registry().lock() {
        Ok(mut guard) => f(&mut guard),
        Err(_) => R::default(),
    }
}

/// Clone des données d'une carte (rendu / table de cartographie).
pub fn map_data(id: i32) -> Option<MapItemSavedData> {
    with_registry(|r| r.get(id).cloned())
}

/// True si un id est déjà pris.
pub fn map_exists(id: i32) -> bool {
    with_registry(|r| r.get(id).is_some())
}

/// Crée une carte fraîche et retourne son id.
pub fn create_map(
    x: f64,
    z: f64,
    scale: u8,
    dimension: DimensionKey,
) -> i32 {
    with_registry(|r| r.create_fresh(x, z, scale, true, false, dimension))
}

/// Cible créée pour une carte au trésor de cartographe
/// (`MapItem.create` + `MapItem.renderBiomePreviewMap` +
/// `MapItemSavedData.addTargetDecoration`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TreasureMapTarget {
    pub map_id: i32,
    pub x: i32,
    pub z: i32,
}

/// `ChunkGenerator.findNearestMapStructure` pour les tags d'exploration
/// (`#minecraft:on_ocean_explorer_maps` → `monument`,
/// `#minecraft:on_woodland_explorer_maps` → `mansion`) : placements
/// `RandomSpread`, anneaux `k = 0..=100` chunks, `getPotentialStructureChunk`
/// puis validation par un `StructureStart` non vide (`getStructureGeneratingAt`)
/// et position `getLocatePos`.
fn find_nearest_explorer_structure(
    kind: crate::minecraft_data::TreasureMapKind,
    origin: (i32, i32, i32),
    seed: i64,
    dimension: crate::world::gen::dimension::Dimension,
) -> Option<(i32, i32, i32)> {
    let names: &[&str] = match kind {
        crate::minecraft_data::TreasureMapKind::OceanExplorer => {
            &["monument", "ocean_monument"]
        }
        crate::minecraft_data::TreasureMapKind::WoodlandExplorer => {
            &["mansion", "woodland_mansion"]
        }
    };
    find_nearest_mapped_structure(names, origin, seed, dimension)
}

/// Recherche générique d'une structure d'un tag de carte parmi `names`
/// (`findNearestMapStructure` : anneaux de `RandomSpread`, structure valide la
/// plus proche, `locate_pos`).
fn find_nearest_mapped_structure(
    names: &[&str],
    origin: (i32, i32, i32),
    seed: i64,
    dimension: crate::world::gen::dimension::Dimension,
) -> Option<(i32, i32, i32)> {
    find_nearest_mapped_structure_radius(names, origin, seed, dimension, 100)
}

/// Variante de [`find_nearest_mapped_structure`] avec rayon de recherche en
/// chunks configurable (`ChunkGenerator.findNearestMapStructure(..., radius,
/// ...)` : 100 pour les cartes au trésor, 50 pour le dauphin, 100 pour
/// l'œil de l'Ender).
pub(crate) fn find_nearest_mapped_structure_radius(
    names: &[&str],
    origin: (i32, i32, i32),
    seed: i64,
    dimension: crate::world::gen::dimension::Dimension,
    max_radius: i32,
) -> Option<(i32, i32, i32)> {
    crate::world::gen::with_world_gen_dim(seed, dimension, |gen| {
        let target_structures: Vec<usize> = names
            .iter()
            .filter_map(|name| gen.structures.by_short.get(*name).copied())
            .collect();
        if target_structures.is_empty() {
            return None;
        }
        let mut sets: Vec<usize> = Vec::new();
        for (set_index, set) in gen.structures.sets.iter().enumerate() {
            if set
                .entries
                .iter()
                .any(|(index, _)| target_structures.contains(index))
                && matches!(
                    set.placement,
                    crate::world::gen::structure::placement::StructurePlacement::RandomSpread { .. }
                )
            {
                sets.push(set_index);
            }
        }
        if sets.is_empty() {
            return None;
        }
        let seed = gen.structures.seed;
        let player_chunk = (origin.0.div_euclid(16), origin.2.div_euclid(16));
        let dist_sq = |a: (i32, i32, i32), b: (i32, i32, i32)| -> i64 {
            let dx = (a.0 - b.0) as i64;
            let dy = (a.1 - b.1) as i64;
            let dz = (a.2 - b.2) as i64;
            dx * dx + dy * dy + dz * dz
        };
        let mut best: Option<((i32, i32, i32), i64)> = None;
        for radius in 0..=max_radius.max(0) {
            let mut found_this_radius = false;
            for &set_index in &sets {
                let placement = &gen.structures.sets[set_index].placement;
                let crate::world::gen::structure::placement::StructurePlacement::RandomSpread {
                    spacing,
                    ..
                } = placement
                else {
                    continue;
                };
                let spacing = *spacing;
                'ring: for j in -radius..=radius {
                    let edge_j = j == -radius || j == radius;
                    for k in -radius..=radius {
                        if !(edge_j || k == -radius || k == radius) {
                            continue;
                        }
                        let chunk_x = player_chunk.0 + spacing * j;
                        let chunk_z = player_chunk.1 + spacing * k;
                        let (cx, cz) = placement.potential_chunk(seed, chunk_x, chunk_z);
                        let Some(start) = gen.structure_start_for_set(set_index, cx, cz) else {
                            continue;
                        };
                        if !target_structures.contains(&start.structure) || !start.is_valid() {
                            continue;
                        }
                        found_this_radius = true;
                        let pos = placement.locate_pos(cx, cz);
                        let d = dist_sq(pos, origin);
                        if best.map_or(true, |(_, best_d)| d < best_d) {
                            best = Some((pos, d));
                        }
                        break 'ring;
                    }
                }
            }
            if found_this_radius {
                return best.map(|(pos, _)| pos);
            }
        }
        best.map(|(pos, _)| pos)
    })
    .flatten()
}

/// `MapItem.renderBiomePreviewMap` : colore la carte en prévisualisation des
/// biomes du tag `#minecraft:water_on_map_outlines` (océans/rivières/marais en
/// orange, contours terre en brun).
fn render_biome_preview_map(
    data: &mut MapItemSavedData,
    gen: &crate::world::gen::chunk_gen::OverworldGenerator,
) {
    let scale = 1i32 << data.scale;
    let l = data.center_x / scale - 64;
    let i1 = data.center_z / scale - 64;
    let water_biomes = gen
        .structures
        .biome_tags
        .get("minecraft:water_on_map_outlines");
    let mut watery = [false; MAP_PIXELS];
    for j1 in 0..MAP_SIZE as i32 {
        for k1 in 0..MAP_SIZE as i32 {
            let biome = gen.biome_at((l + k1) * scale, 0, (i1 + j1) * scale);
            watery[(j1 * MAP_SIZE as i32 + k1) as usize] = water_biomes.contains(&biome);
        }
    }
    let is_watery = |x: i32, y: i32| -> bool {
        if !(0..MAP_SIZE as i32).contains(&x) || !(0..MAP_SIZE as i32).contains(&y) {
            return false;
        }
        watery[(y * MAP_SIZE as i32 + x) as usize]
    };
    for j2 in 1..(MAP_SIZE as i32 - 1) {
        for k2 in 1..(MAP_SIZE as i32 - 1) {
            let mut l2 = 0;
            for l1 in -1..=1 {
                for i2 in -1..=1 {
                    if (l1 != 0 || i2 != 0) && is_watery(j2 + l1, k2 + i2) {
                        l2 += 1;
                    }
                }
            }
            let mut brightness = Brightness::Lowest;
            let mut color: u8 = 0;
            if is_watery(j2, k2) {
                // `MapColor.COLOR_ORANGE` (id 15).
                color = 15;
                if l2 > 7 && k2 % 2 == 0 {
                    let angle = ((k2 as f32) + 0.0).sin() * 7.0;
                    let bucket = ((j2 as f32 + angle) as i32 / 8) % 5;
                    match bucket {
                        0 | 4 => brightness = Brightness::Low,
                        1 | 3 => brightness = Brightness::Normal,
                        2 => brightness = Brightness::High,
                        _ => {}
                    }
                } else if l2 > 7 {
                    color = 0;
                } else if l2 > 5 {
                    brightness = Brightness::Normal;
                } else if l2 > 3 {
                    brightness = Brightness::Low;
                } else if l2 > 1 {
                    brightness = Brightness::Low;
                }
            } else if l2 > 0 {
                // `MapColor.COLOR_BROWN` (id 26).
                color = 26;
                if l2 > 3 {
                    brightness = Brightness::Normal;
                } else {
                    brightness = Brightness::Lowest;
                }
            }
            if color != 0 {
                data.set_color(j2, k2, packed_id(color, brightness));
            }
        }
    }
}

/// `VillagerTrades.TreasureMapForEmeralds.getOffer` côté monde :
/// `findNearestMapStructure(destination, origin, 100, true)` puis
/// `MapItem.create(level, x, z, 2, true, true)`,
/// `renderBiomePreviewMap` et `MapItemSavedData.addTargetDecoration`
/// (`+`, type de destination). Retourne `None` si aucune structure n'existe.
pub fn create_treasure_map(
    kind: crate::minecraft_data::TreasureMapKind,
    origin: (i32, i32, i32),
    seed: i64,
    dimension: crate::world::gen::dimension::Dimension,
) -> Option<TreasureMapTarget> {
    let target = find_nearest_explorer_structure(kind, origin, seed, dimension)?;
    let dim_key = DimensionKey::from_builtin(dimension);
    let map_id = with_registry(|reg| {
        let id = reg.create_fresh(
            target.0 as f64,
            target.2 as f64,
            2,
            true,
            true,
            dim_key,
        );
        if let Some(data) = reg.get_mut(id) {
            crate::world::gen::with_world_gen_dim(seed, dimension, |gen| {
                render_biome_preview_map(data, gen);
            });
            data.add_decoration(
                kind.decoration(),
                "+",
                target.0 as f64,
                target.2 as f64,
                180.0,
            );
        }
        id
    });
    Some(TreasureMapTarget {
        map_id,
        x: target.0,
        z: target.2,
    })
}

/// `ExplorationMapFunction.run` : carte d'exploration vers la structure la
/// plus proche du tag `#minecraft:on_treasure_maps` (`buried_treasure`),
/// `MapItem.create(level, x, z, zoom, true, true)`, aperçu de biomes et
/// décoration `+` (`red_x` pour les cartes d'épave). Retourne l'id de carte
/// créée et la cible, ou `None` si aucune structure n'est trouvée.
pub fn create_exploration_map(
    decoration: MapDecorationType,
    zoom: u8,
    origin: (i32, i32, i32),
    seed: i64,
    dimension: crate::world::gen::dimension::Dimension,
) -> Option<TreasureMapTarget> {
    let target = find_nearest_mapped_structure(&["buried_treasure"], origin, seed, dimension)?;
    let dim_key = DimensionKey::from_builtin(dimension);
    let map_id = with_registry(|reg| {
        let id = reg.create_fresh(
            target.0 as f64,
            target.2 as f64,
            zoom,
            true,
            true,
            dim_key,
        );
        if let Some(data) = reg.get_mut(id) {
            crate::world::gen::with_world_gen_dim(seed, dimension, |gen| {
                render_biome_preview_map(data, gen);
            });
            data.add_decoration(
                decoration,
                "+",
                target.0 as f64,
                target.2 as f64,
                180.0,
            );
        }
        id
    });
    Some(TreasureMapTarget {
        map_id,
        x: target.0,
        z: target.2,
    })
}

/// Zoom (`map_scale_direction = 1`) : nouvel id.
pub fn zoom_map(id: i32) -> Option<i32> {
    with_registry(|r| r.scale_map(id, 1))
}

/// Verrou (`map_to_lock`) : nouvel id.
pub fn lock_map(id: i32) -> Option<i32> {
    with_registry(|r| r.lock_map(id))
}

/// `MapItem.update` sur une carte du registre.
pub fn tick_update(id: i32, world: &World, player_x: f64, player_z: f64) -> bool {
    with_registry(|r| {
        // Carte importée dont le `map_<id>.dat` n'a pas été lu : on démarre une
        // carte fraîche au joueur (aucune donnée inventée au-delà de Vanilla).
        if r.get(id).is_none() {
            let data = MapItemSavedData::create_fresh(
                player_x,
                player_z,
                0,
                true,
                false,
                world.dimension_key,
            );
            r.insert(id, data);
        }
        r.get_mut(id)
            .filter(|d| !d.locked)
            .map(|d| d.update(world, player_x, player_z))
            .unwrap_or(false)
    })
}

/// `MapItemSavedData.tickCarriedBy` sur une carte du registre.
pub fn tick_carried_by(
    id: i32,
    player_name: &str,
    x: f64,
    z: f64,
    y_rot: f64,
    dimension: DimensionKey,
) {
    with_registry(|r| {
        if let Some(d) = r.get_mut(id) {
            d.tick_carried_by(player_name, x, z, y_rot, dimension);
        }
    })
}

/// `MapItemSavedData.tickCarriedBy` pour une carte exposée dans un cadre.
pub fn tick_framed_by(
    id: i32,
    entity_id: i32,
    pos: [i32; 3],
    rotation_deg: i32,
    dimension: DimensionKey,
) {
    with_registry(|r| {
        if let Some(d) = r.get_mut(id) {
            d.tick_framed_by(entity_id, pos, rotation_deg, dimension);
        }
    })
}

/// `MapItemSavedData.removedFromFrame`.
pub fn removed_from_frame(id: i32, pos: [i32; 3], entity_id: i32) {
    with_registry(|r| {
        if let Some(d) = r.get_mut(id) {
            d.removed_from_frame(pos, entity_id);
        }
    })
}

/// `MapItemSavedData.toggleBanner` sur une carte du registre.
pub fn toggle_banner(id: i32, banner: MapBanner) -> bool {
    with_registry(|r| r.get_mut(id).map(|d| d.toggle_banner(banner)).unwrap_or(false))
}

/// `MapItemSavedData.checkBanners` sur une carte du registre.
pub fn check_banners_at(id: i32, x: i32, z: i32, current: Option<&MapBanner>) {
    with_registry(|r| {
        if let Some(d) = r.get_mut(id) {
            d.check_banners_at(x, z, current);
        }
    })
}

/// Nettoie le registre (changement de monde).
pub fn clear() {
    with_registry(|r| r.clear());
}

/// Charge `data/map_<id>.dat` + `data/idcounts.dat` du monde (lecture seule).
/// Retourne le nombre de cartes chargées ; un dossier absent vaut 0.
pub fn load_world_maps(world_dir: &Path) -> usize {
    with_registry(|r| r.load_dir(world_dir))
}

/// Écrit les cartes du registre dans `data/` du monde natif. Ne crée rien si
/// le registre est vide. Les mondes Java ne doivent pas appeler cette
/// fonction (lecture seule).
pub fn save_world_maps(world_dir: &Path) -> std::io::Result<usize> {
    match registry().lock() {
        Ok(guard) => guard.save_dir(world_dir),
        Err(_) => Ok(0),
    }
}

/// Compound NBT d'une pile `filled_map` portant `tag.map` (pour
/// `ItemFrame.item_raw`).
pub fn item_nbt_with_map_id(map_id: i32) -> mc_anvil::nbt::Tag {
    use mc_anvil::nbt::Tag;
    Tag::Compound(vec![(
        "tag".to_string(),
        Tag::Compound(vec![("map".to_string(), Tag::Int(map_id))]),
    )])
}

/// `MapItem.getMapId(ItemStack)` : lit `tag.map` (id `Int`).
pub fn map_id_from_nbt(tag: Option<&mc_anvil::nbt::Tag>) -> Option<i32> {
    let tag = tag?;
    // `ItemFrame.item_raw` est le compound `Item` : le NBT de pile est `tag`.
    let stack_tag = tag.get("tag").unwrap_or(tag);
    tag_i32(stack_tag.get("map"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn couleurs_mapcolor_exactes() {
        assert_eq!(MAP_COLOR_RGB[11], 0x707070, "STONE");
        assert_eq!(MAP_COLOR_RGB[12], 0x4040FF, "WATER");
        assert_eq!(MAP_COLOR_RGB[1], 0x7FB238, "GRASS");
        let normal = calculate_rgb_color(11, Brightness::Normal);
        // ARGB : alpha, bleu, vert, rouge (octet faible = rouge).
        // 0x70 * 220 / 255 = 0x60 (division entière, comme Java).
        assert_eq!(normal, 0xFF60_6060);
        let low = calculate_rgb_color(11, Brightness::Low);
        assert_eq!(low & 0xFF, (0x70u32 * 180 / 255) & 0xFF);
        assert_eq!(calculate_rgb_color(0, Brightness::Normal), 0);
    }

    #[test]
    fn packed_id_aller_retour() {
        let packed = packed_id(12, Brightness::High);
        assert_eq!(color_id_of_packed(packed), 12);
        assert_eq!(brightness_of_packed(packed), Brightness::High);
        assert_eq!(packed, 12 << 2 | 2);
        assert_eq!(color_from_packed_id(0), 0);
    }

    #[test]
    fn map_color_des_blocs_vanilla() {
        crate::minecraft_data::init();
        let stone = crate::world::block::default_state(
            crate::minecraft_data::id_by_name("stone").unwrap(),
        );
        assert_eq!(map_color_of_state(stone), 11, "stone → STONE");
        let water = crate::world::block::default_state(
            crate::minecraft_data::id_by_name("water").unwrap(),
        );
        assert_eq!(map_color_of_state(water), 12, "water → WATER");
        let grass = crate::world::block::default_state(
            crate::minecraft_data::id_by_name("grass_block").unwrap(),
        );
        assert_eq!(map_color_of_state(grass), 1, "grass_block → GRASS");
        // Journaux : axe Y = couleur du dessus, axe X/Z = écorce.
        let log = crate::world::block::default_state(
            crate::minecraft_data::id_by_name("oak_log").unwrap(),
        );
        assert_eq!(map_color_of_state(log), 13, "oak_log axe y → WOOD");
        let side = crate::world::block::state_with(
            crate::minecraft_data::id_by_name("oak_log").unwrap(),
            &[("axis", "x")],
        )
        .expect("état oak_log axis=x");
        assert_eq!(map_color_of_state(side), 34, "oak_log axe x → PODZOL");
    }

    #[test]
    fn zoom_et_verrou() {
        let mut map = MapItemSavedData::create_fresh(10.0, 10.0, 0, true, false, DimensionKey::OVERWORLD);
        map.set_color(3, 4, packed_id(11, Brightness::Normal));
        map.add_decoration(MapDecorationType::Player, "joueur", 10.0, 10.0, 90.0);
        let zoomed = map.scaled(1);
        assert_eq!(zoomed.scale, 1);
        assert_eq!(zoomed.colors, vec![0; MAP_PIXELS], "scaled = createFresh vide");
        let locked = map.locked_copy();
        assert!(locked.locked);
        assert_eq!(locked.get_packed_color(3, 4), map.get_packed_color(3, 4));
        assert_eq!(locked.decorations.len(), 1);
        assert_eq!(zoomed.scaled(9).scale, MAX_SCALE, "échelle bornée à 4");
    }

    #[test]
    fn centre_par_echelle_et_rayon() {
        // `createFresh` aligne le centre sur `128 * (1 << scale)`.
        let s0 = MapItemSavedData::create_fresh(0.0, 0.0, 0, true, false, DimensionKey::OVERWORLD);
        assert_eq!((s0.center_x, s0.center_z), (0, 0));
        let s1 = MapItemSavedData::create_fresh(0.0, 0.0, 1, true, false, DimensionKey::OVERWORLD);
        assert_eq!((s1.center_x, s1.center_z), (64, 64));
        let s2 = MapItemSavedData::create_fresh(0.0, 0.0, 2, true, false, DimensionKey::OVERWORLD);
        assert_eq!((s2.center_x, s2.center_z), (192, 192));
        // `MapItem.update` : le rayon d'exploration est `j1 = 128 / i`.
        assert_eq!(128 / (1 << s0.scale), 128);
        assert_eq!(128 / (1 << s1.scale), 64);
        assert_eq!(128 / (1 << s2.scale), 32);
    }

    #[test]
    fn nbt_aller_retour() {
        let mut map = MapItemSavedData::create_fresh(-1000.0, 2500.0, 2, true, true, DimensionKey::NETHER);
        map.set_color(0, 0, packed_id(4, Brightness::Lowest));
        map.set_color(127, 127, packed_id(12, Brightness::High));
        map.locked = true;
        let tag = map.to_nbt();
        let reloaded = MapItemSavedData::from_nbt(&tag).expect("relecture");
        assert_eq!(reloaded.center_x, map.center_x);
        assert_eq!(reloaded.center_z, map.center_z);
        assert_eq!(reloaded.scale, map.scale);
        assert_eq!(reloaded.dimension, DimensionKey::NETHER);
        assert!(reloaded.locked);
        assert!(reloaded.unlimited_tracking);
        assert_eq!(reloaded.colors, map.colors);
        let bytes = mc_anvil::nbt::write_gzip(&mc_anvil::nbt::Root::new(tag)).unwrap();
        let root = mc_anvil::nbt::read_gzip(&bytes).unwrap();
        let again = MapItemSavedData::from_nbt(&root.tag).unwrap();
        assert_eq!(again.colors, map.colors);
    }

    #[test]
    fn decoration_hors_carte_player() {
        let mut map = MapItemSavedData::create_fresh(0.0, 0.0, 0, true, false, DimensionKey::OVERWORLD);
        // Loin hors carte (> 63 blocs) mais < 320 → PLAYER_OFF_MAP.
        map.add_decoration(MapDecorationType::Player, "p", 100.0, 0.0, 0.0);
        let d = map.decorations.get("p").unwrap();
        assert_eq!(d.kind, MapDecorationType::PlayerOffMap);
        // Encore plus loin et `unlimitedTracking = false` → retirée.
        map.add_decoration(MapDecorationType::Player, "p", 100_000.0, 0.0, 0.0);
        assert!(!map.decorations.contains_key("p"));
    }

    #[test]
    fn registre_ids_et_serialisation() {
        let mut r = MapRegistry::default();
        let id0 = r.create_fresh(0.0, 0.0, 0, true, false, DimensionKey::OVERWORLD);
        let id1 = r.create_fresh(64.0, 64.0, 0, true, false, DimensionKey::OVERWORLD);
        assert_eq!((id0, id1), (0, 1));
        r.get_mut(id0).unwrap().set_color(1, 2, packed_id(3, Brightness::High));
        let zoom = r.scale_map(id0, 1).unwrap();
        assert_eq!(zoom, 2);
        let lock = r.lock_map(id0).unwrap();
        assert_eq!(lock, 3);
        assert!(r.get(lock).unwrap().locked);
        let dir = std::env::temp_dir().join(format!(
            "mc_map_test_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        r.save_dir(&dir).unwrap();
        let mut r2 = MapRegistry::default();
        assert_eq!(r2.load_dir(&dir), 4);
        assert_eq!(
            r2.get(id0).unwrap().get_packed_color(1, 2),
            r.get(id0).unwrap().get_packed_color(1, 2)
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Intégration persistance : une carte modifiée survit à `save_dir` +
    /// `load_dir` ; un monde sans carte ne crée aucun `data/`.
    #[test]
    fn sauvegarde_rechargement_carte_et_monde_sans_carte() {
        let base = std::env::temp_dir().join(format!(
            "mc_map_integration_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let with_map = base.join("with_map");
        let without_map = base.join("without_map");
        std::fs::create_dir_all(&with_map).unwrap();
        std::fs::create_dir_all(&without_map).unwrap();

        let mut registry = MapRegistry::default();
        let id = registry.create_fresh(
            -512.0,
            1024.0,
            2,
            true,
            false,
            DimensionKey::NETHER,
        );
        let map = registry.get_mut(id).unwrap();
        let a = packed_id(11, Brightness::Normal);
        let b = packed_id(12, Brightness::High);
        map.set_color(0, 0, a);
        map.set_color(64, 63, b);
        map.set_color(127, 127, packed_id(1, Brightness::Lowest));
        let expected = map.colors.clone();
        assert_eq!(registry.save_dir(&with_map).unwrap(), 1);
        assert!(with_map.join("data").join(format!("map_{id}.dat")).is_file());
        assert!(with_map.join("data/idcounts.dat").is_file());

        let mut reloaded = MapRegistry::default();
        assert_eq!(reloaded.load_dir(&with_map), 1);
        let map = reloaded.get(id).expect("carte rechargée");
        assert_eq!(map.colors, expected, "couleurs identiques après rechargement");
        assert_eq!(map.dimension, DimensionKey::NETHER);
        assert_eq!(map.scale, 2);
        assert_eq!(map.get_packed_color(0, 0), a);
        assert_eq!(map.get_packed_color(64, 63), b);

        // Non-régression : aucun dossier `data/` créé par un monde sans carte.
        let empty = MapRegistry::default();
        assert_eq!(empty.save_dir(&without_map).unwrap(), 0);
        assert!(!without_map.join("data").exists());
        assert_eq!(MapRegistry::default().load_dir(&without_map), 0);

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn map_id_depuis_nbt_de_pile_et_de_cadre() {
        let tag = item_nbt_with_map_id(42);
        assert_eq!(map_id_from_nbt(Some(&tag)), Some(42));
        // Forme « pile » directe (`tag.map`) et absence de `map`.
        let direct = mc_anvil::nbt::Tag::Compound(vec![(
            "map".to_string(),
            mc_anvil::nbt::Tag::Int(7),
        )]);
        assert_eq!(map_id_from_nbt(Some(&direct)), Some(7));
        let none = mc_anvil::nbt::Tag::Compound(vec![]);
        assert_eq!(map_id_from_nbt(Some(&none)), None);
        assert_eq!(map_id_from_nbt(None), None);
    }

    #[test]
    fn uv_des_icones_16_sprites() {
        // Joueur (icône 0) : coin supérieur gauche de la planche.
        assert_eq!(icon_uv(0), [0.0, 0.0, 1.0 / 16.0, 1.0 / 16.0]);
        // Cadre (1) : deuxième colonne, même ligne.
        assert_eq!(icon_uv(1), [1.0 / 16.0, 0.0, 2.0 / 16.0, 1.0 / 16.0]);
        // Icône 16 : première colonne de la deuxième ligne.
        assert_eq!(icon_uv(16), [0.0, 1.0 / 16.0, 1.0 / 16.0, 2.0 / 16.0]);
        // Dernière icône (26) : colonne 10, ligne 1.
        assert_eq!(icon_uv(26), [10.0 / 16.0, 1.0 / 16.0, 11.0 / 16.0, 2.0 / 16.0]);
        // `MapDecorationType.icon()` suit l'ordre de l'enum Vanilla.
        assert_eq!(MapDecorationType::Player.icon(), 0);
        assert_eq!(MapDecorationType::Frame.icon(), 1);
        assert_eq!(MapDecorationType::RedX.icon(), 26);
    }

    /// `MapDecoration.Type` 1.20.1 : `PLAYER`, `RED_MARKER` et `BLUE_MARKER`
    /// ne sont pas rendus sur un cadre ; `TARGET_X`/`TARGET_POINT` le sont.
    #[test]
    fn rendu_sur_cadre_selon_le_type_vanilla() {
        for kind in [
            MapDecorationType::Frame,
            MapDecorationType::TargetX,
            MapDecorationType::TargetPoint,
            MapDecorationType::Mansion,
            MapDecorationType::Monument,
            MapDecorationType::BannerWhite,
            MapDecorationType::BannerBlack,
            MapDecorationType::RedX,
        ] {
            assert!(kind.rendered_on_frame(), "{kind:?}");
        }
        for kind in [
            MapDecorationType::Player,
            MapDecorationType::RedMarker,
            MapDecorationType::BlueMarker,
            MapDecorationType::PlayerOffMap,
            MapDecorationType::PlayerOffLimits,
        ] {
            assert!(!kind.rendered_on_frame(), "{kind:?}");
        }
    }

    #[test]
    fn quad_icone_centre_et_rotation_0_a_15() {
        let mut dec = MapDecoration {
            kind: MapDecorationType::Player,
            x: 0,
            y: 0,
            rot: 0,
            name: None,
        };
        let (corners, uvs) = decoration_icon_quad(&dec);
        // Ancre (64,64), quad local ±4 après `S(4)` et `T(-0.125,0.125)` :
        // x ∈ [64 − 4·1.125, 64 + 4·0.875] = [59.5, 67.5].
        assert!((corners[0][0] - 59.5).abs() < 1e-4, "{:?}", corners[0]);
        assert!((corners[1][0] - 67.5).abs() < 1e-4);
        assert!((corners[0][1] - 68.5).abs() < 1e-4);
        assert!((corners[2][1] - 60.5).abs() < 1e-4);
        // UV du sprite joueur, ordre Java.
        assert_eq!(uvs[0], [0.0, 0.0]);
        assert_eq!(uvs[2], [1.0 / 16.0, 1.0 / 16.0]);
        // Toutes les rotations 0..15 tournent autour de l'ancre.
        for rot in 0..16i8 {
            dec.rot = rot;
            let (c, _) = decoration_icon_quad(&dec);
            let cx = c.iter().map(|p| p[0]).sum::<f32>() / 4.0;
            let cy = c.iter().map(|p| p[1]).sum::<f32>() / 4.0;
            // `translate(-0.125, 0.125)` décale le centre du quad de
            // (−0.5, +0.5) dans le repère **tourné** : le centre décrit donc
            // un cercle de rayon √0.5 autour de l'ancre (64,64).
            let angle = (rot as f32 * 22.5).to_radians();
            let (sin, cos) = angle.sin_cos();
            let ex = 64.0 + (-0.5) * cos - 0.5 * sin;
            let ey = 64.0 + (-0.5) * sin + 0.5 * cos;
            assert!((cx - ex).abs() < 1e-3, "rot {rot} cx {cx} ≠ {ex}");
            assert!((cy - ey).abs() < 1e-3, "rot {rot} cy {cy} ≠ {ey}");
            // Rotation de 180° : le coin 0 devient le symétrique du repos.
            if rot == 8 {
                assert!((c[0][0] - 68.5).abs() < 1e-3);
                assert!((c[0][1] - 59.5).abs() < 1e-3);
            }
        }
        // Déterminisme.
        let a = decoration_icon_quad(&dec);
        let b = decoration_icon_quad(&dec);
        assert_eq!(a, b);
    }

    #[test]
    fn marqueurs_cadre_et_banniere_nbt() {
        let mut map = MapItemSavedData::create_fresh(0.0, 0.0, 0, true, false, DimensionKey::OVERWORLD);
        map.tick_framed_by(77, [3, 64, -2], 90, DimensionKey::OVERWORLD);
        assert!(map.decorations.contains_key("frame-77"));
        assert_eq!(map.frame_markers.len(), 1);
        let d = map.decorations.get("frame-77").unwrap();
        assert_eq!(d.kind, MapDecorationType::Frame);
        assert_eq!((d.x, d.y), (6, -3), "2·3+0,5 → 6 ; 2·(−2)+0,5 → −3 (troncature)");
        assert!(map.decorations["frame-77"].kind.rendered_on_frame());

        let banner = MapBanner::new([1, 70, 1], "red", Some("{\"text\":\"Base\"}".into()));
        assert!(map.toggle_banner(banner.clone()));
        assert!(map.decorations.contains_key(&banner.id()));
        assert_eq!(map.decorations[&banner.id()].kind, MapDecorationType::BannerRed);
        // Second toggle identique → retrait.
        assert!(map.toggle_banner(banner.clone()));
        assert!(!map.decorations.contains_key(&banner.id()));
        // Remise puis sérialisation/relecture.
        assert!(map.toggle_banner(banner.clone()));
        assert!(map.toggle_banner(MapBanner::new([5, 70, 5], "blue", None)));

        let tag = map.to_nbt();
        let reloaded = MapItemSavedData::from_nbt(&tag).expect("relecture");
        assert_eq!(reloaded.banner_markers.len(), 2);
        assert_eq!(reloaded.frame_markers.len(), 1);
        assert_eq!(reloaded.decorations.len(), map.decorations.len());
        let b = reloaded.banner_markers.get(&banner.id()).unwrap();
        assert_eq!(b.color, "red");
        assert_eq!(b.name.as_deref(), Some("{\"text\":\"Base\"}"));

        // `removedFromFrame` retire décoration + marqueur.
        map.removed_from_frame([3, 64, -2], 77);
        assert!(!map.decorations.contains_key("frame-77"));
        assert!(map.frame_markers.is_empty());
    }

    #[test]
    fn tick_carried_by_creation_et_retrait() {
        let mut map = MapItemSavedData::create_fresh(0.0, 0.0, 0, true, false, DimensionKey::OVERWORLD);
        map.tick_carried_by("Steve", 0.0, 0.0, 0.0, DimensionKey::OVERWORLD);
        assert_eq!(map.decorations["Steve"].kind, MapDecorationType::Player);
        // Mauvais dimension → retirée (`trackingPosition` vrai).
        map.tick_carried_by("Steve", 0.0, 0.0, 0.0, DimensionKey::NETHER);
        assert!(!map.decorations.contains_key("Steve"));
        // Carte verrouillée : `tickCarriedBy` continue de déplacer la flèche
        // joueur (seul `update` des couleurs est bloqué, cf. `MapItem`).
        let mut locked = map.locked_copy();
        locked.tick_carried_by("Alex", 0.0, 0.0, 0.0, DimensionKey::OVERWORLD);
        assert_eq!(locked.decorations["Alex"].kind, MapDecorationType::Player);
    }

    /// Monde de test : chunk (0,0) généré, puis une colonne (0,·,0) écrite
    /// sans notification (les fluides ne doivent pas s'écouler pendant le
    /// test).
    fn colonne_test(states: &[(i32, u16)]) -> World {
        crate::minecraft_data::init();
        let mut world = World::new();
        world.get_or_create_chunk(0, 0);
        for &(y, state) in states {
            assert!(
                world.set_state_world_no_update(0, y, 0, state),
                "écriture colonne y={y}"
            );
        }
        world
    }

    fn etat(nom: &str, props: &[(&str, &str)]) -> u16 {
        let id = crate::minecraft_data::id_by_name(nom).expect(nom);
        crate::world::block::state_with(id, props)
            .unwrap_or_else(|| crate::world::block::default_state(id))
    }

    /// Bannière du monde → marqueur de carte (`MapBanner::fromWorld`),
    /// nom personnalisé conservé, `checkBanners` retire le marqueur quand la
    /// bannière change ou disparaît, et `MapItem.update` l'appelle bien sur
    /// la colonne échantillonnée.
    #[test]
    fn banniere_monde_marqueur_nom_et_controle_update() {
        crate::minecraft_data::init();
        let w: i32 = 128 * 900;
        let (bx, by, bz) = (w + 3, 70, w + 4);
        let mut world = World::new();
        world.get_or_create_chunk(bx.div_euclid(16), bz.div_euclid(16));
        let red_banner = crate::minecraft_data::id_by_name("red_banner").unwrap();
        world.set_state_world_no_update(
            bx,
            by,
            bz,
            crate::world::block::default_state(red_banner),
        );
        crate::world::block_entity::store(
            (bx, by, bz),
            crate::world::block_entity::BlockEntity::Banner(crate::world::block_entity::BannerState {
                base_color: 14,
                patterns: vec![crate::minecraft_data::BannerPatternInstance::new("cre", 14)],
                custom_name: Some("Guet".into()),
            }),
        );
        let marker = MapBanner::from_world(&world, [bx, by, bz]).expect("bannière lue");
        assert_eq!(marker.color, "red");
        assert_eq!(marker.name.as_deref(), Some("{\"text\":\"Guet\"}"));
        // Position non-bannière → `None`.
        assert_eq!(MapBanner::from_world(&world, [bx + 1, by, bz]), None);

        let mut map = MapItemSavedData::create_fresh(bx as f64, bz as f64, 0, true, false, DimensionKey::OVERWORLD);
        assert!(map.toggle_banner(marker.clone()));
        let deco = &map.decorations[&marker.id()];
        assert_eq!(deco.kind, MapDecorationType::BannerRed);
        assert_eq!(deco.name.as_deref(), Some("{\"text\":\"Guet\"}"));

        // La bannière change de nom : `checkBanners` retire le marqueur obsolète.
        crate::world::block_entity::store(
            (bx, by, bz),
            crate::world::block_entity::BlockEntity::Banner(crate::world::block_entity::BannerState {
                base_color: 14,
                patterns: vec![],
                custom_name: Some("Autre".into()),
            }),
        );
        map.check_banners_at_world(&world, bx, bz);
        assert!(!map.banner_markers.contains_key(&marker.id()));
        assert!(!map.decorations.contains_key(&marker.id()));

        // Réajout avec le nouvel état, puis démolition : `MapItem.update`
        // (bande `step & 15`) finit par appeler `checkBanners` et retire tout.
        let marker2 = MapBanner::from_world(&world, [bx, by, bz]).unwrap();
        assert!(map.toggle_banner(marker2.clone()));
        crate::world::block_entity::take((bx, by, bz));
        let mut removed = false;
        for _ in 0..16 {
            map.update(&world, w as f64, w as f64);
            if !map.banner_markers.contains_key(&marker2.id()) {
                removed = true;
                break;
            }
        }
        assert!(removed, "update doit contrôler les bannières de la colonne");
        assert!(!map.decorations.contains_key(&marker2.id()));
    }

    /// `MapItem.update` / `getCorrectStateForFluidBlock` : un bloc
    /// `waterlogged=true` non plein en haut prend la couleur de l'eau
    /// (`MapColor.WATER`) et alimente le compteur de fluide `l2`.
    #[test]
    fn eau_waterloggee_couleur_et_compteur() {
        crate::minecraft_data::init();
        let stone = crate::world::block::default_state(
            crate::minecraft_data::id_by_name("stone").unwrap(),
        );
        // Dalle basse waterloggée : pas de face supérieure pleine → eau.
        let slab_bottom = etat("oak_slab", &[("type", "bottom"), ("waterlogged", "true")]);
        let world = colonne_test(&[(300, stone), (301, slab_bottom)]);
        let (color, height, fluid) = sample_column(&world, 0, 0);
        assert_eq!(color, 12, "dalle basse waterloggée → WATER");
        assert_eq!(height, world.dimension.to_vanilla_y(301), "hauteur k3");
        assert_eq!(fluid, 1, "l2 compte le premier bloc sous la surface");

        // Dalle haute waterloggée : face du dessus pleine → couleur de la
        // dalle (Vanilla garde le bloc hôte), mais le fluide est bien présent.
        let slab_top = etat("oak_slab", &[("type", "top"), ("waterlogged", "true")]);
        let world = colonne_test(&[(300, stone), (301, slab_top)]);
        let (color, height, fluid) = sample_column(&world, 0, 0);
        assert_eq!(color, 13, "dalle haute waterloggée → couleur du bois");
        assert_eq!(height, world.dimension.to_vanilla_y(301));
        assert_eq!(fluid, 1, "l2 est incrémenté même si la couleur reste celle du bloc");
    }

    /// `l2` Vanilla : blocs d'eau **et** blocs waterloggés sous la surface,
    /// arrêt sur le premier bloc non fluide (compté une fois).
    #[test]
    fn profondeur_fluide_waterloggee_et_lave() {
        crate::minecraft_data::init();
        let stone = crate::world::block::default_state(
            crate::minecraft_data::id_by_name("stone").unwrap(),
        );
        let water = etat("water", &[]);
        // 3 sources d'eau au-dessus de la pierre → l2 = 3.
        let world = colonne_test(&[(297, stone), (298, water), (299, water), (300, water)]);
        let (color, height, fluid) = sample_column(&world, 0, 0);
        assert_eq!((color, height, fluid), (12, world.dimension.to_vanilla_y(300), 3));

        // Eau + dalle waterloggée + pierre → les deux blocs fluides comptent.
        let slab = etat("oak_slab", &[("type", "bottom"), ("waterlogged", "true")]);
        let world = colonne_test(&[(298, stone), (299, slab), (300, water)]);
        let (color, height, fluid) = sample_column(&world, 0, 0);
        assert_eq!(color, 12);
        assert_eq!(height, world.dimension.to_vanilla_y(300));
        assert_eq!(fluid, 2, "eau + bloc waterloggé sous la surface");

        // Lave : couleur LAVA (4) et même compteur.
        let lava = etat("lava", &[]);
        let world = colonne_test(&[(298, stone), (299, lava), (300, lava)]);
        let (color, height, fluid) = sample_column(&world, 0, 0);
        assert_eq!((color, height, fluid), (4, world.dimension.to_vanilla_y(300), 2));

        // Glace : solide, pas un fluide → couleur ICE (5), l2 = 0.
        let ice = etat("ice", &[]);
        let world = colonne_test(&[(299, stone), (300, ice)]);
        assert_eq!(
            sample_column(&world, 0, 0),
            (5, world.dimension.to_vanilla_y(300), 0)
        );
    }

    /// `d1` est la moyenne des hauteurs `sum(k3) / (i*i)` ; elle ne doit plus
    /// être redivisée par `i*i`.
    #[test]
    fn hauteur_moyenne_pour_la_luminosite() {
        crate::minecraft_data::init();
        let stone = crate::world::block::default_state(
            crate::minecraft_data::id_by_name("stone").unwrap(),
        );
        let mut world = colonne_test(&[(300, stone)]);
        let expected = world.dimension.to_vanilla_y(300) as f64;
        let (color, d1, fluid) = sample_cell(&world, 0, 0, 1).expect("cellule");
        assert_eq!(color, 11);
        assert!((d1 - expected).abs() < 1e-9, "d1 = {d1} ≠ {expected}");
        assert_eq!(fluid, 0);
        // Échelle 2 : 4 colonnes identiques → même moyenne, l2 = 0.
        for (x, z) in [(1, 0), (0, 1), (1, 1)] {
            assert!(world.set_state_world_no_update(x, 300, z, stone));
        }
        let (color, d1, fluid) = sample_cell(&world, 0, 0, 2).expect("cellule");
        assert_eq!(color, 11);
        assert!((d1 - expected).abs() < 1e-9, "d1 = {d1} ≠ {expected}");
        assert_eq!(fluid, 0);
    }

    /// Chunk présent mais entièrement vide : Vanilla ne le saute pas
    /// (`LevelChunk.isEmpty()` vaut toujours `false`) ; la colonne renvoie le
    /// bedrock de secours à `minY + 1`.
    #[test]
    fn chunk_vide_bedrock_et_non_saute() {
        crate::minecraft_data::init();
        let mut world = World::new();
        world.chunks.insert(
            (0, 0),
            std::sync::Arc::new(std::sync::Mutex::new(crate::world::chunk::Chunk::new(0, 0))),
        );
        let bedrock = crate::world::block::default_state(
            crate::minecraft_data::id_by_name("bedrock").unwrap(),
        );
        let min_y = crate::world::gen::dimension::Dimension::Overworld.min_y();
        let expected = (map_color_of_state(bedrock), min_y + 1, 0);
        assert_eq!(sample_column(&world, 0, 0), expected);
        assert_eq!(expected.1, -63, "minY + 1");
    }

    /// `locked()` copie bannières/décorations mais **pas** `frameMarkers` ;
    /// `MapFrame.getId()` est la clé de position (`frame-x,y,z`).
    #[test]
    fn verrou_et_cles_de_cadre() {
        let mut map =
            MapItemSavedData::create_fresh(0.0, 0.0, 0, true, false, DimensionKey::OVERWORLD);
        map.tick_framed_by(77, [3, 64, -2], 90, DimensionKey::OVERWORLD);
        let key = MapFrame::frame_id([3, 64, -2]);
        assert_eq!(key, "frame-3,64,-2");
        assert!(map.frame_markers.contains_key(&key));
        let banner = MapBanner::new([1, 70, 1], "red", None);
        assert!(map.toggle_banner(banner.clone()));

        let locked = map.locked_copy();
        assert!(locked.locked);
        assert_eq!(locked.banner_markers.len(), 1);
        assert!(locked.frame_markers.is_empty(), "frames non copiés par locked()");
        assert!(locked.decorations.contains_key("frame-77"), "décoration copiée");
        assert!(locked.decorations.contains_key(&banner.id()));

        // NBT : `frames` est rechargé avec la même clé de position (pas l'id
        // d'entité), sans doublon.
        let reloaded = MapItemSavedData::from_nbt(&map.to_nbt()).expect("relecture");
        assert_eq!(reloaded.frame_markers.len(), 1);
        assert!(reloaded.frame_markers.contains_key(&key));
        assert!(reloaded.decorations.contains_key("frame-77"));

        // Cadres : `trackingPosition` seul compte, la dimension n'est pas
        // comparée (contrairement aux décorations joueur).
        let mut nether =
            MapItemSavedData::create_fresh(0.0, 0.0, 0, true, false, DimensionKey::OVERWORLD);
        nether.tick_framed_by(5, [0, 64, 0], 0, DimensionKey::NETHER);
        assert!(nether.decorations.contains_key("frame-5"));
        let mut not_tracking =
            MapItemSavedData::create_fresh(0.0, 0.0, 0, false, false, DimensionKey::OVERWORLD);
        not_tracking.tick_framed_by(5, [0, 64, 0], 0, DimensionKey::OVERWORLD);
        assert!(!not_tracking.decorations.contains_key("frame-5"));
        assert!(not_tracking.frame_markers.is_empty());
    }

    /// `toggleBanner` : `isTrackedCountOverLimit(256)` bloque la 257ᵉ
    /// décoration suivie.
    #[test]
    fn limite_de_decorations_suivies() {
        let mut map =
            MapItemSavedData::create_fresh(0.0, 0.0, 0, false, false, DimensionKey::OVERWORLD);
        for i in 0..TRACKED_DECORATION_LIMIT {
            let x = (i % 16) as i32 * 2 - 16;
            let z = (i / 16) as i32 * 2 - 16;
            assert!(
                map.toggle_banner(MapBanner::new([x, 64, z], "white", None)),
                "bannière {i}"
            );
        }
        assert_eq!(map.tracked_decoration_count, TRACKED_DECORATION_LIMIT);
        assert!(map.is_tracked_count_over_limit(TRACKED_DECORATION_LIMIT));
        assert!(
            !map.toggle_banner(MapBanner::new([60, 64, 60], "white", None)),
            "au-delà de 256 → refus"
        );
        assert_eq!(map.decorations.len(), TRACKED_DECORATION_LIMIT);
    }

    #[test]
    fn mise_a_jour_deterministe_sur_monde() {
        crate::minecraft_data::init();
        let mut world = World::new();
        let mut map = MapItemSavedData::create_fresh(8.0, 8.0, 0, true, false, DimensionKey::OVERWORLD);
        // Une passe de 16 ticks met à jour toutes les bandes de colonnes.
        let mut checksum = 0u64;
        for _ in 0..16 {
            map.update(&world, 8.0, 8.0);
            checksum = map.colors.iter().fold(checksum, |acc, &c| {
                acc.wrapping_mul(31).wrapping_add(u64::from(c))
            });
        }
        assert!(map.colors.iter().any(|&c| c != 0), "au moins un pixel échantillonné");
        // Déterminisme : même monde, même séquence → mêmes couleurs.
        let mut map2 = MapItemSavedData::create_fresh(8.0, 8.0, 0, true, false, DimensionKey::OVERWORLD);
        for _ in 0..16 {
            map2.update(&world, 8.0, 8.0);
        }
        assert_eq!(map.colors, map2.colors);
        let _ = world;
    }

    /// Carte au trésor de cartographe : `findNearestMapStructure` pour les
    /// tags d'exploration, `MapItem.create(level, x, z, 2, true, true)`,
    /// `renderBiomePreviewMap` et décoration `+` (monument / manoir).
    #[test]
    fn carte_au_tresor_trouve_structure_et_cree_donnees() {
        use crate::minecraft_data::TreasureMapKind;
        use crate::world::gen::dimension::Dimension;
        let origin = (8, 64, 8);
        let ocean = find_nearest_explorer_structure(
            TreasureMapKind::OceanExplorer,
            origin,
            42,
            Dimension::Overworld,
        )
        .expect("monument de la graine 42");
        let mansion = find_nearest_explorer_structure(
            TreasureMapKind::WoodlandExplorer,
            origin,
            42,
            Dimension::Overworld,
        )
        .expect("manoir de la graine 42");
        assert_ne!(ocean.0, mansion.0);
        assert!(
            ocean.0 % 16 == 0 && ocean.2 % 16 == 0,
            "getLocatePos d'un random_spread aligné sur 16 : {ocean:?}"
        );
        // Le Nether n'a pas de monument/manoir.
        assert!(find_nearest_explorer_structure(
            TreasureMapKind::OceanExplorer,
            origin,
            42,
            Dimension::Nether,
        )
        .is_none());

        let target = create_treasure_map(
            TreasureMapKind::OceanExplorer,
            origin,
            42,
            Dimension::Overworld,
        )
        .expect("carte monument");
        assert_eq!((target.x, target.z), (ocean.0, ocean.2));
        let data = map_data(target.map_id).expect("MapItemSavedData enregistrée");
        assert_eq!(data.scale, 2);
        assert!(data.tracking_position);
        assert!(data.unlimited_tracking);
        assert_eq!(data.dimension, DimensionKey::OVERWORLD);
        // `createFresh` centre sur la grille 128 × (1 << 2) = 512.
        let grid = 128 * 4;
        assert_eq!((data.center_x + 64).rem_euclid(grid), grid / 2);
        assert_eq!((data.center_z + 64).rem_euclid(grid), grid / 2);
        let decoration = data.decorations.get("+").expect("décoration cible +");
        assert_eq!(decoration.kind, MapDecorationType::Monument);
        // Le rendu biome (`water_on_map_outlines`) remplit des pixels.
        assert!(
            data.colors.iter().any(|&c| c != 0),
            "renderBiomePreviewMap doit colorer la prévisualisation"
        );
    }
    /// Carte d'exploration (`ExplorationMapFunction`) : trouve le trésor
    /// enterré le plus proche, crée la carte au zoom demandé avec la
    /// décoration `red_x` (`+`) et l'aperçu de biomes.
    #[test]
    fn carte_d_exploration_trouve_un_tresor_enterre() {
        use crate::world::gen::dimension::Dimension;
        crate::minecraft_data::init();
        let target = create_exploration_map(
            MapDecorationType::RedX,
            1,
            (8, 64, 8),
            42,
            Dimension::Overworld,
        )
        .expect("trésor enterré de la graine 42");
        let data = map_data(target.map_id).expect("MapItemSavedData");
        assert_eq!(data.scale, 1);
        assert!(data.tracking_position && data.unlimited_tracking);
        let decoration = data.decorations.get("+").expect("décoration +");
        assert_eq!(decoration.kind, MapDecorationType::RedX);
        assert!(data.colors.iter().any(|&c| c != 0), "aperçu de biomes");
        assert_eq!(MapDecorationType::by_name("red_x"), Some(MapDecorationType::RedX));
    }

    /// **Bench (ignoré)** : échantillonnage d'une carte à l'échelle 4 (cellule
    /// 16×16 = 256 colonnes) sur un chunk de terrain réel : ancien chemin
    /// (un verrou + scan 24 sections par colonne via `sample_column`) contre
    /// `sample_cell` (un verrou par cellule). Lancer avec
    /// `cargo test --bin minecraft_rs --profile test bench_carte_echantillonnage_16x16 -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn bench_carte_echantillonnage_16x16() {
        crate::minecraft_data::init();
        let mut world = World::with_seed(42);
        world.get_or_create_chunk(0, 0);
        let iters = 200u32;
        let t0 = std::time::Instant::now();
        let mut sum_old = 0u64;
        for _ in 0..iters {
            for dz in 0..16 {
                for dx in 0..16 {
                    let (c, h, f) = sample_column(&world, dx, dz);
                    sum_old += u64::from(c) + h as u64 + f as u64;
                }
            }
        }
        let old = t0.elapsed();
        let t1 = std::time::Instant::now();
        let mut sum_new = 0u64;
        for _ in 0..iters {
            let (c, d1, f) = sample_cell(&world, 0, 0, 16).expect("cellule");
            sum_new += u64::from(c) + d1 as u64 + f as u64;
        }
        let new = t1.elapsed();
        // Même résultat (la moyenne `d1` de l'ancien chemin = 256 × `d1/256`).
        let mut old_avg = 0.0f64;
        for dz in 0..16 {
            for dx in 0..16 {
                old_avg += f64::from(sample_column(&world, dx, dz).1) / 256.0;
            }
        }
        let (_, d1, _) = sample_cell(&world, 0, 0, 16).unwrap();
        assert!((old_avg - d1).abs() < 1e-9, "hauteurs moyennes identiques");
        assert!(sum_old > 0 && sum_new > 0);
        println!(
            "carte 16×16 : ancien {old:?} ({:.3} ms/cellule), cellule {new:?} ({:.3} ms/cellule), gain ×{:.1}",
            old.as_secs_f64() * 1000.0 / iters as f64,
            new.as_secs_f64() * 1000.0 / iters as f64,
            old.as_secs_f64() / new.as_secs_f64().max(1e-9)
        );
    }

    /// Équivalence exacte ancien/nouveau échantillonnage : `sample_cell` sur
    /// un chunk réel donne les mêmes couleurs, hauteurs et fluides que
    /// `sample_column` colonne par colonne (cellules 1, 2, 4 et 16).
    #[test]
    fn sample_cell_equivaut_aux_colonnes_element_par_element() {
        crate::minecraft_data::init();
        crate::world::block::environment::set_raining(false);
        let mut world = World::with_seed(42);
        world.get_or_create_chunk(0, 0);
        // Ajoute de l'eau et une dalle waterloggée en surface pour couvrir
        // fluides/waterloggés dans l'échantillonnage.
        let water = crate::world::block::default_state(
            crate::minecraft_data::id_by_name("water").unwrap(),
        );
        let slab = crate::world::block::state_with(
            crate::minecraft_data::id_by_name("oak_slab").unwrap(),
            &[("type", "bottom"), ("waterlogged", "true")],
        )
        .unwrap();
        world.set_state_world_no_update(3, 75, 4, water);
        world.set_state_world_no_update(7, 75, 8, slab);
        for i in [1i32, 2, 4, 8] {
            let (color, d1, fluid) = sample_cell(&world, 0, 0, i).unwrap();
            let mut counts = [0u32; 64];
            let mut order = Vec::new();
            let mut avg = 0.0f64;
            let mut fluids = 0i32;
            for dz in 0..i {
                for dx in 0..i {
                    let (c, h, f) = sample_column(&world, dx, dz);
                    avg += f64::from(h) / f64::from(i * i);
                    fluids += f;
                    if counts[c as usize] == 0 {
                        order.push(c as usize);
                    }
                    counts[c as usize] += 1;
                }
            }
            let mut best = (0u8, 0u32);
            for c in order {
                if counts[c] > best.1 {
                    best = (c as u8, counts[c]);
                }
            }
            assert_eq!(color, best.0, "couleur i={i}");
            assert!((d1 - avg).abs() < 1e-9, "d1 i={i}: {d1} vs {avg}");
            assert_eq!(fluid, fluids / (i * i), "fluides i={i}");
        }
    }


    /// Les tables denses `état → couleur` et `état → fluide` doivent donner
    /// exactement le même résultat que le calcul direct sur tout le registre.
    #[test]
    fn tables_denses_carte_egales_au_calcul_direct() {
        crate::minecraft_data::init();
        for id in 0..crate::world::block::state_count() {
            let state = id as u16;
            assert_eq!(
                map_color_of_state(state),
                map_color_of_state_slow(state),
                "couleur état {state}"
            );
            assert_eq!(
                fluid_kind_at(state),
                fluid_kind_at_slow(state),
                "fluide état {state}"
            );
        }
    }

    /// **Mesure reproductible** (`#[ignore]`) : résolution couleur + fluide
    /// d'un état de bloc (chemins d'échantillonnage de carte) : ancien calcul
    /// direct `block_of_state` + `property`/`block_name` contre tables denses.
    /// `cargo test --bin minecraft_rs --profile test bench_carte_tables_etat -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn bench_carte_tables_etat() {
        crate::minecraft_data::init();
        let names = [
            "air", "stone", "grass_block", "water", "lava", "sand", "gravel",
            "oak_log", "oak_leaves", "oak_slab", "oak_stairs", "glass", "ice",
            "kelp", "seagrass", "bubble_column", "waterlogged", "oak_planks",
            "dirt", "bedrock",
        ];
        let mut states: Vec<u16> = Vec::new();
        for name in names {
            if let Some(id) = crate::minecraft_data::id_by_name(name) {
                let base = crate::world::block::default_state(id);
                states.push(base);
                let n = crate::world::block::state_count();
                // Quelques variantes d'état autour du bloc (lits, journaux…).
                for s in base.saturating_add(1)..base.saturating_add(4) {
                    if (s as usize) < n {
                        states.push(s);
                    }
                }
            }
        }
        let n = 400_000usize;
        let old = || -> usize {
            let mut acc = 0usize;
            for i in 0..n {
                let s = states[i % states.len()];
                acc = acc.wrapping_add(map_color_of_state_slow(s) as usize);
                acc = acc.wrapping_add(fluid_kind_at_slow(s).map_or(0, |_| 1));
            }
            std::hint::black_box(acc)
        };
        let new = || -> usize {
            let mut acc = 0usize;
            for i in 0..n {
                let s = states[i % states.len()];
                acc = acc.wrapping_add(map_color_of_state(s) as usize);
                acc = acc.wrapping_add(fluid_kind_at(s).map_or(0, |_| 1));
            }
            std::hint::black_box(acc)
        };
        let _ = (old(), new());
        let mut best_old = f64::MAX;
        let mut best_new = f64::MAX;
        for _ in 0..5 {
            let t = std::time::Instant::now();
            let a = old();
            best_old = best_old.min(t.elapsed().as_secs_f64() * 1000.0);
            let t = std::time::Instant::now();
            let b = new();
            best_new = best_new.min(t.elapsed().as_secs_f64() * 1000.0);
            std::hint::black_box((a, b));
        }
        println!(
            "[CARTE-TABLES] {n} états : direct {best_old:.3} ms → tables denses {best_new:.3} ms (×{:.1})",
            best_old / best_new.max(1e-9)
        );
        assert!(best_new < best_old);
    }
}

// ─────────────── Table bloc → couleur (extraite de Blocks.java) ─────────────
//
// `(nom de bloc Prismarine, MapColor.id de l'axe Y, MapColor.id latéral)`.
// Généré depuis `mcp_reborn/.../Blocks.java` (propriétés `mapColor(...)`,
// `Properties.copy`, `log(a, b)`, `bed`, `stainedGlass`, `candle`…).
// Le fichier inclus contient les 1 003 blocs.
include!("map_colors_data.rs");
