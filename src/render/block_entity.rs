// render/block_entity.rs - Block entities dynamiques (coffres, panneaux,
// bannières, beacon, conduit, table d'enchantement, cloche, shulker, feu de
// camp, spawner, portail/passerelle de l'End).
//
// Contrairement aux entités articulées (`render/entity/**`), les block entities
// sont des **quads/boîtes texturés** directement dans la texture d'atlas
// dynamique (`DynamicTextureAtlas`) : une seule passe, un seul bind group
// (atlas + UBO caméra/brouillard partagé avec les chunks) et un seul vertex /
// index buffer réutilisé.
//
// Sous-ensemble documenté (aucune dépendance à `src/app/**` ni `src/world/**`) :
//   - coffres : caisse + couvercle animé (`lid_open` 0..1, easing Vanilla
//     `1-(1-o)³`), variantes normal / trapped / ender, **simple et double**
//     (`ChestSide::Left/Right`) ;
//   - panneaux : debout (poteau + planche) ou mural (planche seule), texte
//     rendu en glyphes de la police bitmap Vanilla (`font/ascii.png`,
//     `accented.png`, `nonlatin_european.png`) : `SignRenderer.renderSignText`
//     exact (centrage `font.width / 2`, `translateSignText`, `scale(f,-f,f)`,
//     coupure `font.split` sur la première ligne, teinte `couleur × 0.4` hors
//     glow, plein jour + contour 8× `drawInBatch8xOutline` en glow) ;
//   - bannières : mât + barre + tissu 20×40×1, oscillation Vanilla, une passe
//     par motif (texture de motif Vanilla), debout ou murale ;
//   - lits : tête/pied + pieds, texture par couleur (`entity/bed/*`) ;
//   - crânes/têtes : humanoïde 8³, piglin et dragon (modèles Vanilla), debout
//     ou muraux ; `animation` = `SkullBlockEntity.getAnimation(partialTick)`
//     pilote la mâchoire du dragon et les oreilles du piglin (skin de tête de
//     joueur par défaut Steve, cf. `world/block_entity/skull.rs`) ;
//   - beacon : faisceau vertical (deux tubes `beacon_beam`) ; le bloc de beacon
//     est rendu par le modèle de bloc ;
//   - conduit : coquille inactive en rotation ou cage + vent + œil animés ;
//   - table d'enchantement : livre flottant animé (`BookModel`) ;
//   - cloche : corps 6×7×6 + base 8×2×8 balancés autour du pivot Vanilla ;
//   - shulker : base + couvercle qui se soulève et tourne (`ShulkerModel`,
//     ouverture interpolée `progressOld`→`progress` et `FACING` six faces) ;
//   - feu de camp : items des 4 slots (`CampfireRenderer`) ; bûches/flammes
//     = modèle de bloc ; spawner : aucune géométrie dans cette passe (cage =
//     modèle de bloc ; l'entité affichée tournante `SpawnerRenderer` est
//     émise par la passe entités via `EntityVisualData::render_transform`,
//     cf. `app/frame.rs::build_spawner_display_entities`) ;
//   - End : portail (`TheEndPortalRenderer` : 2 quads Y, y 0.375/0.75) et
//     passerelle (`TheEndGatewayRenderer` : faisceau de spawn/cooldown façon
//     `BeaconRenderer.renderBeaconBeam` + cube y 0..1 filtré par
//     `shouldRenderFace`), shader `rendertype_end_portal` à 15/16 couches ;
//   - piston en mouvement : bloc déplacé (cube texturé) et tête
//     (`PistonHeadRenderer`), position interpolée fournie par `render::piston`.
//
// API gelée pour `app/**` : `BlockEntityRenderData`, `Renderer::set_block_entities`.
// Les données sont **stockées** par `set_block_entities`, puis converties en
// `BlockEntityInstance` à chaque `prepare` (aucun accès au monde ici).

use crate::render::atlas_dynamic::UvRect;
use bytemuck::{Pod, Zeroable};
use cgmath::{Matrix4, Point3, Rad, Transform};
use crate::render::atlas_dynamic::{AtlasEntryMap, UvMap};
use crate::render::gui::text::GlyphMap;

/// Unités modèle (texels) par bloc.
pub const UNITS_PER_BLOCK: f32 = 16.0;

/// Texte d'un panneau (recto ou verso), tel que sérialisé par le monde.
#[derive(Clone, Debug, PartialEq)]
pub struct SignText {
    /// Quatre lignes (les lignes vides ne produisent aucun quad).
    pub lines: [String; 4],
    /// Couleur du texte (teinte des panneaux plats).
    pub color: [f32; 4],
    /// Texte lumineux (`glowing_text`, rendu en teinte plus vive).
    pub glow: bool,
}

impl Default for SignText {
    fn default() -> Self {
        Self {
            lines: std::array::from_fn(|_| String::new()),
            color: [0.0, 0.0, 0.0, 1.0],
            glow: false,
        }
    }
}

/// Essence du panneau (texture `entity/signs/<bois>.png`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SignWood {
    Oak,
    Spruce,
    Birch,
    Acacia,
    Jungle,
    DarkOak,
    Mangrove,
    Cherry,
    Bamboo,
    Crimson,
    Warped,
}

impl SignWood {
    /// Toutes les essences (tests/diagnostic).
    pub const ALL: [SignWood; 11] = [
        SignWood::Oak,
        SignWood::Spruce,
        SignWood::Birch,
        SignWood::Acacia,
        SignWood::Jungle,
        SignWood::DarkOak,
        SignWood::Mangrove,
        SignWood::Cherry,
        SignWood::Bamboo,
        SignWood::Crimson,
        SignWood::Warped,
    ];

    /// Clé d'atlas (`minecraft_textures_entity_signs_<bois>`).
    pub fn texture_name(self) -> &'static str {
        match self {
            SignWood::Oak => "minecraft_textures_entity_signs_oak",
            SignWood::Spruce => "minecraft_textures_entity_signs_spruce",
            SignWood::Birch => "minecraft_textures_entity_signs_birch",
            SignWood::Acacia => "minecraft_textures_entity_signs_acacia",
            SignWood::Jungle => "minecraft_textures_entity_signs_jungle",
            SignWood::DarkOak => "minecraft_textures_entity_signs_dark_oak",
            SignWood::Mangrove => "minecraft_textures_entity_signs_mangrove",
            SignWood::Cherry => "minecraft_textures_entity_signs_cherry",
            SignWood::Bamboo => "minecraft_textures_entity_signs_bamboo",
            SignWood::Crimson => "minecraft_textures_entity_signs_crimson",
            SignWood::Warped => "minecraft_textures_entity_signs_warped",
        }
    }

    /// Clé d'atlas d'un panneau suspendu
    /// (`minecraft_textures_entity_signs_hanging_<bois>`).
    pub fn hanging_texture_name(self) -> &'static str {
        match self {
            SignWood::Oak => "minecraft_textures_entity_signs_hanging_oak",
            SignWood::Spruce => "minecraft_textures_entity_signs_hanging_spruce",
            SignWood::Birch => "minecraft_textures_entity_signs_hanging_birch",
            SignWood::Acacia => "minecraft_textures_entity_signs_hanging_acacia",
            SignWood::Jungle => "minecraft_textures_entity_signs_hanging_jungle",
            SignWood::DarkOak => "minecraft_textures_entity_signs_hanging_dark_oak",
            SignWood::Mangrove => "minecraft_textures_entity_signs_hanging_mangrove",
            SignWood::Cherry => "minecraft_textures_entity_signs_hanging_cherry",
            SignWood::Bamboo => "minecraft_textures_entity_signs_hanging_bamboo",
            SignWood::Crimson => "minecraft_textures_entity_signs_hanging_crimson",
            SignWood::Warped => "minecraft_textures_entity_signs_hanging_warped",
        }
    }
}

/// Variante de coffre.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ChestVariant {
    Normal,
    Trapped,
    Ender,
}

impl ChestVariant {
    /// Clé d'atlas de la texture du coffre.
    pub fn texture_name(self) -> &'static str {
        match self {
            ChestVariant::Normal => "minecraft_textures_entity_chest_normal",
            ChestVariant::Trapped => "minecraft_textures_entity_chest_trapped",
            ChestVariant::Ender => "minecraft_textures_entity_chest_ender",
        }
    }
}

/// Moitié d'un coffre double (`ChestType.LEFT/RIGHT` Vanilla).
/// `Single` est réservé au variant `Chest` (voir `BlockEntityKind`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ChestSide {
    Single,
    Left,
    Right,
}

impl ChestSide {
    /// Moitié opposée (`ChestType.getOpposite`).
    fn opposite(self) -> Self {
        match self {
            ChestSide::Single => ChestSide::Single,
            ChestSide::Left => ChestSide::Right,
            ChestSide::Right => ChestSide::Left,
        }
    }
}

/// Couleur d'un lit (`DyeColor` : 16 couleurs, `entity/bed/<couleur>.png`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BedColor {
    White,
    Orange,
    Magenta,
    LightBlue,
    Yellow,
    Lime,
    Pink,
    Gray,
    LightGray,
    Cyan,
    Purple,
    Blue,
    Brown,
    Green,
    Red,
    Black,
}

impl BedColor {
    /// Toutes les couleurs (`DyeColor.values()`).
    pub const ALL: [BedColor; 16] = [
        BedColor::White,
        BedColor::Orange,
        BedColor::Magenta,
        BedColor::LightBlue,
        BedColor::Yellow,
        BedColor::Lime,
        BedColor::Pink,
        BedColor::Gray,
        BedColor::LightGray,
        BedColor::Cyan,
        BedColor::Purple,
        BedColor::Blue,
        BedColor::Brown,
        BedColor::Green,
        BedColor::Red,
        BedColor::Black,
    ];

    /// Clé d'atlas (`Sheets.BED_TEXTURES`).
    pub fn texture_name(self) -> &'static str {
        match self {
            BedColor::White => "minecraft_textures_entity_bed_white",
            BedColor::Orange => "minecraft_textures_entity_bed_orange",
            BedColor::Magenta => "minecraft_textures_entity_bed_magenta",
            BedColor::LightBlue => "minecraft_textures_entity_bed_light_blue",
            BedColor::Yellow => "minecraft_textures_entity_bed_yellow",
            BedColor::Lime => "minecraft_textures_entity_bed_lime",
            BedColor::Pink => "minecraft_textures_entity_bed_pink",
            BedColor::Gray => "minecraft_textures_entity_bed_gray",
            BedColor::LightGray => "minecraft_textures_entity_bed_light_gray",
            BedColor::Cyan => "minecraft_textures_entity_bed_cyan",
            BedColor::Purple => "minecraft_textures_entity_bed_purple",
            BedColor::Blue => "minecraft_textures_entity_bed_blue",
            BedColor::Brown => "minecraft_textures_entity_bed_brown",
            BedColor::Green => "minecraft_textures_entity_bed_green",
            BedColor::Red => "minecraft_textures_entity_bed_red",
            BedColor::Black => "minecraft_textures_entity_bed_black",
        }
    }
}

/// Type de crâne (`SkullBlock.Type` / `SKIN_BY_TYPE`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SkullType {
    Skeleton,
    WitherSkeleton,
    Zombie,
    Creeper,
    Dragon,
    Piglin,
    Player,
}

impl SkullType {
    /// Tous les types portés (les 7 `SkullBlock.Type` Vanilla).
    pub const ALL: [SkullType; 7] = [
        SkullType::Skeleton,
        SkullType::WitherSkeleton,
        SkullType::Zombie,
        SkullType::Creeper,
        SkullType::Dragon,
        SkullType::Piglin,
        SkullType::Player,
    ];

    /// Texture de skin utilisée par `SkullBlockRenderer.SKIN_BY_TYPE`.
    pub fn texture_name(self) -> &'static str {
        match self {
            // `textures/entity/skeleton/skeleton.png`
            SkullType::Skeleton => "minecraft_textures_entity_skeleton_skeleton",
            SkullType::WitherSkeleton => "minecraft_textures_entity_skeleton_wither_skeleton",
            SkullType::Zombie => "minecraft_textures_entity_zombie_zombie",
            SkullType::Creeper => "minecraft_textures_entity_creeper_creeper",
            SkullType::Dragon => "minecraft_textures_entity_enderdragon_dragon",
            SkullType::Piglin => "minecraft_textures_entity_piglin_piglin",
            // `DefaultPlayerSkin` : repli documenté sur Steve (skin par défaut).
            SkullType::Player => "minecraft_textures_entity_player_wide_steve",
        }
    }

    /// Le crâne utilise-t-il le modèle humanoïde 8×8×8 (`SkullModel`) ?
    /// Seuls le dragon et le piglin ont un modèle dédié.
    pub fn is_humanoid(self) -> bool {
        !matches!(self, SkullType::Dragon | SkullType::Piglin)
    }
}

/// Axe de balancement d'une cloche (`BellBlockEntity.clickDirection` :
/// nord/sud → X, est/ouest → Z).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BellAxis {
    X,
    Z,
}

/// Couleur de shulker (texture `entity/shulker/shulker_<couleur>.png`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ShulkerColor {
    Default,
    White,
    Orange,
    Magenta,
    LightBlue,
    Yellow,
    Lime,
    Pink,
    Gray,
    LightGray,
    Cyan,
    Purple,
    Blue,
    Brown,
    Green,
    Red,
    Black,
}

impl ShulkerColor {
    /// Toutes les couleurs (tests/diagnostic).
    pub const ALL: [ShulkerColor; 17] = [
        ShulkerColor::Default,
        ShulkerColor::White,
        ShulkerColor::Orange,
        ShulkerColor::Magenta,
        ShulkerColor::LightBlue,
        ShulkerColor::Yellow,
        ShulkerColor::Lime,
        ShulkerColor::Pink,
        ShulkerColor::Gray,
        ShulkerColor::LightGray,
        ShulkerColor::Cyan,
        ShulkerColor::Purple,
        ShulkerColor::Blue,
        ShulkerColor::Brown,
        ShulkerColor::Green,
        ShulkerColor::Red,
        ShulkerColor::Black,
    ];

    /// Clé d'atlas de la texture du shulker.
    pub fn texture_name(self) -> &'static str {
        match self {
            ShulkerColor::Default => "minecraft_textures_entity_shulker_shulker",
            ShulkerColor::White => "minecraft_textures_entity_shulker_shulker_white",
            ShulkerColor::Orange => "minecraft_textures_entity_shulker_shulker_orange",
            ShulkerColor::Magenta => "minecraft_textures_entity_shulker_shulker_magenta",
            ShulkerColor::LightBlue => "minecraft_textures_entity_shulker_shulker_light_blue",
            ShulkerColor::Yellow => "minecraft_textures_entity_shulker_shulker_yellow",
            ShulkerColor::Lime => "minecraft_textures_entity_shulker_shulker_lime",
            ShulkerColor::Pink => "minecraft_textures_entity_shulker_shulker_pink",
            ShulkerColor::Gray => "minecraft_textures_entity_shulker_shulker_gray",
            ShulkerColor::LightGray => "minecraft_textures_entity_shulker_shulker_light_gray",
            ShulkerColor::Cyan => "minecraft_textures_entity_shulker_shulker_cyan",
            ShulkerColor::Purple => "minecraft_textures_entity_shulker_shulker_purple",
            ShulkerColor::Blue => "minecraft_textures_entity_shulker_shulker_blue",
            ShulkerColor::Brown => "minecraft_textures_entity_shulker_shulker_brown",
            ShulkerColor::Green => "minecraft_textures_entity_shulker_shulker_green",
            ShulkerColor::Red => "minecraft_textures_entity_shulker_shulker_red",
            ShulkerColor::Black => "minecraft_textures_entity_shulker_shulker_black",
        }
    }

    /// Couleur depuis le nom du bloc (`shulker_box` ou `*_shulker_box`).
    pub fn from_block_name(name: &str) -> Option<Self> {
        let name = name.strip_prefix("minecraft:").unwrap_or(name);
        Some(match name {
            "shulker_box" => ShulkerColor::Default,
            "white_shulker_box" => ShulkerColor::White,
            "orange_shulker_box" => ShulkerColor::Orange,
            "magenta_shulker_box" => ShulkerColor::Magenta,
            "light_blue_shulker_box" => ShulkerColor::LightBlue,
            "yellow_shulker_box" => ShulkerColor::Yellow,
            "lime_shulker_box" => ShulkerColor::Lime,
            "pink_shulker_box" => ShulkerColor::Pink,
            "gray_shulker_box" => ShulkerColor::Gray,
            "light_gray_shulker_box" => ShulkerColor::LightGray,
            "cyan_shulker_box" => ShulkerColor::Cyan,
            "purple_shulker_box" => ShulkerColor::Purple,
            "blue_shulker_box" => ShulkerColor::Blue,
            "brown_shulker_box" => ShulkerColor::Brown,
            "green_shulker_box" => ShulkerColor::Green,
            "red_shulker_box" => ShulkerColor::Red,
            "black_shulker_box" => ShulkerColor::Black,
            _ => return None,
        })
    }
}

/// Direction d'ouverture d'une boîte de shulker (`ShulkerBoxBlock.FACING`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ShulkerFacing {
    Down,
    Up,
    North,
    South,
    West,
    East,
}

impl ShulkerFacing {
    /// Depuis la propriété de bloc `facing` (`up` par défaut).
    pub fn from_property(name: &str) -> Self {
        match name {
            "down" => ShulkerFacing::Down,
            "north" => ShulkerFacing::North,
            "south" => ShulkerFacing::South,
            "west" => ShulkerFacing::West,
            "east" => ShulkerFacing::East,
            _ => ShulkerFacing::Up,
        }
    }

    /// `Direction.getRotation()` (quaternions JOML : `rotationXYZ` = `Rx·Ry·Rz`).
    pub fn rotation(self) -> Matrix4<f32> {
        use std::f32::consts::{FRAC_PI_2, PI};
        match self {
            ShulkerFacing::Down => Matrix4::from_angle_x(Rad(PI)),
            ShulkerFacing::Up => Matrix4::from_scale(1.0),
            ShulkerFacing::North => {
                Matrix4::from_angle_x(Rad(FRAC_PI_2))
                    * Matrix4::from_angle_z(Rad(PI))
            }
            ShulkerFacing::South => Matrix4::from_angle_x(Rad(FRAC_PI_2)),
            ShulkerFacing::West => {
                Matrix4::from_angle_x(Rad(FRAC_PI_2))
                    * Matrix4::from_angle_z(Rad(FRAC_PI_2))
            }
            ShulkerFacing::East => {
                Matrix4::from_angle_x(Rad(FRAC_PI_2))
                    * Matrix4::from_angle_z(Rad(-FRAC_PI_2))
            }
        }
    }
}

/// Motif de bannière (`entity/banner/<motif>.png`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BannerPatternKind {
    Base,
    Border,
    Bricks,
    Circle,
    Creeper,
    Cross,
    CurlyBorder,
    DiagonalLeft,
    DiagonalRight,
    DiagonalUpLeft,
    DiagonalUpRight,
    Flower,
    Globe,
    Gradient,
    GradientUp,
    HalfHorizontal,
    HalfHorizontalBottom,
    HalfVertical,
    HalfVerticalRight,
    Mojang,
    Piglin,
    Rhombus,
    Skull,
    SmallStripes,
    SquareBottomLeft,
    SquareBottomRight,
    SquareTopLeft,
    SquareTopRight,
    StraightCross,
    StripeBottom,
    StripeCenter,
    StripeDownLeft,
    StripeDownRight,
    StripeLeft,
    StripeMiddle,
    StripeRight,
    StripeTop,
    TriangleBottom,
    TriangleTop,
    TrianglesBottom,
    TrianglesTop,
}

impl BannerPatternKind {
    /// Tous les motifs (base incluse).
    pub const ALL: [BannerPatternKind; 41] = [
        BannerPatternKind::Base,
        BannerPatternKind::Border,
        BannerPatternKind::Bricks,
        BannerPatternKind::Circle,
        BannerPatternKind::Creeper,
        BannerPatternKind::Cross,
        BannerPatternKind::CurlyBorder,
        BannerPatternKind::DiagonalLeft,
        BannerPatternKind::DiagonalRight,
        BannerPatternKind::DiagonalUpLeft,
        BannerPatternKind::DiagonalUpRight,
        BannerPatternKind::Flower,
        BannerPatternKind::Globe,
        BannerPatternKind::Gradient,
        BannerPatternKind::GradientUp,
        BannerPatternKind::HalfHorizontal,
        BannerPatternKind::HalfHorizontalBottom,
        BannerPatternKind::HalfVertical,
        BannerPatternKind::HalfVerticalRight,
        BannerPatternKind::Mojang,
        BannerPatternKind::Piglin,
        BannerPatternKind::Rhombus,
        BannerPatternKind::Skull,
        BannerPatternKind::SmallStripes,
        BannerPatternKind::SquareBottomLeft,
        BannerPatternKind::SquareBottomRight,
        BannerPatternKind::SquareTopLeft,
        BannerPatternKind::SquareTopRight,
        BannerPatternKind::StraightCross,
        BannerPatternKind::StripeBottom,
        BannerPatternKind::StripeCenter,
        BannerPatternKind::StripeDownLeft,
        BannerPatternKind::StripeDownRight,
        BannerPatternKind::StripeLeft,
        BannerPatternKind::StripeMiddle,
        BannerPatternKind::StripeRight,
        BannerPatternKind::StripeTop,
        BannerPatternKind::TriangleBottom,
        BannerPatternKind::TriangleTop,
        BannerPatternKind::TrianglesBottom,
        BannerPatternKind::TrianglesTop,
    ];

    /// Clé d'atlas du motif.
    pub fn texture_name(self) -> &'static str {
        match self {
            BannerPatternKind::Base => "minecraft_textures_entity_banner_base",
            BannerPatternKind::Border => "minecraft_textures_entity_banner_border",
            BannerPatternKind::Bricks => "minecraft_textures_entity_banner_bricks",
            BannerPatternKind::Circle => "minecraft_textures_entity_banner_circle",
            BannerPatternKind::Creeper => "minecraft_textures_entity_banner_creeper",
            BannerPatternKind::Cross => "minecraft_textures_entity_banner_cross",
            BannerPatternKind::CurlyBorder => "minecraft_textures_entity_banner_curly_border",
            BannerPatternKind::DiagonalLeft => "minecraft_textures_entity_banner_diagonal_left",
            BannerPatternKind::DiagonalRight => "minecraft_textures_entity_banner_diagonal_right",
            BannerPatternKind::DiagonalUpLeft => {
                "minecraft_textures_entity_banner_diagonal_up_left"
            }
            BannerPatternKind::DiagonalUpRight => {
                "minecraft_textures_entity_banner_diagonal_up_right"
            }
            BannerPatternKind::Flower => "minecraft_textures_entity_banner_flower",
            BannerPatternKind::Globe => "minecraft_textures_entity_banner_globe",
            BannerPatternKind::Gradient => "minecraft_textures_entity_banner_gradient",
            BannerPatternKind::GradientUp => "minecraft_textures_entity_banner_gradient_up",
            BannerPatternKind::HalfHorizontal => "minecraft_textures_entity_banner_half_horizontal",
            BannerPatternKind::HalfHorizontalBottom => {
                "minecraft_textures_entity_banner_half_horizontal_bottom"
            }
            BannerPatternKind::HalfVertical => "minecraft_textures_entity_banner_half_vertical",
            BannerPatternKind::HalfVerticalRight => {
                "minecraft_textures_entity_banner_half_vertical_right"
            }
            BannerPatternKind::Mojang => "minecraft_textures_entity_banner_mojang",
            BannerPatternKind::Piglin => "minecraft_textures_entity_banner_piglin",
            BannerPatternKind::Rhombus => "minecraft_textures_entity_banner_rhombus",
            BannerPatternKind::Skull => "minecraft_textures_entity_banner_skull",
            BannerPatternKind::SmallStripes => "minecraft_textures_entity_banner_small_stripes",
            BannerPatternKind::SquareBottomLeft => {
                "minecraft_textures_entity_banner_square_bottom_left"
            }
            BannerPatternKind::SquareBottomRight => {
                "minecraft_textures_entity_banner_square_bottom_right"
            }
            BannerPatternKind::SquareTopLeft => "minecraft_textures_entity_banner_square_top_left",
            BannerPatternKind::SquareTopRight => {
                "minecraft_textures_entity_banner_square_top_right"
            }
            BannerPatternKind::StraightCross => "minecraft_textures_entity_banner_straight_cross",
            BannerPatternKind::StripeBottom => "minecraft_textures_entity_banner_stripe_bottom",
            BannerPatternKind::StripeCenter => "minecraft_textures_entity_banner_stripe_center",
            BannerPatternKind::StripeDownLeft => "minecraft_textures_entity_banner_stripe_downleft",
            BannerPatternKind::StripeDownRight => {
                "minecraft_textures_entity_banner_stripe_downright"
            }
            BannerPatternKind::StripeLeft => "minecraft_textures_entity_banner_stripe_left",
            BannerPatternKind::StripeMiddle => "minecraft_textures_entity_banner_stripe_middle",
            BannerPatternKind::StripeRight => "minecraft_textures_entity_banner_stripe_right",
            BannerPatternKind::StripeTop => "minecraft_textures_entity_banner_stripe_top",
            BannerPatternKind::TriangleBottom => "minecraft_textures_entity_banner_triangle_bottom",
            BannerPatternKind::TriangleTop => "minecraft_textures_entity_banner_triangle_top",
            BannerPatternKind::TrianglesBottom => {
                "minecraft_textures_entity_banner_triangles_bottom"
            }
            BannerPatternKind::TrianglesTop => "minecraft_textures_entity_banner_triangles_top",
        }
    }
}

/// Couche de motif d'une bannière (couleur + motif Vanilla).
#[derive(Clone, Debug, PartialEq)]
pub struct BannerPatternLayer {
    pub pattern: BannerPatternKind,
    pub color: [f32; 4],
}

/// Textures uniques utilisées par les block entities.
pub const BEACON_BEAM_TEXTURE: &str = "minecraft_textures_entity_beacon_beam";

/// `BeaconRenderer.MAX_RENDER_Y` : le dernier segment du faisceau s'étend
/// jusqu'à cette altitude (le faisceau n'est pas limité à la hauteur de la
/// pyramide).
pub const BEACON_MAX_RENDER_Y: f32 = 1024.0;

/// Une section du faisceau (`BeaconBlockEntity.BeaconBeamSection`) côté rendu :
/// hauteur réelle en blocs (`getHeight`) et couleur
/// `DyeColor.getTextureDiffuseColors`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BeaconBeamSection {
    pub height: f32,
    pub color: [f32; 3],
}

pub const CONDUIT_BASE_TEXTURE: &str = "minecraft_textures_entity_conduit_base";
pub const CONDUIT_CAGE_TEXTURE: &str = "minecraft_textures_entity_conduit_cage";
pub const CONDUIT_OPEN_EYE_TEXTURE: &str = "minecraft_textures_entity_conduit_open_eye";
pub const CONDUIT_CLOSED_EYE_TEXTURE: &str = "minecraft_textures_entity_conduit_closed_eye";
pub const CONDUIT_WIND_TEXTURE: &str = "minecraft_textures_entity_conduit_wind";
pub const CONDUIT_VERTICAL_WIND_TEXTURE: &str = "minecraft_textures_entity_conduit_wind_vertical";
/// `ModelBakery.BANNER_BASE` : `entity/banner_base.png` (mât + barre + tissu).
pub const BANNER_BASE_TEXTURE: &str = "minecraft_textures_entity_banner_base";
/// Substitut de l'atlas de police (non lié à cette passe) : quad blanc teinté
/// par la couleur du texte. Aucune police n'est inventée ici.
pub const TEXT_WHITE_TEXTURE: &str = "minecraft_textures_block_white_concrete";
pub const ENCHANTING_BOOK_TEXTURE: &str = "minecraft_textures_entity_enchanting_table_book";
pub const BELL_BODY_TEXTURE: &str = "minecraft_textures_entity_bell_bell_body";
pub const END_PORTAL_TEXTURE: &str = "minecraft_textures_entity_end_portal";
/// `TheEndPortalRenderer.END_SKY_LOCATION` : première texture du
/// `MultiTextureStateShard` (`textures/environment/end_sky.png`).
pub const END_SKY_TEXTURE: &str = "minecraft_textures_environment_end_sky";
/// `TheEndGatewayRenderer.BEAM_LOCATION` : faisceau de spawn/cooldown
/// (`BeaconRenderer.renderBeaconBeam`). Le cube de passerelle n'utilise que
/// `END_SKY_TEXTURE` + `END_PORTAL_TEXTURE`.
pub const END_GATEWAY_BEAM_TEXTURE: &str = "minecraft_textures_entity_end_gateway_beam";

/// `DyeColor.MAGENTA.getTextureDiffuseColors()` (0xC74EBD) : faisceau de
/// spawn de la passerelle (`TheEndGatewayRenderer.render`).
pub const END_GATEWAY_SPAWN_COLOR: [f32; 3] = [
    199.0 / 255.0,
    78.0 / 255.0,
    189.0 / 255.0,
];
/// `DyeColor.PURPLE.getTextureDiffuseColors()` (0x8932B8) : faisceau de
/// refroidissement (`isCoolingDown`).
pub const END_GATEWAY_COOLDOWN_COLOR: [f32; 3] = [
    137.0 / 255.0,
    50.0 / 255.0,
    184.0 / 255.0,
];
/// `TheEndGatewayRenderer.render` : `getLevel().getMaxBuildHeight()` en
/// Overworld 1.20.1 = 320 ; la passerelle vit dans l'End (`min_y = 0`,
/// `height = 256`) mais `getMaxBuildHeight()` y vaut 256. Le rendu ne reçoit
/// pas la dimension : on retient la hauteur de l'End (256) comme constante
/// documentée pour le faisceau de spawn (le refroidissement reste à 50).
pub const END_GATEWAY_SPAWN_HEIGHT: f32 = 256.0;
/// Rayon intérieur/extérieur du faisceau de passerelle (`renderBeaconBeam`
/// appelé avec `0.15F, 0.175F` contre `0.2F, 0.25F` pour une balise).
pub const END_GATEWAY_BEAM_INNER_RADIUS: f32 = 0.15;
pub const END_GATEWAY_BEAM_OUTER_RADIUS: f32 = 0.175;

/// `rendertype_end_portal.json` : `EndPortalLayers` **du RenderType
/// `end_portal`** = 15 (la boucle GLSL va de `i = 0` à `< 15`).
pub const END_PORTAL_LAYERS: u8 = 15;
/// `rendertype_end_gateway.json` : `EndPortalLayers` = 16 (même shader,
/// instance de shader distincte).
pub const END_GATEWAY_LAYERS: u8 = 16;

/// `COLORS[]` de `rendertype_end_portal.fsh`, dans l'ordre exact.
pub const END_PORTAL_COLORS: [[f32; 3]; 16] = [
    [0.022087, 0.098399, 0.110818],
    [0.011892, 0.095924, 0.089485],
    [0.027636, 0.101689, 0.100326],
    [0.046564, 0.109883, 0.114838],
    [0.064901, 0.117696, 0.097189],
    [0.063761, 0.086895, 0.123646],
    [0.084817, 0.111994, 0.166380],
    [0.097489, 0.154120, 0.091064],
    [0.106152, 0.131144, 0.195191],
    [0.097721, 0.110188, 0.187229],
    [0.133516, 0.138278, 0.148582],
    [0.070006, 0.243332, 0.235792],
    [0.196766, 0.142899, 0.214696],
    [0.047281, 0.315338, 0.321970],
    [0.204675, 0.390010, 0.302066],
    [0.080955, 0.314821, 0.661491],
];

/// `TheEndPortalRenderer.getOffsetDown()` / `getOffsetUp()`.
pub const END_PORTAL_OFFSET_DOWN: f32 = 0.375;
pub const END_PORTAL_OFFSET_UP: f32 = 0.75;
/// `TheEndGatewayRenderer` : `getOffsetDown() = 0`, `getOffsetUp() = 1`.
pub const END_GATEWAY_OFFSET_DOWN: f32 = 0.0;
pub const END_GATEWAY_OFFSET_UP: f32 = 1.0;

/// `Direction.values()` (indices 0..5) pour `shouldRenderFace` de la
/// passerelle (`Block.shouldRenderFace`). Le portail, lui, ne rend que les
/// faces d'axe Y (`TheEndPortalBlockEntity.shouldRenderFace`).
pub const END_GATEWAY_FACE_DOWN: u8 = 1 << 0;
pub const END_GATEWAY_FACE_UP: u8 = 1 << 1;
pub const END_GATEWAY_FACE_NORTH: u8 = 1 << 2;
pub const END_GATEWAY_FACE_SOUTH: u8 = 1 << 3;
pub const END_GATEWAY_FACE_WEST: u8 = 1 << 4;
pub const END_GATEWAY_FACE_EAST: u8 = 1 << 5;
/// Toutes les faces (bloc isolé dans l'air) ; `EndGatewayFeature` entoure le
/// bloc de bedrock en haut/bas, donc les faces Y sont normalement masquées.
pub const END_GATEWAY_ALL_FACES: u8 = 0b11_1111;
pub const CAMPFIRE_FIRE_TEXTURE: &str = "minecraft_textures_block_campfire_fire";
pub const SOUL_CAMPFIRE_FIRE_TEXTURE: &str = "minecraft_textures_block_soul_campfire_fire";
pub const CAMPFIRE_LOG_TEXTURE: &str = "minecraft_textures_block_campfire_log";
pub const SPAWNER_TEXTURE: &str = "minecraft_textures_block_spawner";
/// Repli documenté si une texture manque dans l'atlas.
pub const FALLBACK_TEXTURE: &str = "minecraft_textures_block_stone";

/// Données de rendu d'une block entity (interface gelée pour `app/**`).
#[derive(Clone, Debug, PartialEq)]
pub struct BlockEntityRenderData {
    pub kind: BlockEntityKind,
    /// Coin minimum du bloc (`x, y, z` monde).
    pub position: [f32; 3],
    /// Rotation autour de +Y en degrés (0 = face locale +Z).
    pub yaw: f32,
    /// Lumière packée (`sky << 4 | blocklight`) à la position du bloc,
    /// échantillonnée par l'app (`World::get_light_world`).
    pub light: u8,
}

/// Mode d'un bloc de structure, pour l'indicateur de zone
/// (`StructureBlockRenderer`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum StructureModeRender {
    Save,
    Load,
    Corner,
    Data,
}

impl StructureModeRender {
    /// Teinte de l'indicateur (SAVE vert, LOAD violet, CORNER orange,
    /// DATA gris — repères de mode du bloc de structure).
    pub fn color(self) -> [f32; 4] {
        match self {
            StructureModeRender::Save => [0.35, 0.9, 0.35, 0.85],
            StructureModeRender::Load => [0.65, 0.4, 1.0, 0.85],
            StructureModeRender::Corner => [1.0, 0.65, 0.2, 0.85],
            StructureModeRender::Data => [0.55, 0.55, 0.55, 0.85],
        }
    }
}

/// Type + état d'une block entity.
#[derive(Clone, Debug, PartialEq)]
pub enum BlockEntityKind {
    /// Coffre (normal/trapped/ender), couvercle ouvert de `lid_open` (0..1).
    Chest {
        variant: ChestVariant,
        lid_open: f32,
    },
    /// Moitié d'un coffre double (`ChestType.LEFT/RIGHT`).
    DoubleChest {
        variant: ChestVariant,
        lid_open: f32,
        side: ChestSide,
    },
    /// Panneau debout : planche + poteau, texte recto/verso.
    Sign {
        wood: SignWood,
        front: SignText,
        back: SignText,
    },
    /// Panneau mural (`*_wall_sign`) : planche sans poteau, contre le mur.
    WallSign {
        wood: SignWood,
        front: SignText,
        back: SignText,
    },
    /// Panneau suspendu (`HangingSignRenderer`) : plafond (chaînes normales ou
    /// en V si `attached`) ou mural (`wall = true`, planchette + 4 chaînes).
    HangingSign {
        wood: SignWood,
        front: SignText,
        back: SignText,
        wall: bool,
        attached: bool,
    },
    /// Bannière : base teintée + motifs empilés.
    Banner {
        base_color: [f32; 4],
        patterns: Vec<BannerPatternLayer>,
        /// `true` = bannière debout (mât), `false` = bannière murale.
        standing: bool,
    },
    /// Lit : tête ou pied, orienté par `yaw`.
    Bed { color: BedColor, head: bool },
    /// Crâne/tête, debout (`wall = false`) ou mural (`wall = true`).
    /// `animation` = `SkullBlockEntity.getAnimation(partialTick)` (compteur
    /// client dragon/piglin, 0 pour les autres types).
    Skull { kind: SkullType, wall: bool, animation: f32 },
    /// Beacon : faisceau découpé en sections ordonnées (`getBeamSections`).
    /// `beam_height` = sommet du dernier tube (culling) ; `color` = couleur de
    /// la dernière section (compatibilité) ; `sections` vide = faisceau unique
    /// historique de `beam_height` blocs.
    Beacon {
        beam_height: f32,
        color: [f32; 3],
        sections: Vec<BeaconBeamSection>,
    },
    /// Conduit : cage, base et œil (`eye_open` 0..1), `tick_count` et
    /// `rotation` lus sur `ConduitBlockEntity` (`getActiveRotation`).
    Conduit {
        active: bool,
        eye_open: f32,
        tick_count: i32,
        active_rotation: f32,
    },
    /// Livre de table d'enchantement : champs `EnchantmentTableBlockEntity`
    /// (`time` en ticks, `rot/oRot` orientation, `flip/oFlip` pages,
    /// `open/oOpen` ouverture 0..1). Le renderer interpole avec la fraction
    /// de l'horloge d'animation, comme `EnchantTableRenderer`.
    EnchantingTableBook {
        time: i32,
        rot: f32,
        o_rot: f32,
        flip: f32,
        o_flip: f32,
        open: f32,
        o_open: f32,
    },
    /// Cloche : `swing` est le **f3 signé** exact de `BellRenderer.render`
    /// (`Mth.sin(f/π)/(4+f/3)`, en radians, positif = south/west) ; `axis`
    /// choisit `xRot` (north/south) ou `zRot` (east/west).
    Bell { swing: f32, axis: BellAxis },
    /// Shulker (`ShulkerBoxBlockEntity.getProgress(partial)` interpolé dans
    /// le renderer) : couleur, `FACING` six directions, progression
    /// `progressOld`→`progress` (0..1).
    Shulker {
        color: ShulkerColor,
        facing: ShulkerFacing,
        progress: f32,
        progress_old: f32,
    },
    /// Feu de camp : `CampfireRenderer` dessine les items des 4 slots
    /// (`items`) autour du centre (`0.5, 0.44921875, 0.5`), tournés par la
    /// direction du bloc (`yaw` = lacet `facing`) et inclinés de 90° en X.
    /// Les flammes/bûches restent le modèle de bloc `template_campfire`.
    /// `soul`/`lit` sont conservés (état) ; les items restent rendus hors
    /// cuisson comme en Vanilla.
    Campfire {
        soul: bool,
        lit: bool,
        items: [crate::inventory::ItemStack; 4],
    },
    /// Spawner : entité affichée non exposée (le cube de cage est le modèle de
    /// bloc) ; `spin` en degrés reste disponible pour un futur rendu d'entité.
    Spawner { spin: f32 },
    /// Portail de l'End (`TheEndPortalRenderer`) : seules les faces d'axe Y
    /// (`shouldRenderFace`), plans `y = 0.375` et `y = 0.75`, shader
    /// `rendertype_end_portal` (`END_PORTAL_LAYERS`).
    ///
    /// `layers` est conservé pour compatibilité d'API mais **ignoré** :
    /// `TheEndPortalBlockEntity` n'a aucun champ de couches, le nombre est
    /// fixé par le RenderType (15).
    EndPortal { layers: u8 },
    /// Passerelle de l'End (`TheEndGatewayRenderer`) : cube `y = 0..1`, shader
    /// `rendertype_end_gateway` (`END_GATEWAY_LAYERS`), toutes faces visibles
    /// (variante historique sans état de voisinage).
    EndGateway { age: f32, teleport_cooldown: i32 },
    /// Passerelle avec le résultat exact de `Block.shouldRenderFace` pour les
    /// six directions (cf. `END_GATEWAY_FACE_*`).
    EndGatewayFaces {
        age: f32,
        teleport_cooldown: i32,
        faces: u8,
    },
    /// Bloc déplacé par un piston (`PistonHeadRenderer`) : le renderer de
    /// block entity dessine le bloc (cube texturé) ou la tête à la position
    /// **déjà interpolée** fournie par l'app.
    MovingPiston {
        /// ID du bloc déplacé (cube texturé) ou `piston_head` si `head`.
        block_id: u16,
        /// Vrai pour la tête de piston (`PistonHeadBlock`).
        head: bool,
        /// Type de tête (`PistonType.STICKY`) — texture du plateau.
        sticky: bool,
        /// `PistonHeadBlock.SHORT` (tige rentrée pendant l'animation).
        short: bool,
    },
    /// Bloc de structure : indicateur de mode + boîte englobante
    /// (`StructureBlockRenderer`). `offset`/`size` sont ceux du block entity.
    Structure {
        mode: StructureModeRender,
        offset: [i32; 3],
        size: [i32; 3],
        show_bounding_box: bool,
    },
    /// Pot décoré (`DecoratedPotRenderer`) : un suffixe de texture
    /// `entity/decorated_pot/<suffixe>` par face. `decorated_pot_side` (brique)
    /// est déjà dessiné par le modèle de bloc : aucune surcouche.
    DecoratedPot {
        back: String,
        left: String,
        right: String,
        front: String,
    },
    /// Bureau de lecture (`LecternRenderer`) : livre `BookModel` posé sur le
    /// pupitre quand `has_book=true` (aucune géométrie si vide).
    LecternBook,
    /// Bloc suspect (`BrushableBlockRenderer`) : l'item en attente dépasse du
    /// sable/gravier après brossage (`dusted` = propriété 0..3, `hit_direction`
    /// = face brossée). Aucune géométrie si `dusted == 0` ou item vide.
    Brushable {
        item: crate::inventory::ItemStack,
        dusted: u8,
        hit_direction: crate::world::chunk::Face,
    },
}

/// Instance convertie depuis `BlockEntityRenderData` au moment du `prepare`.
/// C'est elle qui porte les angles/animations effectifs (lid en radians, etc.).
#[derive(Clone, Debug, PartialEq)]
pub struct BlockEntityInstance {
    pub position: [f32; 3],
    /// Rotation autour de +Y en degrés.
    pub yaw: f32,
    pub kind: BlockEntityInstanceKind,
    /// `[block_light, sky_light]` 0..15 (lightmap).
    pub light: [f32; 2],
}

/// État effectif d'une block entity après conversion.
#[derive(Clone, Debug, PartialEq)]
pub enum BlockEntityInstanceKind {
    Chest {
        variant: ChestVariant,
        /// Angle du couvercle en radians (0 = fermé, π/2 = ouvert).
        lid_angle: f32,
    },
    DoubleChest {
        variant: ChestVariant,
        lid_angle: f32,
        side: ChestSide,
    },
    Sign {
        wood: SignWood,
        front: SignText,
        back: SignText,
        /// `true` = debout (poteau), `false` = mural.
        standing: bool,
    },
    HangingSign {
        wood: SignWood,
        front: SignText,
        back: SignText,
        wall: bool,
        attached: bool,
    },
    Banner {
        base_color: [f32; 4],
        patterns: Vec<BannerPatternLayer>,
        standing: bool,
    },
    Bed {
        color: BedColor,
        head: bool,
    },
    Skull {
        kind: SkullType,
        wall: bool,
        /// `SkullBlockEntity.getAnimation(partialTick)`.
        animation: f32,
    },
    Beacon {
        beam_height: f32,
        color: [f32; 3],
        sections: Vec<BeaconBeamSection>,
    },
    Conduit {
        active: bool,
        eye_open: f32,
        tick_count: i32,
        active_rotation: f32,
        /// `Camera.getYRot()` / `getXRot()` en degrés (convention Vanilla),
        /// pour l'œil billboardé (`rotationYXZ(-yaw, pitch, π)`).
        camera_yaw: f32,
        camera_pitch: f32,
    },
    Book {
        time: i32,
        rot: f32,
        o_rot: f32,
        flip: f32,
        o_flip: f32,
        open: f32,
        o_open: f32,
    },
    Bell {
        /// Angle de balancement en radians.
        swing: f32,
        axis: BellAxis,
    },
    Shulker {
        color: ShulkerColor,
        facing: ShulkerFacing,
        /// `getProgress(partial)` (0..1).
        peek: f32,
    },
    Campfire {
        soul: bool,
        lit: bool,
        items: [crate::inventory::ItemStack; 4],
    },
    Spawner {
        /// Angle de rotation en radians.
        spin: f32,
    },
    EndPortal,
    EndGateway {
        age: f32,
        teleport_cooldown: i32,
        faces: u8,
    },
    MovingPiston {
        block_id: u16,
        head: bool,
        sticky: bool,
        short: bool,
    },
    Structure {
        mode: StructureModeRender,
        offset: [i32; 3],
        size: [i32; 3],
        show_bounding_box: bool,
    },
    DecoratedPot {
        back: String,
        left: String,
        right: String,
        front: String,
    },
    LecternBook,
    Brushable {
        item: crate::inventory::ItemStack,
        dusted: u8,
        hit_direction: crate::world::chunk::Face,
    },
}

/// Sommet d'une block entity : position **monde**, UV d'atlas et teinte.
#[repr(C)]
#[derive(Copy, Clone, Debug, PartialEq, Pod, Zeroable)]
pub struct BlockEntityVertex {
    pub position: [f32; 3],
    pub uv: [f32; 2],
    pub tint: [f32; 4],
    /// `[block_light, sky_light]` 0..15 (lightmap).
    pub light: [f32; 2],
}

impl BlockEntityVertex {
    /// Disposition des attributs (identique au layout des entités).
    pub fn desc() -> wgpu::VertexBufferLayout<'static> {
        wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<BlockEntityVertex>() as wgpu::BufferAddress,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &[
                wgpu::VertexAttribute {
                    offset: std::mem::offset_of!(BlockEntityVertex, position)
                        as wgpu::BufferAddress,
                    shader_location: 0,
                    format: wgpu::VertexFormat::Float32x3,
                },
                wgpu::VertexAttribute {
                    offset: std::mem::offset_of!(BlockEntityVertex, uv) as wgpu::BufferAddress,
                    shader_location: 1,
                    format: wgpu::VertexFormat::Float32x2,
                },
                wgpu::VertexAttribute {
                    offset: std::mem::offset_of!(BlockEntityVertex, tint) as wgpu::BufferAddress,
                    shader_location: 2,
                    format: wgpu::VertexFormat::Float32x4,
                },
                wgpu::VertexAttribute {
                    offset: std::mem::offset_of!(BlockEntityVertex, light) as wgpu::BufferAddress,
                    shader_location: 3,
                    format: wgpu::VertexFormat::Float32x2,
                },
            ],
        }
    }
}

/// Données **par sommet** du shader `rendertype_end_portal` (second vertex
/// buffer, attributs 4..6). Elles sont nulles pour toutes les autres block
/// entities, ce qui permet de garder `BlockEntityVertex` (et les décorations
/// qui le construisent) inchangé.
///
/// Vanilla n'a pas d'attribut UV : `texProj0` est dérivé de `gl_Position`. Les
/// deux rectangles d'atlas remplacent les deux `sampler2D` (`end_sky`,
/// `end_portal`) et `layers`/`game_time` remplacent les uniforms
/// `EndPortalLayers`/`GameTime`.
#[repr(C)]
#[derive(Copy, Clone, Debug, PartialEq, Pod, Zeroable)]
pub struct EndPortalAuxVertex {
    /// `(u_min, v_min, u_max, v_max)` de `environment/end_sky.png`.
    pub sky_rect: [f32; 4],
    /// `(u_min, v_min, u_max, v_max)` de `entity/end_portal.png`.
    pub portal_rect: [f32; 4],
    /// `EndPortalLayers` (15 pour `end_portal`, 16 pour `end_gateway`,
    /// 0 pour un sommet non-portail).
    pub layers: f32,
    /// `RenderSystem.getShaderGameTime()` (fraction de journée 0..1).
    pub game_time: f32,
}

impl Default for EndPortalAuxVertex {
    fn default() -> Self {
        Self {
            sky_rect: [0.0; 4],
            portal_rect: [0.0; 4],
            layers: 0.0,
            game_time: 0.0,
        }
    }
}

impl EndPortalAuxVertex {
    /// Disposition du second vertex buffer (locations 4, 5 et 6).
    pub fn desc() -> wgpu::VertexBufferLayout<'static> {
        wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<EndPortalAuxVertex>() as wgpu::BufferAddress,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &[
                wgpu::VertexAttribute {
                    offset: std::mem::offset_of!(EndPortalAuxVertex, sky_rect)
                        as wgpu::BufferAddress,
                    shader_location: 4,
                    format: wgpu::VertexFormat::Float32x4,
                },
                wgpu::VertexAttribute {
                    offset: std::mem::offset_of!(EndPortalAuxVertex, portal_rect)
                        as wgpu::BufferAddress,
                    shader_location: 5,
                    format: wgpu::VertexFormat::Float32x4,
                },
                wgpu::VertexAttribute {
                    offset: std::mem::offset_of!(EndPortalAuxVertex, layers) as wgpu::BufferAddress,
                    shader_location: 6,
                    format: wgpu::VertexFormat::Float32x2,
                },
            ],
        }
    }
}

/// Convertit les données de l'app en instances (animations dérivées du temps).
pub fn block_entity_instances(
    data: &[BlockEntityRenderData],
    time: f32,
) -> Vec<BlockEntityInstance> {
    // Caméra absente (tests, appels hors rendu) : orientation par défaut
    // `yaw = pitch = 0`, comme `Camera` sans rotation.
    block_entity_instances_with_camera(data, time, [0.0, 0.0])
}

/// Variante de [`block_entity_instances`] recevant le lacet/tangage caméra
/// (`Camera.getYRot`/`getXRot`, degrés) : seul l'œil du conduit en dépend
/// (`ConduitRenderer.render`, `rotationYXZ`).
pub fn block_entity_instances_with_camera(
    data: &[BlockEntityRenderData],
    time: f32,
    camera: [f32; 2],
) -> Vec<BlockEntityInstance> {
    let mut out = Vec::with_capacity(data.len());
    block_entity_instances_with_camera_into(data, time, camera, &mut out);
    out
}

/// Variante sans allocation de sortie : vide `out` (capacité conservée) puis
/// y pousse les instances des données.
pub fn block_entity_instances_with_camera_into(
    data: &[BlockEntityRenderData],
    time: f32,
    camera: [f32; 2],
    out: &mut Vec<BlockEntityInstance>,
) {
    out.clear();
    out.reserve(data.len().saturating_sub(out.capacity()));
    for d in data {
        out.push(BlockEntityInstance {
            position: d.position,
            yaw: d.yaw,
            light: [
                crate::world::chunk::light::block_light_of(d.light) as f32,
                crate::world::chunk::light::sky_light_of(d.light) as f32,
            ],
            kind: match &d.kind {
                BlockEntityKind::Chest { variant, lid_open } => {
                    // `ChestRenderer` : openness → `f = 1 - (1 - f)³` puis
                    // rotation de `-f·π/2` autour de la charnière arrière.
                    let o = lid_open.clamp(0.0, 1.0);
                    let eased = 1.0 - (1.0 - o) * (1.0 - o) * (1.0 - o);
                    BlockEntityInstanceKind::Chest {
                        variant: *variant,
                        lid_angle: eased * std::f32::consts::FRAC_PI_2,
                    }
                }
                BlockEntityKind::DoubleChest {
                    variant,
                    lid_open,
                    side,
                } => {
                    let o = lid_open.clamp(0.0, 1.0);
                    let eased = 1.0 - (1.0 - o) * (1.0 - o) * (1.0 - o);
                    BlockEntityInstanceKind::DoubleChest {
                        variant: *variant,
                        lid_angle: eased * std::f32::consts::FRAC_PI_2,
                        side: *side,
                    }
                }
                BlockEntityKind::Sign { wood, front, back } => BlockEntityInstanceKind::Sign {
                    wood: *wood,
                    front: front.clone(),
                    back: back.clone(),
                    standing: true,
                },
                BlockEntityKind::WallSign { wood, front, back } => BlockEntityInstanceKind::Sign {
                    wood: *wood,
                    front: front.clone(),
                    back: back.clone(),
                    standing: false,
                },
                BlockEntityKind::HangingSign {
                    wood,
                    front,
                    back,
                    wall,
                    attached,
                } => BlockEntityInstanceKind::HangingSign {
                    wood: *wood,
                    front: front.clone(),
                    back: back.clone(),
                    wall: *wall,
                    attached: *attached,
                },
                BlockEntityKind::Banner {
                    base_color,
                    patterns,
                    standing,
                } => BlockEntityInstanceKind::Banner {
                    base_color: *base_color,
                    patterns: patterns.clone(),
                    standing: *standing,
                },
                BlockEntityKind::Bed { color, head } => BlockEntityInstanceKind::Bed {
                    color: *color,
                    head: *head,
                },
                BlockEntityKind::Skull {
                    kind,
                    wall,
                    animation,
                } => BlockEntityInstanceKind::Skull {
                    kind: *kind,
                    wall: *wall,
                    animation: *animation,
                },
                BlockEntityKind::Beacon {
                    beam_height,
                    color,
                    sections,
                } => BlockEntityInstanceKind::Beacon {
                    // `BeaconRenderer.MAX_RENDER_Y = 1024` : seul le **sommet**
                    // du dernier tube est comparé, pas chaque section.
                    beam_height: beam_height.max(0.0),
                    color: *color,
                    sections: sections
                        .iter()
                        .map(|s| BeaconBeamSection {
                            height: s.height.max(0.0),
                            color: s.color,
                        })
                        .collect(),
                },
                BlockEntityKind::Conduit {
                    active,
                    eye_open,
                    tick_count,
                    active_rotation,
                } => BlockEntityInstanceKind::Conduit {
                    active: *active,
                    eye_open: eye_open.clamp(0.0, 1.0),
                    tick_count: *tick_count,
                    active_rotation: *active_rotation,
                    camera_yaw: camera[0],
                    camera_pitch: camera[1],
                },
                BlockEntityKind::EnchantingTableBook {
                    time,
                    rot,
                    o_rot,
                    flip,
                    o_flip,
                    open,
                    o_open,
                } => BlockEntityInstanceKind::Book {
                    time: *time,
                    rot: *rot,
                    o_rot: *o_rot,
                    flip: *flip,
                    o_flip: *o_flip,
                    open: open.clamp(0.0, 1.0),
                    o_open: o_open.clamp(0.0, 1.0),
                },
                BlockEntityKind::Bell { swing, axis } => BlockEntityInstanceKind::Bell {
                    // `BellRenderer` écrit directement `f3` en radians dans
                    // `bellBody.xRot`/`zRot` : aucune conversion ni butée.
                    swing: *swing,
                    axis: *axis,
                },
                BlockEntityKind::Shulker {
                    color,
                    facing,
                    progress,
                    progress_old,
                } => {
                    // `ShulkerBoxBlockEntity.getProgress(partial)` :
                    // `Mth.lerp(partial, progressOld, progress)`.
                    let partial = (time * 20.0).fract();
                    let peek =
                        *progress_old + (*progress - *progress_old) * partial;
                    BlockEntityInstanceKind::Shulker {
                        color: *color,
                        facing: *facing,
                        peek,
                    }
                }
                BlockEntityKind::Campfire { soul, lit, items } => {
                    BlockEntityInstanceKind::Campfire {
                        soul: *soul,
                        lit: *lit,
                        items: *items,
                    }
                }
                BlockEntityKind::Spawner { spin } => BlockEntityInstanceKind::Spawner {
                    spin: spin.to_radians(),
                },
                BlockEntityKind::EndPortal { layers: _ } => BlockEntityInstanceKind::EndPortal,
                BlockEntityKind::EndGateway {
                    age,
                    teleport_cooldown,
                } => BlockEntityInstanceKind::EndGateway {
                    age: *age,
                    teleport_cooldown: *teleport_cooldown,
                    faces: END_GATEWAY_ALL_FACES,
                },
                BlockEntityKind::EndGatewayFaces {
                    age,
                    teleport_cooldown,
                    faces,
                } => BlockEntityInstanceKind::EndGateway {
                    age: *age,
                    teleport_cooldown: *teleport_cooldown,
                    faces: *faces,
                },
                BlockEntityKind::MovingPiston {
                    block_id,
                    head,
                    sticky,
                    short,
                } => BlockEntityInstanceKind::MovingPiston {
                    block_id: *block_id,
                    head: *head,
                    sticky: *sticky,
                    short: *short,
                },
                BlockEntityKind::Structure {
                    mode,
                    offset,
                    size,
                    show_bounding_box,
                } => BlockEntityInstanceKind::Structure {
                    mode: *mode,
                    offset: *offset,
                    size: *size,
                    show_bounding_box: *show_bounding_box,
                },
                BlockEntityKind::DecoratedPot {
                    back,
                    left,
                    right,
                    front,
                } => BlockEntityInstanceKind::DecoratedPot {
                    back: back.clone(),
                    left: left.clone(),
                    right: right.clone(),
                    front: front.clone(),
                },
                BlockEntityKind::LecternBook => BlockEntityInstanceKind::LecternBook,
                BlockEntityKind::Brushable {
                    item,
                    dusted,
                    hit_direction,
                } => BlockEntityInstanceKind::Brushable {
                    item: *item,
                    dusted: *dusted,
                    hit_direction: *hit_direction,
                },
            },
        });
    }
}

/// Résout l'UV d'atlas d'une texture, avec repli documenté (jamais de panic).
pub fn resolve_uv(uvs: &UvMap, name: &str) -> UvRect {
    uvs.get(name)
        .copied()
        .or_else(|| uvs.get(FALLBACK_TEXTURE).copied())
        .unwrap_or(UvRect {
            u_min: 0.0,
            v_min: 0.0,
            u_max: 1.0,
            v_max: 1.0,
        })
}

/// Géométrie + données auxiliaires de toutes les instances (pure, testable
/// sans GPU).
pub struct BlockEntityMesh {
    pub vertices: Vec<BlockEntityVertex>,
    pub indices: Vec<u32>,
    /// Aligné sommet par sommet sur `vertices` ; `layers == 0` hors portail.
    pub portal_aux: Vec<EndPortalAuxVertex>,
}

/// Géométrie de toutes les instances (pure, testable sans GPU).
pub fn build_block_entity_vertices(
    instances: &[BlockEntityInstance],
    uvs: &UvMap,
    time: f32,
) -> (Vec<BlockEntityVertex>, Vec<u32>) {
    let mesh = build_block_entity_mesh(instances, uvs, time, 0.0);
    (mesh.vertices, mesh.indices)
}

/// Géométrie complète (sommets + indices + attributs `end_portal`).
/// `game_time` est `RenderSystem.getShaderGameTime()` (0..1).
pub fn build_block_entity_mesh(
    instances: &[BlockEntityInstance],
    uvs: &UvMap,
    time: f32,
    game_time: f32,
) -> BlockEntityMesh {
    let mut vertices = Vec::new();
    let mut indices = Vec::new();
    let mut portal_aux = Vec::new();
    build_block_entity_mesh_into(
        instances,
        uvs,
        time,
        game_time,
        &mut vertices,
        &mut indices,
        &mut portal_aux,
    );
    BlockEntityMesh {
        vertices,
        indices,
        portal_aux,
    }
}

/// Variante réutilisable de [`build_block_entity_mesh`] : vide et remplit les
/// trois tampons fournis (capacités conservées). Chaque instance écrit
/// directement à la suite des précédentes, sans `Vec` temporaire par entité
/// ni recopie des indices.
#[allow(clippy::too_many_arguments)]
pub fn build_block_entity_mesh_into(
    instances: &[BlockEntityInstance],
    uvs: &UvMap,
    time: f32,
    game_time: f32,
    vertices: &mut Vec<BlockEntityVertex>,
    indices: &mut Vec<u32>,
    portal_aux: &mut Vec<EndPortalAuxVertex>,
) {
    vertices.clear();
    indices.clear();
    portal_aux.clear();
    for instance in instances {
        block_entity_vertices_into(
            instance,
            uvs,
            time,
            game_time,
            vertices,
            indices,
            portal_aux,
        );
    }
    debug_assert_eq!(portal_aux.len(), vertices.len());
}

/// Géométrie d'une instance.
pub fn block_entity_vertices(
    instance: &BlockEntityInstance,
    uvs: &UvMap,
    time: f32,
) -> (Vec<BlockEntityVertex>, Vec<u32>) {
    let (v, i, _) = block_entity_vertices_with_aux(instance, uvs, time);
    (v, i)
}

fn block_entity_vertices_with_aux(
    instance: &BlockEntityInstance,
    uvs: &UvMap,
    time: f32,
) -> (Vec<BlockEntityVertex>, Vec<u32>, Vec<EndPortalAuxVertex>) {
    let mut out = Vec::new();
    let mut idx = Vec::new();
    let mut aux = Vec::new();
    block_entity_vertices_into(instance, uvs, time, 0.0, &mut out, &mut idx, &mut aux);
    (out, idx, aux)
}

/// Ajoute la géométrie d'une instance à la suite des tampons fournis.
#[allow(clippy::too_many_arguments)]
fn block_entity_vertices_into(
    instance: &BlockEntityInstance,
    uvs: &UvMap,
    time: f32,
    game_time: f32,
    mut out: &mut Vec<BlockEntityVertex>,
    mut idx: &mut Vec<u32>,
    mut aux: &mut Vec<EndPortalAuxVertex>,
) {
    let vertex_start = out.len();
    let aux_start = aux.len();
    let world = world_transform(instance.position, instance.yaw);
    match &instance.kind {
        BlockEntityInstanceKind::Chest { variant, lid_angle } => {
            push_chest(
                &mut out,
                &mut idx,
                *variant,
                ChestSide::Single,
                *lid_angle,
                &world,
                uvs,
            );
        }
        BlockEntityInstanceKind::DoubleChest {
            variant,
            lid_angle,
            side,
        } => {
            // `ChestBlock.getConnectedDirection` : pour un coffre orienté
            // **sud**, la moitié `LEFT` a son partenaire à l'ouest, donc c'est
            // le bloc **est**. L'app étiquette toujours ouest=Left / est=Right
            // (`build_block_entity_render_data`) : on inverse pour le sud.
            // Nord (180°) est déjà correct ; est/ouest ne forment pas de paire
            // sur l'axe X dans ce moteur.
            let yaw = instance.yaw.rem_euclid(360.0);
            let side = if yaw.abs() < 0.5 {
                side.opposite()
            } else {
                *side
            };
            push_chest(&mut out, &mut idx, *variant, side, *lid_angle, &world, uvs);
        }
        BlockEntityInstanceKind::Sign {
            wood,
            front,
            back,
            standing,
        } => {
            push_sign(
                &mut out,
                &mut idx,
                *wood,
                *standing,
                instance.yaw,
                front,
                back,
                &world,
                uvs,
            );
        }
        BlockEntityInstanceKind::HangingSign {
            wood,
            front,
            back,
            wall,
            attached,
        } => {
            push_hanging_sign(
                &mut out,
                &mut idx,
                *wood,
                *wall,
                *attached,
                instance.yaw,
                front,
                back,
                &world,
                uvs,
            );
        }
        BlockEntityInstanceKind::Banner {
            base_color,
            patterns,
            standing,
        } => {
            push_banner(
                &mut out,
                &mut idx,
                *base_color,
                patterns,
                *standing,
                instance.yaw,
                &world,
                uvs,
                time,
                instance.position,
            );
        }
        BlockEntityInstanceKind::Bed { color, head } => {
            push_bed(&mut out, &mut idx, *color, *head, instance.yaw, &world, uvs);
        }
        BlockEntityInstanceKind::Skull {
            kind,
            wall,
            animation,
        } => {
            push_skull(
                &mut out,
                &mut idx,
                *kind,
                *wall,
                instance.yaw,
                *animation,
                &world,
                uvs,
            );
        }
        BlockEntityInstanceKind::Beacon {
            beam_height,
            color,
            sections,
        } => {
            push_beacon(
                &mut out,
                &mut idx,
                *beam_height,
                *color,
                sections,
                time,
                &world,
                uvs,
            );
        }
        BlockEntityInstanceKind::Conduit {
            active,
            eye_open,
            tick_count,
            active_rotation,
            camera_yaw,
            camera_pitch,
        } => {
            push_conduit(
                &mut out,
                &mut idx,
                *active,
                *eye_open,
                *tick_count,
                *active_rotation,
                *camera_yaw,
                *camera_pitch,
                time,
                &world,
                uvs,
            );
        }
        BlockEntityInstanceKind::Book {
            time: book_time,
            rot,
            o_rot,
            flip,
            o_flip,
            open,
            o_open,
        } => {
            push_book(
                &mut out,
                &mut idx,
                *book_time,
                *rot,
                *o_rot,
                *flip,
                *o_flip,
                *open,
                *o_open,
                time,
                &world,
                uvs,
            );
        }
        BlockEntityInstanceKind::Bell { swing, axis } => {
            push_bell(&mut out, &mut idx, *swing, *axis, &world, uvs);
        }
        BlockEntityInstanceKind::Shulker { color, facing, peek } => {
            push_shulker(&mut out, &mut idx, *color, *facing, *peek, &world, uvs);
        }
        BlockEntityInstanceKind::Campfire { soul, lit, items } => {
            push_campfire(
                &mut out, &mut idx, *soul, *lit, items, time, &world, uvs,
            );
        }
        BlockEntityInstanceKind::Spawner { spin } => {
            push_spawner(&mut out, &mut idx, *spin, &world, uvs);
        }
        BlockEntityInstanceKind::EndPortal => {
            push_end_portal(&mut out, &mut idx, &mut aux, &world, uvs);
        }
        BlockEntityInstanceKind::EndGateway {
            age,
            teleport_cooldown,
            faces,
        } => {
            push_end_gateway(
                &mut out,
                &mut idx,
                &mut aux,
                *age,
                *teleport_cooldown,
                *faces,
                time,
                &world,
                uvs,
            );
        }
        BlockEntityInstanceKind::MovingPiston {
            block_id,
            head,
            sticky,
            short,
        } => {
            push_moving_piston(
                &mut out, &mut idx, *block_id, *head, *sticky, *short, &world, uvs,
            );
        }
        BlockEntityInstanceKind::Structure {
            mode,
            offset,
            size,
            show_bounding_box,
        } => {
            push_structure_indicator(
                &mut out,
                &mut idx,
                *mode,
                *offset,
                *size,
                *show_bounding_box,
                &world,
                uvs,
            );
        }
        BlockEntityInstanceKind::DecoratedPot {
            back,
            left,
            right,
            front,
        } => {
            push_decorated_pot(
                &mut out,
                &mut idx,
                back,
                left,
                right,
                front,
                &world,
                uvs,
            );
        }
        BlockEntityInstanceKind::LecternBook => {
            push_lectern_book(&mut out, &mut idx, &world, uvs);
        }
        BlockEntityInstanceKind::Brushable {
            item,
            dusted,
            hit_direction,
        } => {
            push_brushable(
                &mut out,
                &mut idx,
                *item,
                *dusted,
                *hit_direction,
                &world,
                uvs,
            );
        }
    }
    // Lightmap : lumière du bloc de la block entity sur tous ses sommets.
    // Le texte lumineux (`glowing_text`) est marqué par `GLOW_LIGHT` et reste
    // en plein jour (`15728880` dans `SignRenderer.renderSignText`).
    for v in &mut out[vertex_start..] {
        if v.light == GLOW_LIGHT {
            v.light = [15.0, 15.0];
        } else {
            v.light = instance.light;
        }
    }
    // Les autres block entities n'ont pas d'attributs `end_portal` : on
    // complète avec des zéros pour garder l'alignement 1:1 avec `out`.
    if aux.len() == aux_start {
        aux.resize(out.len(), EndPortalAuxVertex::default());
    }
    // `GameTime` n'est connu qu'ici (uniform Vanilla) : on l'écrit sur les
    // seuls sommets du shader `end_portal`.
    for vertex_aux in &mut aux[aux_start..] {
        if vertex_aux.layers > 0.0 {
            vertex_aux.game_time = game_time;
        }
    }
    debug_assert_eq!(aux.len(), out.len());
}

// ── Transformations / primitives ────────────────────────────────────────────

/// `T(position + 0.5, position.y, position.z + 0.5) · Ry(yaw) · T(-0.5, 0, -0.5)`
/// (la rotation se fait autour du centre du bloc).
pub fn world_transform(position: [f32; 3], yaw_deg: f32) -> Matrix4<f32> {
    Matrix4::from_translation(cgmath::vec3(
        position[0] + 0.5,
        position[1],
        position[2] + 0.5,
    )) * Matrix4::from_angle_y(Rad(yaw_deg.to_radians()))
        * Matrix4::from_translation(cgmath::vec3(-0.5, 0.0, -0.5))
}

fn transform_point(m: &Matrix4<f32>, p: [f32; 3]) -> [f32; 3] {
    let q = m.transform_point(Point3::new(p[0], p[1], p[2]));
    [q.x, q.y, q.z]
}

fn rotate_x(pivot: [f32; 3], angle: f32) -> Matrix4<f32> {
    Matrix4::from_translation(cgmath::vec3(pivot[0], pivot[1], pivot[2]))
        * Matrix4::from_angle_x(Rad(angle))
        * Matrix4::from_translation(cgmath::vec3(-pivot[0], -pivot[1], -pivot[2]))
}

fn rotate_y(pivot: [f32; 3], angle: f32) -> Matrix4<f32> {
    Matrix4::from_translation(cgmath::vec3(pivot[0], pivot[1], pivot[2]))
        * Matrix4::from_angle_y(Rad(angle))
        * Matrix4::from_translation(cgmath::vec3(-pivot[0], -pivot[1], -pivot[2]))
}

fn rotate_z(pivot: [f32; 3], angle: f32) -> Matrix4<f32> {
    Matrix4::from_translation(cgmath::vec3(pivot[0], pivot[1], pivot[2]))
        * Matrix4::from_angle_z(Rad(angle))
        * Matrix4::from_translation(cgmath::vec3(-pivot[0], -pivot[1], -pivot[2]))
}

/// Rotation d'angle `angle` (radians) autour d'un axe passant par `pivot`.
fn rotate_axis(pivot: [f32; 3], axis: [f32; 3], angle: f32) -> Matrix4<f32> {
    use cgmath::InnerSpace;
    let axis = cgmath::vec3(axis[0], axis[1], axis[2]).normalize();
    Matrix4::from_translation(cgmath::vec3(pivot[0], pivot[1], pivot[2]))
        * Matrix4::from_axis_angle(axis, Rad(angle))
        * Matrix4::from_translation(cgmath::vec3(-pivot[0], -pivot[1], -pivot[2]))
}

/// `T(pivot) · R · C` : pose d'un `ModelPart` Vanilla (translation du pivot
/// puis rotation, appliquées aux coordonnées **locales** du cube).
fn part_rotation(pivot: [f32; 3], rot: Matrix4<f32>) -> Matrix4<f32> {
    Matrix4::from_translation(cgmath::vec3(pivot[0], pivot[1], pivot[2])) * rot
}

/// Convertit une UV en texels du sprite en UV d'atlas.
fn map_uv(rect: UvRect, u: f32, v: f32, tex_w: f32, tex_h: f32) -> [f32; 2] {
    let tu = if tex_w > 0.0 { u / tex_w } else { 0.0 };
    let tv = if tex_h > 0.0 { v / tex_h } else { 0.0 };
    [
        rect.u_min + tu * (rect.u_max - rect.u_min),
        rect.v_min + tv * (rect.v_max - rect.v_min),
    ]
}

/// Décalage vertical cyclique dans une région d'atlas (textures animées :
/// beacon, flammes, portail…). `offset` est en unités de sprite (0..1).
fn scroll_uv(rect: UvRect, u: f32, v: f32, offset: f32) -> [f32; 2] {
    let local_v = (v + offset).rem_euclid(1.0);
    [
        rect.u_min + u.clamp(0.0, 1.0) * (rect.u_max - rect.u_min),
        rect.v_min + local_v * (rect.v_max - rect.v_min),
    ]
}

fn push_quad(
    out: &mut Vec<BlockEntityVertex>,
    idx: &mut Vec<u32>,
    corners: [[f32; 3]; 4],
    uvs: [[f32; 2]; 4],
    transform: &Matrix4<f32>,
    tint: [f32; 4],
) {
    push_quad_light(out, idx, corners, uvs, transform, tint, [0.0, 15.0]);
}

/// Quad avec lightmap imposée (texte lumineux : `[15, 15]`).
#[allow(clippy::too_many_arguments)]
fn push_quad_light(
    out: &mut Vec<BlockEntityVertex>,
    idx: &mut Vec<u32>,
    corners: [[f32; 3]; 4],
    uvs: [[f32; 2]; 4],
    transform: &Matrix4<f32>,
    tint: [f32; 4],
    light: [f32; 2],
) {
    let base = out.len() as u32;
    for i in 0..4 {
        out.push(BlockEntityVertex {
            position: transform_point(transform, corners[i]),
            uv: uvs[i],
            tint,
            // Valeur provisoire ; `block_entity_vertices` applique la lumière
            // de l'instance après construction.
            light,
        });
    }
    idx.extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
}

/// Rectangle UV de chaque face d'une boîte (dépliage Vanilla), en texels :
/// ordre `[Down, Up, West, North, East, South]`.
fn box_uv_rects(tex_offs: [f32; 2], size: [f32; 3]) -> [[f32; 4]; 6] {
    let [u, v] = tex_offs;
    let [w, h, d] = size;
    [
        [u + d, u + d + w, v, v + d],
        [u + d + w, u + d + 2.0 * w, v, v + d],
        [u, u + d, v + d, v + d + h],
        [u + d, u + d + w, v + d, v + d + h],
        [u + d + w, u + d + w + d, v + d, v + d + h],
        [u + d + w + d, u + d + w + d + w, v + d, v + d + h],
    ]
}

/// Sentinelle de lumière des sommets de texte lumineux (remplacée par
/// `[15, 15]` en fin de construction).
const GLOW_LIGHT: [f32; 2] = [-1.0, -1.0];

/// Émet une boîte texturée. `tex_offs`/`tex_size` sont en texels du sprite
/// (l'UI utilise `size` en blocs, converti en texels pour le dépliage UV).
#[allow(clippy::too_many_arguments)]
fn push_box(
    out: &mut Vec<BlockEntityVertex>,
    idx: &mut Vec<u32>,
    min: [f32; 3],
    max: [f32; 3],
    tex_offs: [f32; 2],
    tex_size: [f32; 2],
    rect: UvRect,
    transform: &Matrix4<f32>,
    tint: [f32; 4],
) {
    let size_px = [
        (max[0] - min[0]) * UNITS_PER_BLOCK,
        (max[1] - min[1]) * UNITS_PER_BLOCK,
        (max[2] - min[2]) * UNITS_PER_BLOCK,
    ];
    push_box_sized(
        out, idx, min, max, tex_offs, tex_size, size_px, rect, transform, tint,
    );
}

/// Boîte dont les dimensions **UV** (en texels du modèle, avant mise à
/// l'échelle) diffèrent des dimensions monde : panneaux et bannières sont
/// modélisés en texels puis rendus à l'échelle 2/3 (`SignRenderer`,
/// `BannerRenderer`).
#[allow(clippy::too_many_arguments)]
fn push_box_sized(
    out: &mut Vec<BlockEntityVertex>,
    idx: &mut Vec<u32>,
    min: [f32; 3],
    max: [f32; 3],
    tex_offs: [f32; 2],
    tex_size: [f32; 2],
    size_px: [f32; 3],
    rect: UvRect,
    transform: &Matrix4<f32>,
    tint: [f32; 4],
) {
    let (x0, x1) = (min[0], max[0]);
    let (y0, y1) = (min[1], max[1]);
    let (z0, z1) = (min[2], max[2]);
    let uv_rects = box_uv_rects(tex_offs, size_px);
    // Évite tout débordement hors du sprite d'atlas (les petites textures de
    // conduit/spawner ont un dépliage plus large que leur taille réelle).
    let tex_w = tex_size[0].max(tex_offs[0] + 2.0 * (size_px[0] + size_px[2]));
    let tex_h = tex_size[1].max(tex_offs[1] + size_px[2] + size_px[1]);

    // Face -Y.
    push_box_face(
        out,
        idx,
        &uv_rects[0],
        tex_w,
        tex_h,
        rect,
        [[x0, y0, z0], [x1, y0, z0], [x1, y0, z1], [x0, y0, z1]],
        false,
        transform,
        tint,
    );
    // Face +Y.
    push_box_face(
        out,
        idx,
        &uv_rects[1],
        tex_w,
        tex_h,
        rect,
        [[x0, y1, z1], [x1, y1, z1], [x1, y1, z0], [x0, y1, z0]],
        false,
        transform,
        tint,
    );
    // Face -X.
    push_box_face(
        out,
        idx,
        &uv_rects[2],
        tex_w,
        tex_h,
        rect,
        [[x0, y0, z0], [x0, y0, z1], [x0, y1, z1], [x0, y1, z0]],
        true,
        transform,
        tint,
    );
    // Face -Z.
    push_box_face(
        out,
        idx,
        &uv_rects[3],
        tex_w,
        tex_h,
        rect,
        [[x1, y0, z0], [x0, y0, z0], [x0, y1, z0], [x1, y1, z0]],
        true,
        transform,
        tint,
    );
    // Face +X.
    push_box_face(
        out,
        idx,
        &uv_rects[4],
        tex_w,
        tex_h,
        rect,
        [[x1, y0, z1], [x1, y0, z0], [x1, y1, z0], [x1, y1, z1]],
        true,
        transform,
        tint,
    );
    // Face +Z.
    push_box_face(
        out,
        idx,
        &uv_rects[5],
        tex_w,
        tex_h,
        rect,
        [[x0, y0, z1], [x1, y0, z1], [x1, y1, z1], [x0, y1, z1]],
        true,
        transform,
        tint,
    );
}

/// Émet une face de boîte : `side=true` signifie que les coins bas/haut sont
/// aux indices 0/1 et 2/3 (v1 en bas, v0 en haut) ; sinon les UV sont mis à
/// plat (faces horizontales).
#[allow(clippy::too_many_arguments)]
fn push_box_face(
    out: &mut Vec<BlockEntityVertex>,
    idx: &mut Vec<u32>,
    uv_rect: &[f32; 4],
    tex_w: f32,
    tex_h: f32,
    atlas: UvRect,
    corners: [[f32; 3]; 4],
    side: bool,
    transform: &Matrix4<f32>,
    tint: [f32; 4],
) {
    let [u0, u1, v0, v1] = *uv_rect;
    let uvs = if side {
        [
            map_uv(atlas, u0, v1, tex_w, tex_h),
            map_uv(atlas, u1, v1, tex_w, tex_h),
            map_uv(atlas, u1, v0, tex_w, tex_h),
            map_uv(atlas, u0, v0, tex_w, tex_h),
        ]
    } else {
        [
            map_uv(atlas, u0, v0, tex_w, tex_h),
            map_uv(atlas, u1, v0, tex_w, tex_h),
            map_uv(atlas, u1, v1, tex_w, tex_h),
            map_uv(atlas, u0, v1, tex_w, tex_h),
        ]
    };
    push_quad(out, idx, corners, uvs, transform, tint);
}

const WHITE: [f32; 4] = [1.0, 1.0, 1.0, 1.0];

/// Textures (top, side, bottom) d'un bloc déplacé par piston.
///
/// Les blocs pleins sont couverts par l'atlas bloc (`block_atlas_uv`) ; sinon
/// on retombe sur la texture `block/<nom>` du même atlas. Aucune valeur
/// inventée : atlas absent → repli documenté de [`resolve_uv`].
fn moving_block_textures(
    block_id: u16,
    uvs: &UvMap,
) -> [UvRect; 3] {
    let name = crate::minecraft_data::block_name(block_id);
    let by_name = resolve_uv(uvs, &format!("minecraft_textures_block_{}", name));
    [
        crate::world::mesher::block_atlas_uv(block_id, "top").unwrap_or(by_name),
        crate::world::mesher::block_atlas_uv(block_id, "side").unwrap_or(by_name),
        crate::world::mesher::block_atlas_uv(block_id, "bottom").unwrap_or(by_name),
    ]
}

/// Émet les 6 faces d'une boîte avec un rectangle d'atlas **par face**.
/// Ordre des rectangles : `[Down, Up, West, North, East, South]` (même
/// convention que [`box_uv_rects`]). UV pleines (0..16) sur chaque face.
fn push_textured_box(
    out: &mut Vec<BlockEntityVertex>,
    idx: &mut Vec<u32>,
    min: [f32; 3],
    max: [f32; 3],
    rects: [UvRect; 6],
    transform: &Matrix4<f32>,
) {
    let (x0, y0, z0) = (min[0], min[1], min[2]);
    let (x1, y1, z1) = (max[0], max[1], max[2]);
    let uv = [0.0, 0.0, 16.0, 16.0];
    // -Y
    push_box_face(
        out,
        idx,
        &uv,
        16.0,
        16.0,
        rects[0],
        [[x0, y0, z0], [x1, y0, z0], [x1, y0, z1], [x0, y0, z1]],
        false,
        transform,
        WHITE,
    );
    // +Y
    push_box_face(
        out,
        idx,
        &uv,
        16.0,
        16.0,
        rects[1],
        [[x0, y1, z1], [x1, y1, z1], [x1, y1, z0], [x0, y1, z0]],
        false,
        transform,
        WHITE,
    );
    // -X
    push_box_face(
        out,
        idx,
        &uv,
        16.0,
        16.0,
        rects[2],
        [[x0, y0, z0], [x0, y0, z1], [x0, y1, z1], [x0, y1, z0]],
        true,
        transform,
        WHITE,
    );
    // -Z
    push_box_face(
        out,
        idx,
        &uv,
        16.0,
        16.0,
        rects[3],
        [[x1, y0, z0], [x0, y0, z0], [x0, y1, z0], [x1, y1, z0]],
        true,
        transform,
        WHITE,
    );
    // +X
    push_box_face(
        out,
        idx,
        &uv,
        16.0,
        16.0,
        rects[4],
        [[x1, y0, z1], [x1, y0, z0], [x1, y1, z0], [x1, y1, z1]],
        true,
        transform,
        WHITE,
    );
    // +Z
    push_box_face(
        out,
        idx,
        &uv,
        16.0,
        16.0,
        rects[5],
        [[x0, y0, z1], [x1, y0, z1], [x1, y1, z1], [x0, y1, z1]],
        true,
        transform,
        WHITE,
    );
}

/// Bloc déplacé (`PistonHeadRenderer`) : cube texturé du bloc, ou tête de
/// piston (plateau + tige de `template_piston_head`).
/// Indicateur d'un bloc de structure : petit marqueur de mode (cube plein à la
/// position du bloc) + arêtes de la boîte `offset..offset+size` quand
/// `showBoundingBox` est actif (`StructureBlockRenderer`).
#[allow(clippy::too_many_arguments)]
fn push_structure_indicator(
    out: &mut Vec<BlockEntityVertex>,
    idx: &mut Vec<u32>,
    mode: StructureModeRender,
    offset: [i32; 3],
    size: [i32; 3],
    show_bounding_box: bool,
    transform: &Matrix4<f32>,
    uvs: &UvMap,
) {
    let rect = resolve_uv(uvs, FALLBACK_TEXTURE);
    let tint = mode.color();
    // Marqueur de mode : petit cube au centre du bloc.
    push_box(
        out,
        idx,
        [0.44, 0.44, 0.44],
        [0.56, 0.56, 0.56],
        [0.0, 0.0],
        [16.0, 16.0],
        rect,
        transform,
        tint,
    );
    if !show_bounding_box || size.iter().any(|&s| s <= 0) {
        return;
    }
    let min = [
        offset[0] as f32,
        offset[1] as f32,
        offset[2] as f32,
    ];
    let max = [
        (offset[0] + size[0]) as f32,
        (offset[1] + size[1]) as f32,
        (offset[2] + size[2]) as f32,
    ];
    let t = 0.025;
    let mut edge = |a: [f32; 3], b: [f32; 3]| {
        let lo = [a[0].min(b[0]), a[1].min(b[1]), a[2].min(b[2])];
        let hi = [a[0].max(b[0]), a[1].max(b[1]), a[2].max(b[2])];
        let thin = [
            (hi[0] - lo[0]).abs() < 1e-6,
            (hi[1] - lo[1]).abs() < 1e-6,
            (hi[2] - lo[2]).abs() < 1e-6,
        ];
        let mut lo = lo;
        let mut hi = hi;
        for axis in 0..3 {
            if thin[axis] {
                lo[axis] -= t;
                hi[axis] += t;
            }
        }
        push_box(
            out,
            idx,
            lo,
            hi,
            [0.0, 0.0],
            [16.0, 16.0],
            rect,
            transform,
            tint,
        );
    };
    let corners = [
        [min[0], min[1], min[2]],
        [max[0], min[1], min[2]],
        [min[0], max[1], min[2]],
        [max[0], max[1], min[2]],
        [min[0], min[1], max[2]],
        [max[0], min[1], max[2]],
        [min[0], max[1], max[2]],
        [max[0], max[1], max[2]],
    ];
    let edges = [
        (0, 1),
        (2, 3),
        (4, 5),
        (6, 7),
        (0, 2),
        (1, 3),
        (4, 6),
        (5, 7),
        (0, 4),
        (1, 5),
        (2, 6),
        (3, 7),
    ];
    for (a, b) in edges {
        edge(corners[a], corners[b]);
    }
}

fn push_moving_piston(
    out: &mut Vec<BlockEntityVertex>,
    idx: &mut Vec<u32>,
    block_id: u16,
    head: bool,
    sticky: bool,
    short: bool,
    world: &Matrix4<f32>,
    uvs: &UvMap,
) {
    if !head {
        let [top, side, bottom] = moving_block_textures(block_id, uvs);
        push_textured_box(
            out,
            idx,
            [0.0, 0.0, 0.0],
            [1.0, 1.0, 1.0],
            [bottom, top, side, side, side, side],
            world,
        );
        return;
    }
    // `template_piston_head` : plateau 16×16×4 (face nord = plateau, face sud
    // = face non collante) + tige 4×4×16 centrée, de z=4 à z=20.
    let platform = resolve_uv(
        uvs,
        if sticky {
            "minecraft_textures_block_piston_top_sticky"
        } else {
            "minecraft_textures_block_piston_top"
        },
    );
    let unsticky = resolve_uv(uvs, "minecraft_textures_block_piston_top");
    let side = resolve_uv(uvs, "minecraft_textures_block_piston_side");
    push_textured_box(
        out,
        idx,
        [0.0, 0.0, 0.0],
        [1.0, 1.0, 0.25],
        [side, side, side, platform, side, unsticky],
        world,
    );
    push_textured_box(
        out,
        idx,
        [0.375, 0.375, 0.25],
        [0.625, 0.625, if short { 1.0 } else { 1.25 }],
        [side; 6],
        world,
    );
}


// ── Constructeurs par type ──────────────────────────────────────────────────

/// **Pot décoré** (`DecoratedPotRenderer.renderSide`) : une face par texture de
/// motif. Le modèle de bloc (`pot_code_model`) dessine le col, les plans et les
/// quatre faces **briques** ; ce BER ne superpose que les faces personnalisées,
/// décalées d'un vingtième de texel vers l'extérieur pour éviter le z-fighting.
///
/// Géométrie : `addBox(0,0,0, 14,16,0)` avec uniquement la face NORTH, puis
/// `PartPose.offsetAndRotation` du renderer Vanilla (front/back/left/right).
fn push_decorated_pot(
    out: &mut Vec<BlockEntityVertex>,
    idx: &mut Vec<u32>,
    back: &str,
    left: &str,
    right: &str,
    front: &str,
    world: &Matrix4<f32>,
    uvs: &UvMap,
) {
    /// Décalage vers l'extérieur, en blocs (0,05 texel).
    const OUT: f32 = 0.05 / 16.0;
    // (texture, offset en texels, rx, ry, rz, normale extérieure locale).
    let faces = [
        (front, [1.0, 16.0, 15.0], 180.0f32, 0.0f32, 0.0f32, [0.0f32, 1.0f32]),
        (back, [15.0, 16.0, 1.0], 0.0, 0.0, 180.0, [0.0, -1.0]),
        (left, [1.0, 16.0, 1.0], 0.0, -90.0, 180.0, [-1.0, 0.0]),
        (right, [15.0, 16.0, 15.0], 0.0, 90.0, 180.0, [1.0, 0.0]),
    ];
    for (pattern, offset, rx, ry, rz, [out_x, out_z]) in faces {
        if pattern == "decorated_pot_side" {
            continue; // brique : déjà dessinée par le modèle de bloc
        }
        let local = Matrix4::from_scale(1.0 / 16.0)
            * Matrix4::from_translation(cgmath::Vector3::new(
                offset[0], offset[1], offset[2],
            ))
            * Matrix4::from_angle_z(Rad(rz.to_radians()))
            * Matrix4::from_angle_y(Rad(ry.to_radians()))
            * Matrix4::from_angle_x(Rad(rx.to_radians()));
        let m = *world
            * Matrix4::from_translation(cgmath::Vector3::new(out_x * OUT, 0.0, out_z * OUT))
            * local;
        let texture = format!("minecraft_textures_entity_decorated_pot_{pattern}");
        let atlas = resolve_uv(uvs, &texture);
        // Face NORTH du cube `addBox(0,0,0,14,16,0)` : l'image couvre les
        // texels u = 1..15 (bord transparent de 1 px) et v = 0..16.
        push_box_face(
            out,
            idx,
            &[1.0, 15.0, 0.0, 16.0],
            16.0,
            16.0,
            atlas,
            [
                [14.0, 0.0, 0.0],
                [0.0, 0.0, 0.0],
                [0.0, 16.0, 0.0],
                [14.0, 16.0, 0.0],
            ],
            true,
            &m,
            WHITE,
        );
    }
}

/// Coffre simple ou moitié de coffre double.
///
/// Références : `ChestRenderer.createSingleBodyLayer`,
/// `createDoubleBodyRightLayer`, `createDoubleBodyLeftLayer`.
/// Les cubes sont exprimés en texels/16 (`addBox`) et la charnière du couvercle
/// est `PartPose.offset(0, 9, 1)`.
///
/// **Pas de double rendu** : les blocs `BlockEntityRenderer` (coffres,
/// shulker, conduit, panneaux, bannières, crânes) sont exclus du maillage
/// statique par `world::block_model::uses_block_entity_renderer` (le mesher
/// n'émet pas leur `code_model`) : cette passe est l'unique source de leur
/// géométrie, comme en Vanilla (`builtin/entity`). Le `code_model` reste
/// utilisé pour les icônes d'item (`render/item_atlas`) et les wagonnets.
#[allow(clippy::too_many_arguments)]
fn push_chest(
    out: &mut Vec<BlockEntityVertex>,
    idx: &mut Vec<u32>,
    variant: ChestVariant,
    side: ChestSide,
    lid_angle: f32,
    world: &Matrix4<f32>,
    uvs: &UvMap,
) {
    let rect = resolve_uv(uvs, variant.texture_name());
    let tex = [64.0, 64.0];
    let px = |v: f32| v / 16.0;
    // (caisse, couvercle, loquet) : coordonnées `addBox` Vanilla.
    let (bottom, lid_box, lock) = match side {
        ChestSide::Single => (
            ([1.0, 0.0, 1.0], [15.0, 10.0, 15.0]),
            ([1.0, 0.0, 0.0], [15.0, 5.0, 14.0]),
            ([7.0, -2.0, 14.0], [9.0, 2.0, 15.0]),
        ),
        ChestSide::Left => (
            ([0.0, 0.0, 1.0], [15.0, 10.0, 15.0]),
            ([0.0, 0.0, 0.0], [15.0, 5.0, 14.0]),
            ([0.0, -2.0, 14.0], [1.0, 2.0, 15.0]),
        ),
        ChestSide::Right => (
            ([1.0, 0.0, 1.0], [16.0, 10.0, 15.0]),
            ([1.0, 0.0, 0.0], [16.0, 5.0, 14.0]),
            ([15.0, -2.0, 14.0], [16.0, 2.0, 15.0]),
        ),
    };
    // Caisse (texOffs 0,19).
    push_box(
        out,
        idx,
        [px(bottom.0[0]), px(bottom.0[1]), px(bottom.0[2])],
        [px(bottom.1[0]), px(bottom.1[1]), px(bottom.1[2])],
        [0.0, 19.0],
        tex,
        rect,
        world,
        WHITE,
    );
    // Couvercle (texOffs 0,0) + loquet, décalés par `PartPose.offset(0, 9, 1)`
    // puis tournés autour de la charnière arrière.
    let hinge = [0.5, px(9.0), px(1.0)];
    let lid = *world * rotate_x(hinge, -lid_angle);
    let pivot_y = 9.0;
    let pivot_z = 1.0;
    for (min, max) in [lid_box, lock] {
        push_box(
            out,
            idx,
            [px(min[0]), px(min[1] + pivot_y), px(min[2] + pivot_z)],
            [px(max[0]), px(max[1] + pivot_y), px(max[2] + pivot_z)],
            [0.0, 0.0],
            tex,
            rect,
            &lid,
            WHITE,
        );
    }
}

/// Panneau debout ou mural.
///
/// Références : `SignRenderer.createSignLayer` (planche 24×12×2 `texOffs(0,0)`,
/// poteau 2×14×2 `texOffs(0,14)`), `translateSign` (`T(0.5, 0.5, 0.5)`,
/// échelle `2/3`, translation murale `(0, -0.3125, -0.4375)` et poteau masqué),
/// `renderSignText` (`TEXT_OFFSET (0, 1/3, 7/150)`, échelle texte `1/64 · 2/3`,
/// lignes espacées de 10 texels).
#[allow(clippy::too_many_arguments)]
fn push_sign(
    out: &mut Vec<BlockEntityVertex>,
    idx: &mut Vec<u32>,
    wood: SignWood,
    standing: bool,
    yaw: f32,
    front: &SignText,
    back: &SignText,
    world: &Matrix4<f32>,
    uvs: &UvMap,
) {
    let rect = resolve_uv(uvs, wood.texture_name());
    let tex = [64.0, 32.0];
    // `StandingSignBlock.getYRotationDegrees` = rotation·22.5°, rendu avec
    // `Ry(-rotation·22.5°)`. Le lacet fourni par l'app vaut `rotation·22.5°`
    // (convention MC) : on inverse le lacet pour les panneaux debout. Les
    // panneaux muraux passent déjà un lacet géométrique (`facing`).
    let world = if standing {
        *world * rotate_y([0.5, 0.0, 0.5], -2.0 * yaw.to_radians())
    } else {
        *world
    };
    let wall_shift = if standing {
        Matrix4::from_translation(cgmath::vec3(0.0, 0.0, 0.0))
    } else {
        Matrix4::from_translation(cgmath::vec3(0.0, -0.3125, -0.4375))
    };
    // `translateSign` : `T(0.5, 0.5, 0.5)` (le modèle est centré sur 0),
    // puis translation murale dans le repère tourné.
    let model_origin = world * Matrix4::from_translation(cgmath::vec3(0.5, 0.5, 0.5)) * wall_shift;
    let text_origin = world * Matrix4::from_translation(cgmath::vec3(0.0, 0.5, 0.0)) * wall_shift;
    // `scale(2/3, -2/3, -2/3)` de `renderSign`.
    let model = model_origin * Matrix4::from_nonuniform_scale(2.0 / 3.0, -2.0 / 3.0, -2.0 / 3.0);
    // Planche (24×12×2 texels).
    push_box_sized(
        out,
        idx,
        [-12.0 / 16.0, -14.0 / 16.0, -1.0 / 16.0],
        [12.0 / 16.0, -2.0 / 16.0, 1.0 / 16.0],
        [0.0, 0.0],
        tex,
        [24.0, 12.0, 2.0],
        rect,
        &model,
        WHITE,
    );
    if standing {
        // Poteau (2×14×2 texels).
        push_box_sized(
            out,
            idx,
            [-1.0 / 16.0, -2.0 / 16.0, -1.0 / 16.0],
            [1.0 / 16.0, 12.0 / 16.0, 1.0 / 16.0],
            [0.0, 14.0],
            tex,
            [2.0, 14.0, 2.0],
            rect,
            &model,
            WHITE,
        );
    }

    // Texte recto (glyphes bitmap de la police Vanilla).
    push_sign_text(out, idx, front, true, &text_origin, uvs);
    // Texte verso (miroir horizontal).
    push_sign_text(out, idx, back, false, &text_origin, uvs);
}

/// Panneau suspendu (`HangingSignRenderer`) : planche 14×10×2 `texOffs(0,12)`,
/// planchette murale 16×2×4 `texOffs(0,0)`, chaînes normales ou en V
/// (`attached`), et texte (échelle `0.9`, décalage `(0, -0.32, 0.073)`,
/// hauteur de ligne 9, largeur max 60 px).
///
/// Références : `HangingSignRenderer.translateSign` (`T(0.5, 0.9375, 0.5)`,
/// `Ry(-getYRotationDegrees)`, `T(0, -0.3125, 0)`), `renderSignModel`
/// (`scale(1, -1, -1)`), `renderSignText` (`f = 0.015625 × 0.9`,
/// `TEXT_OFFSET = (0, -0.32, 0.073)`, `getTextLineHeight = 9`,
/// `getMaxTextLineWidth = 60`).
#[allow(clippy::too_many_arguments)]
fn push_hanging_sign(
    out: &mut Vec<BlockEntityVertex>,
    idx: &mut Vec<u32>,
    wood: SignWood,
    wall: bool,
    attached: bool,
    yaw: f32,
    front: &SignText,
    back: &SignText,
    world: &Matrix4<f32>,
    uvs: &UvMap,
) {
    let rect = resolve_uv(uvs, wood.hanging_texture_name());
    let tex = [64.0, 32.0];
    // Même compensation que `push_sign` : l'app fournit `rotation × 22,5°`
    // pour un panneau de plafond, `facing_yaw` (déjà `-toYRot`) pour un mural.
    let world = if wall {
        *world
    } else {
        *world * rotate_y([0.5, 0.0, 0.5], -2.0 * yaw.to_radians())
    };
    let anchor = world
        * Matrix4::from_translation(cgmath::vec3(0.5, 0.9375, 0.5))
        * Matrix4::from_translation(cgmath::vec3(0.0, -0.3125, 0.0));
    let model = anchor * Matrix4::from_nonuniform_scale(1.0, -1.0, -1.0);
    // Planche.
    push_box_sized(
        out,
        idx,
        [-7.0 / 16.0, 0.0, -1.0 / 16.0],
        [7.0 / 16.0, 10.0 / 16.0, 1.0 / 16.0],
        [0.0, 12.0],
        tex,
        [14.0, 10.0, 2.0],
        rect,
        &model,
        WHITE,
    );
    if wall {
        // Planchette supérieure (`plank`).
        push_box_sized(
            out,
            idx,
            [-8.0 / 16.0, -6.0 / 16.0, -2.0 / 16.0],
            [8.0 / 16.0, -4.0 / 16.0, 2.0 / 16.0],
            [0.0, 0.0],
            tex,
            [16.0, 2.0, 4.0],
            rect,
            &model,
            WHITE,
        );
    }
    if wall || !attached {
        // 4 chaînes plates (`normalChains`) : 3×6×0, pivot ±5/16, ±45°.
        for (x, tex_off, y_rot) in [
            (-5.0 / 16.0, [0.0, 6.0], -std::f32::consts::FRAC_PI_4),
            (-5.0 / 16.0, [6.0, 6.0], std::f32::consts::FRAC_PI_4),
            (5.0 / 16.0, [0.0, 6.0], -std::f32::consts::FRAC_PI_4),
            (5.0 / 16.0, [6.0, 6.0], std::f32::consts::FRAC_PI_4),
        ] {
            let pose = Matrix4::from_translation(cgmath::vec3(x, -6.0 / 16.0, 0.0))
                * Matrix4::from_angle_y(Rad(y_rot));
            let transform = model * pose;
            push_box_sized(
                out,
                idx,
                [-1.5 / 16.0, 0.0, 0.0],
                [1.5 / 16.0, 6.0 / 16.0, 0.0],
                tex_off,
                tex,
                [3.0, 6.0, 0.0],
                rect,
                &transform,
                WHITE,
            );
        }
    } else {
        // Chaînes en V (`vChains`, panneau de plafond `attached=true`).
        push_box_sized(
            out,
            idx,
            [-6.0 / 16.0, -6.0 / 16.0, 0.0],
            [6.0 / 16.0, 0.0, 0.0],
            [14.0, 6.0],
            tex,
            [12.0, 6.0, 0.0],
            rect,
            &model,
            WHITE,
        );
    }
    let text_origin =
        world * Matrix4::from_translation(cgmath::vec3(0.0, 0.9375 - 0.3125 - 0.32, 0.0));
    push_hanging_sign_text(out, idx, front, true, &text_origin, uvs);
    push_hanging_sign_text(out, idx, back, false, &text_origin, uvs);
}

/// Texte d'un panneau suspendu (`HangingSignRenderer.renderSignText` via
/// [`SignRenderer.renderSignText`]) : échelle `0.9`, décalage `(0, -0.32,
/// 0.073)`, hauteur de ligne 9, largeur max 60 px.
#[allow(clippy::too_many_arguments)]
fn push_hanging_sign_text(
    out: &mut Vec<BlockEntityVertex>,
    idx: &mut Vec<u32>,
    text: &SignText,
    front: bool,
    origin: &Matrix4<f32>,
    uvs: &UvMap,
) {
    // Le décalage vertical `-0.32` est déjà replié dans `origin` par
    // `push_hanging_sign` ; `translateSignText` applique `TEXT_OFFSET` restant
    // `(0, 0, 0.073)` puis `scale(f, -f, f)` avec `f = 0.015625 × 0.9`.
    push_sign_text_quads(
        out,
        idx,
        text,
        front,
        origin,
        0.0,
        0.073,
        0.015625 * 0.9,
        9.0,
        60.0,
        uvs,
    );
}

/// `getSignTextRenderScale() = 0.6666667`, `TEXT_OFFSET = (0, 0.33333334,
/// 0.046666667)`, hauteur de ligne `10`, largeur max `90` (`SignRenderer` /
/// `SignBlockEntity`).
#[allow(clippy::too_many_arguments)]
fn push_sign_text(
    out: &mut Vec<BlockEntityVertex>,
    idx: &mut Vec<u32>,
    text: &SignText,
    front: bool,
    origin: &Matrix4<f32>,
    uvs: &UvMap,
) {
    push_sign_text_quads(
        out,
        idx,
        text,
        front,
        origin,
        0.33333334,
        7.0 / 150.0,
        0.015625 * (2.0 / 3.0),
        10.0,
        90.0,
        uvs,
    );
}

/// Premier glyphe de repli (`FontSet.computeBakedGlyph` → `SpecialGlyphs.MISSING`
/// / `?` ASCII) ; `None` si la table n'a aucun glyphe.
fn sign_glyph(
    glyphs: &GlyphMap,
    ch: char,
) -> Option<crate::render::gui::text::FontGlyph> {
    glyphs
        .get(&ch)
        .copied()
        .or_else(|| glyphs.get(&'?').copied())
}

/// Avance d'un caractère pour la police bitmap par défaut (largeur `Font.width`).
fn sign_glyph_advance(
    glyphs: &GlyphMap,
    ch: char,
) -> f32 {
    sign_glyph(glyphs, ch).map(|g| g.advance).unwrap_or(0.0)
}

/// Première ligne de `Font.split(message, maxWidth)` (`StringSplitter.
/// LineBreakFinder` + `splitLines(..., keepLeadingSpaces = false)`) : retourne
/// les caractères rendus et leur largeur cumulée en unités de police.
///
/// `LineBreakFinder` coupe sur un saut de ligne, sur le dernier espace si la largeur
/// dépasse `maxWidth`, sinon avant le caractère qui déborde ; le séparateur
/// coupé n'est pas dessiné.
fn sign_first_line(
    line: &str,
    max_width: f32,
    glyphs: &GlyphMap,
) -> (Vec<char>, f32) {
    let max = max_width.max(1.0);
    let chars: Vec<char> = line.chars().collect();
    let mut width = 0.0f32;
    let mut had_nonzero = false;
    let mut last_space: Option<usize> = None;
    let mut split = chars.len();
    for (i, &ch) in chars.iter().enumerate() {
        if ch == '\n' {
            split = i;
            break;
        }
        if ch == ' ' {
            last_space = Some(i);
        }
        let adv = sign_glyph_advance(glyphs, ch);
        width += adv;
        if had_nonzero && width > max {
            split = last_space.unwrap_or(i);
            break;
        }
        had_nonzero |= adv != 0.0;
    }
    let rendered = chars[..split].to_vec();
    let width = rendered
        .iter()
        .map(|&ch| sign_glyph_advance(glyphs, ch))
        .sum();
    (rendered, width)
}

/// Texte de panneau fidèle à `SignRenderer.renderSignText` : chaque glyphe est
/// un quad de la planche bitmap Vanilla (`font/ascii.png`, `accented.png`,
/// `nonlatin_european.png`), placé par `translateSignText` (`Ry(180°)` verso,
/// `TEXT_OFFSET`, `scale(f, -f, f)`) et la ligne centrée par `font.width / 2`.
///
/// Le texte lumineux (`hasGlowingText`) est en plein jour et porte le contour
/// `drawInBatch8xOutline` (8 copies décalées d'un pixel de police : crème
/// `0xFFF0EBCC` pour du noir, `couleur × 0.4` sinon). Hors glow, la teinte est
/// `couleur × 0.4` (`getDarkColor`).
#[allow(clippy::too_many_arguments)]
fn push_sign_text_quads(
    out: &mut Vec<BlockEntityVertex>,
    idx: &mut Vec<u32>,
    text: &SignText,
    front: bool,
    origin: &Matrix4<f32>,
    y_offset: f32,
    z_offset: f32,
    scale: f32,
    line_height: f32,
    max_width: f32,
    uvs: &UvMap,
) {
    let glyphs = crate::render::gui::text::cached_font_glyphs();
    let base = *origin * Matrix4::from_translation(cgmath::vec3(0.5, y_offset, 0.5));
    let anchor = if front {
        base
    } else {
        base * Matrix4::from_angle_y(Rad(std::f32::consts::PI))
    };
    let text_transform = anchor
        * Matrix4::from_translation(cgmath::vec3(0.0, 0.0, z_offset))
        * Matrix4::from_nonuniform_scale(scale, -scale, scale);
    let color = text.color;
    let dark = [
        color[0] * 0.4,
        color[1] * 0.4,
        color[2] * 0.4,
        color[3],
    ];
    let black = color[0] < 0.01 && color[1] < 0.01 && color[2] < 0.01;
    let tint = if text.glow { color } else { dark };
    let outline_tint = if black {
        [240.0 / 255.0, 235.0 / 255.0, 204.0 / 255.0, color[3]]
    } else {
        dark
    };
    let light = if text.glow { GLOW_LIGHT } else { [0.0, 15.0] };

    for (i, line) in text.lines.iter().enumerate() {
        let (chars, width) = sign_first_line(line, max_width, glyphs);
        if chars.is_empty() {
            continue;
        }
        // `float f = (float)(-this.font.width(...) / 2)` : division entière
        // Java après `ceil` de la largeur.
        let width_int = width.ceil() as i32;
        let mut x = -(width_int / 2) as f32;
        let line_y = i as f32 * line_height - 2.0 * line_height;
        for ch in chars {
            let Some(g) = sign_glyph(glyphs, ch) else {
                continue;
            };
            if !g.region.is_empty() && g.tex_size[0] > 0.0 && g.tex_size[1] > 0.0 {
                if let Some(rect) = uvs.get(g.region).copied() {
                    let u0 = rect.u_min
                        + (rect.u_max - rect.u_min) * (g.src[0] / g.tex_size[0]);
                    let u1 = rect.u_min
                        + (rect.u_max - rect.u_min)
                            * ((g.src[0] + g.src[2]) / g.tex_size[0]);
                    let v0 = rect.v_min
                        + (rect.v_max - rect.v_min) * (g.src[1] / g.tex_size[1]);
                    let v1 = rect.v_min
                        + (rect.v_max - rect.v_min)
                            * ((g.src[1] + g.src[3]) / g.tex_size[1]);
                    let glyph_uvs = [[u0, v0], [u0, v1], [u1, v1], [u1, v0]];
                    let x0 = x;
                    let x1 = x + g.size[0];
                    let y0 = line_y + g.y_offset;
                    let y1 = y0 + g.size[1];
                    if text.glow {
                        // `drawInBatch8xOutline` : 8 copies à ±1 px de police
                        // (`GlyphInfo.getShadowOffset`), dessinées avant le
                        // glyphe principal.
                        for dy in -1..=1 {
                            for dx in -1..=1 {
                                if dx == 0 && dy == 0 {
                                    continue;
                                }
                                let ox = dx as f32;
                                let oy = dy as f32;
                                let corners = [
                                    [x0 + ox, y0 + oy, 0.0],
                                    [x0 + ox, y1 + oy, 0.0],
                                    [x1 + ox, y1 + oy, 0.0],
                                    [x1 + ox, y0 + oy, 0.0],
                                ];
                                push_quad_light(
                                    out,
                                    idx,
                                    corners,
                                    glyph_uvs,
                                    &text_transform,
                                    outline_tint,
                                    light,
                                );
                            }
                        }
                    }
                    let corners = [
                        [x0, y0, 0.0],
                        [x0, y1, 0.0],
                        [x1, y1, 0.0],
                        [x1, y0, 0.0],
                    ];
                    push_quad_light(
                        out,
                        idx,
                        corners,
                        glyph_uvs,
                        &text_transform,
                        tint,
                        light,
                    );
                }
            }
            x += g.advance;
        }
    }
}

/// Bannière debout ou murale.
///
/// Références : `BannerRenderer.createBodyLayer` (tissu 20×40×1 `texOffs(0,0)`,
/// mât 2×42×2 `texOffs(44,0)`, barre 20×2×2 `texOffs(0,42)`), transformations
/// `T(0.5,0.5,0.5) · Ry` (debout) ou `T(0.5,-1/6,0.5) · Ry ·
/// T(0,-0.3125,-0.4375)` (murale, mât masqué), échelle `(2/3,-2/3,-2/3)`,
/// oscillation `flag.xRot = (-0.0125 + 0.01·cos(2π f2))·π`, `flag.y = -32`.
#[allow(clippy::too_many_arguments)]
fn push_banner(
    out: &mut Vec<BlockEntityVertex>,
    idx: &mut Vec<u32>,
    base_color: [f32; 4],
    patterns: &[BannerPatternLayer],
    standing: bool,
    yaw: f32,
    world: &Matrix4<f32>,
    uvs: &UvMap,
    time: f32,
    position: [f32; 3],
) {
    let base_rect = resolve_uv(uvs, BANNER_BASE_TEXTURE);
    let tex = [64.0, 64.0];
    // `BannerBlock.ROTATION` est rendu avec `Ry(-rotation·22.5°)` ; le lacet
    // fourni suit la convention MC (`rotation·22.5°`). Les bannières murales
    // passent déjà un lacet géométrique (`facing`).
    let world = if standing {
        *world * rotate_y([0.5, 0.0, 0.5], -2.0 * yaw.to_radians())
    } else {
        *world
    };
    let scale = Matrix4::from_nonuniform_scale(2.0 / 3.0, -2.0 / 3.0, -2.0 / 3.0);
    let m = if standing {
        world * Matrix4::from_translation(cgmath::vec3(0.5, 0.5, 0.5)) * scale
    } else {
        world
            * Matrix4::from_translation(cgmath::vec3(0.5, -1.0 / 6.0, 0.5))
            * Matrix4::from_translation(cgmath::vec3(0.0, -0.3125, -0.4375))
            * scale
    };
    // Mât (2×42×2) : visible seulement pour une bannière debout.
    if standing {
        push_box_sized(
            out,
            idx,
            [-1.0 / 16.0, -30.0 / 16.0, -1.0 / 16.0],
            [1.0 / 16.0, 12.0 / 16.0, 1.0 / 16.0],
            [44.0, 0.0],
            tex,
            [2.0, 42.0, 2.0],
            base_rect,
            &m,
            WHITE,
        );
    }
    // Barre (20×2×2), toujours visible.
    push_box_sized(
        out,
        idx,
        [-10.0 / 16.0, -32.0 / 16.0, -1.0 / 16.0],
        [10.0 / 16.0, -30.0 / 16.0, 1.0 / 16.0],
        [0.0, 42.0],
        tex,
        [20.0, 2.0, 2.0],
        base_rect,
        &m,
        WHITE,
    );

    // Oscillation du tissu (`getGameTime` + hash de position).
    let ticks = time * 20.0;
    let hash = position[0] as i64 * 7 + position[1] as i64 * 9 + position[2] as i64 * 13;
    let f2 = ((hash + ticks as i64).rem_euclid(100) as f32 + ticks.fract()) / 100.0;
    let sway = (-0.0125 + 0.01 * (std::f32::consts::TAU * f2).cos()) * std::f32::consts::PI;
    let flag = m
        * Matrix4::from_translation(cgmath::vec3(0.0, -2.0, 0.0))
        * Matrix4::from_angle_x(Rad(sway));
    // Tissu (20×40×1) : base teintée puis une passe par motif.
    let flag_min = [-10.0 / 16.0, 0.0, -2.0 / 16.0];
    let flag_max = [10.0 / 16.0, 40.0 / 16.0, -1.0 / 16.0];
    push_box_sized(
        out,
        idx,
        flag_min,
        flag_max,
        [0.0, 0.0],
        tex,
        [20.0, 40.0, 1.0],
        base_rect,
        &flag,
        base_color,
    );
    for layer in patterns {
        let rect = resolve_uv(uvs, layer.pattern.texture_name());
        push_box_sized(
            out,
            idx,
            flag_min,
            flag_max,
            [0.0, 0.0],
            tex,
            [20.0, 40.0, 1.0],
            rect,
            &flag,
            layer.color,
        );
    }
}

/// Faisceau de beacon (`BeaconRenderer.render` / `renderBeaconBeam`).
///
/// Vanilla parcourt `getBeamSections()` en cumulant `j` :
///   `renderBeaconBeam(j, k == last ? 1024 : section.getHeight(), color)`
/// puis `j += section.getHeight()`.
/// Chaque section est donc un tube allant de `j` à `j + longueur`, la
/// **dernière** recevant toujours une longueur de `MAX_RENDER_Y` (1024) — même
/// si sa hauteur scannée est plus petite. Les sections partagent le même angle
/// de rotation, donc les raccords sont jointifs (même `y` de fin/début).
///
/// Chaque section porte deux tubes carrés : rayon `0.2` alpha `1.0` et rayon
/// `0.25` alpha `0.125`, tournés de `(gameTime % 40)·2.25° − 45°`.
/// Le bloc de beacon lui-même est rendu par le modèle de bloc.
#[allow(clippy::too_many_arguments)]
fn push_beacon(
    out: &mut Vec<BlockEntityVertex>,
    idx: &mut Vec<u32>,
    height: f32,
    color: [f32; 3],
    sections: &[BeaconBeamSection],
    time: f32,
    world: &Matrix4<f32>,
    uvs: &UvMap,
) {
    let rect = resolve_uv(uvs, BEACON_BEAM_TEXTURE);
    let f = (time * 20.0).rem_euclid(40.0);
    let angle = (f * 2.25 - 45.0).to_radians();
    let m = *world * rotate_y([0.5, 0.0, 0.5], angle);

    // Faisceau historique sans sections : un seul tube de `height` blocs.
    if sections.is_empty() {
        push_beacon_segment(out, idx, rect, &m, 0.0, height.max(0.0), color);
        return;
    }

    let mut offset = 0.0f32;
    for (k, section) in sections.iter().enumerate() {
        let length = if k + 1 == sections.len() {
            BEACON_MAX_RENDER_Y
        } else {
            section.height
        };
        push_beacon_segment(
            out,
            idx,
            rect,
            &m,
            offset,
            offset + length,
            section.color,
        );
        offset += section.height;
    }
}

/// Deux tubes d'une section, à la couleur/alpha exacts de
/// `renderBeaconBeam` (`renderPart` appelé deux fois).
#[allow(clippy::too_many_arguments)]
fn push_beacon_segment(
    out: &mut Vec<BlockEntityVertex>,
    idx: &mut Vec<u32>,
    rect: UvRect,
    transform: &Matrix4<f32>,
    y0: f32,
    y1: f32,
    color: [f32; 3],
) {
    push_beam_pair(out, idx, rect, transform, y0, y1, color, 0.2, 0.25);
}

/// Paire de tubes (`renderPart` intérieur alpha 1,0 / extérieur alpha 0,125)
/// avec rayons explicites : `0.2`/`0.25` pour une balise, `0.15`/`0.175` pour
/// le faisceau de la passerelle de l'End.
#[allow(clippy::too_many_arguments)]
fn push_beam_pair(
    out: &mut Vec<BlockEntityVertex>,
    idx: &mut Vec<u32>,
    rect: UvRect,
    transform: &Matrix4<f32>,
    y0: f32,
    y1: f32,
    color: [f32; 3],
    inner_radius: f32,
    outer_radius: f32,
) {
    push_beam(
        out,
        idx,
        rect,
        transform,
        [0.5, 0.5],
        inner_radius,
        y0,
        y1,
        [color[0], color[1], color[2], 1.0],
    );
    push_beam(
        out,
        idx,
        rect,
        transform,
        [0.5, 0.5],
        outer_radius,
        y0,
        y1,
        [color[0], color[1], color[2], 0.125],
    );
}

/// Tube carré vertical, découpé par bloc pour que chaque face garde une UV
/// `0..1` (l'atlas ne peut pas répéter hors de son sous-rectangle).
#[allow(clippy::too_many_arguments)]
fn push_beam(
    out: &mut Vec<BlockEntityVertex>,
    idx: &mut Vec<u32>,
    rect: UvRect,
    transform: &Matrix4<f32>,
    center: [f32; 2],
    radius: f32,
    y0: f32,
    y1: f32,
    tint: [f32; 4],
) {
    let uvs = [
        [rect.u_min, rect.v_min],
        [rect.u_max, rect.v_min],
        [rect.u_max, rect.v_max],
        [rect.u_min, rect.v_max],
    ];
    let y1 = y1.max(y0);
    let mut y = y0;
    while y < y1 - 1e-4 {
        let top = (y + 1.0).min(y1);
        let (x0, x1) = (center[0] - radius, center[0] + radius);
        let (z0, z1) = (center[1] - radius, center[1] + radius);
        // Face -Z, +Z, -X, +X (les quatre côtés du prisme).
        push_quad_light(
            out,
            idx,
            [[x0, y, z0], [x1, y, z0], [x1, top, z0], [x0, top, z0]],
            uvs,
            transform,
            tint,
            GLOW_LIGHT,
        );
        push_quad_light(
            out,
            idx,
            [[x1, y, z1], [x0, y, z1], [x0, top, z1], [x1, top, z1]],
            uvs,
            transform,
            tint,
            GLOW_LIGHT,
        );
        push_quad_light(
            out,
            idx,
            [[x0, y, z1], [x0, y, z0], [x0, top, z0], [x0, top, z1]],
            uvs,
            transform,
            tint,
            GLOW_LIGHT,
        );
        push_quad_light(
            out,
            idx,
            [[x1, y, z0], [x1, y, z1], [x1, top, z1], [x1, top, z0]],
            uvs,
            transform,
            tint,
            GLOW_LIGHT,
        );
        y = top;
    }
}

fn push_conduit(
    out: &mut Vec<BlockEntityVertex>,
    idx: &mut Vec<u32>,
    active: bool,
    eye_open: f32,
    tick_count: i32,
    active_rotation: f32,
    camera_yaw: f32,
    camera_pitch: f32,
    time: f32,
    world: &Matrix4<f32>,
    uvs: &UvMap,
) {
    let base = resolve_uv(uvs, CONDUIT_BASE_TEXTURE);
    let cage = resolve_uv(uvs, CONDUIT_CAGE_TEXTURE);
    let wind = resolve_uv(uvs, CONDUIT_WIND_TEXTURE);
    let wind_vertical = resolve_uv(uvs, CONDUIT_VERTICAL_WIND_TEXTURE);
    let eye = resolve_uv(
        uvs,
        if eye_open > 0.5 {
            CONDUIT_OPEN_EYE_TEXTURE
        } else {
            CONDUIT_CLOSED_EYE_TEXTURE
        },
    );
    let ticks = tick_count as f32;
    // `ConduitBlockEntity.getActiveRotation` : `(activeRotation + partial)·-0.0375`
    // (degrés). L'inactif passe par `rotationY(f5 × π/180)` ; l'actif par
    // `rotationAxis(f1 × π/180)` avec `f1 = getActiveRotation × 180/π`, soit
    // `activeRotation × -0.0375` radians.
    let partial = (time * 20.0).fract();
    let rotation_degrees = (active_rotation + partial) * -0.0375;

    if !active {
        // Coquille inactive : cube 6×6×6 en rotation (`createShellLayer`).
        // Vanilla appelle `getActiveRotation(0.0F)` : **sans** `partialTick`.
        let inactive_degrees = active_rotation * -0.0375;
        let m = *world * rotate_y([0.5, 0.5, 0.5], inactive_degrees.to_radians());
        push_box(
            out,
            idx,
            [5.0 / 16.0, 5.0 / 16.0, 5.0 / 16.0],
            [11.0 / 16.0, 11.0 / 16.0, 11.0 / 16.0],
            [0.0, 0.0],
            [32.0, 16.0],
            base,
            &m,
            WHITE,
        );
        return;
    }

    // `f2 = (sin((tickCount + partial)·0.1)/2 + 0.5)² + (…)` puis y = 0.3 + f2·0.2.
    let s = ((ticks + partial) * 0.1).sin() / 2.0 + 0.5;
    let f2 = s * s + s;
    let cy = 0.3 + f2 * 0.2;
    // Cage 8×8×8, axe de rotation (0.5, 1, 0.5).
    let m = *world
        * Matrix4::from_translation(cgmath::vec3(0.0, cy - 0.5, 0.0))
        * rotate_axis(
            [0.5, cy, 0.5],
            [0.5, 1.0, 0.5],
            // `f1 × π/180` avec `f1 = getActiveRotation × 180/π` : l'angle de
            // l'axe vaut donc directement `rotation_degrees` en radians.
            rotation_degrees,
        );
    push_box(
        out,
        idx,
        [4.0 / 16.0, 4.0 / 16.0, 4.0 / 16.0],
        [12.0 / 16.0, 12.0 / 16.0, 12.0 / 16.0],
        [0.0, 0.0],
        [32.0, 16.0],
        cage,
        &m,
        WHITE,
    );

    // Vent : cube 16³ au centre, deux passes (orientation `tickCount/66 % 3`).
    let i = (ticks as i32 / 66).rem_euclid(3);
    let wind_rect = if i == 1 { wind_vertical } else { wind };
    let mut wm = *world;
    if i == 1 {
        wm = wm * rotate_x([0.5, 0.5, 0.5], 90.0);
    } else if i == 2 {
        wm = wm * rotate_z([0.5, 0.5, 0.5], 90.0);
    }
    push_box(
        out,
        idx,
        [0.0, 0.0, 0.0],
        [1.0, 1.0, 1.0],
        [0.0, 0.0],
        [64.0, 32.0],
        wind_rect,
        &wm,
        WHITE,
    );
    let wm2 = *world
        * Matrix4::from_translation(cgmath::vec3(0.5, 0.5, 0.5))
        * Matrix4::from_nonuniform_scale(0.875, 0.875, 0.875)
        * rotate_y([0.0, 0.0, 0.0], 180.0)
        * Matrix4::from_translation(cgmath::vec3(-0.5, -0.5, -0.5));
    push_box(
        out,
        idx,
        [0.0, 0.0, 0.0],
        [1.0, 1.0, 1.0],
        [0.0, 0.0],
        [64.0, 32.0],
        wind_rect,
        &wm2,
        WHITE,
    );

    // Œil : plan 8×8 texels (`createEyeLayer`, `CubeDeformation(0.01)`),
    // billboardé face caméra. Pose Vanilla exacte :
    //   T(0.5, 0.3+f2·0.2, 0.5)
    //   · S(0.5)
    //   · rotationYXZ(-camYaw, camPitch, π)   [Ry(-yaw)·Rx(pitch)·Rz(π)]
    //   · S(1.3333334)
    // puis cube/16 : demi-taille locale 4/16 = 0.25 avant les deux échelles.
    // Le quad reprend la face **north** du cube (z = minZ) : UV 0..8 sur un
    // sprite 16×16 (`open_eye`/`closed_eye` n'occupent que le quart 8×8).
    let eye_u1 = eye.u_min + 0.5 * (eye.u_max - eye.u_min);
    let eye_v1 = eye.v_min + 0.5 * (eye.v_max - eye.v_min);
    // `CubeDeformation(0.01)` : min = (-4,-4,0) − 0.01, max = (4,4,0) + 0.01.
    let hs = 4.01 / 16.0;
    let ez = -0.01 / 16.0; // face north (z = minZ)
    let yaw = camera_yaw.to_radians();
    let pitch = camera_pitch.to_radians();
    let eye_m = *world
        * Matrix4::from_translation(cgmath::vec3(0.5, cy, 0.5))
        * Matrix4::from_nonuniform_scale(0.5, 0.5, 0.5)
        * Matrix4::from_angle_y(Rad(-yaw))
        * Matrix4::from_angle_x(Rad(pitch))
        * Matrix4::from_angle_z(Rad(std::f32::consts::PI))
        * Matrix4::from_nonuniform_scale(1.3333334, 1.3333334, 1.3333334);
    // Ordre/UV de `ModelPart.Cube` pour la face NORTH :
    // (x1,y0)->(u0,v0), (x0,y0)->(u1,v0), (x0,y1)->(u1,v1), (x1,y1)->(u0,v1).
    push_quad(
        out,
        idx,
        [
            [hs, -hs, ez],
            [-hs, -hs, ez],
            [-hs, hs, ez],
            [hs, hs, ez],
        ],
        [
            [eye.u_min, eye.v_min],
            [eye_u1, eye.v_min],
            [eye_u1, eye_v1],
            [eye.u_min, eye_v1],
        ],
        &eye_m,
        WHITE,
    );
}

/// Livre de table d'enchantement (`EnchantTableRenderer` + `BookModel`).
///
/// Le livre est posé à `T(0.5, 0.75, 0.5)`, translaté de
/// `0.1 + sin(f·0.1)·0.01`, tourné de `-f2` autour de Y puis de 80° autour
/// de Z. `f = time + partial`, `f2 = oRot + wrap(rot - oRot)·partial` ;
/// les pages suivent `f3 = lerp(partial, oFlip, flip)` et l'ouverture
/// `f6 = lerp(partial, oOpen, open)` (`BookModel.setupAnim`, texture 64×32).
#[allow(clippy::too_many_arguments)]
fn push_book(
    out: &mut Vec<BlockEntityVertex>,
    idx: &mut Vec<u32>,
    state_time: i32,
    rot: f32,
    o_rot: f32,
    flip: f32,
    o_flip: f32,
    open: f32,
    o_open: f32,
    phase: f32,
    world: &Matrix4<f32>,
    uvs: &UvMap,
) {
    let partial = (phase * 20.0).fract();
    let f = state_time as f32 + partial;
    let bob = (f * 0.1).sin() * 0.01;
    // `EnchantTableRenderer.render` : f1 = rot − oRot ramené dans [−π, π[,
    // puis f2 = oRot + f1·partialTick (`Axis.YP.rotation(-f2)`).
    let mut f1 = rot - o_rot;
    while f1 >= std::f32::consts::PI {
        f1 -= std::f32::consts::TAU;
    }
    while f1 < -std::f32::consts::PI {
        f1 += std::f32::consts::TAU;
    }
    let f2 = o_rot + f1 * partial;
    let root = *world
        * Matrix4::from_translation(cgmath::vec3(0.5, 0.75, 0.5))
        * Matrix4::from_translation(cgmath::vec3(0.0, 0.1 + bob, 0.0))
        * Matrix4::from_angle_y(Rad(-f2))
        * Matrix4::from_angle_z(Rad(80.0f32.to_radians()));
    // `EnchantRenderer` : f3 = lerp(partial, oFlip, flip) puis
    //   f4 = clamp(frac(f3+0.25)·1.6 − 0.3)
    //   f5 = clamp(frac(f3+0.75)·1.6 − 0.3)
    // `BookModel.setupAnim(f, f4, f5, f6)` : f6 = lerp(partial, oOpen, open)
    // et l'angle des couvertures vaut (sin(f·0.02)·0.1 + 1.25)·f6.
    let f6 = o_open + (open - o_open) * partial;
    let book_f = ((f * 0.02).sin() * 0.1 + 1.25) * f6;
    let f3 = o_flip + (flip - o_flip) * partial;
    let frac = |v: f32| v - v.floor();
    let flip_a = (frac(f3 + 0.25) * 1.6 - 0.3).clamp(0.0, 1.0);
    let flip_b = (frac(f3 + 0.75) * 1.6 - 0.3).clamp(0.0, 1.0);
    push_book_model(out, idx, root, book_f, flip_a, flip_b, uvs);
}

/// Bureau de lecture (`LecternRenderer`) : `BookModel` posé à
/// `T(0.5, 1.0625, 0.5) · Ry(-f) · Rz(67.5°) · T(0, −0.125, 0)` avec
/// `setupAnim(0.0, 0.1, 0.9, 1.2)` (f = 1.5, pages 0.1/0.9) ; `world` porte
/// déjà la translation du bloc et `Ry(-f)` via `yaw`.
fn push_lectern_book(
    out: &mut Vec<BlockEntityVertex>,
    idx: &mut Vec<u32>,
    world: &Matrix4<f32>,
    uvs: &UvMap,
) {
    let root = *world
        * Matrix4::from_translation(cgmath::vec3(0.5, 1.0625, 0.5))
        * Matrix4::from_angle_z(Rad(67.5f32.to_radians()))
        * Matrix4::from_translation(cgmath::vec3(0.0, -0.125, 0.0));
    // `setupAnim(0.0F, 0.1F, 0.9F, 1.2F)` :
    // f = (sin(0 × 0.02) × 0.1 + 1.25) × 1.2 = 1.5 ; flip_page1 = 0.1,
    // flip_page2 = 0.9.
    push_book_model(out, idx, root, 1.5, 0.1, 0.9, uvs);
}

/// Géométrie `BookModel` (`left_lid`, `right_lid`, `seam`, `left_pages`,
/// `right_pages`, `flip_page1/2`) pour une racine et des angles donnés.
fn push_book_model(
    out: &mut Vec<BlockEntityVertex>,
    idx: &mut Vec<u32>,
    root: Matrix4<f32>,
    f: f32,
    flip_a: f32,
    flip_b: f32,
    uvs: &UvMap,
) {
    let rect = resolve_uv(uvs, ENCHANTING_BOOK_TEXTURE);
    let tex = [64.0, 32.0];
    let x_pages = f.sin() / 16.0;
    let px = |v: f32| v / 16.0;

    // Couverture gauche (6×10×0.005, pivot z=-1) : yRot = π + f.
    let left = root
        * part_rotation(
            [0.0, 0.0, px(-1.0)],
            Matrix4::from_angle_y(Rad(std::f32::consts::PI + f)),
        );
    push_box_sized(
        out,
        idx,
        [px(-6.0), px(-5.0), px(-0.005)],
        [px(0.0), px(5.0), px(0.005)],
        [0.0, 0.0],
        tex,
        [6.0, 10.0, 0.01],
        rect,
        &left,
        WHITE,
    );
    // Couverture droite (pivot z=+1) : yRot = -f.
    let right = root * part_rotation([0.0, 0.0, px(1.0)], Matrix4::from_angle_y(Rad(-f)));
    push_box_sized(
        out,
        idx,
        [px(0.0), px(-5.0), px(-0.005)],
        [px(6.0), px(5.0), px(0.005)],
        [16.0, 0.0],
        tex,
        [6.0, 10.0, 0.01],
        rect,
        &right,
        WHITE,
    );
    // Tranche centrale (2×10×0.005, rotation Y 90°).
    let seam = root * Matrix4::from_angle_y(Rad(std::f32::consts::FRAC_PI_2));
    push_box_sized(
        out,
        idx,
        [px(-1.0), px(-5.0), 0.0],
        [px(1.0), px(5.0), px(0.005)],
        [12.0, 0.0],
        tex,
        [2.0, 10.0, 0.005],
        rect,
        &seam,
        WHITE,
    );

    let pages = |y_rot: f32| {
        Matrix4::from_translation(cgmath::vec3(x_pages, 0.0, 0.0))
            * Matrix4::from_angle_y(Rad(y_rot))
    };
    // Pages gauches/droites (5×8×1).
    let left_pages = root * pages(f);
    push_box_sized(
        out,
        idx,
        [px(0.0), px(-4.0), px(-0.99)],
        [px(5.0), px(4.0), px(0.01)],
        [0.0, 10.0],
        tex,
        [5.0, 8.0, 1.0],
        rect,
        &left_pages,
        [0.95, 0.93, 0.85, 1.0],
    );
    let right_pages = root * pages(-f);
    push_box_sized(
        out,
        idx,
        [px(0.0), px(-4.0), px(-0.01)],
        [px(5.0), px(4.0), px(0.99)],
        [12.0, 10.0],
        tex,
        [5.0, 8.0, 1.0],
        rect,
        &right_pages,
        [0.95, 0.93, 0.85, 1.0],
    );
    // Pages tournées : `flipPage1.yRot = f - f·2·f4`, `flipPage2 = f - f·2·f5`
    // (`setupAnim`), avec f4/f5 ci-dessus ; mêmes `x = sin(f)` que les pages.
    for flip_pos in [flip_a, flip_b] {
        let m = root * pages(f - 2.0 * f * flip_pos);
        push_box_sized(
            out,
            idx,
            [px(0.0), px(-4.0), 0.0],
            [px(5.0), px(4.0), px(0.005)],
            [24.0, 10.0],
            tex,
            [5.0, 8.0, 0.005],
            rect,
            &m,
            [0.95, 0.93, 0.85, 1.0],
        );
    }
}

/// Cloche (`BellRenderer.createBodyLayer`).
///
/// `bell_body` : cube 6×7×6 (x/z 5..11, y 6..13), pivot `(8, 12, 8)` ; la
/// base 8×2×8 (x/z 4..12, y 4..6) est un enfant du corps et tourne avec lui.
/// `xRot` = nord/sud, `zRot` = est/ouest (`clickDirection`).
fn push_bell(
    out: &mut Vec<BlockEntityVertex>,
    idx: &mut Vec<u32>,
    swing: f32,
    axis: BellAxis,
    world: &Matrix4<f32>,
    uvs: &UvMap,
) {
    let rect = resolve_uv(uvs, BELL_BODY_TEXTURE);
    let tex = [32.0, 32.0];
    let pivot = [0.5, 12.0 / 16.0, 0.5];
    let m = *world
        * match axis {
            // `swing` est le `f3` Vanilla déjà en radians.
            BellAxis::X => rotate_x(pivot, swing),
            BellAxis::Z => rotate_z(pivot, swing),
        };
    // corps 6×7×6 (texOffs 0,0).
    push_box(
        out,
        idx,
        [5.0 / 16.0, 6.0 / 16.0, 5.0 / 16.0],
        [11.0 / 16.0, 13.0 / 16.0, 11.0 / 16.0],
        [0.0, 0.0],
        tex,
        rect,
        &m,
        WHITE,
    );
    // base 8×2×8 (texOffs 0,13).
    push_box(
        out,
        idx,
        [4.0 / 16.0, 4.0 / 16.0, 4.0 / 16.0],
        [12.0 / 16.0, 6.0 / 16.0, 12.0 / 16.0],
        [0.0, 13.0],
        tex,
        rect,
        &m,
        WHITE,
    );
}

/// Shulker (`ShulkerBoxRenderer` + `ShulkerModel`).
///
/// `peek` est `ShulkerBoxBlockEntity.getProgress(partial)` (0..1). Pose du
/// renderer de block entity (Vanilla 1.20.1) :
/// `T(0.5,0.5,0.5)·S(0.9995)·getRotation(FACING)·S(1,-1,-1)·T(0,-1,0)`.
/// `FACING` couvre les six directions (`ShulkerFacing::rotation`).
///
/// Couvercle : `setPos(0, 24 − progress·0.5·16, 0)` puis
/// `yRot = 270°·progress` ; base : `setPos(0, 24, 0)`. Les deux cubes sont
/// exprimés en unités de modèle (16 = 1 bloc) avec leurs `texOffs` exacts.
fn push_shulker(
    out: &mut Vec<BlockEntityVertex>,
    idx: &mut Vec<u32>,
    color: ShulkerColor,
    facing: ShulkerFacing,
    peek: f32,
    world: &Matrix4<f32>,
    uvs: &UvMap,
) {
    let rect = resolve_uv(uvs, color.texture_name());
    let tex = [64.0, 64.0];
    // `push_box_sized` attend des coordonnées déjà transformées : on modélise
    // en unités de modèle puis on applique `1/16` comme `ModelPart.compile`.
    let pose = *world
        * Matrix4::from_translation(cgmath::vec3(0.5, 0.5, 0.5))
        * Matrix4::from_nonuniform_scale(0.9995, 0.9995, 0.9995)
        * facing.rotation()
        * Matrix4::from_nonuniform_scale(1.0, -1.0, -1.0)
        * Matrix4::from_translation(cgmath::vec3(0.0, -1.0, 0.0))
        * Matrix4::from_nonuniform_scale(1.0 / 16.0, 1.0 / 16.0, 1.0 / 16.0);
    // Base (texOffs 0,28 ; addBox -8,-8,-8, 16,8,16 ; PartPose.offset 0,24,0).
    let base = pose * Matrix4::from_translation(cgmath::vec3(0.0, 24.0, 0.0));
    push_box_sized(
        out,
        idx,
        [-8.0, -8.0, -8.0],
        [8.0, 0.0, 8.0],
        [0.0, 28.0],
        tex,
        [16.0, 8.0, 16.0],
        rect,
        &base,
        WHITE,
    );
    // Couvercle (texOffs 0,0 ; addBox -8,-16,-8, 16,12,16).
    let p = peek.clamp(0.0, 1.0);
    let lid = pose
        * Matrix4::from_translation(cgmath::vec3(0.0, 24.0 - p * 0.5 * 16.0, 0.0))
        * Matrix4::from_angle_y(Rad(270.0f32.to_radians() * p));
    push_box_sized(
        out,
        idx,
        [-8.0, -16.0, -8.0],
        [8.0, -4.0, 8.0],
        [0.0, 0.0],
        tex,
        [16.0, 12.0, 16.0],
        rect,
        &lid,
        WHITE,
    );
}

/// Feu de camp (`CampfireRenderer.render`, 1.20.1) : uniquement les items
/// des 4 slots (`getItems`), les bûches et flammes étant déjà le modèle de
/// bloc `template_campfire`.
///
/// Pour chaque slot `j` occupé, la pile est rendue en `FIXED` :
/// `T(0.5, 0.44921875, 0.5) · Ry(-direction1.toYRot()) · Rx(90°) ·
/// T(-0.3125, -0.3125, 0) · S(0.375) · display.fixed`.
/// `world` porte déjà `Ry(facing_yaw)` (le lacet `facing` du bloc, même
/// convention que les autres renderers) : `direction1.toYRot =
/// direction.toYRot + 90°·j`, donc la rotation locale restante est `-90°·j`.
/// La pile est dessinée comme les items de cadre (`item/generated` : deux
/// quads opposés à l'icône d'atlas, teinte `ItemColors`) ; les modèles de
/// bloc pleins ne sont pas extrudés (écart documenté commun aux items hors
/// inventaire).
#[allow(clippy::too_many_arguments)]
fn push_campfire(
    out: &mut Vec<BlockEntityVertex>,
    idx: &mut Vec<u32>,
    _soul: bool,
    _lit: bool,
    items: &[crate::inventory::ItemStack; 4],
    _time: f32,
    world: &Matrix4<f32>,
    uvs: &UvMap,
) {
    use crate::render::entity::equipment::stack_fixed_display_transform;
    for (j, stack) in items.iter().enumerate() {
        if stack.is_empty() {
            continue;
        }
        let Some((key, tint)) = crate::render::item_atlas::stack_icon_candidates(*stack)
            .into_iter()
            .find(|(key, _)| uvs.contains_key(key))
        else {
            continue;
        };
        let atlas = resolve_uv(uvs, &key);
        let transform = *world
            * Matrix4::from_translation(cgmath::vec3(0.5, 0.44921875, 0.5))
            * Matrix4::from_angle_y(Rad((-90.0 * j as f32).to_radians()))
            * Matrix4::from_angle_x(Rad(90.0f32.to_radians()))
            * Matrix4::from_translation(cgmath::vec3(-0.3125, -0.3125, 0.0))
            * Matrix4::from_scale(0.375)
            * stack_fixed_display_transform(*stack).matrix(false);

        let front_uvs = [
            map_uv(atlas, 0.0, 1.0, 1.0, 1.0),
            map_uv(atlas, 1.0, 1.0, 1.0, 1.0),
            map_uv(atlas, 1.0, 0.0, 1.0, 1.0),
            map_uv(atlas, 0.0, 0.0, 1.0, 1.0),
        ];
        let back_uvs = [
            map_uv(atlas, 1.0, 1.0, 1.0, 1.0),
            map_uv(atlas, 0.0, 1.0, 1.0, 1.0),
            map_uv(atlas, 0.0, 0.0, 1.0, 1.0),
            map_uv(atlas, 1.0, 0.0, 1.0, 1.0),
        ];
        let s = 0.5;
        push_quad(
            out,
            idx,
            [[-s, -s, 0.0], [s, -s, 0.0], [s, s, 0.0], [-s, s, 0.0]],
            front_uvs,
            &transform,
            tint,
        );
        push_quad(
            out,
            idx,
            [[s, s, 0.0], [-s, s, 0.0], [-s, -s, 0.0], [s, -s, 0.0]],
            back_uvs,
            &transform,
            tint,
        );
    }
}

/// Bloc suspect (`BrushableBlockRenderer.render`, 1.20.1) : l'item en attente
/// dépasse du bloc une fois le brossage commencé (`dusted > 0` et pile non
/// vide). Pose Vanilla :
/// `T(0, 0.5, 0) · T(translations(DIRECTION, dusted)) · Ry(75°) ·
///  Ry((flag ? 90° : 0°) + 11°) · S(0.5) · display.fixed`, où
/// `translations` décale le centre `(0.5, 0, 0.5)` de `dusted / 10 × 0.75`
/// vers la face brossée (`EAST/WEST/UP/DOWN/NORTH/SOUTH`).
fn push_brushable(
    out: &mut Vec<BlockEntityVertex>,
    idx: &mut Vec<u32>,
    item: crate::inventory::ItemStack,
    dusted: u8,
    hit_direction: crate::world::chunk::Face,
    world: &Matrix4<f32>,
    uvs: &UvMap,
) {
    use crate::render::entity::equipment::stack_fixed_display_transform;
    use crate::world::chunk::Face;
    if dusted == 0 || item.is_empty() {
        return;
    }
    let Some((key, tint)) = crate::render::item_atlas::stack_icon_candidates(item)
        .into_iter()
        .find(|(key, _)| uvs.contains_key(key))
    else {
        return;
    };
    let atlas = resolve_uv(uvs, &key);
    // `BrushableBlockRenderer.translations` : centre par défaut, puis
    // décalage croissant vers la face brossée.
    let mut t = [0.5f32, 0.0, 0.5];
    let f = (dusted as f32 / 10.0) * 0.75;
    match hit_direction {
        Face::East => t[0] = 0.73 + f,
        Face::West => t[0] = 0.25 - f,
        Face::Up => t[1] = 0.25 + f,
        Face::Down => t[1] = -0.23 - f,
        Face::North => t[2] = 0.25 - f,
        Face::South => t[2] = 0.73 + f,
    }
    let sideways = matches!(hit_direction, Face::East | Face::West);
    let yaw: f32 = 75.0 + if sideways { 90.0 } else { 0.0 } + 11.0;
    let transform = *world
        * Matrix4::from_translation(cgmath::vec3(0.0, 0.5, 0.0))
        * Matrix4::from_translation(cgmath::vec3(t[0], t[1], t[2]))
        * Matrix4::from_angle_y(Rad(yaw.to_radians()))
        * Matrix4::from_scale(0.5)
        * stack_fixed_display_transform(item).matrix(false);

    let front_uvs = [
        map_uv(atlas, 0.0, 1.0, 1.0, 1.0),
        map_uv(atlas, 1.0, 1.0, 1.0, 1.0),
        map_uv(atlas, 1.0, 0.0, 1.0, 1.0),
        map_uv(atlas, 0.0, 0.0, 1.0, 1.0),
    ];
    let back_uvs = [
        map_uv(atlas, 1.0, 1.0, 1.0, 1.0),
        map_uv(atlas, 0.0, 1.0, 1.0, 1.0),
        map_uv(atlas, 0.0, 0.0, 1.0, 1.0),
        map_uv(atlas, 1.0, 0.0, 1.0, 1.0),
    ];
    let s = 0.5;
    push_quad(
        out,
        idx,
        [[-s, -s, 0.0], [s, -s, 0.0], [s, s, 0.0], [-s, s, 0.0]],
        front_uvs,
        &transform,
        tint,
    );
    push_quad(
        out,
        idx,
        [[s, s, 0.0], [-s, s, 0.0], [-s, -s, 0.0], [s, -s, 0.0]],
        back_uvs,
        &transform,
        tint,
    );
}

/// Générateur de monstres : `SpawnerRenderer` ne rend que l'entité affichée
/// (rotation `spin·10°`, inclinaison X −30°, échelle 0.53125 / max(w, h)).
/// Le cube de la cage est le modèle de bloc, pas la block entity ; cette
/// passe atlas n'émet donc aucun quad. L'entité affichée est rendue par la
/// passe entités (`app/frame.rs::build_spawner_display_entities` →
/// `EntityVisualData::render_transform`), ce qui réutilise les modèles et
/// textures vanilla des mobs (`SpawnerRenderer.render`).
fn push_spawner(
    _out: &mut Vec<BlockEntityVertex>,
    _idx: &mut Vec<u32>,
    _spin: f32,
    _world: &Matrix4<f32>,
    _uvs: &UvMap,
) {
}

/// Lit (`BedRenderer.createHeadLayer` / `createFootLayer`).
///
/// `renderPiece` : `T(0, 0.5625, -1)` pour le pied, `Rx(90°)`,
/// `T(0.5)·Rz(180° + toYRot)·T(-0.5)`. `toYRot` est converti depuis notre
/// convention de lacet (`0 = sud`, `90 = est`). Le lacet de `world` est annulé
/// puis ré-appliqué via la rotation Z de Vanilla (équivalente à un lacet Y).
fn push_bed(
    out: &mut Vec<BlockEntityVertex>,
    idx: &mut Vec<u32>,
    color: BedColor,
    head: bool,
    yaw: f32,
    world: &Matrix4<f32>,
    uvs: &UvMap,
) {
    let rect = resolve_uv(uvs, color.texture_name());
    let tex = [64.0, 64.0];
    let px = |v: f32| v / 16.0;
    // Annule le lacet de `world` (la rotation du lit est en Z locale).
    let base = *world * rotate_y([0.5, 0.0, 0.5], -yaw.to_radians());
    let m = base
        * Matrix4::from_translation(cgmath::vec3(0.0, 0.5625, if head { 0.0 } else { -1.0 }))
        * Matrix4::from_angle_x(Rad(90.0f32.to_radians()))
        * Matrix4::from_translation(cgmath::vec3(0.5, 0.5, 0.5))
        * Matrix4::from_angle_z(Rad((180.0 - yaw).to_radians()))
        * Matrix4::from_translation(cgmath::vec3(-0.5, -0.5, -0.5));

    // Matelas (16×16×6).
    push_box(
        out,
        idx,
        [0.0, 0.0, 0.0],
        [1.0, 1.0, px(6.0)],
        [0.0, if head { 0.0 } else { 22.0 }],
        tex,
        rect,
        &m,
        WHITE,
    );
    let legs: [(Matrix4<f32>, [f32; 3], [f32; 3], [f32; 2]); 2] = if head {
        [
            (
                Matrix4::from_angle_z(Rad(90.0f32.to_radians()))
                    * Matrix4::from_angle_x(Rad(90.0f32.to_radians())),
                [0.0, 6.0, 0.0],
                [3.0, 9.0, 3.0],
                [50.0, 6.0],
            ),
            (
                Matrix4::from_angle_z(Rad(180.0f32.to_radians()))
                    * Matrix4::from_angle_x(Rad(90.0f32.to_radians())),
                [-16.0, 6.0, 0.0],
                [-13.0, 9.0, 3.0],
                [50.0, 18.0],
            ),
        ]
    } else {
        [
            (
                Matrix4::from_angle_x(Rad(90.0f32.to_radians())),
                [0.0, 6.0, -16.0],
                [3.0, 9.0, -13.0],
                [50.0, 0.0],
            ),
            (
                Matrix4::from_angle_z(Rad(270.0f32.to_radians()))
                    * Matrix4::from_angle_x(Rad(90.0f32.to_radians())),
                [-16.0, 6.0, -16.0],
                [-13.0, 9.0, -13.0],
                [50.0, 12.0],
            ),
        ]
    };
    for (rot, min, max, tex_off) in legs {
        push_box(
            out,
            idx,
            [px(min[0]), px(min[1]), px(min[2])],
            [px(max[0]), px(max[1]), px(max[2])],
            tex_off,
            tex,
            rect,
            &(m * rot),
            WHITE,
        );
    }
}

/// Crâne/tête (`SkullBlockRenderer.renderSkull` + modèles
/// `SkullModel` / `PiglinHeadModel` / `DragonHeadModel`).
///
/// `T(0.5, 0, 0.5)` (debout) ou `T(0.5 - stepX·0.25, 0.25, 0.5 - stepZ·0.25)`
/// (mural), `scale(-1, -1, 1)`, `yRot = yaw + 180°` (notre convention).
#[allow(clippy::too_many_arguments)]
fn push_skull(
    out: &mut Vec<BlockEntityVertex>,
    idx: &mut Vec<u32>,
    kind: SkullType,
    wall: bool,
    yaw: f32,
    animation: f32,
    world: &Matrix4<f32>,
    uvs: &UvMap,
) {
    let rect = resolve_uv(uvs, kind.texture_name());
    let px = |v: f32| v / 16.0;
    let theta = yaw + 180.0;
    // Annule le lacet de `world` (le crâne gère sa rotation via `head.yRot`).
    let base = *world * rotate_y([0.5, 0.0, 0.5], -yaw.to_radians());
    let rad = theta.to_radians();
    let (offset, tex_size) = if wall {
        let step_x = yaw.to_radians().sin();
        let step_z = yaw.to_radians().cos();
        (
            cgmath::vec3(0.5 - step_x * 0.25, 0.25, 0.5 - step_z * 0.25),
            [64.0, 64.0],
        )
    } else {
        (cgmath::vec3(0.5, 0.0, 0.5), [64.0, 32.0])
    };
    let outer =
        base * Matrix4::from_translation(offset) * Matrix4::from_nonuniform_scale(-1.0, -1.0, 1.0);

    if kind == SkullType::Dragon {
        // `DragonHeadModel.renderToBuffer` : T(0,-0.374375,0)·scale(0.75).
        let m = outer
            * Matrix4::from_translation(cgmath::vec3(0.0, -0.374375, 0.0))
            * Matrix4::from_nonuniform_scale(0.75, 0.75, 0.75)
            * Matrix4::from_angle_y(Rad(rad));
        let tex = [256.0, 256.0];
        let mut cube =
            |min: [f32; 3], max: [f32; 3], uv: [f32; 2], size: [f32; 3], m: &Matrix4<f32>| {
                push_box_sized(out, idx, min, max, uv, tex, size, rect, m, WHITE);
            };
        cube(
            [px(-6.0), px(-1.0), px(-24.0)],
            [px(6.0), px(4.0), px(-8.0)],
            [176.0, 44.0],
            [12.0, 5.0, 16.0],
            &m,
        );
        cube(
            [px(-8.0), px(-8.0), px(-10.0)],
            [px(8.0), px(8.0), px(6.0)],
            [112.0, 30.0],
            [16.0, 16.0, 16.0],
            &m,
        );
        for x in [-5.0, 3.0] {
            cube(
                [px(x), px(-12.0), px(-4.0)],
                [px(x + 2.0), px(-8.0), px(2.0)],
                [0.0, 0.0],
                [2.0, 4.0, 6.0],
                &m,
            );
            cube(
                [px(x), px(-3.0), px(-22.0)],
                [px(x + 2.0), px(-1.0), px(-18.0)],
                [112.0, 0.0],
                [2.0, 2.0, 4.0],
                &m,
            );
        }
        let jaw_angle = crate::world::block_entity::skull::dragon_jaw_angle(animation);
        drop(cube);
        let jaw = m * part_rotation(
            [0.0, px(4.0), px(-8.0)],
            Matrix4::from_angle_x(Rad(jaw_angle)),
        );
        push_box_sized(
            out,
            idx,
            [px(-6.0), 0.0, px(-16.0)],
            [px(6.0), px(4.0), 0.0],
            [176.0, 65.0],
            tex,
            [12.0, 4.0, 16.0],
            rect,
            &jaw,
            WHITE,
        );
        return;
    }

    let m = outer * Matrix4::from_angle_y(Rad(rad));
    if kind == SkullType::Piglin {
        let tex = [64.0, 64.0];
        let mut cube =
            |min: [f32; 3], max: [f32; 3], uv: [f32; 2], size: [f32; 3], m: &Matrix4<f32>| {
                push_box_sized(out, idx, min, max, uv, tex, size, rect, m, WHITE);
            };
        cube(
            [px(-5.0), px(-8.0), px(-4.0)],
            [px(5.0), 0.0, px(4.0)],
            [0.0, 0.0],
            [10.0, 8.0, 8.0],
            &m,
        );
        cube(
            [px(-2.0), px(-4.0), px(-5.0)],
            [px(2.0), 0.0, px(-4.0)],
            [31.0, 1.0],
            [4.0, 4.0, 1.0],
            &m,
        );
        cube(
            [px(2.0), px(-2.0), px(-5.0)],
            [px(3.0), 0.0, px(-4.0)],
            [2.0, 4.0],
            [1.0, 2.0, 1.0],
            &m,
        );
        cube(
            [px(-3.0), px(-2.0), px(-5.0)],
            [px(-2.0), 0.0, px(-4.0)],
            [2.0, 0.0],
            [1.0, 2.0, 1.0],
            &m,
        );
        // Oreilles (`PiglinHeadModel.setupAnim` : zRot piloté par animation).
        drop(cube);
        let (left_rot, right_rot) =
            crate::world::block_entity::skull::piglin_ear_rotations(animation);
        for (pivot_x, tex_off, z_rot) in [
            (4.5f32, [51.0, 6.0], left_rot),
            (-4.5, [39.0, 6.0], right_rot),
        ] {
            let ear = m * part_rotation(
                [px(pivot_x), px(-6.0), 0.0],
                Matrix4::from_angle_z(Rad(z_rot)),
            );
            let (min_x, max_x) = if pivot_x > 0.0 {
                (0.0, 1.0)
            } else {
                (-1.0, 0.0)
            };
            push_box_sized(
                out,
                idx,
                [px(min_x), 0.0, px(-2.0)],
                [px(max_x), px(5.0), px(2.0)],
                tex_off,
                tex,
                [1.0, 5.0, 4.0],
                rect,
                &ear,
                WHITE,
            );
        }
        return;
    }

    // Modèle humanoïde 8×8×8 (`SkullModel.createHeadModel`).
    push_box(
        out,
        idx,
        [px(-4.0), px(-8.0), px(-4.0)],
        [px(4.0), 0.0, px(4.0)],
        [0.0, 0.0],
        if kind == SkullType::Player {
            [64.0, 64.0]
        } else {
            [64.0, 32.0]
        },
        rect,
        &m,
        WHITE,
    );
    if kind == SkullType::Player {
        // Chapeau (`createHumanoidHeadLayer`, CubeDeformation 0.25).
        push_box_sized(
            out,
            idx,
            [px(-4.25), px(-8.25), px(-4.25)],
            [px(4.25), px(0.25), px(4.25)],
            [32.0, 0.0],
            [64.0, 64.0],
            [8.5, 8.5, 8.5],
            rect,
            &m,
            [1.0, 1.0, 1.0, 0.6],
        );
    }
    let _ = tex_size;
}

/// `UvRect` → `(u_min, v_min, u_max, v_max)` pour `EndPortalAuxVertex`.
fn rect4(rect: UvRect) -> [f32; 4] {
    [rect.u_min, rect.v_min, rect.u_max, rect.v_max]
}

/// Une face du renderer `end_portal`/`end_gateway`.
///
/// Vanilla (`TheEndPortalRenderer.renderFace`) n'émet que des positions : le
/// format de sommet est `DefaultVertexFormat.POSITION`. Les UV de `BlockEntityVertex`
/// restent donc nulles ; le shader dérive `texProj0` de la position clip et
/// échantillonne les deux textures via `EndPortalAuxVertex`.
fn push_end_portal_face(
    out: &mut Vec<BlockEntityVertex>,
    idx: &mut Vec<u32>,
    aux: &mut Vec<EndPortalAuxVertex>,
    corners: [[f32; 3]; 4],
    world: &Matrix4<f32>,
    sky_rect: UvRect,
    portal_rect: UvRect,
    layers: u8,
) {
    let base = out.len() as u32;
    for corner in corners {
        out.push(BlockEntityVertex {
            position: transform_point(world, corner),
            uv: [0.0, 0.0],
            tint: WHITE,
            light: GLOW_LIGHT,
        });
        aux.push(EndPortalAuxVertex {
            sky_rect: rect4(sky_rect),
            portal_rect: rect4(portal_rect),
            layers: f32::from(layers),
            game_time: 0.0,
        });
    }
    idx.extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
}

/// Portail de l'End (`TheEndPortalRenderer.renderCube`).
///
/// `renderCube` appelle six `renderFace`, mais
/// `TheEndPortalBlockEntity.shouldRenderFace` ne rend que les faces d'axe Y :
/// **deux quads** (DOWN `y = getOffsetDown() = 0.375`, UP
/// `y = getOffsetUp() = 0.75`). Il n'y a **aucun** offset `-0.001` dans la
/// version 1.20.1 de référence.
///
/// Écart mineur : le pipeline partagé des block entities garde `cull_mode:
/// None` (nécessaire aux panneaux plats) alors que `RenderType.endPortal` est
/// `CULL` ; les quads sont opaques et triés par profondeur, l'effet est
/// invisible hors caméra à l'intérieur du bloc.
fn push_end_portal(
    out: &mut Vec<BlockEntityVertex>,
    idx: &mut Vec<u32>,
    aux: &mut Vec<EndPortalAuxVertex>,
    world: &Matrix4<f32>,
    uvs: &UvMap,
) {
    let sky = resolve_uv(uvs, END_SKY_TEXTURE);
    let portal = resolve_uv(uvs, END_PORTAL_TEXTURE);
    let down = END_PORTAL_OFFSET_DOWN;
    let up = END_PORTAL_OFFSET_UP;
    // Ordre exact de `renderCube` : DOWN puis UP (SOUTH/NORTH/EAST/WEST sont
    // filtrés par `shouldRenderFace`).
    push_end_portal_face(
        out,
        idx,
        aux,
        [
            [0.0, down, 0.0],
            [1.0, down, 0.0],
            [1.0, down, 1.0],
            [0.0, down, 1.0],
        ],
        world,
        sky,
        portal,
        END_PORTAL_LAYERS,
    );
    push_end_portal_face(
        out,
        idx,
        aux,
        [
            [0.0, up, 1.0],
            [1.0, up, 1.0],
            [1.0, up, 0.0],
            [0.0, up, 0.0],
        ],
        world,
        sky,
        portal,
        END_PORTAL_LAYERS,
    );
}

/// Passerelle de l'End (`TheEndGatewayRenderer`) : faisceau de spawn/cooldown
/// (`BeaconRenderer.renderBeaconBeam` avec `end_gateway_beam.png`, rayons
/// `0.15`/`0.175`) puis cube `y = 0..1` (`getOffsetDown() = 0`,
/// `getOffsetUp() = 1`), faces filtrées par `Block.shouldRenderFace`.
///
/// Le faisceau n'existe que si `isSpawning()` (`age < 200`) ou
/// `isCoolingDown()` (`teleportCooldown > 0`) :
///   - `f` = `sin(percent × π)` où `percent` est `getSpawnPercent(partial)`
///     (magenta, hauteur `maxBuildHeight` = 256 dans l'End) ou
///     `getCooldownPercent(partial)` (violet, hauteur 50) ;
///   - `i = floor(f × hauteur)`, tube de `-i` à `+i` autour de la passerelle ;
///   - rotation `(floorMod(gameTime, 40) + partial) × 2.25 − 45` degrés ;
///   - alpha identiques à `renderBeaconBeam` (1,0 et 0,125).
///
/// `time` est l'horloge d'animation en secondes (`gameTime + partial` en
/// ticks) : la partie fractionnaire donne le `partialTick` de la frame.
#[allow(clippy::too_many_arguments)]
fn push_end_gateway(
    out: &mut Vec<BlockEntityVertex>,
    idx: &mut Vec<u32>,
    aux: &mut Vec<EndPortalAuxVertex>,
    age: f32,
    teleport_cooldown: i32,
    faces: u8,
    time: f32,
    world: &Matrix4<f32>,
    uvs: &UvMap,
) {
    let spawning = age < 200.0;
    let cooling_down = teleport_cooldown > 0;
    if spawning || cooling_down {
        let ticks = time * 20.0;
        let partial = ticks.fract();
        let percent = if spawning {
            ((age + partial) / 200.0).clamp(0.0, 1.0)
        } else {
            1.0 - ((teleport_cooldown as f32 - partial) / 40.0).clamp(0.0, 1.0)
        };
        let height = if spawning {
            END_GATEWAY_SPAWN_HEIGHT
        } else {
            50.0
        };
        let f = (percent * std::f32::consts::PI).sin();
        let i = (f * height).floor();
        let color = if spawning {
            END_GATEWAY_SPAWN_COLOR
        } else {
            END_GATEWAY_COOLDOWN_COLOR
        };
        let f_rot = ticks.rem_euclid(40.0);
        let angle = (f_rot * 2.25 - 45.0).to_radians();
        let m = *world * rotate_y([0.5, 0.0, 0.5], angle);
        let rect = resolve_uv(uvs, END_GATEWAY_BEAM_TEXTURE);
        let before = out.len();
        push_beam_pair(
            out,
            idx,
            rect,
            &m,
            -i,
            i,
            color,
            END_GATEWAY_BEAM_INNER_RADIUS,
            END_GATEWAY_BEAM_OUTER_RADIUS,
        );
        // Le faisceau n'utilise pas le shader `end_portal` : attributs
        // auxiliaires nuls pour garder `aux.len() == out.len()`.
        aux.extend(
            std::iter::repeat(EndPortalAuxVertex::default()).take(out.len() - before),
        );
    }
    let sky = resolve_uv(uvs, END_SKY_TEXTURE);
    let portal = resolve_uv(uvs, END_PORTAL_TEXTURE);
    let y0 = END_GATEWAY_OFFSET_DOWN;
    let y1 = END_GATEWAY_OFFSET_UP;
    let mut face = |bit: u8, corners: [[f32; 3]; 4]| {
        if faces & bit != 0 {
            push_end_portal_face(
                out,
                idx,
                aux,
                corners,
                world,
                sky,
                portal,
                END_GATEWAY_LAYERS,
            );
        }
    };
    // Ordre exact de `renderCube` : SOUTH, NORTH, EAST, WEST, DOWN, UP.
    face(
        END_GATEWAY_FACE_SOUTH,
        [
            [0.0, y0, 1.0],
            [1.0, y0, 1.0],
            [1.0, y1, 1.0],
            [0.0, y1, 1.0],
        ],
    );
    face(
        END_GATEWAY_FACE_NORTH,
        [
            [1.0, y0, 0.0],
            [0.0, y0, 0.0],
            [0.0, y1, 0.0],
            [1.0, y1, 0.0],
        ],
    );
    face(
        END_GATEWAY_FACE_EAST,
        [
            [1.0, y0, 1.0],
            [1.0, y0, 0.0],
            [1.0, y1, 0.0],
            [1.0, y1, 1.0],
        ],
    );
    face(
        END_GATEWAY_FACE_WEST,
        [
            [0.0, y0, 0.0],
            [0.0, y0, 1.0],
            [0.0, y1, 1.0],
            [0.0, y1, 0.0],
        ],
    );
    face(
        END_GATEWAY_FACE_DOWN,
        [
            [0.0, y0, 0.0],
            [1.0, y0, 0.0],
            [1.0, y0, 1.0],
            [0.0, y0, 1.0],
        ],
    );
    face(
        END_GATEWAY_FACE_UP,
        [
            [0.0, y1, 1.0],
            [1.0, y1, 1.0],
            [1.0, y1, 0.0],
            [0.0, y1, 0.0],
        ],
    );
}

// ── Rendu GPU ───────────────────────────────────────────────────────────────

/// Shader WGSL des block entities. Même layout de bind group (atlas + sampler +
/// UBO caméra/brouillard) que les entités ; mélange alpha pour les plans
/// translucides (bannières, faisceaux, portails).
pub const BLOCK_ENTITY_WGSL: &str = r#"
struct Uniforms {
    mvp: mat4x4<f32>,
    fog_color: vec4<f32>,
    fog_start: f32,
    fog_end: f32,
    fog_kind: u32,
    fog_param: f32,
    camera_pos: vec3<f32>,
    day_light: f32,
}

@group(0) @binding(0) var texture: texture_2d<f32>;
@group(0) @binding(1) var tex_sampler: sampler;
@group(0) @binding(2) var<uniform> uniforms: Uniforms;
// Lightmap 16×16 (`LightTexture`) : x = block_light, y = sky_light.
@group(1) @binding(0) var lightmap_tex: texture_2d<f32>;
@group(1) @binding(1) var lightmap_sampler: sampler;

// `COLORS[]` de `rendertype_end_portal.fsh` (indexation dynamique : `var`).
var<private> END_PORTAL_COLORS: array<vec3<f32>, 16> = array<vec3<f32>, 16>(
    vec3<f32>(0.022087, 0.098399, 0.110818),
    vec3<f32>(0.011892, 0.095924, 0.089485),
    vec3<f32>(0.027636, 0.101689, 0.100326),
    vec3<f32>(0.046564, 0.109883, 0.114838),
    vec3<f32>(0.064901, 0.117696, 0.097189),
    vec3<f32>(0.063761, 0.086895, 0.123646),
    vec3<f32>(0.084817, 0.111994, 0.166380),
    vec3<f32>(0.097489, 0.154120, 0.091064),
    vec3<f32>(0.106152, 0.131144, 0.195191),
    vec3<f32>(0.097721, 0.110188, 0.187229),
    vec3<f32>(0.133516, 0.138278, 0.148582),
    vec3<f32>(0.070006, 0.243332, 0.235792),
    vec3<f32>(0.196766, 0.142899, 0.214696),
    vec3<f32>(0.047281, 0.315338, 0.321970),
    vec3<f32>(0.204675, 0.390010, 0.302066),
    vec3<f32>(0.080955, 0.314821, 0.661491),
);

struct VertexInput {
    @location(0) position: vec3<f32>,
    @location(1) uv: vec2<f32>,
    @location(2) tint: vec4<f32>,
    @location(3) light: vec2<f32>,
    // Second vertex buffer (`EndPortalAuxVertex`) : zéros hors portail.
    @location(4) sky_rect: vec4<f32>,
    @location(5) portal_rect: vec4<f32>,
    // x = EndPortalLayers (0 = pas un portail), y = GameTime (0..1).
    @location(6) portal_meta: vec2<f32>,
}

struct VertexOutput {
    @builtin(position) clip_position: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) tint: vec4<f32>,
    @location(2) world_pos: vec3<f32>,
    @location(3) light: vec2<f32>,
    // `texProj0 = projection_from_position(gl_Position)` (projection.glsl).
    @location(4) tex_proj: vec4<f32>,
    @location(5) sky_rect: vec4<f32>,
    @location(6) portal_rect: vec4<f32>,
    @location(7) portal_meta: vec2<f32>,
}

@vertex
fn vs_main(model: VertexInput) -> VertexOutput {
    var output: VertexOutput;
    let clip = uniforms.mvp * vec4<f32>(model.position, 1.0);
    output.clip_position = clip;
    output.uv = model.uv;
    output.tint = model.tint;
    output.world_pos = model.position;
    output.light = model.light;
    output.tex_proj = vec4<f32>(
        clip.x * 0.5 + clip.w,
        clip.y * 0.5 + clip.w,
        clip.z,
        clip.w,
    );
    output.sky_rect = model.sky_rect;
    output.portal_rect = model.portal_rect;
    output.portal_meta = model.portal_meta;
    return output;
}

fn compute_fog(dist: f32) -> f32 {
    let span = max(uniforms.fog_end - uniforms.fog_start, 1e-3);
    var f = clamp((dist - uniforms.fog_start) / span, 0.0, 1.0);
    if (uniforms.fog_kind == 1u) {
        f = 1.0 - exp(-uniforms.fog_param * max(dist, 0.0));
    }
    return clamp(f, 0.0, 1.0);
}

// L'atlas du port est sRGB décodé par le sampler ; Vanilla multiplie les
// valeurs **encodées** puis écrit dans une cible non-sRGB. On ré-encode pour
// reproduire les mêmes produits, puis on décode le résultat final (cible sRGB).
fn linear_to_srgb(c: vec3<f32>) -> vec3<f32> {
    let x = max(c, vec3<f32>(0.0));
    let lo = x * 12.92;
    let hi = 1.055 * pow(x, vec3<f32>(1.0 / 2.4)) - 0.055;
    return select(lo, hi, x > vec3<f32>(0.0031308));
}

fn srgb_to_linear(c: vec3<f32>) -> vec3<f32> {
    let x = max(c, vec3<f32>(0.0));
    let lo = x / 12.92;
    let hi = pow((x + vec3<f32>(0.055)) / 1.055, vec3<f32>(2.4));
    return select(lo, hi, x > vec3<f32>(0.04045));
}

// `textureProj` + GL_REPEAT, restreint au rectangle du sprite dans l'atlas.
fn sample_projected(tex_proj: vec4<f32>, rect: vec4<f32>) -> vec3<f32> {
    var p = tex_proj.xy / tex_proj.w;
    p = fract(p);
    let atlas_uv = rect.xy + p * (rect.zw - rect.xy);
    return textureSampleLevel(texture, tex_sampler, atlas_uv, 0.0).rgb;
}

// `end_portal_layer(float layer)` de `rendertype_end_portal.fsh`.
fn end_portal_layer(layer: f32, game_time: f32) -> mat4x4<f32> {
    let translate = mat4x4<f32>(
        vec4<f32>(1.0, 0.0, 0.0, 17.0 / layer),
        vec4<f32>(0.0, 1.0, 0.0, (2.0 + layer / 1.5) * (game_time * 1.5)),
        vec4<f32>(0.0, 0.0, 1.0, 0.0),
        vec4<f32>(0.0, 0.0, 0.0, 1.0),
    );
    let angle = radians((layer * layer * 4321.0 + layer * 9.0) * 2.0);
    let c = cos(angle);
    let s = sin(angle);
    let k = (4.5 - layer / 4.0) * 2.0;
    // `mat4(mat2(scale * rotate))` : colonnes (k·c, -k·s) et (k·s, k·c).
    let scale_rotate = mat4x4<f32>(
        vec4<f32>(k * c, -k * s, 0.0, 0.0),
        vec4<f32>(k * s, k * c, 0.0, 0.0),
        vec4<f32>(0.0, 0.0, 1.0, 0.0),
        vec4<f32>(0.0, 0.0, 0.0, 1.0),
    );
    let scale_translate = mat4x4<f32>(
        vec4<f32>(0.5, 0.0, 0.0, 0.25),
        vec4<f32>(0.0, 0.5, 0.0, 0.25),
        vec4<f32>(0.0, 0.0, 1.0, 0.0),
        vec4<f32>(0.0, 0.0, 0.0, 1.0),
    );
    return scale_rotate * translate * scale_translate;
}

// GLSL `v * M` (vecteur ligne) : composante j = dot(v, colonne j).
fn row_mul(v: vec4<f32>, m: mat4x4<f32>) -> vec4<f32> {
    return vec4<f32>(dot(v, m[0]), dot(v, m[1]), dot(v, m[2]), dot(v, m[3]));
}

fn end_portal_color(input: VertexOutput) -> vec3<f32> {
    // Base : Sampler0 (`end_sky`) × COLORS[0].
    var color = linear_to_srgb(sample_projected(input.tex_proj, input.sky_rect))
        * END_PORTAL_COLORS[0];
    let layers = u32(input.portal_meta.x + 0.5);
    for (var i: u32 = 0u; i < layers; i = i + 1u) {
        let layer = f32(i + 1u);
        let projected = row_mul(
            input.tex_proj,
            end_portal_layer(layer, input.portal_meta.y),
        );
        color += linear_to_srgb(sample_projected(projected, input.portal_rect))
            * END_PORTAL_COLORS[i];
    }
    return srgb_to_linear(clamp(color, vec3<f32>(0.0), vec3<f32>(1.0)));
}

@fragment
fn fs_main(input: VertexOutput) -> @location(0) vec4<f32> {
    // RenderType `end_portal`/`end_gateway` : pas de lightmap, pas de brouillard,
    // alpha 1 (blend SRCA/1-SRCA du shader JSON).
    if (input.portal_meta.x > 0.5) {
        return vec4<f32>(end_portal_color(input), 1.0);
    }
    let tex_color = textureSample(texture, tex_sampler, input.uv);
    let alpha = tex_color.a * input.tint.a;
    if (alpha < 0.02) {
        discard;
    }
    let light = textureSample(
        lightmap_tex,
        lightmap_sampler,
        vec2<f32>((input.light.x + 0.5) / 16.0, (input.light.y + 0.5) / 16.0),
    ).rgb;
    let base_color = tex_color.rgb * srgb_to_linear(input.tint.rgb) * light;
    let fog_factor = compute_fog(distance(input.world_pos, uniforms.camera_pos));
    return vec4<f32>(mix(base_color, uniforms.fog_color.rgb, fog_factor), alpha);
}
"#;

/// Vrai si la géométrie d'une block entity dépend de l'horloge de rendu
/// (`time` en secondes ou `game_time` de journée) ou de la caméra :
/// bannière (ondulation), beacon (défilement UV), conduit (rotation/œil),
/// livre de table (bob/pages), boîte de shulker (interpolation `progress`),
/// portail et passerelle de l'End (shader animé). Toutes les autres espèces
/// sont statiques : leur géométrie ne change que lorsque les données changent.
pub fn block_entity_kind_animates_with_time(kind: &BlockEntityKind) -> bool {
    matches!(
        kind,
        BlockEntityKind::Banner { .. }
            | BlockEntityKind::Beacon { .. }
            | BlockEntityKind::Conduit { .. }
            | BlockEntityKind::EnchantingTableBook { .. }
            | BlockEntityKind::Shulker { .. }
            | BlockEntityKind::EndPortal { .. }
            | BlockEntityKind::EndGateway { .. }
            | BlockEntityKind::EndGatewayFaces { .. }
    )
}

/// Même test que [`block_entity_kind_animates_with_time`] sur une instance
/// convertie : seules ces espèces sont reconstruites à chaque frame ; les
/// autres (panneaux, coffres, crânes, lits, feux de camp, pot décoré, …)
/// peuvent réutiliser leur géométrie en cache dès que l'instance n'a pas changé.
pub fn block_entity_instance_animates_with_time(kind: &BlockEntityInstanceKind) -> bool {
    matches!(
        kind,
        BlockEntityInstanceKind::Banner { .. }
            | BlockEntityInstanceKind::Beacon { .. }
            | BlockEntityInstanceKind::Conduit { .. }
            | BlockEntityInstanceKind::Book { .. }
            | BlockEntityInstanceKind::Shulker { .. }
            | BlockEntityInstanceKind::EndPortal
            | BlockEntityInstanceKind::EndGateway { .. }
    )
}

/// Géométrie mise en cache d'une instance statique (indices locaux 0-based,
/// auxiliaires alignés sur les sommets). La clé est l'instance convertie
/// complète (position, yaw, lumière, état) : toute modification la reconstruit.
struct CachedInstanceGeometry {
    instance: BlockEntityInstance,
    vertices: Vec<BlockEntityVertex>,
    indices: Vec<u32>,
    aux: Vec<EndPortalAuxVertex>,
}

/// Cache par instance statique, partagé entre le renderer GPU et les tests
/// purs (sans wgpu). Aligné sur la liste d'instances fournie.
#[derive(Default)]
pub struct BlockEntityStaticCache {
    entries: Vec<Option<CachedInstanceGeometry>>,
    scratch_vertices: Vec<BlockEntityVertex>,
    scratch_indices: Vec<u32>,
    scratch_aux: Vec<EndPortalAuxVertex>,
    hits: u64,
}

impl BlockEntityStaticCache {
    /// Construit la géométrie de toutes les instances dans les tampons
    /// fournis (vidés d'abord) : les espèces animées et les instances
    /// statiques nouvelles ou modifiées sont maillées ; les instances
    /// statiques inchangées sont recopiées depuis le cache. Renvoie le nombre
    /// de réutilisations de cette frame.
    pub fn build_mesh_into(
        &mut self,
        instances: &[BlockEntityInstance],
        uvs: &UvMap,
        time: f32,
        game_time: f32,
        vertices: &mut Vec<BlockEntityVertex>,
        indices: &mut Vec<u32>,
        aux: &mut Vec<EndPortalAuxVertex>,
    ) -> u64 {
        vertices.clear();
        indices.clear();
        aux.clear();
        if self.entries.len() > instances.len() {
            self.entries.truncate(instances.len());
        }
        self.entries.resize_with(instances.len(), || None);
        let mut frame_hits = 0u64;
        for i in 0..instances.len() {
            let animated = block_entity_instance_animates_with_time(&instances[i].kind);
            if !animated {
                if let Some(cached) = &self.entries[i] {
                    if cached.instance == instances[i] {
                        let base = vertices.len() as u32;
                        vertices.extend_from_slice(&cached.vertices);
                        indices.extend(cached.indices.iter().map(|index| index + base));
                        aux.extend_from_slice(&cached.aux);
                        frame_hits += 1;
                        continue;
                    }
                }
            }
            if animated {
                block_entity_vertices_into(
                    &instances[i],
                    uvs,
                    time,
                    game_time,
                    vertices,
                    indices,
                    aux,
                );
            } else {
                let mut sv = std::mem::take(&mut self.scratch_vertices);
                let mut si = std::mem::take(&mut self.scratch_indices);
                let mut sa = std::mem::take(&mut self.scratch_aux);
                sv.clear();
                si.clear();
                sa.clear();
                block_entity_vertices_into(
                    &instances[i],
                    uvs,
                    time,
                    game_time,
                    &mut sv,
                    &mut si,
                    &mut sa,
                );
                let base = vertices.len() as u32;
                vertices.extend_from_slice(&sv);
                indices.extend(si.iter().map(|index| index + base));
                aux.extend_from_slice(&sa);
                self.entries[i] = Some(CachedInstanceGeometry {
                    instance: instances[i].clone(),
                    vertices: sv,
                    indices: si,
                    aux: sa,
                });
            }
        }
        self.hits = self.hits.saturating_add(frame_hits);
        debug_assert_eq!(aux.len(), vertices.len());
        frame_hits
    }

    /// Total des réutilisations depuis la création (diagnostic).
    pub fn hit_count(&self) -> u64 {
        self.hits
    }

    /// Oublie tout le cache (changement d'atlas par exemple).
    pub fn clear(&mut self) {
        self.entries.clear();
        self.scratch_vertices.clear();
        self.scratch_indices.clear();
        self.scratch_aux.clear();
        self.hits = 0;
    }
}

/// Vrai si la géométrie d'une décoration dépend de l'horloge de rendu
/// (`EndCrystalRenderer` : flottement/rotation/faisceau) ; cadres et tableaux
/// sont statiques (le reflet d'enchantement du cadre est animé par shader).
pub fn decoration_animates_with_time(
    decoration: &crate::render::entity::decoration::DecorationRenderData,
) -> bool {
    use crate::render::entity::decoration::DecorationRenderData;
    matches!(
        decoration,
        DecorationRenderData::EndCrystal(_) | DecorationRenderData::EndCrystalBeam(_)
    )
}

/// Décide si `BlockEntityRenderer::prepare` doit reconstruire instances et
/// géométrie : faux quand rien n'a changé et qu'aucune espèce n'est animée
/// par l'horloge (cas courant des panneaux/coffres/feux de camp statiques).
pub fn block_entity_geometry_needs_rebuild(
    data_dirty: bool,
    decorations_dirty: bool,
    data: &[BlockEntityRenderData],
    decorations: &[crate::render::entity::decoration::DecorationRenderData],
) -> bool {
    data_dirty
        || decorations_dirty
        || data
            .iter()
            .any(|d| block_entity_kind_animates_with_time(&d.kind))
        || decorations.iter().any(decoration_animates_with_time)
}

/// Rendu GPU des block entities : pipeline + buffers dynamiques + cache UV.
pub struct BlockEntityRenderer {
    pipeline: wgpu::RenderPipeline,
    vertex_buffer: wgpu::Buffer,
    /// Second vertex buffer : attributs `rendertype_end_portal` (locations 4..6).
    aux_buffer: wgpu::Buffer,
    index_buffer: wgpu::Buffer,
    vertex_capacity: usize,
    aux_capacity: usize,
    index_capacity: usize,
    vertex_count: u32,
    index_count: u32,
    /// UV d'atlas par nom de texture (clonées depuis `DynamicTextureAtlas`).
    uvs: UvMap,
    /// Données brutes de l'app (converties en instances à chaque `prepare`).
    data: Vec<BlockEntityRenderData>,
    /// Entités décoratives (cadres d'objet, tableaux) : même atlas/pipeline,
    /// géométrie fournie par `render::entity::decoration`.
    decorations: Vec<crate::render::entity::decoration::DecorationRenderData>,
    /// Reflet d'enchantement des items de cadres (même repère que les
    /// décorations), reconstruit à chaque `prepare`.
    decoration_glint: crate::render::entity::glint::GlintMesh,
    instances: Vec<BlockEntityInstance>,
    /// Tampons du maillage reconstruit (réutilisés d'une reconstruction à
    /// l'autre : aucune allocation de `Vec` par instance ni par frame).
    mesh_vertices: Vec<BlockEntityVertex>,
    mesh_indices: Vec<u32>,
    mesh_aux: Vec<EndPortalAuxVertex>,
    /// Tampons réutilisés pour la géométrie des entités décoratives (cadres,
    /// tableaux, cristaux) avant concaténation au maillage du frame.
    decoration_vertices_scratch: Vec<BlockEntityVertex>,
    decoration_indices_scratch: Vec<u32>,
    /// `Camera.getYRot()` / `getXRot()` (degrés, convention Vanilla) pour le
    /// billboard de l'œil de conduit.
    camera_yaw: f32,
    camera_pitch: f32,
    /// Empreinte des derniers sommets uploadés.
    mesh_hash: u64,
    /// Les données ont changé depuis le dernier `prepare` (comparaison par
    /// valeur dans `set_data`, sans ré-allocation quand elles sont identiques).
    data_dirty: bool,
    /// Idem pour les décorations.
    decorations_dirty: bool,
    /// Nombre de `prepare` ayant réellement reconstruit la géométrie
    /// (diagnostic/tests de perf sans GPU).
    geometry_rebuilds: u64,
    /// Cache par instance statique, utilisé quand une block entity animée
    /// force une reconstruction de la frame : seules les instances animées ou
    /// modifiées sont maillées, les panneaux/coffres statiques sont recopiés
    /// depuis leur géométrie déjà construite.
    static_cache: BlockEntityStaticCache,
}

impl BlockEntityRenderer {
    /// Crée le pipeline et les buffers initiaux. Aucune texture dédiée : les UV
    /// proviennent de l'atlas dynamique (une seule passe, un seul bind group).
    pub fn new(
        device: &wgpu::Device,
        pipeline_layout: &wgpu::PipelineLayout,
        format: wgpu::TextureFormat,
        entries: &AtlasEntryMap,
    ) -> Self {
        let shader = super::pipelines::create_block_entity_shader(device);
        let pipeline = super::pipelines::create_block_entity_pipeline(
            device,
            pipeline_layout,
            format,
            &shader,
        );
        let vertex_capacity = super::pipelines::BLOCK_ENTITY_INITIAL_VERTEX_CAPACITY;
        let index_capacity = super::pipelines::BLOCK_ENTITY_INITIAL_INDEX_CAPACITY;
        let vertex_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Block Entity Vertex Buffer"),
            size: (vertex_capacity * std::mem::size_of::<BlockEntityVertex>()) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let aux_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Block Entity End Portal Aux Buffer"),
            size: (vertex_capacity * std::mem::size_of::<EndPortalAuxVertex>()) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let index_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Block Entity Index Buffer"),
            size: (index_capacity * std::mem::size_of::<u32>()) as u64,
            usage: wgpu::BufferUsages::INDEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let uvs = entries
            .iter()
            .map(|(name, entry)| (name.clone(), entry.uv))
            .collect();
        Self {
            pipeline,
            vertex_buffer,
            aux_buffer,
            index_buffer,
            vertex_capacity,
            aux_capacity: vertex_capacity,
            index_capacity,
            vertex_count: 0,
            index_count: 0,
            uvs,
            data: Vec::new(),
            decorations: Vec::new(),
            decoration_glint: crate::render::entity::glint::GlintMesh::default(),
            instances: Vec::new(),
            mesh_vertices: Vec::new(),
            mesh_indices: Vec::new(),
            mesh_aux: Vec::new(),
            decoration_vertices_scratch: Vec::new(),
            decoration_indices_scratch: Vec::new(),
            camera_yaw: 0.0,
            camera_pitch: 0.0,
            mesh_hash: 0,
            data_dirty: false,
            decorations_dirty: false,
            geometry_rebuilds: 0,
            static_cache: BlockEntityStaticCache::default(),
        }
    }

    /// Lacet/tangage caméra (`Camera.getYRot`/`getXRot`, degrés Vanilla).
    /// Utilisé uniquement par l'œil billboardé du conduit.
    pub fn set_camera(&mut self, yaw_deg: f32, pitch_deg: f32) {
        self.camera_yaw = yaw_deg;
        self.camera_pitch = pitch_deg;
    }

    /// Stocke les block entities fournies par l'app (aucun accès au monde).
    /// L'app reconstruit la liste à chaque frame : si elle est identique
    /// (comparaison par valeur), aucune copie ni reconstruction de géométrie
    /// n'a lieu.
    pub fn set_data(&mut self, data: &[BlockEntityRenderData]) {
        if self.data.as_slice() == data {
            return;
        }
        self.data.clear();
        self.data.extend_from_slice(data);
        self.data_dirty = true;
    }

    /// Stocke les entités décoratives (cadres d'objet, tableaux, cristaux).
    /// Même court-circuit par valeur que [`Self::set_data`].
    pub fn set_decorations(
        &mut self,
        decorations: &[crate::render::entity::decoration::DecorationRenderData],
    ) {
        if self.decorations.as_slice() == decorations {
            return;
        }
        self.decorations.clear();
        self.decorations.extend_from_slice(decorations);
        self.decorations_dirty = true;
    }

    /// Convertit les données en instances puis reconstruit la géométrie
    /// (l'upload GPU est ignoré si l'empreinte n'a pas changé).
    ///
    /// `time` = horloge d'animation (secondes) ; `game_time` =
    /// `RenderSystem.getShaderGameTime()` (fraction de journée 0..1) pour
    /// `rendertype_end_portal`.
    ///
    /// **Cache statique** : si les données et décorations sont inchangées et
    /// qu'aucun élément n'est animé par l'horloge ([`block_entity_kind_animates_with_time`],
    /// [`decoration_animates_with_time`]), la préparation est sautée et les
    /// buffers GPU précédents restent valides.
    pub fn prepare(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        time: f32,
        game_time: f32,
    ) {
        if !block_entity_geometry_needs_rebuild(
            self.data_dirty,
            self.decorations_dirty,
            &self.data,
            &self.decorations,
        ) {
            return;
        }
        self.data_dirty = false;
        self.decorations_dirty = false;
        self.geometry_rebuilds = self.geometry_rebuilds.saturating_add(1);
        block_entity_instances_with_camera_into(
            &self.data,
            time,
            [self.camera_yaw, self.camera_pitch],
            &mut self.instances,
        );
        // Reflet des items de cadres : indépendant de l'empreinte des quads
        // (le foil peut changer sans modifier la géométrie de l'item). Le
        // `GlintMesh` est vidé puis reconstruit sur place (capacité conservée).
        crate::render::entity::decoration::build_decoration_glint_into(
            &self.decorations,
            &self.uvs,
            &mut self.decoration_glint,
        );
        if self.instances.is_empty() && self.decorations.is_empty() {
            self.vertex_count = 0;
            self.index_count = 0;
            self.mesh_hash = 0;
            return;
        }
        // Maillage des block entities écrit directement dans les tampons
        // réutilisés du renderer (aucun `Vec` temporaire par instance). Les
        // instances statiques inchangées sont recopiées depuis leur cache :
        // une seule table d'enchantement ou bannière animée ne force plus le
        // re-maillage de tous les panneaux/coffres de la scène.
        self.static_cache.build_mesh_into(
            &self.instances,
            &self.uvs,
            time,
            game_time,
            &mut self.mesh_vertices,
            &mut self.mesh_indices,
            &mut self.mesh_aux,
        );
        let mut decoration_vertices = std::mem::take(&mut self.decoration_vertices_scratch);
        let mut decoration_indices = std::mem::take(&mut self.decoration_indices_scratch);
        crate::render::entity::decoration::build_decoration_vertices_into(
            &self.decorations,
            &self.uvs,
            time,
            &mut decoration_vertices,
            &mut decoration_indices,
        );
        if !decoration_vertices.is_empty() {
            let base = self.mesh_vertices.len() as u32;
            self.mesh_aux.extend(
                std::iter::repeat(EndPortalAuxVertex::default())
                    .take(decoration_vertices.len()),
            );
            self.mesh_vertices.extend_from_slice(&decoration_vertices);
            self.mesh_indices
                .extend(decoration_indices.iter().map(|index| index + base));
        }
        self.decoration_vertices_scratch = decoration_vertices;
        self.decoration_indices_scratch = decoration_indices;
        let vertices = &self.mesh_vertices;
        let indices = &self.mesh_indices;
        let aux = &self.mesh_aux;
        if vertices.is_empty() || indices.is_empty() {
            self.vertex_count = 0;
            self.index_count = 0;
            self.mesh_hash = 0;
            return;
        }
        debug_assert_eq!(aux.len(), vertices.len());
        let hash = mesh_hash(vertices, aux);
        if hash == self.mesh_hash {
            return;
        }
        self.mesh_hash = hash;

        if vertices.len() > self.vertex_capacity {
            self.vertex_capacity = (vertices.len() * 2).next_power_of_two();
            self.vertex_buffer = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("Block Entity Vertex Buffer (grown)"),
                size: (self.vertex_capacity * std::mem::size_of::<BlockEntityVertex>()) as u64,
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
        }
        if aux.len() > self.aux_capacity {
            self.aux_capacity = (aux.len() * 2).next_power_of_two();
            self.aux_buffer = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("Block Entity End Portal Aux Buffer (grown)"),
                size: (self.aux_capacity * std::mem::size_of::<EndPortalAuxVertex>()) as u64,
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
        }
        if indices.len() > self.index_capacity {
            self.index_capacity = (indices.len() * 2).next_power_of_two();
            self.index_buffer = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("Block Entity Index Buffer (grown)"),
                size: (self.index_capacity * std::mem::size_of::<u32>()) as u64,
                usage: wgpu::BufferUsages::INDEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
        }
        queue.write_buffer(&self.vertex_buffer, 0, bytemuck::cast_slice(vertices));
        queue.write_buffer(&self.aux_buffer, 0, bytemuck::cast_slice(aux));
        queue.write_buffer(&self.index_buffer, 0, bytemuck::cast_slice(indices));
        self.vertex_count = vertices.len() as u32;
        self.index_count = indices.len() as u32;
    }

    /// Nombre d'indices à dessiner (0 = aucune block entity).
    pub fn index_count(&self) -> u32 {
        self.index_count
    }

    /// Reflet d'enchantement des items de cadres de la dernière préparation.
    pub fn decoration_glint(&self) -> &crate::render::entity::glint::GlintMesh {
        &self.decoration_glint
    }

    /// Instances de la dernière préparation (diagnostic/tests).
    pub fn instances(&self) -> &[BlockEntityInstance] {
        &self.instances
    }

    /// Nombre de préparations ayant reconstruit la géométrie (diagnostic).
    pub fn geometry_rebuild_count(&self) -> u64 {
        self.geometry_rebuilds
    }

    /// Nombre de réutilisations du cache de géométrie statique (diagnostic).
    pub fn static_cache_hit_count(&self) -> u64 {
        self.static_cache.hit_count()
    }

    pub fn pipeline(&self) -> &wgpu::RenderPipeline {
        &self.pipeline
    }

    /// Dessine les quads dans la passe fournie (bind group 0 déjà lié).
    pub fn draw<'a>(&'a self, pass: &mut wgpu::RenderPass<'a>) {
        if self.index_count == 0 {
            return;
        }
        pass.set_vertex_buffer(0, self.vertex_buffer.slice(..));
        pass.set_vertex_buffer(1, self.aux_buffer.slice(..));
        pass.set_index_buffer(self.index_buffer.slice(..), wgpu::IndexFormat::Uint32);
        pass.draw_indexed(0..self.index_count, 0, 0..1);
    }
}

/// Empreinte FNV-1a des sommets + attributs portail (évite les uploads quand
/// rien n'a changé ; `GameTime` fait partie de l'empreinte).
fn mesh_hash(vertices: &[BlockEntityVertex], aux: &[EndPortalAuxVertex]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for v in vertices {
        for x in v
            .position
            .iter()
            .chain(v.uv.iter())
            .chain(v.tint.iter())
            .chain(v.light.iter())
        {
            mix(&mut h, x.to_bits() as u64);
        }
    }
    for a in aux {
        for x in a
            .sky_rect
            .iter()
            .chain(a.portal_rect.iter())
            .chain([a.layers, a.game_time].iter())
        {
            mix(&mut h, x.to_bits() as u64);
        }
    }
    h
}

#[inline]
fn mix(h: &mut u64, x: u64) {
    *h ^= x;
    *h = h.wrapping_mul(0x0000_0100_0000_01b3);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn uvs() -> UvMap {
        let mut map = UvMap::default();
        // Une région unique (et distincte) par texture utilisée.
        let mut names = vec![
            FALLBACK_TEXTURE,
            BEACON_BEAM_TEXTURE,
            CONDUIT_BASE_TEXTURE,
            CONDUIT_CAGE_TEXTURE,
            CONDUIT_OPEN_EYE_TEXTURE,
            CONDUIT_CLOSED_EYE_TEXTURE,
            CONDUIT_WIND_TEXTURE,
            CONDUIT_VERTICAL_WIND_TEXTURE,
            BANNER_BASE_TEXTURE,
            TEXT_WHITE_TEXTURE,
            ENCHANTING_BOOK_TEXTURE,
            BELL_BODY_TEXTURE,
            END_SKY_TEXTURE,
            END_PORTAL_TEXTURE,
            END_GATEWAY_BEAM_TEXTURE,
            CAMPFIRE_FIRE_TEXTURE,
            SOUL_CAMPFIRE_FIRE_TEXTURE,
            CAMPFIRE_LOG_TEXTURE,
            SPAWNER_TEXTURE,
            "minecraft_textures_font_ascii",
            "minecraft_textures_font_accented",
            "minecraft_textures_font_nonlatin_european",
        ];
        names.extend([
            ChestVariant::Normal.texture_name(),
            ChestVariant::Trapped.texture_name(),
            ChestVariant::Ender.texture_name(),
        ]);
        for wood in SignWood::ALL {
            names.push(wood.texture_name());
            names.push(wood.hanging_texture_name());
        }
        for color in ShulkerColor::ALL {
            names.push(color.texture_name());
        }
        for color in BedColor::ALL {
            names.push(color.texture_name());
        }
        for kind in SkullType::ALL {
            names.push(kind.texture_name());
        }
        for pattern in BannerPatternKind::ALL {
            names.push(pattern.texture_name());
        }
        // Pot décoré : une texture par motif (`entity/decorated_pot/`).
        for texture in [
            "minecraft_textures_entity_decorated_pot_decorated_pot_side",
            "minecraft_textures_entity_decorated_pot_angler_pottery_pattern",
            "minecraft_textures_entity_decorated_pot_archer_pottery_pattern",
            "minecraft_textures_entity_decorated_pot_arms_up_pottery_pattern",
            "minecraft_textures_entity_decorated_pot_blade_pottery_pattern",
            "minecraft_textures_entity_decorated_pot_brewer_pottery_pattern",
            "minecraft_textures_entity_decorated_pot_burn_pottery_pattern",
            "minecraft_textures_entity_decorated_pot_danger_pottery_pattern",
            "minecraft_textures_entity_decorated_pot_explorer_pottery_pattern",
            "minecraft_textures_entity_decorated_pot_friend_pottery_pattern",
            "minecraft_textures_entity_decorated_pot_heart_pottery_pattern",
            "minecraft_textures_entity_decorated_pot_heartbreak_pottery_pattern",
            "minecraft_textures_entity_decorated_pot_howl_pottery_pattern",
            "minecraft_textures_entity_decorated_pot_miner_pottery_pattern",
            "minecraft_textures_entity_decorated_pot_mourner_pottery_pattern",
            "minecraft_textures_entity_decorated_pot_plenty_pottery_pattern",
            "minecraft_textures_entity_decorated_pot_prize_pottery_pattern",
            "minecraft_textures_entity_decorated_pot_sheaf_pottery_pattern",
            "minecraft_textures_entity_decorated_pot_shelter_pottery_pattern",
            "minecraft_textures_entity_decorated_pot_skull_pottery_pattern",
            "minecraft_textures_entity_decorated_pot_snort_pottery_pattern",
        ] {
            names.push(texture);
        }
        for (i, name) in names.iter().enumerate() {
            if map.contains_key(*name) {
                continue;
            }
            // Régions distinctes (grille 20×20 de pas 0.05, largeur 0.008) :
            // aucun chevauchement, donc `colors_in_rect` identifie un motif.
            let col = (i % 20) as f32;
            let row = (i / 20) as f32;
            map.insert(
                (*name).to_string(),
                UvRect {
                    u_min: col * 0.05,
                    v_min: row * 0.05,
                    u_max: col * 0.05 + 0.008,
                    v_max: row * 0.05 + 0.008,
                },
            );
        }
        map
    }

    fn data(kind: BlockEntityKind) -> BlockEntityRenderData {
        BlockEntityRenderData {
            kind,
            position: [10.0, 64.0, -3.0],
            yaw: 37.0,
            light: crate::world::chunk::light::FULL_SKY,
        }
    }

    fn colors_in_rect(vertices: &[BlockEntityVertex], rect: UvRect) -> Vec<BlockEntityVertex> {
        vertices
            .iter()
            .copied()
            .filter(|v| {
                v.uv[0] >= rect.u_min - 1e-5
                    && v.uv[0] <= rect.u_max + 1e-5
                    && v.uv[1] >= rect.v_min - 1e-5
                    && v.uv[1] <= rect.v_max + 1e-5
            })
            .collect()
    }

    #[test]
    fn instances_depuis_donnees() {
        let cases = vec![
            BlockEntityKind::Chest {
                variant: ChestVariant::Normal,
                lid_open: 0.5,
            },
            BlockEntityKind::DoubleChest {
                variant: ChestVariant::Trapped,
                lid_open: 1.0,
                side: ChestSide::Left,
            },
            BlockEntityKind::Sign {
                wood: SignWood::Oak,
                front: SignText::default(),
                back: SignText::default(),
            },
            BlockEntityKind::WallSign {
                wood: SignWood::Spruce,
                front: SignText::default(),
                back: SignText::default(),
            },
            BlockEntityKind::Banner {
                base_color: [1.0, 0.0, 0.0, 1.0],
                patterns: Vec::new(),
                standing: true,
            },
            BlockEntityKind::Banner {
                base_color: [0.0, 0.0, 1.0, 1.0],
                patterns: Vec::new(),
                standing: false,
            },
            BlockEntityKind::Bed {
                color: BedColor::Red,
                head: true,
            },
            BlockEntityKind::Bed {
                color: BedColor::Red,
                head: false,
            },
            BlockEntityKind::Skull {
                kind: SkullType::Skeleton,
                wall: false,
                animation: 0.0,
            },
            BlockEntityKind::Skull {
                kind: SkullType::Dragon,
                wall: true,
                animation: 0.0,
            },
            BlockEntityKind::Skull {
                kind: SkullType::Piglin,
                wall: false,
                animation: 0.0,
            },
            BlockEntityKind::Beacon {
                beam_height: 16.0,
                color: [1.0, 1.0, 1.0],
                sections: Vec::new(),
            },
            BlockEntityKind::Conduit {
                active: true,
                eye_open: 1.0,
                tick_count: 120,
                active_rotation: 120.0,
            },
            BlockEntityKind::Conduit {
                active: false,
                eye_open: 0.0,
                tick_count: 0,
                active_rotation: 0.0,
            },
            BlockEntityKind::EnchantingTableBook {
                time: 0,
                rot: 0.0,
                o_rot: 0.0,
                flip: 0.0,
                o_flip: 0.0,
                open: 1.0,
                o_open: 1.0,
            },
            BlockEntityKind::Bell {
                swing: 0.15,
                axis: BellAxis::X,
            },
            BlockEntityKind::Bell {
                swing: -0.15,
                axis: BellAxis::Z,
            },
            BlockEntityKind::Shulker {
                color: ShulkerColor::White,
                facing: ShulkerFacing::Up,
                progress: 0.5,
                progress_old: 0.5,
            },
            BlockEntityKind::Campfire {
                soul: false,
                lit: true,
                items: [crate::inventory::ItemStack::EMPTY; 4],
            },
            BlockEntityKind::Spawner { spin: 90.0 },
            BlockEntityKind::EndPortal { layers: 0 },
            BlockEntityKind::EndGatewayFaces {
                age: 0.2,
                teleport_cooldown: 0,
                faces: END_GATEWAY_ALL_FACES,
            },
            BlockEntityKind::MovingPiston {
                block_id: crate::minecraft_data::id_by_name("stone").unwrap_or(1),
                head: false,
                sticky: false,
                short: false,
            },
            BlockEntityKind::MovingPiston {
                block_id: crate::minecraft_data::id_by_name("piston_head").unwrap_or(1),
                head: true,
                sticky: true,
                short: true,
            },
            BlockEntityKind::LecternBook,
        ];
        for kind in cases {
            // Feu de camp / spawner : la block entity Vanilla n'ajoute aucune
            // géométrie (items/entité non exposés), le modèle de bloc suffit.
            let empty = matches!(
                kind,
                BlockEntityKind::Campfire { .. } | BlockEntityKind::Spawner { .. }
            );
            let data = [data(kind)];
            let instances = block_entity_instances(&data, 1.25);
            assert_eq!(instances.len(), 1);
            assert_eq!(instances[0].position, [10.0, 64.0, -3.0]);
            assert_eq!(instances[0].yaw, 37.0);
            let (v, i) = block_entity_vertices(&instances[0], &uvs(), 1.25);
            if empty {
                assert!(
                    v.is_empty(),
                    "géométrie inattendue : {:?}",
                    instances[0].kind
                );
                continue;
            }
            assert!(!v.is_empty(), "géométrie vide : {:?}", instances[0].kind);
            assert_eq!(v.len() % 4, 0, "quads uniquement");
            assert_eq!(i.len(), v.len() / 4 * 6);
            assert!(i.iter().all(|&k| (k as usize) < v.len()));
        }
    }

    #[test]
    fn moving_piston_cube_a_la_position_interpolee() {
        let id = crate::minecraft_data::id_by_name("stone").unwrap_or(1);
        let instance = block_entity_instances(
            &[BlockEntityRenderData {
                kind: BlockEntityKind::MovingPiston {
                    block_id: id,
                    head: false,
                    sticky: false,
                    short: false,
                },
                position: [10.5, 64.25, -3.0],
                yaw: 0.0,
                light: crate::world::chunk::light::FULL_SKY,
            }],
            0.0,
        );
        let (v, i) = block_entity_vertices(&instance[0], &uvs(), 0.0);
        assert_eq!(v.len(), 24, "cube : 6 quads");
        assert_eq!(i.len(), 36);
        let xs: Vec<f32> = v.iter().map(|v| v.position[0]).collect();
        let ys: Vec<f32> = v.iter().map(|v| v.position[1]).collect();
        let zs: Vec<f32> = v.iter().map(|v| v.position[2]).collect();
        assert!((xs.iter().cloned().fold(f32::MAX, f32::min) - 10.5).abs() < 1e-5);
        assert!((xs.iter().cloned().fold(f32::MIN, f32::max) - 11.5).abs() < 1e-5);
        assert!((ys.iter().cloned().fold(f32::MAX, f32::min) - 64.25).abs() < 1e-5);
        assert!((ys.iter().cloned().fold(f32::MIN, f32::max) - 65.25).abs() < 1e-5);
        assert!((zs.iter().cloned().fold(f32::MAX, f32::min) + 3.0).abs() < 1e-5);
        assert!((zs.iter().cloned().fold(f32::MIN, f32::max) + 2.0).abs() < 1e-5);
    }

    #[test]
    fn moving_piston_tete_oriente_et_tige_courte() {
        let id = crate::minecraft_data::id_by_name("piston_head").unwrap_or(1);
        let long = block_entity_instances(
            &[data(BlockEntityKind::MovingPiston {
                block_id: id,
                head: true,
                sticky: false,
                short: false,
            })],
            0.0,
        );
        let short = block_entity_instances(
            &[data(BlockEntityKind::MovingPiston {
                block_id: id,
                head: true,
                sticky: true,
                short: true,
            })],
            0.0,
        );
        let (vl, _) = block_entity_vertices(&long[0], &uvs(), 0.0);
        let (vs, _) = block_entity_vertices(&short[0], &uvs(), 0.0);
        assert!(!vl.is_empty() && !vs.is_empty());
        // Tige longue : z jusqu'à 1,25 ; courte : 1,0 (bornes locales avant
        // rotation, yaw 37° — on compare les étendues en Z monde projetées).
        let zl = vl.iter().fold(f32::MIN, |m, v| m.max(v.position[2]));
        let zs = vs.iter().fold(f32::MIN, |m, v| m.max(v.position[2]));
        assert!(zl > zs, "tige longue plus profonde que la courte");
    }

    #[test]
    fn angle_couvercle_coffre() {
        let closed = block_entity_instances(
            &[data(BlockEntityKind::Chest {
                variant: ChestVariant::Normal,
                lid_open: 0.0,
            })],
            0.0,
        );
        let half = block_entity_instances(
            &[data(BlockEntityKind::Chest {
                variant: ChestVariant::Normal,
                lid_open: 0.5,
            })],
            0.0,
        );
        let open = block_entity_instances(
            &[data(BlockEntityKind::Chest {
                variant: ChestVariant::Normal,
                lid_open: 2.0,
            })],
            0.0,
        );
        let angle = |instances: &[BlockEntityInstance]| match &instances[0].kind {
            BlockEntityInstanceKind::Chest { lid_angle, .. } => *lid_angle,
            _ => unreachable!(),
        };
        assert!((angle(&closed) - 0.0).abs() < 1e-6);
        // Vanilla : `f = 1 - (1 - openness)³`, angle = f·π/2.
        assert!(
            (angle(&half) - (0.875 * std::f32::consts::FRAC_PI_2)).abs() < 1e-5,
            "angle à mi-ouverture : {}",
            angle(&half)
        );
        assert!((angle(&open) - std::f32::consts::FRAC_PI_2).abs() < 1e-6);

        // Le couvercle ouvert monte : la hauteur max croît nettement.
        let max_y = |i: &BlockEntityInstance| {
            block_entity_vertices(i, &uvs(), 0.0)
                .0
                .iter()
                .map(|v| v.position[1])
                .fold(f32::NEG_INFINITY, f32::max)
        };
        assert!(max_y(&open[0]) > max_y(&closed[0]) + 0.4);
    }

    #[test]
    fn transformations_texte_panneau() {
        let mut front = SignText::default();
        front.lines[0] = "A".to_string();
        front.color = [1.0, 0.0, 0.0, 1.0];
        front.glow = true;
        let mut back = SignText::default();
        back.lines[0] = "B".to_string();
        back.color = [0.0, 1.0, 0.0, 1.0];
        back.glow = true;
        let data = BlockEntityRenderData {
            kind: BlockEntityKind::Sign {
                wood: SignWood::Oak,
                front,
                back,
            },
            position: [0.0, 0.0, 0.0],
            yaw: 0.0,
            light: crate::world::chunk::light::FULL_SKY,
        };
        let instances = block_entity_instances(&[data], 0.0);
        let (v, _) = block_entity_vertices(&instances[0], &uvs(), 0.0);
        let red: Vec<_> = v
            .iter()
            .filter(|v| v.tint[0] > 0.9 && v.tint[1] < 0.1)
            .collect();
        let green: Vec<_> = v
            .iter()
            .filter(|v| v.tint[1] > 0.9 && v.tint[0] < 0.1)
            .collect();
        assert!(!red.is_empty(), "texte recto présent");
        assert!(!green.is_empty(), "texte verso présent");
        // Recto devant la planche (z > 0.5), verso derrière (z < 0.4583).
        assert!(red.iter().all(|v| v.position[2] > 0.5));
        assert!(green.iter().all(|v| v.position[2] < 0.4583));
        // Une seule ligne, centrée horizontalement selon la largeur d'avance
        // (`font.width("A") = 6`, `x = -(6/2) = -3`) ; la cellule du glyphe
        // fait 8 px de large (`left = 0`, `right = 8`), d'où un centre de
        // cellule à `( -3 + 5 ) / 2 = +1 px` de police = +1/96 bloc.
        let cx = red.iter().map(|v| v.position[0]).sum::<f32>() / red.len() as f32;
        assert!(
            (cx - (0.5 + 1.0 / 96.0)).abs() < 1e-4,
            "centre glyphe {cx}"
        );

        // Yaw 90° (rotation=4) : Vanilla tourne de -rotation·22.5°, le recto
        // passe donc du côté -X (rotation autour du centre).
        let instances = block_entity_instances(
            &[BlockEntityRenderData {
                yaw: 90.0,
                ..data_with_sign()
            }],
            0.0,
        );
        let (v, _) = block_entity_vertices(&instances[0], &uvs(), 0.0);
        let red: Vec<_> = v
            .iter()
            .filter(|v| v.tint[0] > 0.9 && v.tint[1] < 0.1)
            .collect();
        assert!(!red.is_empty());
        assert!(red.iter().all(|v| v.position[0] < 0.5));
        // Après Ry(90°), le décalage de demi-cellule du glyphe (+1 px de
        // police) se retrouve sur Z : 0.5 + 1/96.
        let mean_z = red.iter().map(|v| v.position[2]).sum::<f32>() / red.len() as f32;
        assert!(
            (mean_z - (0.5 + 1.0 / 96.0)).abs() < 1e-3,
            "centre z : {mean_z} ; positions : {:?}",
            red.iter().map(|v| v.position).collect::<Vec<_>>()
        );
    }

    #[test]
    fn panneau_texte_glyphes_uv_largeur_et_glow() {
        let map = uvs();
        let ascii = map.get("minecraft_textures_font_ascii").copied().unwrap();
        let f = 0.015625 * (2.0 / 3.0);
        let verts = |kind: BlockEntityKind| -> Vec<BlockEntityVertex> {
            let data = BlockEntityRenderData {
                kind,
                ..data_with_sign()
            };
            let inst = block_entity_instances(&[data], 0.0);
            block_entity_vertices(&inst[0], &map, 0.0).0
        };
        let glyph_verts = |vs: &[BlockEntityVertex]| -> Vec<BlockEntityVertex> {
            // Le texte est le seul quad dont l'UV tombe dans la planche ASCII.
            vs.iter()
                .copied()
                .filter(|v| {
                    v.uv[0] >= ascii.u_min - 1e-6
                        && v.uv[0] <= ascii.u_max + 1e-6
                        && v.uv[1] >= ascii.v_min - 1e-6
                        && v.uv[1] <= ascii.v_max + 1e-6
                })
                .collect()
        };

        // Texte noir non lumineux : teinte assombrie × 0.4, 4 sommets par
        // glyphe (« A »), largeur centrée par `font.width / 2` (avance 6).
        let mut text = SignText::default();
        text.lines[0] = "A".to_string();
        text.color = [1.0, 0.5, 0.25, 1.0];
        let vs = verts(BlockEntityKind::Sign {
            wood: SignWood::Oak,
            front: text.clone(),
            back: SignText::default(),
        });
        let glyphs = glyph_verts(&vs);
        assert_eq!(glyphs.len(), 4, "un glyphe = un quad");
        assert!(glyphs
            .iter()
            .all(|v| (v.tint[0] - 0.4).abs() < 1e-4
                && (v.tint[1] - 0.2).abs() < 1e-4
                && (v.tint[2] - 0.1).abs() < 1e-4));
        let xmin = glyphs.iter().map(|v| v.position[0]).fold(f32::INFINITY, f32::min);
        let xmax = glyphs.iter().map(|v| v.position[0]).fold(f32::NEG_INFINITY, f32::max);
        assert!((xmin - (0.5 - 3.0 * f)).abs() < 1e-5, "xmin {xmin}");
        assert!((xmax - (0.5 + 5.0 * f)).abs() < 1e-5, "xmax {xmax}");
        assert!(glyphs
            .iter()
            .all(|v| (v.position[2] - (0.5 + 7.0 / 150.0)).abs() < 1e-5));

        // Deux caractères (dont un espace, sans géométrie) : la largeur
        // cumulée décale le centrage (`width("A B")`).
        text.lines[0] = "A B".to_string();
        let vs2 = verts(BlockEntityKind::Sign {
            wood: SignWood::Oak,
            front: text.clone(),
            back: SignText::default(),
        });
        let glyphs2 = glyph_verts(&vs2);
        assert_eq!(glyphs2.len(), 8, "l'espace n'émet aucun quad");
        let xmin2 = glyphs2.iter().map(|v| v.position[0]).fold(f32::INFINITY, f32::min);
        assert!(xmin2 < xmin - 1e-4, "centrage sur trois avances");

        // Texte lumineux noir : 8 copies de contour crème + le glyphe noir
        // (`drawInBatch8xOutline`), plein jour `[15, 15]`.
        let mut glow = SignText::default();
        glow.lines[0] = "A".to_string();
        glow.glow = true;
        let vsg = verts(BlockEntityKind::Sign {
            wood: SignWood::Oak,
            front: glow,
            back: SignText::default(),
        });
        let gg = glyph_verts(&vsg);
        assert_eq!(gg.len(), 9 * 4, "8 contours + glyphe");
        let cream = gg
            .iter()
            .filter(|v| (v.tint[0] - 240.0 / 255.0).abs() < 1e-4)
            .count();
        let black = gg
            .iter()
            .filter(|v| v.tint[0] < 0.01 && v.tint[1] < 0.01 && v.tint[2] < 0.01)
            .count();
        assert_eq!(cream, 8 * 4);
        assert_eq!(black, 4);
        assert!(gg.iter().all(|v| v.light == [15.0, 15.0]));
    }

    #[test]
    fn panneau_texte_premiere_ligne_et_coupure() {
        let glyphs = crate::render::gui::text::cached_font_glyphs();
        let adv = |s: &str| -> f32 {
            s.chars()
                .map(|c| sign_glyph_advance(glyphs, c))
                .sum::<f32>()
        };
        // Tient en entier : pas de coupure.
        let (chars, width) = sign_first_line("AB", 90.0, glyphs);
        assert_eq!(chars, vec!['A', 'B']);
        assert!((width - adv("AB")).abs() < 1e-4);
        // Saut de ligne : coupé avant.
        let (chars, _) = sign_first_line("AB\nCD", 90.0, glyphs);
        assert_eq!(chars, vec!['A', 'B']);
        // Débordement sur un mot : coupé avant le caractère qui déborde.
        let word = "WWWWWWWWWWWWWWWWWWWW";
        let (chars, width) = sign_first_line(word, 90.0, glyphs);
        assert!(width <= 90.0);
        assert!(chars.len() < word.chars().count());
        assert!(width + sign_glyph_advance(glyphs, 'W') > 90.0);
        // Débordement après un espace : coupure au dernier espace (exclu).
        let (chars, width) = sign_first_line("AAAA AAAA", adv("AAAA") + 1.0, glyphs);
        assert_eq!(chars, vec!['A', 'A', 'A', 'A']);
        assert!(width <= adv("AAAA") + 1.0);
        // Limite des panneaux suspendus (60 px) : « Bonjour » tient,
        // un texte plus long est tronqué.
        let (chars, width) = sign_first_line("Bonjour le monde", 60.0, glyphs);
        assert!(width <= 60.0);
        assert!(chars.len() < "Bonjour le monde".chars().count());
    }

    fn data_with_sign() -> BlockEntityRenderData {
        let mut front = SignText::default();
        front.lines[0] = "A".to_string();
        front.color = [1.0, 0.0, 0.0, 1.0];
        front.glow = true;
        BlockEntityRenderData {
            kind: BlockEntityKind::Sign {
                wood: SignWood::Oak,
                front,
                back: SignText::default(),
            },
            position: [0.0, 0.0, 0.0],
            yaw: 0.0,
            light: crate::world::chunk::light::FULL_SKY,
        }
    }

    #[test]
    fn uv_motifs_banniere() {
        let map = uvs();
        let patterns = vec![
            BannerPatternLayer {
                pattern: BannerPatternKind::Border,
                color: [1.0, 1.0, 1.0, 1.0],
            },
            BannerPatternLayer {
                pattern: BannerPatternKind::Creeper,
                color: [0.2, 0.8, 0.2, 1.0],
            },
        ];
        let kind = BlockEntityKind::Banner {
            base_color: [0.9, 0.1, 0.1, 1.0],
            patterns: patterns.clone(),
            standing: true,
        };
        let instances = block_entity_instances(&[data(kind)], 0.0);
        let (v, _) = block_entity_vertices(&instances[0], &map, 0.0);
        for layer in &patterns {
            let rect = resolve_uv(&map, layer.pattern.texture_name());
            let hits = colors_in_rect(&v, rect);
            assert!(
                !hits.is_empty(),
                "motif {:?} absent des sommets",
                layer.pattern
            );
            // Chaque couche porte bien sa teinte `DyeColor`.
            assert!(
                hits.iter().any(|vertex| vertex.tint == layer.color),
                "teinte {:?} absente pour {:?}",
                layer.color,
                layer.pattern
            );
            // `map_uv` normalise le dépliage 64×64 dans la région d'atlas :
            // le tissu (20×40 texels) atteint 20/64 et 40/64 de la région.
            let du = rect.u_max - rect.u_min;
            let dv = rect.v_max - rect.v_min;
            assert!(hits
                .iter()
                .any(|v| v.uv[0] >= rect.u_min + du * 20.0 / 64.0 - 1e-6));
            assert!(hits
                .iter()
                .any(|v| v.uv[1] >= rect.v_min + dv * 40.0 / 64.0 - 1e-6));
        }
        // La base utilise `entity/banner_base` (mât + barre + tissu).
        let base = resolve_uv(&map, BANNER_BASE_TEXTURE);
        assert!(!colors_in_rect(&v, base).is_empty());
        // Les rectangles des motifs sont distincts (UV d'atlas par texture).
        let border = resolve_uv(&map, BannerPatternKind::Border.texture_name());
        let creeper = resolve_uv(&map, BannerPatternKind::Creeper.texture_name());
        assert!(
            (border.u_min - creeper.u_min).abs() > 1e-6
                || (border.v_min - creeper.v_min).abs() > 1e-6
        );
    }

    /// Non-régression : une bannière unie (aucun motif) rend la base seule.
    #[test]
    fn banniere_sans_motif_rend_la_base_seule() {
        let map = uvs();
        let kind = BlockEntityKind::Banner {
            base_color: [1.0, 1.0, 1.0, 1.0],
            patterns: Vec::new(),
            standing: true,
        };
        let instances = block_entity_instances(&[data(kind)], 0.0);
        let (v, i) = block_entity_vertices(&instances[0], &map, 0.0);
        assert!(!v.is_empty() && !i.is_empty());
        let base = resolve_uv(&map, BANNER_BASE_TEXTURE);
        assert!(!colors_in_rect(&v, base).is_empty());
        // Aucune autre texture de motif n'est référencée.
        let border = resolve_uv(&map, BannerPatternKind::Border.texture_name());
        assert!(colors_in_rect(&v, border).is_empty());
    }

    #[test]
    fn vide_sans_effet() {
        assert!(block_entity_instances(&[], 3.0).is_empty());
        let (v, i) = build_block_entity_vertices(&[], &UvMap::default(), 3.0);
        assert!(v.is_empty());
        assert!(i.is_empty());
    }

    #[test]
    fn textures_absentes_sans_panique() {
        let empty = UvMap::default();
        let fallback = resolve_uv(&empty, "texture/inexistante");
        assert!(fallback.u_max > fallback.u_min);
        assert!(fallback.v_max > fallback.v_min);

        let cases = vec![
            BlockEntityKind::Chest {
                variant: ChestVariant::Ender,
                lid_open: 0.3,
            },
            BlockEntityKind::DoubleChest {
                variant: ChestVariant::Normal,
                lid_open: 0.3,
                side: ChestSide::Right,
            },
            BlockEntityKind::Sign {
                wood: SignWood::Warped,
                front: SignText::default(),
                back: SignText::default(),
            },
            BlockEntityKind::WallSign {
                wood: SignWood::Warped,
                front: SignText::default(),
                back: SignText::default(),
            },
            BlockEntityKind::Banner {
                base_color: [1.0; 4],
                patterns: vec![BannerPatternLayer {
                    pattern: BannerPatternKind::Globe,
                    color: [1.0; 4],
                }],
                standing: false,
            },
            BlockEntityKind::Bed {
                color: BedColor::Black,
                head: false,
            },
            BlockEntityKind::Skull {
                kind: SkullType::Player,
                wall: true,
                animation: 0.0,
            },
            BlockEntityKind::Skull {
                kind: SkullType::WitherSkeleton,
                wall: false,
                animation: 0.0,
            },
            BlockEntityKind::Beacon {
                beam_height: 4.0,
                color: [1.0, 0.0, 1.0],
                sections: Vec::new(),
            },
            BlockEntityKind::Conduit {
                active: true,
                eye_open: 0.0,
                tick_count: 240,
                active_rotation: 240.0,
            },
            BlockEntityKind::Conduit {
                active: false,
                eye_open: 1.0,
                tick_count: 40,
                active_rotation: 5.0,
            },
            BlockEntityKind::EnchantingTableBook {
                time: 0,
                rot: 0.0,
                o_rot: 0.0,
                flip: 0.0,
                o_flip: 0.0,
                open: 0.0,
                o_open: 0.0,
            },
            BlockEntityKind::Bell {
                swing: 0.0,
                axis: BellAxis::Z,
            },
            BlockEntityKind::Shulker {
                color: ShulkerColor::LightBlue,
                facing: ShulkerFacing::Up,
                progress: 1.0,
                progress_old: 1.0,
            },
            BlockEntityKind::Campfire {
                soul: true,
                lit: true,
                items: [crate::inventory::ItemStack::EMPTY; 4],
            },
            BlockEntityKind::Spawner { spin: 0.0 },
            BlockEntityKind::EndPortal { layers: 0 },
            BlockEntityKind::EndGatewayFaces {
                age: 0.0,
                teleport_cooldown: 0,
                faces: END_GATEWAY_ALL_FACES,
            },
            BlockEntityKind::LecternBook,
        ];
        for kind in cases {
            let no_geometry = matches!(
                kind,
                BlockEntityKind::Campfire { .. } | BlockEntityKind::Spawner { .. }
            );
            let instances = block_entity_instances(&[data(kind)], 0.0);
            let (v, i) = block_entity_vertices(&instances[0], &empty, 0.0);
            if no_geometry {
                assert!(v.is_empty());
                assert!(i.is_empty());
                continue;
            }
            assert!(!v.is_empty());
            assert_eq!(i.len(), v.len() / 4 * 6);
        }
    }

    fn verts_of(kind: BlockEntityKind, yaw: f32, time: f32) -> Vec<BlockEntityVertex> {
        let d = BlockEntityRenderData {
            kind,
            position: [0.0, 0.0, 0.0],
            yaw,
            light: crate::world::chunk::light::FULL_SKY,
        };
        let instances = block_entity_instances(&[d], time);
        block_entity_vertices(&instances[0], &uvs(), time).0
    }

    fn extents(v: &[BlockEntityVertex]) -> ([f32; 3], [f32; 3]) {
        let mut min = [f32::INFINITY; 3];
        let mut max = [f32::NEG_INFINITY; 3];
        for v in v {
            for i in 0..3 {
                min[i] = min[i].min(v.position[i]);
                max[i] = max[i].max(v.position[i]);
            }
        }
        (min, max)
    }

    #[test]
    fn pot_decore_superpose_les_faces_non_briques() {
        let bricks = BlockEntityKind::DecoratedPot {
            back: "decorated_pot_side".into(),
            left: "decorated_pot_side".into(),
            right: "decorated_pot_side".into(),
            front: "decorated_pot_side".into(),
        };
        // Toutes les faces en brique sont déjà dessinées par le modèle de bloc :
        // le BER n'émet aucune géométrie.
        assert!(verts_of(bricks, 0.0, 0.0).is_empty());

        let mixed = BlockEntityKind::DecoratedPot {
            back: "skull_pottery_pattern".into(),
            left: "angler_pottery_pattern".into(),
            right: "decorated_pot_side".into(),
            front: "heart_pottery_pattern".into(),
        };
        let vertices = verts_of(mixed.clone(), 0.0, 0.0);
        assert_eq!(vertices.len(), 12, "3 faces × 4 sommets");
        // Chaque texture n'apparaît que sur sa face (régions distinctes).
        for texture in [
            "minecraft_textures_entity_decorated_pot_skull_pottery_pattern",
            "minecraft_textures_entity_decorated_pot_angler_pottery_pattern",
            "minecraft_textures_entity_decorated_pot_heart_pottery_pattern",
        ] {
            let rect = resolve_uv(&uvs(), texture);
            assert_eq!(
                colors_in_rect(&vertices, rect).len(),
                4,
                "{texture} : une face"
            );
        }
        // Déterminisme et rotation : même entrée → mêmes sommets ; le lacet
        // tourne la géométrie autour du centre du bloc.
        let again = verts_of(mixed.clone(), 0.0, 0.0);
        assert_eq!(vertices, again);
        let turned = verts_of(mixed, 90.0, 0.0);
        assert_eq!(turned.len(), 12);
        let (min, max) = extents(&vertices);
        assert!(min[0] >= 0.0 && max[0] <= 1.0, "{min:?} {max:?}");
        assert!(min[1] >= -1e-3 && max[1] <= 1.0 + 1e-3);
        // Faces : front (+Z), back (−Z), left (−X), décalées vers l'extérieur.
        let out = 0.05 / 16.0;
        let avg = |slice: &[BlockEntityVertex], axis: usize| {
            slice.iter().map(|v| v.position[axis]).sum::<f32>() / slice.len() as f32
        };
        assert!((avg(&vertices[0..4], 2) - (15.0 / 16.0 + out)).abs() < 1e-5);
        assert!((avg(&vertices[4..8], 2) - (1.0 / 16.0 - out)).abs() < 1e-5);
        assert!((avg(&vertices[8..12], 0) - (1.0 / 16.0 - out)).abs() < 1e-5);
        assert!((avg(&vertices[8..12], 2) - 8.0 / 16.0).abs() < 1e-5);
    }

    #[test]
    fn coffre_simple_et_double_geometrie() {
        // Simple fermé : caisse 0..10, couvercle 9..14 (Vanilla addBox).
        let single = verts_of(
            BlockEntityKind::Chest {
                variant: ChestVariant::Normal,
                lid_open: 0.0,
            },
            0.0,
            0.0,
        );
        let (min, max) = extents(&single);
        assert!((min[0] - 1.0 / 16.0).abs() < 1e-5, "min x {min:?}");
        assert!((max[0] - 15.0 / 16.0).abs() < 1e-5, "max x {max:?}");
        assert!((max[1] - 14.0 / 16.0).abs() < 1e-5, "dessus {max:?}");
        assert!((max[2] - 1.0).abs() < 1e-5, "loquet z {max:?}");

        // Moitié gauche : boîte qui touche x=0, loquet x 0..1.
        // À yaw 0 (sud), le rendu inverse les côtés de l'app (LEFT Vanilla =
        // bloc est) : `ChestSide::Right` produit donc la moitié gauche.
        let left = verts_of(
            BlockEntityKind::DoubleChest {
                variant: ChestVariant::Normal,
                lid_open: 0.0,
                side: ChestSide::Right,
            },
            0.0,
            0.0,
        );
        let (lmin, lmax) = extents(&left);
        assert!((lmin[0] - 0.0).abs() < 1e-5);
        assert!((lmax[0] - 15.0 / 16.0).abs() < 1e-5);
        // Moitié droite : boîte qui touche x=1, loquet x 15..16.
        let right = verts_of(
            BlockEntityKind::DoubleChest {
                variant: ChestVariant::Normal,
                lid_open: 0.0,
                side: ChestSide::Left,
            },
            0.0,
            0.0,
        );
        let (rmin, rmax) = extents(&right);
        assert!((rmin[0] - 1.0 / 16.0).abs() < 1e-5);
        assert!((rmax[0] - 1.0).abs() < 1e-5);

        // Les deux moitiés utilisent la même texture/dépliage 64×64.
        let rect = resolve_uv(&uvs(), ChestVariant::Normal.texture_name());
        assert!(left
            .iter()
            .all(|v| v.uv[0] >= rect.u_min && v.uv[0] <= rect.u_max));
    }

    /// Orientation du coffre par `facing` (app : 0 = sud, 90 = est, 180 =
    /// nord, 270 = ouest) : le loquet est sur la face avant. `world_transform`
    /// applique `cgmath::from_angle_y`, même convention que `Axis.YP`
    /// (`+90°` = +Z → +X), comme le modèle statique du chunk.
    #[test]
    fn coffre_orientation_par_facing() {
        let chest = BlockEntityKind::Chest {
            variant: ChestVariant::Normal,
            lid_open: 0.0,
        };
        // Sud (+Z) : loquet z=1, corps x 1/16..15/16.
        let (min, max) = extents(&verts_of(chest.clone(), 0.0, 0.0));
        assert!((max[2] - 1.0).abs() < 1e-5, "sud loquet {max:?}");
        assert!((min[0] - 1.0 / 16.0).abs() < 1e-5, "sud corps {min:?}");
        // Nord (−Z) : loquet z=0.
        let (min, _) = extents(&verts_of(chest.clone(), 180.0, 0.0));
        assert!(min[2].abs() < 1e-5, "nord loquet {min:?}");
        // Est (+X) : loquet x=1, corps z 1/16..15/16.
        let (min, max) = extents(&verts_of(chest.clone(), 90.0, 0.0));
        assert!((max[0] - 1.0).abs() < 1e-5, "est loquet {max:?}");
        assert!((min[2] - 1.0 / 16.0).abs() < 1e-5, "est corps {min:?}");
        // Ouest (−X) : loquet x=0.
        let (min, max) = extents(&verts_of(chest, 270.0, 0.0));
        assert!(min[0].abs() < 1e-5, "ouest loquet {min:?}");
        assert!((max[2] - 15.0 / 16.0).abs() < 1e-5, "ouest corps {max:?}");
    }

    /// UV du couvercle : dessus dans la région `u 28..42, v 0..14` (texOffs
    /// 0,0 d'une boîte 14×5×14) et face avant `u 42..56, v 14..19`, comme le
    /// dépliage `ModelPart.Cube` de Vanilla. Vérifie aussi qu'aucune face
    /// ouverte/double ne sort du sprite 64×64.
    #[test]
    fn coffre_couvercle_uv_vanilla() {
        let chest = BlockEntityKind::Chest {
            variant: ChestVariant::Normal,
            lid_open: 0.0,
        };
        let vertices = verts_of(chest.clone(), 0.0, 0.0);
        let rect = resolve_uv(&uvs(), ChestVariant::Normal.texture_name());
        let to_local = |uv: [f32; 2]| {
            [
                (uv[0] - rect.u_min) / (rect.u_max - rect.u_min) * 64.0,
                (uv[1] - rect.v_min) / (rect.v_max - rect.v_min) * 64.0,
            ]
        };
        // Caisse = 6 faces (24 sommets), puis couvercle : down 24..28,
        // up 28..32, west 32..36, north 36..40, east 40..44, south 44..48.
        let up = &vertices[28..32];
        assert!(up
            .iter()
            .all(|v| (v.position[1] - 14.0 / 16.0).abs() < 1.0e-5));
        for v in up {
            let [u, vv] = to_local(v.uv);
            assert!(
                (27.99..=42.01).contains(&u) && (-0.01..=14.01).contains(&vv),
                "dessus couvercle UV ({u}, {vv})"
            );
        }
        let south = &vertices[44..48];
        assert!(south
            .iter()
            .all(|v| (v.position[2] - 15.0 / 16.0).abs() < 1.0e-5));
        for v in south {
            let [u, vv] = to_local(v.uv);
            assert!(
                (41.99..=56.01).contains(&u) && (13.99..=19.01).contains(&vv),
                "face avant couvercle UV ({u}, {vv})"
            );
        }
        // Ouvert et moitiés doubles : toutes les UV restent dans le sprite.
        for kind in [
            chest,
            BlockEntityKind::DoubleChest {
                variant: ChestVariant::Normal,
                lid_open: 1.0,
                side: ChestSide::Left,
            },
            BlockEntityKind::DoubleChest {
                variant: ChestVariant::Normal,
                lid_open: 0.4,
                side: ChestSide::Right,
            },
        ] {
            for v in verts_of(kind, 90.0, 0.0) {
                let [u, vv] = to_local(v.uv);
                assert!((-0.01..=64.01).contains(&u), "u hors sprite {u}");
                assert!((-0.01..=64.01).contains(&vv), "v hors sprite {vv}");
            }
        }
    }

    /// Double coffre : les loquets doivent être côté **centre** de la paire.
    /// L'app passe ouest=Left / est=Right ; pour un coffre orienté sud la
    /// moitié `LEFT` Vanilla est le bloc est, d'où l'inversion dans le rendu.
    #[test]
    fn coffre_double_loquets_au_centre() {
        let half = |side, yaw| {
            verts_of(
                BlockEntityKind::DoubleChest {
                    variant: ChestVariant::Normal,
                    lid_open: 0.0,
                    side,
                },
                yaw,
                0.0,
            )
        };
        let lock_x = |verts: &[BlockEntityVertex], south: bool| {
            let z = if south { 15.75 / 16.0 } else { 0.25 / 16.0 };
            let xs: Vec<f32> = verts
                .iter()
                .filter(|v| {
                    (v.position[2] - z).abs() < 0.5 / 16.0
                        && (7.0 / 16.0..=11.0 / 16.0).contains(&v.position[1])
                })
                .map(|v| v.position[0])
                .collect();
            assert!(!xs.is_empty(), "loquet introuvable z={z}");
            (xs.iter().cloned().fold(f32::INFINITY, f32::min),
             xs.iter().cloned().fold(f32::NEG_INFINITY, f32::max))
        };
        // Sud : ouest (side Left côté app) → loquet à l'est (centre).
        let (min, _) = lock_x(&half(ChestSide::Left, 0.0), true);
        assert!(min > 15.0 / 16.0 - 1e-5, "sud ouest loquet {min}");
        let (_, max) = lock_x(&half(ChestSide::Right, 0.0), true);
        assert!(max < 1.0 / 16.0 + 1e-5, "sud est loquet {max}");
        // Nord : même résultat après rotation 180°.
        let (min, _) = lock_x(&half(ChestSide::Left, 180.0), false);
        assert!(min > 15.0 / 16.0 - 1e-5, "nord ouest loquet {min}");
        let (_, max) = lock_x(&half(ChestSide::Right, 180.0), false);
        assert!(max < 1.0 / 16.0 + 1e-5, "nord est loquet {max}");
    }

    /// Couvercle ouvert : la charnière est à l'arrière, le loquet monte. Le
    /// dessus fermé reste à 14/16 ; ouvert, le couvercle dépasse 1 bloc.
    #[test]
    fn coffre_couvercle_s_ouvre_vers_le_haut() {
        let closed = verts_of(
            BlockEntityKind::Chest {
                variant: ChestVariant::Normal,
                lid_open: 0.0,
            },
            90.0,
            0.0,
        );
        let open = verts_of(
            BlockEntityKind::Chest {
                variant: ChestVariant::Normal,
                lid_open: 1.0,
            },
            90.0,
            0.0,
        );
        let (_, cmax) = extents(&closed);
        let (_, omax) = extents(&open);
        assert!((cmax[1] - 14.0 / 16.0).abs() < 1e-5, "{cmax:?}");
        assert!(omax[1] > 1.0, "couvercle ouvert {omax:?}");
        // Le loquet est toujours côté est (devant), pas retourné.
        assert!((omax[0] - 1.0).abs() < 1e-5 || omax[0] > 0.9);
    }

    #[test]
    fn panneau_debout_et_mural() {
        let mut front = SignText::default();
        front.lines[0] = "AB".to_string();
        front.color = [0.0, 0.5, 1.0, 1.0];
        front.glow = true;
        let standing = verts_of(
            BlockEntityKind::Sign {
                wood: SignWood::Oak,
                front: front.clone(),
                back: SignText::default(),
            },
            0.0,
            0.0,
        );
        let (min, max) = extents(&standing);
        // Planche 24×12×2 × 2/3 : largeur pleine, y 0.5833..1.0833
        // (le poteau descend jusqu'à y=0).
        assert!((min[0] - 0.0).abs() < 1e-5, "planche x min {min:?}");
        assert!((max[0] - 1.0).abs() < 1e-5, "planche x max {max:?}");
        assert!((min[1] - 0.0).abs() < 1e-5, "poteau bas {min:?}");
        assert!((max[1] - 13.0 / 12.0).abs() < 1e-5, "planche y max {max:?}");
        assert!(standing
            .iter()
            .any(|v| (v.position[1] - 7.0 / 12.0).abs() < 1e-5));
        // Le texte lumineux est en plein jour.
        let glow = standing.iter().filter(|v| v.light == [15.0, 15.0]).count();
        assert!(glow > 0, "texte glowing fullbright");

        let wall = verts_of(
            BlockEntityKind::WallSign {
                wood: SignWood::Oak,
                front: front.clone(),
                back: SignText::default(),
            },
            0.0,
            0.0,
        );
        let (wmin, wmax) = extents(&wall);
        // Mural : translation (0,-0.3125,-0.4375), planche centrée en x/z.
        assert!(wmin[1] > 0.1, "mural y min {wmin:?}");
        assert!(
            (wmin[2] - (0.5 - 0.4375 - (1.0 / 16.0) * (2.0 / 3.0))).abs() < 1e-5,
            "mural z {wmin:?}"
        );
        // Plus bas qu'un panneau debout et sans poteau sous la planche.
        assert!(wall.iter().all(|v| v.position[1] > 0.1));
        assert!(wmax[1] < standing_max_y(&standing));
    }

    fn standing_max_y(v: &[BlockEntityVertex]) -> f32 {
        extents(v).1[1]
    }

    #[test]
    fn panneau_suspendu_texte_recto_verso_et_geometrie() {
        let mut front = SignText::default();
        front.lines[0] = "Haut".to_string();
        front.color = [1.0, 0.0, 0.0, 1.0];
        front.glow = true;
        let mut back = SignText::default();
        back.lines[0] = "Dos".to_string();
        back.color = [0.0, 1.0, 0.0, 1.0];
        back.glow = true;
        let ceiling = verts_of(
            BlockEntityKind::HangingSign {
                wood: SignWood::Oak,
                front: front.clone(),
                back: back.clone(),
                wall: false,
                attached: false,
            },
            0.0,
            0.0,
        );
        // Le texte recto/verso est émis avec sa teinte et son glow.
        assert!(ceiling
            .iter()
            .any(|v| v.tint[0] > 0.9 && v.tint[1] < 0.1 && v.light == [15.0, 15.0]));
        assert!(ceiling
            .iter()
            .any(|v| v.tint[1] > 0.9 && v.tint[0] < 0.1 && v.light == [15.0, 15.0]));
        let (min, max) = extents(&ceiling);
        assert!(min[1] >= -1e-4, "planche/chaînes dans le bloc : {min:?}");
        assert!(max[1] <= 1.0 + 1e-4, "hauteur max {max:?}");
        // Chaînes en V : géométrie distincte de `attached=false`.
        let attached = verts_of(
            BlockEntityKind::HangingSign {
                wood: SignWood::Oak,
                front: front.clone(),
                back: back.clone(),
                wall: false,
                attached: true,
            },
            0.0,
            0.0,
        );
        assert_ne!(
            ceiling.len(),
            attached.len(),
            "attached change les chaînes (4 normales vs V)"
        );
        // Mural : planchette + 4 chaînes, texte présent aussi.
        let wall = verts_of(
            BlockEntityKind::HangingSign {
                wood: SignWood::Spruce,
                front,
                back,
                wall: true,
                attached: false,
            },
            0.0,
            0.0,
        );
        assert!(wall
            .iter()
            .any(|v| v.tint[0] > 0.9 && v.tint[1] < 0.1));
        let (wmin, wmax) = extents(&wall);
        assert!(wmin[1] <= 1.0 && wmax[1] <= 1.0 + 1e-4);
    }

    #[test]
    fn banniere_taille_et_mur() {
        let standing = verts_of(
            BlockEntityKind::Banner {
                base_color: [0.8, 0.1, 0.1, 1.0],
                patterns: vec![BannerPatternLayer {
                    pattern: BannerPatternKind::Border,
                    color: [1.0; 4],
                }],
                standing: true,
            },
            0.0,
            0.0,
        );
        let (min, max) = extents(&standing);
        // Mât : y 0..1.75 ; tissu : x 0.0833..0.9167, y 0.1667..1.8333.
        assert!((min[1] - 0.0).abs() < 1e-5);
        assert!((max[1] - 1.8333).abs() < 2e-3, "haut bannière {max:?}");
        assert!((min[0] - 2.0 / 24.0).abs() < 2e-3, "largeur tissu {min:?}");
        assert!((max[0] - 22.0 / 24.0).abs() < 2e-3);

        let wall = verts_of(
            BlockEntityKind::Banner {
                base_color: [0.8, 0.1, 0.1, 1.0],
                patterns: Vec::new(),
                standing: false,
            },
            0.0,
            0.0,
        );
        let (wmin, _) = extents(&wall);
        // Murale : plus basse que la variante debout (pas de mât), elle pend
        // sous le bloc d'attache.
        assert!(wmin[1] < 0.0, "bannière murale {wmin:?}");
    }

    #[test]
    fn shulker_couvercle_et_rotation() {
        let closed = verts_of(
            BlockEntityKind::Shulker {
                color: ShulkerColor::White,
                facing: ShulkerFacing::Up,
                progress: 0.0,
                progress_old: 0.0,
            },
            0.0,
            0.0,
        );
        let (min, max) = extents(&closed);
        // `ShulkerBoxRenderer` : `T(0.5)·S(0.9995)·S(1,-1,-1)·T(0,-1,0)`
        // → boîte 0.00025..0.99975 (le 0.9995 évite le z-fighting).
        assert!((min[1] - 0.00025).abs() < 1e-5);
        assert!((max[1] - 0.99975).abs() < 1e-5, "couvercle fermé {max:?}");
        // Base = moitié basse, couvercle chevauche à partir de 0.250125.
        assert!(closed.iter().any(|v| (v.position[1] - 0.250125).abs() < 1e-4));

        let open = verts_of(
            BlockEntityKind::Shulker {
                color: ShulkerColor::White,
                facing: ShulkerFacing::Up,
                progress: 1.0,
                progress_old: 1.0,
            },
            0.0,
            0.0,
        );
        let (omin, omax) = extents(&open);
        // Couvercle levé de `progress·0.5·16/16 = 0.5` → haut à 1.4995.
        assert!((omax[1] - 1.4995).abs() < 1e-5, "couvercle levé {omax:?}");
        assert!((omin[1] - 0.00025).abs() < 1e-5, "base immobile {omin:?}");

        // À mi-course, `yRot = 135°` : l'empreinte X/Z dépasse le bloc.
        let half = verts_of(
            BlockEntityKind::Shulker {
                color: ShulkerColor::White,
                facing: ShulkerFacing::Up,
                progress: 0.5,
                progress_old: 0.5,
            },
            0.0,
            0.0,
        );
        let (hmin, hmax) = extents(&half);
        assert!((hmax[1] - 1.249625).abs() < 1e-5, "couvercle 135° {hmax:?}");
        assert!(hmax[0] - hmin[0] > 1.3, "rotation Y du couvercle {hmin:?} {hmax:?}");
    }

    /// `ShulkerBoxRenderer` oriente le couvercle selon `FACING` (six faces) et
    /// interpole `progressOld`→`progress` avec `partialTick`.
    #[test]
    fn shulker_orientation_et_interpolation() {
        let open_for = |facing: ShulkerFacing| {
            verts_of(
                BlockEntityKind::Shulker {
                    color: ShulkerColor::Red,
                    facing,
                    progress: 1.0,
                    progress_old: 1.0,
                },
                0.0,
                0.0,
            )
        };
        // `getRotation()` : chaque direction déplace le couvercle le long de
        // son axe (Up était couvert par `shulker_couvercle_et_rotation`).
        let (dmin, _) = extents(&open_for(ShulkerFacing::Down));
        assert!(dmin[1] < -0.49, "couvercle vers le bas {dmin:?}");
        let (_, nmax) = extents(&open_for(ShulkerFacing::North));
        let (nmin, _) = extents(&open_for(ShulkerFacing::North));
        assert!(nmin[2] < -0.49, "couvercle vers le nord {nmin:?}");
        assert!(nmax[1] < 1.1, "le couvercle nord ne monte pas {nmax:?}");
        let (smin, smax) = extents(&open_for(ShulkerFacing::South));
        assert!(smax[2] > 1.49, "couvercle vers le sud {smax:?}");
        assert!(smin[1] > -0.01);
        let (wmin, _) = extents(&open_for(ShulkerFacing::West));
        assert!(wmin[0] < -0.49, "couvercle vers l'ouest {wmin:?}");
        let (_, emax) = extents(&open_for(ShulkerFacing::East));
        assert!(emax[0] > 1.49, "couvercle vers l'est {emax:?}");

        // Interpolation : `time = 0.025 s` → `partialTick = 0.5`.
        let data = BlockEntityRenderData {
            kind: BlockEntityKind::Shulker {
                color: ShulkerColor::Cyan,
                facing: ShulkerFacing::East,
                progress: 1.0,
                progress_old: 0.0,
            },
            position: [0.0, 0.0, 0.0],
            yaw: 0.0,
            light: crate::world::chunk::light::FULL_SKY,
        };
        let instances = block_entity_instances(&[data], 0.025);
        match &instances[0].kind {
            BlockEntityInstanceKind::Shulker {
                color,
                facing,
                peek,
            } => {
                assert_eq!(*color, ShulkerColor::Cyan);
                assert_eq!(*facing, ShulkerFacing::East);
                assert!((*peek - 0.5).abs() < 1e-5);
            }
            other => panic!("Shulker attendu, obtenu {other:?}"),
        }
        assert_eq!(
            ShulkerFacing::from_property("north"),
            ShulkerFacing::North
        );
        assert_eq!(ShulkerFacing::from_property("?"), ShulkerFacing::Up);
        let names = [
            "shulker_box",
            "white_shulker_box",
            "orange_shulker_box",
            "magenta_shulker_box",
            "light_blue_shulker_box",
            "yellow_shulker_box",
            "lime_shulker_box",
            "pink_shulker_box",
            "gray_shulker_box",
            "light_gray_shulker_box",
            "cyan_shulker_box",
            "purple_shulker_box",
            "blue_shulker_box",
            "brown_shulker_box",
            "green_shulker_box",
            "red_shulker_box",
            "black_shulker_box",
        ];
        for (name, color) in names.into_iter().zip(ShulkerColor::ALL) {
            assert_eq!(ShulkerColor::from_block_name(name), Some(color));
        }
        assert_eq!(ShulkerColor::from_block_name("stone"), None);
    }

    #[test]
    fn conduit_oeil_billboard_face_camera_et_uv() {
        let data = BlockEntityRenderData {
            kind: BlockEntityKind::Conduit {
                active: true,
                eye_open: 1.0,
                tick_count: 100,
                active_rotation: 40.0,
            },
            position: [0.0, 0.0, 0.0],
            yaw: 0.0,
            light: crate::world::chunk::light::FULL_SKY,
        };
        // Lacet/tangage Vanilla (degrés) : la caméra regarde vers +X et le haut.
        let (cam_yaw, cam_pitch) = (-35.0f32, 20.0f32);
        // `time = 1.0` → `partialTick = 0` (20 ticks exactement).
        let instances =
            block_entity_instances_with_camera(&[data], 1.0, [cam_yaw, cam_pitch]);
        let (v, _) = block_entity_vertices(&instances[0], &uvs(), 1.0);
        let eye = &v[v.len() - 4..];
        // Centre : `T(0.5, 0.3 + f2·0.2, 0.5)`.
        let s = (100.0f32 * 0.1).sin() / 2.0 + 0.5;
        let f2 = s * s + s;
        let cy = 0.3 + f2 * 0.2;
        // Centre du plan = milieu de la diagonale (les deux faces nord/sud).
        let center = [
            0.5 * (eye[0].position[0] + eye[2].position[0]),
            0.5 * (eye[0].position[1] + eye[2].position[1]),
            0.5 * (eye[0].position[2] + eye[2].position[2]),
        ];
        assert!((center[0] - 0.5).abs() < 1e-3, "centre {center:?}");
        assert!((center[1] - cy).abs() < 1e-3, "centre {center:?} / {cy}");
        assert!((center[2] - 0.5).abs() < 1e-3, "centre {center:?}");
        // Taille : 8 texels + `CubeDeformation(0.01)` × 0.5 × 1.3333334.
        let e1 = [
            eye[1].position[0] - eye[0].position[0],
            eye[1].position[1] - eye[0].position[1],
            eye[1].position[2] - eye[0].position[2],
        ];
        let width = (e1[0] * e1[0] + e1[1] * e1[1] + e1[2] * e1[2]).sqrt();
        let expected = (8.02 / 16.0) * 0.5 * 1.3333334;
        assert!((width - expected).abs() < 1e-5, "largeur œil {width}");
        // Normale : `rotationYXZ(-yaw, pitch, π)` → −forward caméra.
        let a = [
            eye[2].position[0] - eye[0].position[0],
            eye[2].position[1] - eye[0].position[1],
            eye[2].position[2] - eye[0].position[2],
        ];
        let n = [
            e1[1] * a[2] - e1[2] * a[1],
            e1[2] * a[0] - e1[0] * a[2],
            e1[0] * a[1] - e1[1] * a[0],
        ];
        let len = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
        let n = [n[0] / len, n[1] / len, n[2] / len];
        let y = cam_yaw.to_radians();
        let p = cam_pitch.to_radians();
        let forward = [-y.sin() * p.cos(), -p.sin(), y.cos() * p.cos()];
        let dot = n[0] * forward[0] + n[1] * forward[1] + n[2] * forward[2];
        assert!(dot.abs() > 0.9999, "normale face caméra {n:?} / {forward:?}");
        // UV : seule la moitié 8×8 du sprite 16×16 est utilisée.
        let rect = resolve_uv(&uvs(), CONDUIT_OPEN_EYE_TEXTURE);
        let du = eye[1].uv[0] - eye[0].uv[0];
        let dv = eye[2].uv[1] - eye[1].uv[1];
        assert!((du - 0.5 * (rect.u_max - rect.u_min)).abs() < 1e-6);
        assert!((dv - 0.5 * (rect.v_max - rect.v_min)).abs() < 1e-6);
    }

    #[test]
    fn conduit_inactif_ignore_le_temps() {
        let data = BlockEntityRenderData {
            kind: BlockEntityKind::Conduit {
                active: false,
                eye_open: 0.0,
                tick_count: 0,
                active_rotation: 12.0,
            },
            position: [0.0, 0.0, 0.0],
            yaw: 0.0,
            light: crate::world::chunk::light::FULL_SKY,
        };
        let a = verts_of(data.kind.clone(), 0.0, 0.0);
        let b = verts_of(data.kind, 0.0, 0.63);
        assert_eq!(a.len(), b.len());
        for (va, vb) in a.iter().zip(&b) {
            assert!((va.position[1] - vb.position[1]).abs() < 1e-6);
            assert!((va.position[0] - vb.position[0]).abs() < 1e-6);
        }
    }

    #[test]
    fn cloche_corps_et_base() {
        let v = verts_of(
            BlockEntityKind::Bell {
                swing: 0.0,
                axis: BellAxis::X,
            },
            0.0,
            0.0,
        );
        let (min, max) = extents(&v);
        assert!((min[0] - 4.0 / 16.0).abs() < 1e-5, "base x {min:?}");
        assert!((max[0] - 12.0 / 16.0).abs() < 1e-5);
        assert!((min[1] - 4.0 / 16.0).abs() < 1e-5);
        assert!((max[1] - 13.0 / 16.0).abs() < 1e-5);
        // Balancement : le point bas bouge autour du pivot (0.5, 12/16).
        let swung = verts_of(
            BlockEntityKind::Bell {
                swing: 0.22,
                axis: BellAxis::X,
            },
            0.0,
            0.0,
        );
        let (smin, _) = extents(&swung);
        assert!(smin[1] < min[1] - 0.01, "cloche balancée {smin:?}");
    }

    #[test]
    fn lit_tete_et_pied() {
        let head = verts_of(
            BlockEntityKind::Bed {
                color: BedColor::Red,
                head: true,
            },
            0.0,
            0.0,
        );
        let (min, max) = extents(&head);
        // renderPiece : matelas y 0.1875..0.5625, pieds jusqu'au sol (y=0),
        // longueur z 0..1.
        assert!((min[1] - 0.0).abs() < 1e-5, "pieds du lit {min:?}");
        assert!((max[1] - 0.5625).abs() < 1e-5);
        assert!((min[2] - 0.0).abs() < 0.06);
        let foot = verts_of(
            BlockEntityKind::Bed {
                color: BedColor::Red,
                head: false,
            },
            0.0,
            0.0,
        );
        let (fmin, _) = extents(&foot);
        assert!(fmin[2] < min[2] - 0.8, "pied décalé de -1: {fmin:?}");
        // Texture dédiée à la couleur.
        let red = resolve_uv(&uvs(), BedColor::Red.texture_name());
        assert!(head
            .iter()
            .any(|v| v.uv[0] >= red.u_min && v.uv[0] <= red.u_max));
    }

    #[test]
    fn crane_humanoide_mural_et_dragon() {
        assert!(SkullType::Skeleton.is_humanoid());
        assert!(!SkullType::Dragon.is_humanoid());
        let humanoid = verts_of(
            BlockEntityKind::Skull {
                kind: SkullType::Skeleton,
                wall: false,
                animation: 0.0,
            },
            0.0,
            0.0,
        );
        let (min, max) = extents(&humanoid);
        assert!((min[1] - 0.0).abs() < 1e-5, "crâne debout {min:?}");
        assert!((max[1] - 0.5).abs() < 1e-5);
        assert!((min[0] - 0.25).abs() < 1e-5);
        assert!((max[0] - 0.75).abs() < 1e-5);

        let wall = verts_of(
            BlockEntityKind::Skull {
                kind: SkullType::Player,
                wall: true,
                animation: 0.0,
            },
            0.0,
            0.0,
        );
        let (wmin, wmax) = extents(&wall);
        // Crâne mural : centré à y 0.25..0.75 (le chapeau du joueur dépasse de
        // 0.25 texel, d'où la tolérance).
        assert!((wmin[1] - 0.25).abs() < 0.02, "crâne mural {wmin:?}");
        assert!((wmax[1] - 0.75).abs() < 0.02);
        // Mur sud (yaw 0) : reculé de 0.25 en z.
        assert!(wmin[2] > -0.02 && wmin[2] < 0.02);
        // Joueur : chapeau (texture 64×64) en plus de la tête.
        assert!(wall.len() > humanoid.len());

        let dragon = verts_of(
            BlockEntityKind::Skull {
                kind: SkullType::Dragon,
                wall: false,
                animation: 0.0,
            },
            0.0,
            0.0,
        );
        let (dmin, dmax) = extents(&dragon);
        // Le museau du dragon dépasse le bloc en +Z (rotation 180° du modèle).
        assert!(dmax[2] > 1.0, "museau dragon {dmax:?}");
        assert!(dmin[2] < 0.4, "arrière du crâne {dmin:?}");
    }

    #[test]
    fn crane_animation_machoire_dragon_oreilles_piglin() {
        let dragon = |animation: f32| {
            verts_of(
                BlockEntityKind::Skull {
                    kind: SkullType::Dragon,
                    wall: false,
                    animation,
                },
                0.0,
                0.0,
            )
        };
        let rest = dragon(0.0);
        let moving = dragon(2.5);
        assert_ne!(rest, moving, "la mâchoire du dragon suit l'animation");
        assert_eq!(
            crate::world::block_entity::skull::dragon_jaw_angle(0.0),
            0.2
        );
        let piglin = |animation: f32| {
            verts_of(
                BlockEntityKind::Skull {
                    kind: SkullType::Piglin,
                    wall: false,
                    animation,
                },
                0.0,
                0.0,
            )
        };
        assert_ne!(piglin(0.0), piglin(2.5), "les oreilles du piglin suivent l'animation");
        // Les modèles humanoïdes ignorent l'animation (`SkullModel.setupAnim`
        // ne lit que la rotation).
        let humanoid = |animation: f32| {
            verts_of(
                BlockEntityKind::Skull {
                    kind: SkullType::Skeleton,
                    wall: false,
                    animation,
                },
                0.0,
                0.0,
            )
        };
        assert_eq!(humanoid(0.0), humanoid(7.5));
    }

    /// Mesh d'une instance isolée (avec attributs `end_portal`).
    fn mesh_of(kind: BlockEntityKind, time: f32, game_time: f32) -> BlockEntityMesh {
        let d = BlockEntityRenderData {
            kind,
            position: [0.0, 0.0, 0.0],
            yaw: 0.0,
            light: crate::world::chunk::light::FULL_SKY,
        };
        let instances = block_entity_instances(&[d], time);
        build_block_entity_mesh(&instances, &uvs(), time, game_time)
    }

    #[test]
    fn portail_end_geometrie_et_attributs_exacts() {
        let mesh = mesh_of(BlockEntityKind::EndPortal { layers: 0 }, 0.0, 0.25);
        // `TheEndPortalBlockEntity.shouldRenderFace` : DOWN + UP seulement.
        assert_eq!(mesh.vertices.len(), 2 * 4, "deux quads (pas six faces)");
        assert_eq!(mesh.indices.len(), 2 * 6);
        assert_eq!(mesh.portal_aux.len(), mesh.vertices.len());

        let (min, max) = extents(&mesh.vertices);
        assert!((min[1] - END_PORTAL_OFFSET_DOWN).abs() < 1e-5, "{min:?}");
        assert!((max[1] - END_PORTAL_OFFSET_UP).abs() < 1e-5, "{max:?}");
        assert!((min[0] - 0.0).abs() < 1e-5);
        assert!((max[2] - 1.0).abs() < 1e-5);

        let sky = uvs()[END_SKY_TEXTURE];
        let portal = uvs()[END_PORTAL_TEXTURE];
        for aux in &mesh.portal_aux {
            assert_eq!(aux.layers, f32::from(END_PORTAL_LAYERS));
            assert!((aux.game_time - 0.25).abs() < 1e-6, "GameTime uniforme");
            assert_eq!(aux.sky_rect, rect4(sky));
            assert_eq!(aux.portal_rect, rect4(portal));
        }
        // Les positions sont le format POSITION Vanilla : aucun UV de sommet.
        for v in &mesh.vertices {
            assert_eq!(v.uv, [0.0, 0.0]);
        }
    }

    #[test]
    fn end_portal_couleurs_et_couche_a_un_temps_donne() {
        // Valeurs exactes de `rendertype_end_portal.fsh` (16 entrées).
        assert_eq!(
            END_PORTAL_COLORS,
            [
                [0.022087, 0.098399, 0.110818],
                [0.011892, 0.095924, 0.089485],
                [0.027636, 0.101689, 0.100326],
                [0.046564, 0.109883, 0.114838],
                [0.064901, 0.117696, 0.097189],
                [0.063761, 0.086895, 0.123646],
                [0.084817, 0.111994, 0.166380],
                [0.097489, 0.154120, 0.091064],
                [0.106152, 0.131144, 0.195191],
                [0.097721, 0.110188, 0.187229],
                [0.133516, 0.138278, 0.148582],
                [0.070006, 0.243332, 0.235792],
                [0.196766, 0.142899, 0.214696],
                [0.047281, 0.315338, 0.321970],
                [0.204675, 0.390010, 0.302066],
                [0.080955, 0.314821, 0.661491],
            ]
        );

        // `end_portal_layer(1.0)` à `GameTime = 0.5`, appliqué en GLSL
        // (`v * M`) au point projeté (0.2, 0.3, 0, 1).
        let layer = 1.0_f32;
        let game_time = 0.5_f32;
        let angle = ((layer * layer * 4321.0 + layer * 9.0) * 2.0).to_radians();
        let (c, s) = (angle.cos(), angle.sin());
        let k = (4.5 - layer / 4.0) * 2.0;
        let (x, y, w) = (0.2_f32, 0.3_f32, 1.0_f32);
        // v * rotate_scale (vecteur ligne, donc +angle).
        let rx = k * (c * x - s * y);
        let ry = k * (s * x + c * y);
        // v * translate.
        let rx = rx + w * (17.0 / layer);
        let ry = ry + w * ((2.0 + layer / 1.5) * (game_time * 1.5));
        // v * SCALE_TRANSLATE.
        let rx = rx * 0.5 + 0.25 * w;
        let ry = ry * 0.5 + 0.25 * w;
        assert!((rx - 9.112663).abs() < 1e-4, "x = {rx}");
        assert!((ry - 2.738825).abs() < 1e-4, "y = {ry}");

        // Tailles uniformes Vanilla : 15 couches portail, 16 passerelle.
        assert_eq!(END_PORTAL_LAYERS, 15);
        assert_eq!(END_GATEWAY_LAYERS, 16);
    }

    #[test]
    fn passerelle_end_cube_et_faces_visibles() {
        let gateway = mesh_of(
            BlockEntityKind::EndGatewayFaces {
                age: 0.0,
                teleport_cooldown: 0,
                faces: END_GATEWAY_ALL_FACES,
            },
            0.0,
            0.0,
        );
        let (gmin, gmax) = extents(&gateway.vertices);
        assert!((gmin[1] - 0.0).abs() < 1e-5, "gateway bas {gmin:?}");
        assert!((gmax[1] - 1.0).abs() < 1e-5, "gateway haut {gmax:?}");
        assert_eq!(gateway.vertices.len(), 6 * 4, "six faces");
        for aux in &gateway.portal_aux {
            assert_eq!(aux.layers, f32::from(END_GATEWAY_LAYERS));
        }

        // `EndGatewayFeature` : bedrock au-dessus/en dessous -> faces Y masquées.
        let sides = END_GATEWAY_FACE_NORTH
            | END_GATEWAY_FACE_SOUTH
            | END_GATEWAY_FACE_EAST
            | END_GATEWAY_FACE_WEST;
        let gateway = mesh_of(
            BlockEntityKind::EndGatewayFaces {
                age: 200.0,
                teleport_cooldown: 0,
                faces: sides,
            },
            0.0,
            0.0,
        );
        assert_eq!(gateway.vertices.len(), 4 * 4, "quatre faces latérales");
        let (_, gmax) = extents(&gateway.vertices);
        assert!((gmax[1] - 1.0).abs() < 1e-5);
    }

    #[test]
    fn passerelle_end_faisceau_spawn_et_cooldown() {
        let sides = END_GATEWAY_FACE_NORTH
            | END_GATEWAY_FACE_SOUTH
            | END_GATEWAY_FACE_EAST
            | END_GATEWAY_FACE_WEST;
        let split = |mesh: &BlockEntityMesh| -> (Vec<BlockEntityVertex>, Vec<BlockEntityVertex>) {
            let mut cube = Vec::new();
            let mut beam = Vec::new();
            for (v, aux) in mesh.vertices.iter().zip(&mesh.portal_aux) {
                if aux.layers == f32::from(END_GATEWAY_LAYERS) {
                    cube.push(*v);
                } else {
                    beam.push(*v);
                }
            }
            (cube, beam)
        };

        // Spawn : age 100 → percent 0,5 → sin(0,5π)=1 → i=floor(256)=256,
        // tube de -256 à +256, couleur magenta, rayons 0,15/0,175.
        let mesh = mesh_of(
            BlockEntityKind::EndGatewayFaces {
                age: 100.0,
                teleport_cooldown: 0,
                faces: sides,
            },
            0.0,
            0.0,
        );
        let (cube, beam) = split(&mesh);
        assert_eq!(cube.len(), 4 * 4, "quatre faces latérales");
        assert!(!beam.is_empty(), "faisceau de spawn émis");
        let (min, max) = extents(&beam);
        assert!((min[1] + END_GATEWAY_SPAWN_HEIGHT).abs() < 1e-3, "{min:?}");
        assert!((max[1] - END_GATEWAY_SPAWN_HEIGHT).abs() < 1e-3, "{max:?}");
        assert!(
            beam.iter().any(|v| v.tint[3] == 1.0
                && (v.tint[0] - END_GATEWAY_SPAWN_COLOR[0]).abs() < 1e-6
                && (v.tint[1] - END_GATEWAY_SPAWN_COLOR[1]).abs() < 1e-6
                && (v.tint[2] - END_GATEWAY_SPAWN_COLOR[2]).abs() < 1e-6),
            "tube intérieur magenta"
        );
        assert!(
            beam.iter().any(|v| (v.tint[3] - 0.125).abs() < 1e-6),
            "tube extérieur alpha 0,125"
        );
        let (bmin, bmax) = {
            let xs: Vec<f32> = beam.iter().map(|v| v.position[0]).collect();
            let zs: Vec<f32> = beam.iter().map(|v| v.position[2]).collect();
            (
                [xs.iter().cloned().fold(f32::MAX, f32::min), zs.iter().cloned().fold(f32::MAX, f32::min)],
                [xs.iter().cloned().fold(f32::MIN, f32::max), zs.iter().cloned().fold(f32::MIN, f32::max)],
            )
        };
        assert!((bmin[0] - (0.5 - END_GATEWAY_BEAM_OUTER_RADIUS)).abs() < 0.26);
        assert!(bmax[0] > bmin[0]);
        assert!(bmax[1] > bmin[1]);

        // Fin du spawn, pas de cooldown : cube seul, aucun faisceau.
        let idle = mesh_of(
            BlockEntityKind::EndGatewayFaces {
                age: 200.0,
                teleport_cooldown: 0,
                faces: sides,
            },
            0.0,
            0.0,
        );
        let (cube, beam) = split(&idle);
        assert_eq!(cube.len(), 4 * 4);
        assert!(beam.is_empty(), "aucun faisceau hors spawn/cooldown");

        // Cooldown : cooldown 20 → percent 0,5 → i=50 (±50), violet.
        let cool = mesh_of(
            BlockEntityKind::EndGatewayFaces {
                age: 500.0,
                teleport_cooldown: 20,
                faces: sides,
            },
            0.0,
            0.0,
        );
        let (_, beam) = split(&cool);
        assert!(!beam.is_empty());
        let (min, max) = extents(&beam);
        assert!((min[1] + 50.0).abs() < 1e-3, "{min:?}");
        assert!((max[1] - 50.0).abs() < 1e-3, "{max:?}");
        assert!(
            beam.iter().any(|v| (v.tint[0] - END_GATEWAY_COOLDOWN_COLOR[0]).abs() < 1e-6
                && (v.tint[1] - END_GATEWAY_COOLDOWN_COLOR[1]).abs() < 1e-6
                && (v.tint[2] - END_GATEWAY_COOLDOWN_COLOR[2]).abs() < 1e-6),
            "faisceau violet en refroidissement"
        );
    }

    #[test]
    fn beacon_faisceau_sans_base() {
        let v = verts_of(
            BlockEntityKind::Beacon {
                beam_height: 16.0,
                color: [1.0, 0.0, 0.0],
                sections: Vec::new(),
            },
            0.0,
            0.0,
        );
        let (min, max) = extents(&v);
        assert!((min[1] - 0.0).abs() < 1e-5, "pas de base inventée {min:?}");
        assert!((max[1] - 16.0).abs() < 1e-5, "faisceau {max:?}");
        // Demi-largeur 0.25 (carré tourné) autour du centre.
        for v in &v {
            let dx = v.position[0] - 0.5;
            let dz = v.position[2] - 0.5;
            assert!(dx * dx + dz * dz <= 2.0 * 0.25 * 0.25 + 1e-4);
        }
        // Deux tubes : 8 faces par bloc (4+4).
        assert_eq!(v.len(), 16 * 8 * 4);
        // Couleur du faisceau appliquée aux deux tubes (alpha 1 et 0.125).
        let mut alphas = [false, false];
        for v in &v {
            assert_eq!([v.tint[0], v.tint[1], v.tint[2]], [1.0, 0.0, 0.0]);
            if (v.tint[3] - 1.0).abs() < 1e-6 {
                alphas[0] = true;
            }
            if (v.tint[3] - 0.125).abs() < 1e-6 {
                alphas[1] = true;
            }
        }
        assert_eq!(alphas, [true, true], "tube opaque + tube translucide");
    }

    /// Faisceau à sections : chaque section est rendue à son offset cumulé,
    /// la dernière reçoit `MAX_RENDER_Y` (1024) de longueur, et les couleurs
    /// restent celles de leur section (pas seulement la dernière).
    #[test]
    fn beacon_faisceau_sections_empilees() {
        let sections = vec![
            BeaconBeamSection {
                height: 1.0,
                color: [1.0, 1.0, 1.0],
            },
            BeaconBeamSection {
                height: 2.0,
                color: [1.0, 0.0, 0.0],
            },
            BeaconBeamSection {
                height: 3.0,
                color: [0.0, 0.0, 1.0],
            },
        ];
        let v = verts_of(
            BlockEntityKind::Beacon {
                beam_height: 1.0 + 2.0 + BEACON_MAX_RENDER_Y,
                color: [0.0, 0.0, 1.0],
                sections: sections.clone(),
            },
            0.0,
            0.0,
        );
        let (min, max) = extents(&v);
        assert!((min[1] - 0.0).abs() < 1e-5);
        assert!(
            (max[1] - (1.0 + 2.0 + BEACON_MAX_RENDER_Y)).abs() < 1e-5,
            "sommet = offset des sections précédentes + 1024 : {max:?}"
        );

        // Chaque section garde sa couleur : un sommet de chaque étage.
        let color_at = |y: f32| {
            let vertex = v
                .iter()
                .find(|v| (v.position[1] - y).abs() < 1e-4)
                .expect("étage présent");
            [vertex.tint[0], vertex.tint[1], vertex.tint[2]]
        };
        assert_eq!(color_at(0.0), [1.0, 1.0, 1.0], "section blanche y=0..1");
        assert_eq!(color_at(2.0), [1.0, 0.0, 0.0], "section rouge y=1..3");
        assert_eq!(color_at(4.0), [0.0, 0.0, 1.0], "section bleue y=3..1027");

        // Raccords jointifs : la section k se termine exactement où la
        // section k+1 commence (aucun trou).
        let mut ys: Vec<f32> = v.iter().map(|v| v.position[1]).collect();
        ys.sort_by(|a, b| a.partial_cmp(b).unwrap());
        ys.dedup_by(|a, b| (*a - *b).abs() < 1e-5);
        for boundary in [1.0f32, 3.0] {
            assert!(
                ys.iter().any(|y| (y - boundary).abs() < 1e-5),
                "raccord à y={boundary}"
            );
        }
    }

    #[test]
    fn campfire_et_spawner_sans_geometrie() {
        for kind in [
            BlockEntityKind::Campfire {
                soul: false,
                lit: true,
                items: [crate::inventory::ItemStack::EMPTY; 4],
            },
            BlockEntityKind::Spawner { spin: 90.0 },
        ] {
            assert!(verts_of(kind, 0.0, 1.0).is_empty());
        }
    }

    /// `CampfireRenderer.render` : un quad recto/verso par slot occupé, centré
    /// autour de `(0.5, 0.44921875, 0.5)`, tourné par `FACING` et `-90°·slot`,
    /// incliné de 90° en X, échelle 0.375 × `display.fixed`.
    #[test]
    fn campfire_dessine_les_items_des_slots() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let beef = crate::inventory::ItemStack::new_item(
            crate::minecraft_data::item_id_u16("beef").expect("beef"),
            1,
        );
        let mut uvs = uvs();
        for (key, _) in crate::render::item_atlas::stack_icon_candidates(beef) {
            uvs.entry(key).or_insert(UvRect {
                u_min: 0.1,
                v_min: 0.1,
                u_max: 0.2,
                v_max: 0.2,
            });
        }
        let empty = crate::inventory::ItemStack::EMPTY;
        // Slot 1 occupé seulement : un item, pas de géométrie des slots vides.
        let kind = BlockEntityKind::Campfire {
            soul: false,
            lit: true,
            items: [empty, beef, empty, empty],
        };
        let data = BlockEntityRenderData {
            kind: kind.clone(),
            position: [0.0, 0.0, 0.0],
            yaw: 0.0,
            light: crate::world::chunk::light::FULL_SKY,
        };
        let instances = block_entity_instances(&[data], 0.0);
        let (v, i) = block_entity_vertices(&instances[0], &uvs, 0.0);
        assert_eq!(v.len(), 8, "deux quads (avant/arrière) pour un item");
        assert_eq!(i.len(), 12);
        // Le plan est horizontal : seule la composante Y est constante, à la
        // hauteur du translate Vanilla (0.44921875).
        let ys: Vec<f32> = v.iter().map(|v| v.position[1]).collect();
        assert!(ys.iter().all(|y| (*y - 0.449_218_75).abs() < 1e-4), "{ys:?}");
        // L'item reste dans la cellule du bloc (centré sur un coin intérieur).
        let positions: Vec<[f32; 3]> = v.iter().map(|v| v.position).collect();
        assert!(
            positions.iter().all(|p| {
                p[0] >= -0.01 && p[0] <= 1.01 && p[2] >= -0.01 && p[2] <= 1.01
            }),
            "{positions:?}"
        );
        // La teinte de l'item est conservée (bœuf : blanc).
        assert!(v.iter().all(|v| v.tint == [1.0, 1.0, 1.0, 1.0]));
        // Changer le lacet `facing` fait tourner les items autour du centre.
        let data90 = BlockEntityRenderData {
            kind,
            position: [0.0, 0.0, 0.0],
            yaw: 90.0,
            light: crate::world::chunk::light::FULL_SKY,
        };
        let instances90 = block_entity_instances(&[data90], 0.0);
        let (v90, _) = block_entity_vertices(&instances90[0], &uvs, 0.0);
        assert_eq!(v90.len(), 8);
        assert!(
            v.iter()
                .zip(v90.iter())
                .any(|(a, b)| (a.position[0] - b.position[0]).abs() > 0.1),
            "la rotation facing doit déplacer l'item"
        );
    }

    /// `BrushableBlockRenderer.render` : rien sans poussière ou sans item ;
    /// sinon deux quads (recto/verso) décalés vers la face brossée par
    /// `dusted / 10 × 0.75` (`translations`).
    #[test]
    fn brushable_dessine_l_item_selon_dusted_et_direction() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let item = crate::inventory::ItemStack::new_item(
            crate::minecraft_data::item_id_u16("beef").expect("beef"),
            1,
        );
        let mut uvs = uvs();
        for (key, _) in crate::render::item_atlas::stack_icon_candidates(item) {
            uvs.entry(key).or_insert(UvRect {
                u_min: 0.1,
                v_min: 0.1,
                u_max: 0.2,
                v_max: 0.2,
            });
        }
        let render = |dusted: u8, hit_direction, item| {
            let data = BlockEntityRenderData {
                kind: BlockEntityKind::Brushable {
                    item,
                    dusted,
                    hit_direction,
                },
                position: [0.0, 0.0, 0.0],
                yaw: 0.0,
                light: crate::world::chunk::light::FULL_SKY,
            };
            let instances = block_entity_instances(&[data], 0.0);
            block_entity_vertices(&instances[0], &uvs, 0.0)
        };
        use crate::world::chunk::Face;
        assert!(render(0, Face::North, item).0.is_empty(), "dusted=0 : rien");
        assert!(
            render(1, Face::North, crate::inventory::ItemStack::EMPTY)
                .0
                .is_empty(),
            "item vide : rien"
        );
        let (v, i) = render(1, Face::North, item);
        assert_eq!(v.len(), 8, "deux quads recto/verso");
        assert_eq!(i.len(), 12);
        let centroid = |verts: &[BlockEntityVertex]| {
            let n = verts.len() as f32;
            let sum = verts.iter().fold([0.0f32; 3], |acc, v| {
                [
                    acc[0] + v.position[0],
                    acc[1] + v.position[1],
                    acc[2] + v.position[2],
                ]
            });
            [sum[0] / n, sum[1] / n, sum[2] / n]
        };
        let c1 = centroid(&v);
        let (v3, _) = render(3, Face::North, item);
        let c3 = centroid(&v3);
        // `f = dusted/10 × 0.75` : 1 → 0.075, 3 → 0.225 vers -Z (north).
        assert!(c3[2] < c1[2], "dusted plus grand s'éloigne vers la face : {c1:?} {c3:?}");
        assert!((c1[2] - 0.175).abs() < 0.02, "centre north {c1:?}");
        assert!((c1[0] - 0.5).abs() < 0.02 && (c1[1] - 0.5).abs() < 0.02, "{c1:?}");
        // Sud : la translation est plus grande en Z et la rotation diffère.
        let (vs, _) = render(1, Face::South, item);
        let cs = centroid(&vs);
        assert!(cs[2] > c1[2], "sud plus loin en Z : {c1:?} {cs:?}");
        assert!(
            v.iter()
                .zip(vs.iter())
                .any(|(a, b)| (a.position[2] - b.position[2]).abs() > 0.1)
        );
    }

    #[test]
    fn cache_geometrie_block_entities_statiques() {
        use crate::render::entity::decoration::{
            DecorationRenderData, EndCrystalBeamRenderData, EndCrystalRenderData,
            PaintingRenderData,
        };
        let chest = BlockEntityKind::Chest {
            variant: ChestVariant::Normal,
            lid_open: 0.0,
        };
        let banner = BlockEntityKind::Banner {
            base_color: [1.0; 4],
            patterns: Vec::new(),
            standing: true,
        };
        assert!(!block_entity_kind_animates_with_time(&chest));
        assert!(!block_entity_kind_animates_with_time(&BlockEntityKind::Sign {
            wood: SignWood::Oak,
            front: SignText::default(),
            back: SignText::default(),
        }));
        assert!(!block_entity_kind_animates_with_time(&BlockEntityKind::Campfire {
            soul: false,
            lit: true,
            items: [crate::inventory::ItemStack::EMPTY; 4],
        }));
        assert!(block_entity_kind_animates_with_time(&banner));
        let painting = DecorationRenderData::Painting(PaintingRenderData {
            position: [0.0; 3],
            direction: crate::world::chunk::Face::Up,
            variant: "kebab".to_string(),
            width: 16,
            height: 16,
            light: crate::world::chunk::light::FULL_SKY,
        });
        let crystal = DecorationRenderData::EndCrystal(EndCrystalRenderData {
            position: [0.0; 3],
            beam_target: None,
            show_bottom: true,
            time: 0,
            light: crate::world::chunk::light::FULL_SKY,
        });
        let beam = DecorationRenderData::EndCrystalBeam(EndCrystalBeamRenderData {
            start: [0.0; 3],
            end: [0.0; 3],
            time: 0.0,
            light: crate::world::chunk::light::FULL_SKY,
        });
        assert!(!decoration_animates_with_time(&painting));
        assert!(decoration_animates_with_time(&crystal));
        assert!(decoration_animates_with_time(&beam));

        let data = [BlockEntityRenderData {
            kind: chest.clone(),
            position: [0.0; 3],
            yaw: 0.0,
            light: crate::world::chunk::light::FULL_SKY,
        }];
        // Rien de sale et aucune animation : pas de reconstruction.
        assert!(!block_entity_geometry_needs_rebuild(false, false, &data, &[]));
        // Données sales : reconstruction.
        assert!(block_entity_geometry_needs_rebuild(true, false, &data, &[]));
        // Données animées : reconstruction à chaque frame même sans changement.
        let animated = [BlockEntityRenderData {
            kind: banner,
            position: [0.0; 3],
            yaw: 0.0,
            light: crate::world::chunk::light::FULL_SKY,
        }];
        assert!(block_entity_geometry_needs_rebuild(
            false,
            false,
            &animated,
            &[]
        ));
        // Cristal animé côté décorations.
        assert!(block_entity_geometry_needs_rebuild(
            false,
            false,
            &data,
            &[crystal]
        ));
    }

    /// Parité exacte et réutilisation des tampons : `build_block_entity_mesh`
    /// (allocations par instance) et `build_block_entity_mesh_into` (tampons
    /// réutilisés) produisent les mêmes sommets, indices et attributs
    /// `end_portal`, y compris mélangés avec un portail et une passerelle.
    #[test]
    fn mesh_into_identique_et_sans_reallocation() {
        let mut sign = SignText::default();
        sign.lines[0] = "Test".to_string();
        let data = vec![
            data(BlockEntityKind::Chest {
                variant: ChestVariant::Normal,
                lid_open: 0.4,
            }),
            data(BlockEntityKind::Sign {
                wood: SignWood::Oak,
                front: sign.clone(),
                back: SignText::default(),
            }),
            data(BlockEntityKind::EndPortal { layers: 15 }),
            data(BlockEntityKind::EndGateway {
                age: 3.0,
                teleport_cooldown: 20,
            }),
            data(BlockEntityKind::EnchantingTableBook {
                time: 5,
                rot: 0.1,
                o_rot: 0.0,
                flip: 0.2,
                o_flip: 0.1,
                open: 0.3,
                o_open: 0.2,
            }),
            data(BlockEntityKind::Banner {
                base_color: [0.8, 0.2, 0.2, 1.0],
                patterns: Vec::new(),
                standing: true,
            }),
        ];
        let map = uvs();
        let instances = block_entity_instances(&data, 0.5);
        let expected = build_block_entity_mesh(&instances, &map, 0.5, 0.125);
        assert!(!expected.vertices.is_empty());
        assert_eq!(expected.vertices.len(), expected.portal_aux.len());

        let mut instances2 = Vec::with_capacity(instances.len());
        block_entity_instances_with_camera_into(&data, 0.5, [0.0, 0.0], &mut instances2);
        assert_eq!(instances2.len(), instances.len());
        let (mut v, mut i, mut a) = (Vec::new(), Vec::new(), Vec::new());
        build_block_entity_mesh_into(&instances2, &map, 0.5, 0.125, &mut v, &mut i, &mut a);
        assert_eq!(v, expected.vertices);
        assert_eq!(i, expected.indices);
        assert_eq!(a.len(), expected.portal_aux.len());
        for (x, y) in a.iter().zip(&expected.portal_aux) {
            assert_eq!(x.sky_rect, y.sky_rect);
            assert_eq!(x.portal_rect, y.portal_rect);
            assert_eq!(x.layers, y.layers);
            assert_eq!(x.game_time, y.game_time);
        }
        // Deuxième passage : les capacités sont conservées (aucune
        // réallocation des trois tampons).
        let caps = (v.capacity(), i.capacity(), a.capacity());
        build_block_entity_mesh_into(&instances2, &map, 0.5, 0.125, &mut v, &mut i, &mut a);
        assert_eq!((v.capacity(), i.capacity(), a.capacity()), caps);
        assert_eq!(v, expected.vertices);
    }

    /// Cache de géométrie statique : dans une scène mixte (panneaux/coffres
    /// statiques + table d'enchantement animée), seules les instances animées
    /// sont re-maillées chaque frame ; la sortie reste identique octet pour
    /// octet à la construction complète de référence.
    #[test]
    fn cache_statique_geometrie_identique_et_reutilisee() {
        let map = uvs();
        let mut sign = SignText::default();
        sign.lines[0] = "Panneau 1".to_string();
        let mut data = vec![
            data_at(
                BlockEntityKind::EnchantingTableBook {
                    time: 0,
                    rot: 0.2,
                    o_rot: 0.1,
                    flip: 0.3,
                    o_flip: 0.2,
                    open: 0.5,
                    o_open: 0.4,
                },
                [0.0, 64.0, 0.0],
            ),
            data_at(
                BlockEntityKind::Chest {
                    variant: ChestVariant::Normal,
                    lid_open: 0.25,
                },
                [2.0, 64.0, 0.0],
            ),
            data_at(
                BlockEntityKind::Sign {
                    wood: SignWood::Oak,
                    front: sign.clone(),
                    back: SignText::default(),
                },
                [4.0, 64.0, 0.0],
            ),
            data_at(
                BlockEntityKind::EndPortal { layers: 15 },
                [6.0, 64.0, 0.0],
            ),
        ];
        let static_count = 2usize; // coffre + panneau
        let mut cache = BlockEntityStaticCache::default();
        let mut prev_hits = 0;
        for frame in 0..4 {
            let time = frame as f32 / 20.0;
            // Anime la table et le portail comme le fait l'app.
            if let BlockEntityKind::EnchantingTableBook { time: t, .. } = &mut data[0].kind {
                *t = frame;
            }
            let instances = block_entity_instances(&data, time);
            let (mut rv, mut ri, mut ra) = (Vec::new(), Vec::new(), Vec::new());
            build_block_entity_mesh_into(&instances, &map, time, 0.125, &mut rv, &mut ri, &mut ra);
            let (mut cv, mut ci, mut ca) = (Vec::new(), Vec::new(), Vec::new());
            let hits = cache.build_mesh_into(
                &instances,
                &map,
                time,
                0.125,
                &mut cv,
                &mut ci,
                &mut ca,
            );
            assert_eq!(cv, rv, "sommets identiques frame {frame}");
            assert_eq!(ci, ri, "indices identiques frame {frame}");
            assert_eq!(ca.len(), ra.len());
            for (x, y) in ca.iter().zip(&ra) {
                assert_eq!(x.sky_rect, y.sky_rect);
                assert_eq!(x.portal_rect, y.portal_rect);
                assert_eq!(x.layers, y.layers);
                assert_eq!(x.game_time, y.game_time);
            }
            if frame == 0 {
                assert_eq!(hits, 0);
            } else {
                assert_eq!(hits, static_count as u64);
            }
            prev_hits += hits;
        }
        assert_eq!(cache.hit_count(), prev_hits);

        // Un panneau déplacé est le seul à être re-maillé.
        data[2].position = [8.0, 64.0, 0.0];
        let instances = block_entity_instances(&data, 0.2);
        let hits = cache.build_mesh_into(
            &instances,
            &map,
            0.2,
            0.125,
            &mut Vec::new(),
            &mut Vec::new(),
            &mut Vec::new(),
        );
        assert_eq!(hits, (static_count - 1) as u64);

        // Tout changement du panneau (texte) invalide son entrée.
        if let BlockEntityKind::Sign { front, .. } = &mut data[2].kind {
            front.lines[1] = "Modifié".to_string();
        }
        let instances = block_entity_instances(&data, 0.3);
        let hits = cache.build_mesh_into(
            &instances,
            &map,
            0.3,
            0.125,
            &mut Vec::new(),
            &mut Vec::new(),
            &mut Vec::new(),
        );
        assert_eq!(hits, (static_count - 1) as u64);
    }

    /// **Mesure reproductible** (`#[ignore]`) : scène mixte de 200 panneaux +
    /// 100 coffres statiques et de 50 tables d'enchantement animées,
    /// reconstruite à chaque frame ; compare la construction complète
    /// (`build_block_entity_mesh_into`) au cache statique.
    /// `cargo test --bin minecraft_rs --profile test bench_cache_statique_block_entities -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn bench_cache_statique_block_entities() {
        use std::time::Instant;
        let map = uvs();
        let mut sign = SignText::default();
        sign.lines[0] = "Bonjour le monde".to_string();
        sign.lines[1] = "Minecraft 1.20.1".to_string();
        let mut data = Vec::new();
        for i in 0..100 {
            data.push(data_at(
                BlockEntityKind::Chest {
                    variant: ChestVariant::Normal,
                    lid_open: 0.0,
                },
                [i as f32, 64.0, 0.0],
            ));
        }
        for i in 0..200 {
            data.push(data_at(
                BlockEntityKind::Sign {
                    wood: SignWood::Oak,
                    front: sign.clone(),
                    back: SignText::default(),
                },
                [i as f32, 65.0, 0.0],
            ));
        }
        for i in 0..50 {
            data.push(data_at(
                BlockEntityKind::EnchantingTableBook {
                    time: i,
                    rot: 0.2,
                    o_rot: 0.1,
                    flip: 0.3,
                    o_flip: 0.2,
                    open: 0.5,
                    o_open: 0.4,
                },
                [i as f32, 66.0, 0.0],
            ));
        }
        let frames = 60usize;
        let mut best_before = f64::MAX;
        let mut best_after = f64::MAX;
        for _ in 0..3 {
            let start = Instant::now();
            for frame in 0..frames {
                let time = frame as f32 / 20.0;
                let instances = block_entity_instances(&data, time);
                let (mut v, mut i, mut a) = (Vec::new(), Vec::new(), Vec::new());
                build_block_entity_mesh_into(
                    &instances,
                    &map,
                    time,
                    0.0,
                    &mut v,
                    &mut i,
                    &mut a,
                );
            }
            best_before = best_before.min(start.elapsed().as_secs_f64() * 1000.0);

            let mut cache = BlockEntityStaticCache::default();
            let start = Instant::now();
            let mut instances = Vec::new();
            let (mut v, mut i, mut a) = (Vec::new(), Vec::new(), Vec::new());
            for frame in 0..frames {
                let time = frame as f32 / 20.0;
                block_entity_instances_with_camera_into(&data, time, [0.0, 0.0], &mut instances);
                cache.build_mesh_into(&instances, &map, time, 0.0, &mut v, &mut i, &mut a);
            }
            best_after = best_after.min(start.elapsed().as_secs_f64() * 1000.0);
        }
        eprintln!(
            "[bench cache statique block entities] 350 entités (300 statiques + 50 animées) × {frames} frames : avant {best_before:.3} ms, après {best_after:.3} ms (×{:.2})",
            best_before / best_after.max(1e-9)
        );
    }

    /// **Mesure reproductible** (`#[ignore]`) : préparation de 300 block
    /// entities animées (table d'enchantement, portail, bannière, coffre)
    /// reconstruites à chaque frame pendant 60 frames. Avant : instances
    /// neuves + `build_block_entity_mesh` (3 `Vec` temporaires par instance et
    /// recopie). Après : `*_into` avec tampons réutilisés.
    /// `cargo test --bin minecraft_rs --profile test bench_prepare_block_entities_rebuild -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn bench_prepare_block_entities_rebuild() {
        use std::time::Instant;
        let mut data = Vec::new();
        for i in 0..100 {
            let frame_i = i;
            data.push(data_at(
                BlockEntityKind::EnchantingTableBook {
                    time: frame_i as i32,
                    rot: 0.2,
                    o_rot: 0.1,
                    flip: 0.3,
                    o_flip: 0.2,
                    open: 0.5,
                    o_open: 0.4,
                },
                [i as f32, 64.0, 0.0],
            ));
        }
        for i in 0..100 {
            data.push(data_at(
                BlockEntityKind::EndPortal { layers: 15 },
                [i as f32, 65.0, 0.0],
            ));
        }
        for i in 0..100 {
            data.push(data_at(
                BlockEntityKind::Banner {
                    base_color: [0.8, 0.2, 0.2, 1.0],
                    patterns: Vec::new(),
                    standing: true,
                },
                [i as f32, 66.0, 0.0],
            ));
        }
        let map = uvs();
        let frames = 60usize;
        let mut best_before = f64::MAX;
        let mut best_after = f64::MAX;
        for _ in 0..3 {
            let start = Instant::now();
            for frame in 0..frames {
                let time = frame as f32 / 20.0;
                let instances = block_entity_instances(&data, time);
                let _ = build_block_entity_mesh(&instances, &map, time, 0.0);
            }
            best_before = best_before.min(start.elapsed().as_secs_f64() * 1000.0);

            let start = Instant::now();
            let mut instances = Vec::new();
            let (mut v, mut i, mut a) = (Vec::new(), Vec::new(), Vec::new());
            for frame in 0..frames {
                let time = frame as f32 / 20.0;
                block_entity_instances_with_camera_into(&data, time, [0.0, 0.0], &mut instances);
                build_block_entity_mesh_into(&instances, &map, time, 0.0, &mut v, &mut i, &mut a);
            }
            best_after = best_after.min(start.elapsed().as_secs_f64() * 1000.0);
        }
        eprintln!(
            "[bench block entities rebuild] 300 entités × {frames} frames : avant {best_before:.3} ms, après {best_after:.3} ms (×{:.2})",
            best_before / best_after.max(1e-9)
        );
    }

    fn data_at(kind: BlockEntityKind, position: [f32; 3]) -> BlockEntityRenderData {
        BlockEntityRenderData {
            kind,
            position,
            yaw: 0.0,
            light: crate::world::chunk::light::FULL_SKY,
        }
    }

    /// Avant/après du cache de géométrie statique : un ensemble de 200
    /// panneaux + 100 coffres est reconstruit à chaque frame sans le cache
    /// (`build_block_entity_mesh` + instances) ; avec le cache, seule la
    /// première frame construit la géométrie.
    /// Lancer avec
    /// `cargo test --bin minecraft_rs --profile test bench_prepare_block_entities_statiques -- --ignored --nocapture`.
    #[test]
    #[ignore = "benchmark long"]
    fn bench_prepare_block_entities_statiques() {
        use std::time::Instant;
        let mut sign = SignText::default();
        sign.lines[0] = "Bonjour le monde".to_string();
        sign.lines[1] = "Minecraft 1.20.1".to_string();
        let mut data = Vec::new();
        for i in 0..100 {
            data.push(BlockEntityRenderData {
                kind: BlockEntityKind::Chest {
                    variant: ChestVariant::Normal,
                    lid_open: 0.0,
                },
                position: [i as f32, 64.0, 0.0],
                yaw: 0.0,
                light: crate::world::chunk::light::FULL_SKY,
            });
        }
        for i in 0..200 {
            data.push(BlockEntityRenderData {
                kind: BlockEntityKind::Sign {
                    wood: SignWood::Oak,
                    front: sign.clone(),
                    back: SignText::default(),
                },
                position: [i as f32, 65.0, 0.0],
                yaw: 0.0,
                light: crate::world::chunk::light::FULL_SKY,
            });
        }
        let frames = 60usize;
        let map = uvs();
        let time_dependent = data
            .iter()
            .any(|d| block_entity_kind_animates_with_time(&d.kind));
        // Avant : instances + mesh reconstruits à chaque frame.
        let start = Instant::now();
        for frame in 0..frames {
            let instances = block_entity_instances(&data, frame as f32 / 20.0);
            let _ = build_block_entity_mesh(&instances, &map, frame as f32 / 20.0, 0.0);
        }
        let before = start.elapsed();
        // Après : seule la première frame reconstruit, puis le cache saute.
        let start = Instant::now();
        let mut dirty = true;
        for frame in 0..frames {
            if !block_entity_geometry_needs_rebuild(dirty, false, &data, &[]) {
                continue;
            }
            dirty = false;
            let instances = block_entity_instances(&data, frame as f32 / 20.0);
            let _ = build_block_entity_mesh(&instances, &map, frame as f32 / 20.0, 0.0);
        }
        let after = start.elapsed();
        assert!(!time_dependent, "jeu de données statique");
        let ratio = before.as_secs_f64() / after.as_secs_f64().max(1e-9);
        eprintln!(
            "[bench block entities statiques] 300 entités × {frames} frames : avant {:.3} ms, après {:.3} ms (×{:.1})",
            before.as_secs_f64() * 1000.0,
            after.as_secs_f64() * 1000.0,
            ratio
        );
    }

    /// Toutes les clés d'atlas référencées par les block entities correspondent
    /// à un fichier PNG présent dans `assets/` (les UV manquants retombent sur
    /// le repli, mais l'asset Vanilla doit exister).
    #[test]
    fn textures_vanilla_presentes() {
        // Mêmes clés que `DynamicTextureAtlas::load_all_textures` : chemin
        // relatif à `assets/`, sans `.png`, séparateurs remplacés par `_`.
        let root = std::path::Path::new("./assets");
        let mut keys = std::collections::HashSet::new();
        for entry in walkdir::WalkDir::new(root)
            .into_iter()
            .filter_map(|e| e.ok())
        {
            let path = entry.path();
            if path.extension().map(|e| e == "png").unwrap_or(false) {
                if let Ok(rel) = path.strip_prefix(root) {
                    let key = rel
                        .to_string_lossy()
                        .replace(".png", "")
                        .replace('\\', "/")
                        .replace('/', "_");
                    keys.insert(key);
                }
            }
        }
        let mut used = vec![
            BEACON_BEAM_TEXTURE,
            CONDUIT_BASE_TEXTURE,
            CONDUIT_CAGE_TEXTURE,
            CONDUIT_OPEN_EYE_TEXTURE,
            CONDUIT_CLOSED_EYE_TEXTURE,
            CONDUIT_WIND_TEXTURE,
            CONDUIT_VERTICAL_WIND_TEXTURE,
            BANNER_BASE_TEXTURE,
            TEXT_WHITE_TEXTURE,
            ENCHANTING_BOOK_TEXTURE,
            BELL_BODY_TEXTURE,
            END_SKY_TEXTURE,
            END_PORTAL_TEXTURE,
            END_GATEWAY_BEAM_TEXTURE,
            CAMPFIRE_FIRE_TEXTURE,
            SOUL_CAMPFIRE_FIRE_TEXTURE,
            CAMPFIRE_LOG_TEXTURE,
            SPAWNER_TEXTURE,
            "minecraft_textures_font_ascii",
            "minecraft_textures_font_accented",
            "minecraft_textures_font_nonlatin_european",
        ];
        for v in [
            ChestVariant::Normal,
            ChestVariant::Trapped,
            ChestVariant::Ender,
        ] {
            used.push(v.texture_name());
        }
        for w in SignWood::ALL {
            used.push(w.texture_name());
            used.push(w.hanging_texture_name());
        }
        for p in BannerPatternKind::ALL {
            used.push(p.texture_name());
        }
        for c in ShulkerColor::ALL {
            used.push(c.texture_name());
        }
        for c in BedColor::ALL {
            used.push(c.texture_name());
        }
        for s in SkullType::ALL {
            used.push(s.texture_name());
        }
        for key in used {
            assert!(keys.contains(key), "texture absente de assets/ : {key}");
        }
    }

    #[test]
    fn structure_indicator_mode_et_boite_englobante() {
        let uvs = uvs();
        let full = data(BlockEntityKind::Structure {
            mode: StructureModeRender::Save,
            offset: [0, 1, 0],
            size: [3, 2, 4],
            show_bounding_box: true,
        });
        let (vertices, indices) = block_entity_vertices(
            &block_entity_instances(&[full], 0.0)[0],
            &uvs,
            0.0,
        );
        assert!(!vertices.is_empty() && !indices.is_empty());
        // Marqueur + 12 arêtes, chaque arête étant une boîte de 6 faces.
        assert!(
            vertices.len() > 12 * 4 * 6,
            "boîte englobante attendue : {} sommets",
            vertices.len()
        );
        // La teinte du mode SAVE est verte (composante G dominante).
        let tint = StructureModeRender::Save.color();
        assert!(tint[1] > tint[0] && tint[1] > tint[2]);

        // Sans boîte : seul le marqueur de mode reste.
        let marker = data(BlockEntityKind::Structure {
            mode: StructureModeRender::Load,
            offset: [0, 1, 0],
            size: [3, 2, 4],
            show_bounding_box: false,
        });
        let (only_marker, _) =
            block_entity_vertices(&block_entity_instances(&[marker], 0.0)[0], &uvs, 0.0);
        assert!(only_marker.len() < vertices.len());
        assert_eq!(StructureModeRender::Load.color()[2], 1.0);
    }
}
