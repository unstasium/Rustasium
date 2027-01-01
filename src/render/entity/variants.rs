// render/entity/variants.rs - Variantes de texture Vanilla 1.20.1.
//
// Une famille (`ModelKind`) ne suffit pas à choisir la texture : le chat a 11
// robes, le cheval 7 couleurs + 4 marques + 4 armures, le mouton 16 couleurs
// (texture `sheep.png` teintée + couche `sheep_fur.png`), le perroquet 5
// couleurs, le villageois une profession/un niveau, l'axolotl 5 couleurs, le
// poisson tropical 2 formes × 6 motifs × couleurs, le renard une variante
// neige, le lapin 8 robes et le lama 4 couleurs + décor.
//
// Ce module est **pur** : il ne fait que résoudre des chemins `assets/` et des
// teintes. `EntityRenderData` reste inchangé (interface gelée pour `app/**`) ;
// l'app peut remplir [`EntityVisualData::variant`] quand elle branchera les
// variantes. `ModelKind::texture_path()` reste le repli par défaut.
use super::ModelKind;

/// Teinte RGBA normalisée (`[r, g, b, a]`, composantes 0..1).
pub type Tint = [f32; 4];

/// Couleur de teinte neutre (texture inchangée).
pub const NO_TINT: Tint = [1.0, 1.0, 1.0, 1.0];

/// Une robe de chat (`CatVariant` Vanilla, 11 valeurs).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum CatVariant {
    #[default]
    Tabby,
    Black,
    Red,
    Siamese,
    BritishShorthair,
    Calico,
    Persian,
    Ragdoll,
    White,
    Jellie,
    /// `CatVariant.ALL_BLACK` : robe des huttes de sorcière (`CATS_SPAWN_AS_BLACK`)
    /// et des pleines lunes (`FULL_MOON_SPAWNS`).
    AllBlack,
}

impl CatVariant {
    /// Les 11 robes du registre Vanilla (ordre des `CatVariant`).
    pub const ALL: [CatVariant; 11] = [
        CatVariant::Tabby,
        CatVariant::Black,
        CatVariant::Red,
        CatVariant::Siamese,
        CatVariant::BritishShorthair,
        CatVariant::Calico,
        CatVariant::Persian,
        CatVariant::Ragdoll,
        CatVariant::White,
        CatVariant::Jellie,
        CatVariant::AllBlack,
    ];

    /// Nom de fichier (`CatVariant` : `textures/entity/cat/<nom>.png`).
    pub fn name(self) -> &'static str {
        match self {
            CatVariant::Tabby => "tabby",
            CatVariant::Black => "black",
            CatVariant::Red => "red",
            CatVariant::Siamese => "siamese",
            CatVariant::BritishShorthair => "british_shorthair",
            CatVariant::Calico => "calico",
            CatVariant::Persian => "persian",
            CatVariant::Ragdoll => "ragdoll",
            CatVariant::White => "white",
            CatVariant::Jellie => "jellie",
            CatVariant::AllBlack => "all_black",
        }
    }

    /// Chemin relatif à `./assets`.
    pub fn texture_path(self) -> &'static str {
        match self {
            CatVariant::Tabby => "minecraft/textures/entity/cat/tabby.png",
            CatVariant::Black => "minecraft/textures/entity/cat/black.png",
            CatVariant::Red => "minecraft/textures/entity/cat/red.png",
            CatVariant::Siamese => "minecraft/textures/entity/cat/siamese.png",
            CatVariant::BritishShorthair => "minecraft/textures/entity/cat/british_shorthair.png",
            CatVariant::Calico => "minecraft/textures/entity/cat/calico.png",
            CatVariant::Persian => "minecraft/textures/entity/cat/persian.png",
            CatVariant::Ragdoll => "minecraft/textures/entity/cat/ragdoll.png",
            CatVariant::White => "minecraft/textures/entity/cat/white.png",
            CatVariant::Jellie => "minecraft/textures/entity/cat/jellie.png",
            CatVariant::AllBlack => "minecraft/textures/entity/cat/all_black.png",
        }
    }

    /// Couche Collier (`cat_collar.png`, teintée par la couleur du collier).
    pub fn collar_texture() -> &'static str {
        "minecraft/textures/entity/cat/cat_collar.png"
    }
}

/// Couleur de base d'un cheval (`HorseColor`, 7 valeurs).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum HorseColor {
    #[default]
    White,
    Creamy,
    Chestnut,
    Brown,
    Black,
    Gray,
    DarkBrown,
}

impl HorseColor {
    pub const ALL: [HorseColor; 7] = [
        HorseColor::White,
        HorseColor::Creamy,
        HorseColor::Chestnut,
        HorseColor::Brown,
        HorseColor::Black,
        HorseColor::Gray,
        HorseColor::DarkBrown,
    ];

    pub fn name(self) -> &'static str {
        match self {
            HorseColor::White => "white",
            HorseColor::Creamy => "creamy",
            HorseColor::Chestnut => "chestnut",
            HorseColor::Brown => "brown",
            HorseColor::Black => "black",
            HorseColor::Gray => "gray",
            HorseColor::DarkBrown => "darkbrown",
        }
    }

    pub fn texture_path(self) -> &'static str {
        match self {
            HorseColor::White => "minecraft/textures/entity/horse/horse_white.png",
            HorseColor::Creamy => "minecraft/textures/entity/horse/horse_creamy.png",
            HorseColor::Chestnut => "minecraft/textures/entity/horse/horse_chestnut.png",
            HorseColor::Brown => "minecraft/textures/entity/horse/horse_brown.png",
            HorseColor::Black => "minecraft/textures/entity/horse/horse_black.png",
            HorseColor::Gray => "minecraft/textures/entity/horse/horse_gray.png",
            HorseColor::DarkBrown => "minecraft/textures/entity/horse/horse_darkbrown.png",
        }
    }
}

/// Marques d'un cheval (`HorseMarking`, 4 valeurs + aucune).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum HorseMarking {
    #[default]
    None,
    White,
    WhiteField,
    WhiteDots,
    BlackDots,
}

impl HorseMarking {
    pub const ALL: [HorseMarking; 5] = [
        HorseMarking::None,
        HorseMarking::White,
        HorseMarking::WhiteField,
        HorseMarking::WhiteDots,
        HorseMarking::BlackDots,
    ];

    pub fn texture_path(self) -> Option<&'static str> {
        Some(match self {
            HorseMarking::None => return None,
            HorseMarking::White => "minecraft/textures/entity/horse/horse_markings_white.png",
            HorseMarking::WhiteField => {
                "minecraft/textures/entity/horse/horse_markings_whitefield.png"
            }
            HorseMarking::WhiteDots => {
                "minecraft/textures/entity/horse/horse_markings_whitedots.png"
            }
            HorseMarking::BlackDots => {
                "minecraft/textures/entity/horse/horse_markings_blackdots.png"
            }
        })
    }
}

/// Matériau d'armure de cheval (`HorseArmorLayer`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum HorseArmor {
    Leather,
    Iron,
    Gold,
    Diamond,
}

impl HorseArmor {
    pub const ALL: [HorseArmor; 4] = [
        HorseArmor::Leather,
        HorseArmor::Iron,
        HorseArmor::Gold,
        HorseArmor::Diamond,
    ];

    pub fn texture_path(self) -> &'static str {
        match self {
            HorseArmor::Leather => "minecraft/textures/entity/horse/armor/horse_armor_leather.png",
            HorseArmor::Iron => "minecraft/textures/entity/horse/armor/horse_armor_iron.png",
            HorseArmor::Gold => "minecraft/textures/entity/horse/armor/horse_armor_gold.png",
            HorseArmor::Diamond => "minecraft/textures/entity/horse/armor/horse_armor_diamond.png",
        }
    }

    /// Teinte de repli du matériau (si l'overlay est absent).
    pub fn fallback_color(self) -> [u8; 4] {
        match self {
            HorseArmor::Leather => [120, 80, 50, 255],
            HorseArmor::Iron => [200, 200, 200, 255],
            HorseArmor::Gold => [240, 200, 60, 255],
            HorseArmor::Diamond => [100, 220, 220, 255],
        }
    }
}

/// Les 16 couleurs de laine du mouton (`DyeColor`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum SheepColor {
    #[default]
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

impl SheepColor {
    pub const ALL: [SheepColor; 16] = [
        SheepColor::White,
        SheepColor::Orange,
        SheepColor::Magenta,
        SheepColor::LightBlue,
        SheepColor::Yellow,
        SheepColor::Lime,
        SheepColor::Pink,
        SheepColor::Gray,
        SheepColor::LightGray,
        SheepColor::Cyan,
        SheepColor::Purple,
        SheepColor::Blue,
        SheepColor::Brown,
        SheepColor::Green,
        SheepColor::Red,
        SheepColor::Black,
    ];

    /// Couleur RVB `DyeColor.getTextureDiffuseColors()` (constante 24 bits du
    /// registre 1.20.1, `DyeColor.java` l.13-28) : `[r/255, g/255, b/255]`.
    ///
    /// Sert aux couches qui teintent directement avec `DyeColor` : colliers
    /// (`CatCollarLayer`/`WolfCollarLayer`), poisson tropical
    /// (`TropicalFishRenderer`/`TropicalFishPatternLayer`), tapis de lama. La
    /// laine du mouton passe par [`Self::sheep_fur_tint`], qui applique la
    /// formule distincte de `Sheep.createSheepColor`.
    pub fn rgb(self) -> [f32; 3] {
        let hex: u32 = match self {
            SheepColor::White => 0xF9_FFFE,
            SheepColor::Orange => 0xF9_801D,
            SheepColor::Magenta => 0xC7_4EBD,
            SheepColor::LightBlue => 0x3A_B3DA,
            SheepColor::Yellow => 0xFE_D83D,
            SheepColor::Lime => 0x80_C71F,
            SheepColor::Pink => 0xF3_8BAA,
            SheepColor::Gray => 0x47_4F52,
            SheepColor::LightGray => 0x9D_9D97,
            SheepColor::Cyan => 0x16_9C9C,
            SheepColor::Purple => 0x89_32B8,
            SheepColor::Blue => 0x3C_44AA,
            SheepColor::Brown => 0x83_5432,
            SheepColor::Green => 0x5E_7C16,
            SheepColor::Red => 0xB0_2E26,
            SheepColor::Black => 0x1D_1D21,
        };
        [
            ((hex >> 16) & 0xFF) as f32 / 255.0,
            ((hex >> 8) & 0xFF) as f32 / 255.0,
            (hex & 0xFF) as f32 / 255.0,
        ]
    }

    /// `Sheep.createSheepColor(DyeColor)` (l.91-98) : le blanc vaut
    /// `0.9019608` par composante, les autres couleurs `rgb × 0.75`.
    pub fn sheep_fur_rgb(self) -> [f32; 3] {
        if self == SheepColor::White {
            [0.901_960_8, 0.901_960_8, 0.901_960_8]
        } else {
            let [r, g, b] = self.rgb();
            [r * 0.75, g * 0.75, b * 0.75]
        }
    }

    /// Teinte `DyeColor.getTextureDiffuseColors()` (`1.0` alpha) : colliers,
    /// poisson tropical, tapis de lama.
    pub fn wool_tint(self) -> Tint {
        let [r, g, b] = self.rgb();
        [r, g, b, 1.0]
    }

    /// Teinte de la toison (`Sheep.getColorArray`, utilisée par
    /// `SheepFurLayer` sur `sheep_fur.png`).
    pub fn sheep_fur_tint(self) -> Tint {
        let [r, g, b] = self.sheep_fur_rgb();
        [r, g, b, 1.0]
    }

    /// Nom Prismarine de la laine (`Sheep.ITEM_BY_DYE` / `DyeColor`).
    pub fn wool_name(self) -> &'static str {
        match self {
            SheepColor::White => "white_wool",
            SheepColor::Orange => "orange_wool",
            SheepColor::Magenta => "magenta_wool",
            SheepColor::LightBlue => "light_blue_wool",
            SheepColor::Yellow => "yellow_wool",
            SheepColor::Lime => "lime_wool",
            SheepColor::Pink => "pink_wool",
            SheepColor::Gray => "gray_wool",
            SheepColor::LightGray => "light_gray_wool",
            SheepColor::Cyan => "cyan_wool",
            SheepColor::Purple => "purple_wool",
            SheepColor::Blue => "blue_wool",
            SheepColor::Brown => "brown_wool",
            SheepColor::Green => "green_wool",
            SheepColor::Red => "red_wool",
            SheepColor::Black => "black_wool",
        }
    }

    /// Texture de base du mouton (tondue/rasée), commune aux 16 couleurs.
    pub fn texture_path(self) -> &'static str {
        "minecraft/textures/entity/sheep/sheep.png"
    }

    /// Couche de laine (`SheepFurModel`, texture dédiée).
    pub fn fur_texture() -> &'static str {
        "minecraft/textures/entity/sheep/sheep_fur.png"
    }

    /// Item de laine correspondant (`Sheep.ITEM_BY_DYE` : `white_wool`,
    /// `light_blue_wool`, …, nom sans namespace comme les ids Prismarine).
    pub fn wool_item_name(self) -> &'static str {
        match self {
            SheepColor::White => "white_wool",
            SheepColor::Orange => "orange_wool",
            SheepColor::Magenta => "magenta_wool",
            SheepColor::LightBlue => "light_blue_wool",
            SheepColor::Yellow => "yellow_wool",
            SheepColor::Lime => "lime_wool",
            SheepColor::Pink => "pink_wool",
            SheepColor::Gray => "gray_wool",
            SheepColor::LightGray => "light_gray_wool",
            SheepColor::Cyan => "cyan_wool",
            SheepColor::Purple => "purple_wool",
            SheepColor::Blue => "blue_wool",
            SheepColor::Brown => "brown_wool",
            SheepColor::Green => "green_wool",
            SheepColor::Red => "red_wool",
            SheepColor::Black => "black_wool",
        }
    }
}

/// Les 5 perroquets (`Parrot.Variant`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ParrotVariant {
    #[default]
    RedBlue,
    Blue,
    Green,
    YellowBlue,
    Gray,
}

impl ParrotVariant {
    pub const ALL: [ParrotVariant; 5] = [
        ParrotVariant::RedBlue,
        ParrotVariant::Blue,
        ParrotVariant::Green,
        ParrotVariant::YellowBlue,
        ParrotVariant::Gray,
    ];

    pub fn name(self) -> &'static str {
        match self {
            ParrotVariant::RedBlue => "red_blue",
            ParrotVariant::Blue => "blue",
            ParrotVariant::Green => "green",
            ParrotVariant::YellowBlue => "yellow_blue",
            ParrotVariant::Gray => "gray",
        }
    }

    pub fn texture_path(self) -> &'static str {
        match self {
            ParrotVariant::RedBlue => "minecraft/textures/entity/parrot/parrot_red_blue.png",
            ParrotVariant::Blue => "minecraft/textures/entity/parrot/parrot_blue.png",
            ParrotVariant::Green => "minecraft/textures/entity/parrot/parrot_green.png",
            ParrotVariant::YellowBlue => "minecraft/textures/entity/parrot/parrot_yellow_blue.png",
            ParrotVariant::Gray => "minecraft/textures/entity/parrot/parrot_grey.png",
        }
    }
}

/// Les 5 couleurs d'axolotl (`Axolotl.Variant`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum AxolotlVariant {
    #[default]
    Lucy,
    Wild,
    Gold,
    Cyan,
    Blue,
}

impl AxolotlVariant {
    pub const ALL: [AxolotlVariant; 5] = [
        AxolotlVariant::Lucy,
        AxolotlVariant::Wild,
        AxolotlVariant::Gold,
        AxolotlVariant::Cyan,
        AxolotlVariant::Blue,
    ];

    pub fn texture_path(self) -> &'static str {
        match self {
            AxolotlVariant::Lucy => "minecraft/textures/entity/axolotl/axolotl_lucy.png",
            AxolotlVariant::Wild => "minecraft/textures/entity/axolotl/axolotl_wild.png",
            AxolotlVariant::Gold => "minecraft/textures/entity/axolotl/axolotl_gold.png",
            AxolotlVariant::Cyan => "minecraft/textures/entity/axolotl/axolotl_cyan.png",
            AxolotlVariant::Blue => "minecraft/textures/entity/axolotl/axolotl_blue.png",
        }
    }
}

/// Forme du poisson tropical (`TropicalFish.Pattern` → modèle A/B).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum TropicalFishShape {
    #[default]
    Small,
    Large,
}

impl TropicalFishShape {
    pub fn base_texture(self) -> &'static str {
        match self {
            TropicalFishShape::Small => "minecraft/textures/entity/fish/tropical_a.png",
            TropicalFishShape::Large => "minecraft/textures/entity/fish/tropical_b.png",
        }
    }

    pub fn pattern_texture(self, pattern: TropicalFishPattern) -> &'static str {
        match (self, pattern) {
            (TropicalFishShape::Small, TropicalFishPattern::Kob) => {
                "minecraft/textures/entity/fish/tropical_a_pattern_1.png"
            }
            (TropicalFishShape::Small, TropicalFishPattern::Sunstreak) => {
                "minecraft/textures/entity/fish/tropical_a_pattern_2.png"
            }
            (TropicalFishShape::Small, TropicalFishPattern::Snooper) => {
                "minecraft/textures/entity/fish/tropical_a_pattern_3.png"
            }
            (TropicalFishShape::Small, TropicalFishPattern::Dasher) => {
                "minecraft/textures/entity/fish/tropical_a_pattern_4.png"
            }
            (TropicalFishShape::Small, TropicalFishPattern::Brinely) => {
                "minecraft/textures/entity/fish/tropical_a_pattern_5.png"
            }
            (TropicalFishShape::Small, TropicalFishPattern::Spotty) => {
                "minecraft/textures/entity/fish/tropical_a_pattern_6.png"
            }
            (TropicalFishShape::Large, TropicalFishPattern::Kob) => {
                "minecraft/textures/entity/fish/tropical_b_pattern_1.png"
            }
            (TropicalFishShape::Large, TropicalFishPattern::Sunstreak) => {
                "minecraft/textures/entity/fish/tropical_b_pattern_2.png"
            }
            (TropicalFishShape::Large, TropicalFishPattern::Snooper) => {
                "minecraft/textures/entity/fish/tropical_b_pattern_3.png"
            }
            (TropicalFishShape::Large, TropicalFishPattern::Dasher) => {
                "minecraft/textures/entity/fish/tropical_b_pattern_4.png"
            }
            (TropicalFishShape::Large, TropicalFishPattern::Brinely) => {
                "minecraft/textures/entity/fish/tropical_b_pattern_5.png"
            }
            (TropicalFishShape::Large, TropicalFishPattern::Spotty) => {
                "minecraft/textures/entity/fish/tropical_b_pattern_6.png"
            }
        }
    }
}

/// Les 6 motifs de poisson tropical.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum TropicalFishPattern {
    #[default]
    Kob,
    Sunstreak,
    Snooper,
    Dasher,
    Brinely,
    Spotty,
}

impl TropicalFishPattern {
    pub const ALL: [TropicalFishPattern; 6] = [
        TropicalFishPattern::Kob,
        TropicalFishPattern::Sunstreak,
        TropicalFishPattern::Snooper,
        TropicalFishPattern::Dasher,
        TropicalFishPattern::Brinely,
        TropicalFishPattern::Spotty,
    ];
}

/// Poisson tropical complet (forme + motif + deux couleurs `DyeColor`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct TropicalFishVariant {
    pub shape: TropicalFishShape,
    pub pattern: TropicalFishPattern,
    /// Couleur du corps (`DyeColor`, 0..15).
    pub base_color: SheepColor,
    /// Couleur du motif (`DyeColor`, 0..15).
    pub pattern_color: SheepColor,
}

impl TropicalFishVariant {
    /// Texture de base (`tropical_a/b.png`).
    pub fn base_texture(&self) -> &'static str {
        self.shape.base_texture()
    }

    /// Texture du motif (superposée, teintée par `pattern_color`).
    pub fn pattern_texture(&self) -> &'static str {
        self.shape.pattern_texture(self.pattern)
    }

    /// Teinte de base (`DyeColor.getTextureDiffuseColor`).
    pub fn base_tint(&self) -> Tint {
        self.base_color.wool_tint()
    }

    /// Teinte du motif.
    pub fn pattern_tint(&self) -> Tint {
        self.pattern_color.wool_tint()
    }
}

/// Variante neige du renard (`Fox.Type.SNOW`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum FoxVariant {
    #[default]
    Red,
    Snow,
}

impl FoxVariant {
    pub fn texture_path(self) -> &'static str {
        match self {
            FoxVariant::Red => "minecraft/textures/entity/fox/fox.png",
            FoxVariant::Snow => "minecraft/textures/entity/fox/snow_fox.png",
        }
    }

    /// Texture endormie (`FoxRenderer` : `fox_sleep.png`/`snow_fox_sleep.png`).
    pub fn sleep_texture_path(self) -> &'static str {
        match self {
            FoxVariant::Red => "minecraft/textures/entity/fox/fox_sleep.png",
            FoxVariant::Snow => "minecraft/textures/entity/fox/snow_fox_sleep.png",
        }
    }

    pub fn sleeping_texture_path(self) -> &'static str {
        self.sleep_texture_path()
    }
}

/// Les 8 robes de lapin (`Rabbit.Variant`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum RabbitVariant {
    #[default]
    Brown,
    White,
    Black,
    WhiteSplotched,
    Gold,
    Salt,
    Toast,
    Killer,
}

impl RabbitVariant {
    pub const ALL: [RabbitVariant; 8] = [
        RabbitVariant::Brown,
        RabbitVariant::White,
        RabbitVariant::Black,
        RabbitVariant::WhiteSplotched,
        RabbitVariant::Gold,
        RabbitVariant::Salt,
        RabbitVariant::Toast,
        RabbitVariant::Killer,
    ];

    pub fn name(self) -> &'static str {
        match self {
            RabbitVariant::Brown => "brown",
            RabbitVariant::White => "white",
            RabbitVariant::Black => "black",
            RabbitVariant::WhiteSplotched => "white_splotched",
            RabbitVariant::Gold => "gold",
            RabbitVariant::Salt => "salt",
            RabbitVariant::Toast => "toast",
            RabbitVariant::Killer => "caerbannog",
        }
    }

    pub fn texture_path(self) -> &'static str {
        match self {
            RabbitVariant::Brown => "minecraft/textures/entity/rabbit/brown.png",
            RabbitVariant::White => "minecraft/textures/entity/rabbit/white.png",
            RabbitVariant::Black => "minecraft/textures/entity/rabbit/black.png",
            RabbitVariant::WhiteSplotched => "minecraft/textures/entity/rabbit/white_splotched.png",
            RabbitVariant::Gold => "minecraft/textures/entity/rabbit/gold.png",
            RabbitVariant::Salt => "minecraft/textures/entity/rabbit/salt.png",
            RabbitVariant::Toast => "minecraft/textures/entity/rabbit/toast.png",
            RabbitVariant::Killer => "minecraft/textures/entity/rabbit/caerbannog.png",
        }
    }
}

/// Couleur de lama (4 valeurs) et décor éventuel.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum LlamaColor {
    #[default]
    Creamy,
    White,
    Brown,
    Gray,
}

impl LlamaColor {
    pub const ALL: [LlamaColor; 4] = [
        LlamaColor::Creamy,
        LlamaColor::White,
        LlamaColor::Brown,
        LlamaColor::Gray,
    ];

    pub fn texture_path(self) -> &'static str {
        match self {
            LlamaColor::Creamy => "minecraft/textures/entity/llama/creamy.png",
            LlamaColor::White => "minecraft/textures/entity/llama/white.png",
            LlamaColor::Brown => "minecraft/textures/entity/llama/brown.png",
            LlamaColor::Gray => "minecraft/textures/entity/llama/gray.png",
        }
    }
}

/// Décor de lama (`LlamaDecorLayer`) : tapis coloré ou lama marchand.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum LlamaDecor {
    #[default]
    None,
    Carpet(SheepColor),
    Trader,
}

impl LlamaDecor {
    pub fn texture_path(self) -> Option<&'static str> {
        Some(match self {
            LlamaDecor::None => return None,
            LlamaDecor::Trader => "minecraft/textures/entity/llama/decor/trader_llama.png",
            LlamaDecor::Carpet(color) => match color {
                SheepColor::White => "minecraft/textures/entity/llama/decor/white.png",
                SheepColor::Orange => "minecraft/textures/entity/llama/decor/orange.png",
                SheepColor::Magenta => "minecraft/textures/entity/llama/decor/magenta.png",
                SheepColor::LightBlue => "minecraft/textures/entity/llama/decor/light_blue.png",
                SheepColor::Yellow => "minecraft/textures/entity/llama/decor/yellow.png",
                SheepColor::Lime => "minecraft/textures/entity/llama/decor/lime.png",
                SheepColor::Pink => "minecraft/textures/entity/llama/decor/pink.png",
                SheepColor::Gray => "minecraft/textures/entity/llama/decor/gray.png",
                SheepColor::LightGray => "minecraft/textures/entity/llama/decor/light_gray.png",
                SheepColor::Cyan => "minecraft/textures/entity/llama/decor/cyan.png",
                SheepColor::Purple => "minecraft/textures/entity/llama/decor/purple.png",
                SheepColor::Blue => "minecraft/textures/entity/llama/decor/blue.png",
                SheepColor::Brown => "minecraft/textures/entity/llama/decor/brown.png",
                SheepColor::Green => "minecraft/textures/entity/llama/decor/green.png",
                SheepColor::Red => "minecraft/textures/entity/llama/decor/red.png",
                SheepColor::Black => "minecraft/textures/entity/llama/decor/black.png",
            },
        })
    }
}

/// Profession de villageois (`VillagerProfession`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum VillagerProfession {
    #[default]
    None,
    Armorer,
    Butcher,
    Cartographer,
    Cleric,
    Farmer,
    Fisherman,
    Fletcher,
    Leatherworker,
    Librarian,
    Mason,
    Nitwit,
    Shepherd,
    Toolsmith,
    Weaponsmith,
}

impl VillagerProfession {
    pub const ALL: [VillagerProfession; 15] = [
        VillagerProfession::None,
        VillagerProfession::Armorer,
        VillagerProfession::Butcher,
        VillagerProfession::Cartographer,
        VillagerProfession::Cleric,
        VillagerProfession::Farmer,
        VillagerProfession::Fisherman,
        VillagerProfession::Fletcher,
        VillagerProfession::Leatherworker,
        VillagerProfession::Librarian,
        VillagerProfession::Mason,
        VillagerProfession::Nitwit,
        VillagerProfession::Shepherd,
        VillagerProfession::Toolsmith,
        VillagerProfession::Weaponsmith,
    ];

    pub fn name(self) -> &'static str {
        match self {
            VillagerProfession::None => "none",
            VillagerProfession::Armorer => "armorer",
            VillagerProfession::Butcher => "butcher",
            VillagerProfession::Cartographer => "cartographer",
            VillagerProfession::Cleric => "cleric",
            VillagerProfession::Farmer => "farmer",
            VillagerProfession::Fisherman => "fisherman",
            VillagerProfession::Fletcher => "fletcher",
            VillagerProfession::Leatherworker => "leatherworker",
            VillagerProfession::Librarian => "librarian",
            VillagerProfession::Mason => "mason",
            VillagerProfession::Nitwit => "nitwit",
            VillagerProfession::Shepherd => "shepherd",
            VillagerProfession::Toolsmith => "toolsmith",
            VillagerProfession::Weaponsmith => "weaponsmith",
        }
    }

    /// Couche de profession (superposée au villageois de base), `None` pour
    /// `None`.
    pub fn texture_path(self) -> Option<&'static str> {
        Some(match self {
            VillagerProfession::None => return None,
            VillagerProfession::Armorer => {
                "minecraft/textures/entity/villager/profession/armorer.png"
            }
            VillagerProfession::Butcher => {
                "minecraft/textures/entity/villager/profession/butcher.png"
            }
            VillagerProfession::Cartographer => {
                "minecraft/textures/entity/villager/profession/cartographer.png"
            }
            VillagerProfession::Cleric => {
                "minecraft/textures/entity/villager/profession/cleric.png"
            }
            VillagerProfession::Farmer => {
                "minecraft/textures/entity/villager/profession/farmer.png"
            }
            VillagerProfession::Fisherman => {
                "minecraft/textures/entity/villager/profession/fisherman.png"
            }
            VillagerProfession::Fletcher => {
                "minecraft/textures/entity/villager/profession/fletcher.png"
            }
            VillagerProfession::Leatherworker => {
                "minecraft/textures/entity/villager/profession/leatherworker.png"
            }
            VillagerProfession::Librarian => {
                "minecraft/textures/entity/villager/profession/librarian.png"
            }
            VillagerProfession::Mason => "minecraft/textures/entity/villager/profession/mason.png",
            VillagerProfession::Nitwit => {
                "minecraft/textures/entity/villager/profession/nitwit.png"
            }
            VillagerProfession::Shepherd => {
                "minecraft/textures/entity/villager/profession/shepherd.png"
            }
            VillagerProfession::Toolsmith => {
                "minecraft/textures/entity/villager/profession/toolsmith.png"
            }
            VillagerProfession::Weaponsmith => {
                "minecraft/textures/entity/villager/profession/weaponsmith.png"
            }
        })
    }
}

/// Type biome du villageois (`VillagerType`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum VillagerType {
    #[default]
    Plains,
    Desert,
    Jungle,
    Savanna,
    Snow,
    Swamp,
    Taiga,
}

impl VillagerType {
    pub const ALL: [VillagerType; 7] = [
        VillagerType::Plains,
        VillagerType::Desert,
        VillagerType::Jungle,
        VillagerType::Savanna,
        VillagerType::Snow,
        VillagerType::Swamp,
        VillagerType::Taiga,
    ];

    pub fn texture_path(self) -> &'static str {
        match self {
            VillagerType::Plains => "minecraft/textures/entity/villager/type/plains.png",
            VillagerType::Desert => "minecraft/textures/entity/villager/type/desert.png",
            VillagerType::Jungle => "minecraft/textures/entity/villager/type/jungle.png",
            VillagerType::Savanna => "minecraft/textures/entity/villager/type/savanna.png",
            VillagerType::Snow => "minecraft/textures/entity/villager/type/snow.png",
            VillagerType::Swamp => "minecraft/textures/entity/villager/type/swamp.png",
            VillagerType::Taiga => "minecraft/textures/entity/villager/type/taiga.png",
        }
    }
}

/// Niveau de profession (badge de ceinture, texture `profession_level/`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum VillagerLevel {
    #[default]
    Novice,
    Apprentice,
    Journeyman,
    Expert,
    Master,
}

impl VillagerLevel {
    pub const ALL: [VillagerLevel; 5] = [
        VillagerLevel::Novice,
        VillagerLevel::Apprentice,
        VillagerLevel::Journeyman,
        VillagerLevel::Expert,
        VillagerLevel::Master,
    ];

    /// `VillagerProfession` : niveau 1 → pierre, 2 → fer, 3 → or, 4 →
    /// émeraude, 5 → diamant.
    pub fn texture_path(self) -> &'static str {
        match self {
            VillagerLevel::Novice => {
                "minecraft/textures/entity/villager/profession_level/stone.png"
            }
            VillagerLevel::Apprentice => {
                "minecraft/textures/entity/villager/profession_level/iron.png"
            }
            VillagerLevel::Journeyman => {
                "minecraft/textures/entity/villager/profession_level/gold.png"
            }
            VillagerLevel::Expert => {
                "minecraft/textures/entity/villager/profession_level/emerald.png"
            }
            VillagerLevel::Master => {
                "minecraft/textures/entity/villager/profession_level/diamond.png"
            }
        }
    }

    /// Depuis le niveau de carrière 1..=5 (`Villager.getVillagerXp`).
    pub fn from_level(level: u8) -> Self {
        match level {
            0 | 1 => VillagerLevel::Novice,
            2 => VillagerLevel::Apprentice,
            3 => VillagerLevel::Journeyman,
            4 => VillagerLevel::Expert,
            _ => VillagerLevel::Master,
        }
    }
}

/// Variante de villageois (type + profession + niveau).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct VillagerVariant {
    pub kind: VillagerType,
    pub profession: VillagerProfession,
    pub level: VillagerLevel,
}

impl VillagerVariant {
    /// Peau de base commune (`VillagerRenderer.VILLAGER_BASE_SKIN`) : les
    /// textures de type/profession/niveau sont des couches superposées.
    pub fn base_texture(&self) -> &'static str {
        "minecraft/textures/entity/villager/villager.png"
    }

    /// Overlay du biome (`VillagerType`).
    pub fn type_texture(&self) -> &'static str {
        self.kind.texture_path()
    }

    /// Overlay profession (si présente).
    pub fn profession_texture(&self) -> Option<&'static str> {
        self.profession.texture_path()
    }

    /// Overlay niveau.
    pub fn level_texture(&self) -> &'static str {
        self.level.texture_path()
    }
}

/// Variante d'une entité : `None`/défaut = texture historique
/// `ModelKind::texture_path()`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum EntityVariant {
    #[default]
    None,
    /// Chat : variante de robe + couleur de collier (`None` = non
    /// apprivoisé, `CatCollarLayer` n'est pas rendue).
    Cat {
        variant: CatVariant,
        collar: Option<SheepColor>,
    },
    /// Loup : texture apprivoisée (`wolf_tame.png`) et collier teinté.
    Wolf { collar: Option<SheepColor> },
    /// Vache champignon (`MushroomCow.MushroomType`) : rouge ou brune.
    Mooshroom(crate::entity::mob::MooshroomVariant),
    Horse {
        color: HorseColor,
        marking: HorseMarking,
        armor: Option<HorseArmor>,
    },
    Sheep {
        color: SheepColor,
        sheared: bool,
    },
    Parrot(ParrotVariant),
    Villager(VillagerVariant),
    Axolotl(AxolotlVariant),
    TropicalFish(TropicalFishVariant),
    Fox(FoxVariant),
    Rabbit(RabbitVariant),
    /// Panda : gène exprimé (`Panda.getVariant()`), choisit la texture
    /// `PandaRenderer.TEXTURES`.
    Panda(crate::entity::mob::PandaGene),
    Llama {
        color: LlamaColor,
        decor: LlamaDecor,
    },
    /// Grenouille : variante `Frog.Variant` (`temperate`/`cold`/`warm`),
    /// texture `textures/entity/frog/<nom>_frog.png`.
    Frog(crate::entity::drops::FrogVariant),
    /// Shulker : `Optional<DyeColor>` (`Shulker.getColor`), texture
    /// `textures/entity/shulker/shulker_<couleur>.png` ou `shulker.png`.
    Shulker { color: Option<SheepColor> },
    WanderingTrader,
}

/// `ShulkerRenderer.getTextureLocation(DyeColor)` : 16 textures teintées +
/// la texture par défaut `shulker.png` quand `getColor() == null`.
fn shulker_texture(color: Option<SheepColor>) -> &'static str {
    match color {
        None => "minecraft/textures/entity/shulker/shulker.png",
        Some(SheepColor::White) => "minecraft/textures/entity/shulker/shulker_white.png",
        Some(SheepColor::Orange) => "minecraft/textures/entity/shulker/shulker_orange.png",
        Some(SheepColor::Magenta) => "minecraft/textures/entity/shulker/shulker_magenta.png",
        Some(SheepColor::LightBlue) => "minecraft/textures/entity/shulker/shulker_light_blue.png",
        Some(SheepColor::Yellow) => "minecraft/textures/entity/shulker/shulker_yellow.png",
        Some(SheepColor::Lime) => "minecraft/textures/entity/shulker/shulker_lime.png",
        Some(SheepColor::Pink) => "minecraft/textures/entity/shulker/shulker_pink.png",
        Some(SheepColor::Gray) => "minecraft/textures/entity/shulker/shulker_gray.png",
        Some(SheepColor::LightGray) => "minecraft/textures/entity/shulker/shulker_light_gray.png",
        Some(SheepColor::Cyan) => "minecraft/textures/entity/shulker/shulker_cyan.png",
        Some(SheepColor::Purple) => "minecraft/textures/entity/shulker/shulker_purple.png",
        Some(SheepColor::Blue) => "minecraft/textures/entity/shulker/shulker_blue.png",
        Some(SheepColor::Brown) => "minecraft/textures/entity/shulker/shulker_brown.png",
        Some(SheepColor::Green) => "minecraft/textures/entity/shulker/shulker_green.png",
        Some(SheepColor::Red) => "minecraft/textures/entity/shulker/shulker_red.png",
        Some(SheepColor::Black) => "minecraft/textures/entity/shulker/shulker_black.png",
    }
}

impl EntityVariant {
    /// Texture principale (celle que remplace `ModelKind::texture_path()`).
    pub fn texture_path(&self) -> Option<&'static str> {
        Some(match self {
            EntityVariant::None => return None,
            EntityVariant::Cat { variant, .. } => variant.texture_path(),
            EntityVariant::Wolf { collar } => {
                if collar.is_some() {
                    "minecraft/textures/entity/wolf/wolf_tame.png"
                } else {
                    "minecraft/textures/entity/wolf/wolf.png"
                }
            }
            EntityVariant::Mooshroom(kind) => match kind {
                crate::entity::mob::MooshroomVariant::Brown => {
                    "minecraft/textures/entity/cow/brown_mooshroom.png"
                }
                crate::entity::mob::MooshroomVariant::Red => {
                    "minecraft/textures/entity/cow/red_mooshroom.png"
                }
            },
            EntityVariant::Horse { color, .. } => color.texture_path(),
            EntityVariant::Sheep { color, .. } => color.texture_path(),
            EntityVariant::Parrot(v) => v.texture_path(),
            EntityVariant::Villager(v) => v.base_texture(),
            EntityVariant::Axolotl(v) => v.texture_path(),
            EntityVariant::TropicalFish(v) => v.base_texture(),
            EntityVariant::Fox(v) => v.texture_path(),
            EntityVariant::Rabbit(v) => v.texture_path(),
            EntityVariant::Panda(gene) => gene.texture_path(),
            EntityVariant::Llama { color, .. } => color.texture_path(),
            EntityVariant::Frog(v) => match v {
                crate::entity::drops::FrogVariant::Temperate => {
                    "minecraft/textures/entity/frog/temperate_frog.png"
                }
                crate::entity::drops::FrogVariant::Cold => {
                    "minecraft/textures/entity/frog/cold_frog.png"
                }
                crate::entity::drops::FrogVariant::Warm => {
                    "minecraft/textures/entity/frog/warm_frog.png"
                }
            },
            EntityVariant::Shulker { color } => shulker_texture(*color),
            EntityVariant::WanderingTrader => "minecraft/textures/entity/wandering_trader.png",
        })
    }

    /// Couche de texture superposée (marques, laine, profession, motif…).
    pub fn overlay_path(&self) -> Option<&'static str> {
        match self {
            EntityVariant::None => None,
            EntityVariant::Cat { collar: None, .. } => None,
            EntityVariant::Cat { collar: Some(_), .. } => Some(CatVariant::collar_texture()),
            EntityVariant::Wolf { collar: None } => None,
            EntityVariant::Wolf { collar: Some(_) } => {
                Some("minecraft/textures/entity/wolf/wolf_collar.png")
            }
            EntityVariant::Horse { marking, armor, .. } => marking
                .texture_path()
                .or_else(|| armor.map(HorseArmor::texture_path)),
            EntityVariant::Sheep { sheared, .. } => {
                if *sheared {
                    None
                } else {
                    Some(SheepColor::fur_texture())
                }
            }
            EntityVariant::Villager(v) => v.profession_texture(),
            EntityVariant::TropicalFish(v) => Some(v.pattern_texture()),
            EntityVariant::Llama { decor, .. } => decor.texture_path(),
            _ => None,
        }
    }

    /// Teinte de la couche principale (laine/motif de poisson).
    pub fn tint(&self) -> Tint {
        match self {
            // Vanilla ne teinte que `sheep_fur.png` (`SheepFurLayer`) ; la
            // peau (`sheep.png`) reste blanche.
            EntityVariant::TropicalFish(v) => v.base_tint(),
            _ => NO_TINT,
        }
    }

    /// Teinte de l'overlay (laine, motif, collier…).
    pub fn overlay_tint(&self) -> Tint {
        match self {
            EntityVariant::Sheep { color, sheared } => {
                if *sheared {
                    NO_TINT
                } else {
                    color.sheep_fur_tint()
                }
            }
            EntityVariant::TropicalFish(v) => v.pattern_tint(),
            _ => NO_TINT,
        }
    }

    /// Toutes les couches superposées, dans l'ordre Vanilla (un cheval peut
    /// avoir marques **et** armure ; un villageois profession **et** niveau).
    pub fn overlay_entries(&self) -> Vec<(&'static str, Tint)> {
        let mut out = Vec::new();
        match self {
            EntityVariant::None => {}
            // `CatCollarLayer` : uniquement un chat apprivoisé, teinté par
            // `getCollarColor()`.
            EntityVariant::Cat { collar: None, .. } => {}
            EntityVariant::Cat {
                collar: Some(color),
                ..
            } => out.push((CatVariant::collar_texture(), color.wool_tint())),
            // `WolfCollarLayer` : uniquement un loup apprivoisé, teinté.
            EntityVariant::Wolf { collar: None } => {}
            EntityVariant::Wolf {
                collar: Some(color),
            } => out.push((
                "minecraft/textures/entity/wolf/wolf_collar.png",
                color.wool_tint(),
            )),
            EntityVariant::Horse { marking, armor, .. } => {
                if let Some(path) = marking.texture_path() {
                    out.push((path, NO_TINT));
                }
                if let Some(armor) = armor {
                    out.push((armor.texture_path(), NO_TINT));
                }
            }
            EntityVariant::Sheep { sheared, .. } => {
                if !*sheared {
                    out.push((SheepColor::fur_texture(), self.overlay_tint()));
                }
            }
            EntityVariant::Villager(v) => {
                // `VillagerProfessionLayer` : type, puis profession, puis badge.
                out.push((v.type_texture(), NO_TINT));
                if let Some(path) = v.profession_texture() {
                    out.push((path, NO_TINT));
                }
                // Vanilla (`VillagerProfessionLayer`) : le badge de niveau
                // n'est rendu que si une profession est présente et qu'elle
                // n'est pas nitwit.
                if v.profession != VillagerProfession::None
                    && v.profession != VillagerProfession::Nitwit
                {
                    out.push((v.level_texture(), NO_TINT));
                }
            }
            EntityVariant::TropicalFish(v) => {
                out.push((v.pattern_texture(), v.pattern_tint()));
            }
            EntityVariant::Llama { decor, .. } => {
                if let Some(path) = decor.texture_path() {
                    out.push((path, NO_TINT));
                }
            }
            _ => {}
        }
        out
    }

    /// Chemins de toutes les couches (principale puis overlays), pour l'app.
    pub fn layers(&self) -> Vec<&'static str> {
        let mut out = Vec::with_capacity(3);
        if let Some(path) = self.texture_path() {
            out.push(path);
        }
        out.extend(self.overlay_entries().into_iter().map(|(path, _)| path));
        out
    }

    /// Vérifie que la variante correspond bien à la famille.
    pub fn matches_kind(&self, kind: ModelKind) -> bool {
        match self {
            EntityVariant::None => true,
            EntityVariant::Cat { .. } => kind == ModelKind::Cat,
            EntityVariant::Wolf { .. } => kind == ModelKind::Wolf,
            EntityVariant::Mooshroom(_) => kind == ModelKind::Mooshroom,
            EntityVariant::Horse { .. } => matches!(
                kind,
                ModelKind::Horse | ModelKind::SkeletonHorse | ModelKind::ZombieHorse
            ),
            EntityVariant::Sheep { .. } => kind == ModelKind::Sheep,
            EntityVariant::Parrot(_) => kind == ModelKind::Parrot,
            EntityVariant::Villager(_) => kind == ModelKind::Villager,
            EntityVariant::Axolotl(_) => kind == ModelKind::Axolotl,
            EntityVariant::TropicalFish(_) => kind == ModelKind::TropicalFish,
            EntityVariant::Fox(_) => kind == ModelKind::Fox,
            EntityVariant::Rabbit(_) => kind == ModelKind::Rabbit,
            EntityVariant::Panda(_) => kind == ModelKind::Panda,
            EntityVariant::Llama { .. } => kind == ModelKind::Llama,
            EntityVariant::Frog(_) => kind == ModelKind::Frog,
            EntityVariant::Shulker { .. } => kind == ModelKind::Shulker,
            EntityVariant::WanderingTrader => kind == ModelKind::WanderingTrader,
        }
    }
}

/// Données visuelles optionnelles d'une entité (tout a un `Default`) :
/// variantes, équipement et état d'animation. L'app pourra remplir ce struct
/// sans changer l'interface de [`super::EntityRenderData`].
#[derive(Clone, Debug, Default, PartialEq)]
pub struct EntityVisualData {
    pub variant: EntityVariant,
    pub equipment: super::equipment::EntityEquipment,
    pub animation: super::animation::EntityAnimationState,
    /// Lumière packée (`sky << 4 | blocklight`) à la position de l'entité,
    /// échantillonnée par l'app (`World::get_light_world`). `None` = plein ciel.
    pub light: Option<u8>,
    /// Transformation **monde** finale appliquée aux sommets de toutes les
    /// couches après `world_transform` (et la bascule de mort) : sert aux
    /// entités affichées par un block entity (`SpawnerRenderer` :
    /// `T(bloc) · T(0.5,0,0.5) · T(0,0.4,0) · Ry(yaw) · T(0,-0.2,0) ·
    /// Rx(-30°) · S(f)`). `None` = aucune transformation supplémentaire.
    pub render_transform: Option<cgmath::Matrix4<f32>>,
    /// `LivingEntityRenderer.isEntityUpsideDown` : nom personnalisé
    /// (formatage `§` retiré) égal à `Dinnerbone` ou `Grumm`.
    pub upside_down: bool,
    /// `getBbHeight()` de l'entité pour `setupRotations` tête en bas
    /// (`translate(0, bbHeight + 0.1, 0) · rotateZ(180°)`).
    pub upside_down_height: f32,
    /// Teinte de toison dynamique (`SheepFurLayer`, mouton `jeb_`) : remplace
    /// la teinte statique de `sheep_fur.png` quand `Some`.
    pub sheep_fur_tint: Option<Tint>,
    /// Golem de neige : citrouille retirée aux cisailles
    /// (`SnowGolem.setPumpkin(false)` / `Mob.variants.snow_golem_pumpkin`).
    /// `false` = citrouille présente, couche `SnowGolemHeadLayer` rendue.
    pub snow_golem_pumpkin_removed: bool,
    /// `Entity.isCurrentlyGlowing()` (`LivingEntity` : effet `Glowing` ou
    /// `hasGlowingTag`) et couleur `Entity.getTeamColor()` (blanc par défaut,
    /// couleur de l'équipe scoreboard sinon). `Some(rgb)` déclenche la passe
    /// silhouette lumineuse à travers les murs (`OutlineBufferSource`).
    pub glowing: Option<[f32; 3]>,
    /// `EntityRenderer.getRenderOffset` en espace monde (blocs) : ajouté aux
    /// sommets finaux de toutes les couches avant `render_transform`. Utilisé
    /// par l'Enderman « creepy » (`EndermanRenderer.getRenderOffset` :
    /// `(nextGaussian()×0,02, 0, nextGaussian()×0,02)`). `[0; 3]` par défaut.
    pub render_offset: [f32; 3],
    /// Ender Dragon : échantillons d'animation du runtime `EnderDragon`
    /// (`None` = repli sur une animation neutre et la transformée générique).
    pub dragon: Option<Box<super::animation::DragonRenderState>>,
}

impl EntityVisualData {
    /// Texture principale résolue (variante ou chemin par défaut de la famille).
    pub fn texture_path(&self, kind: ModelKind) -> &'static str {
        if self.variant.matches_kind(kind) {
            if let Some(path) = self.variant.texture_path() {
                return path;
            }
        }
        kind.texture_path()
    }

    /// Première couche superposée éventuelle (texture + teinte).
    pub fn overlay(&self, kind: ModelKind) -> Option<(&'static str, Tint)> {
        self.overlays(kind).into_iter().next()
    }

    /// Toutes les couches superposées de la variante (profession + niveau,
    /// marques + armure…).
    pub fn overlays(&self, kind: ModelKind) -> Vec<(&'static str, Tint)> {
        if self.variant.matches_kind(kind) {
            self.variant.overlay_entries()
        } else {
            Vec::new()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    /// Les 11 chats, 5 perroquets, 5 axolotls, 8 lapins, 7 chevaux et 16
    /// moutons couvrent le registre Vanilla et leurs PNG existent.
    #[test]
    fn variantes_vanilla_completes() {
        assert_eq!(CatVariant::ALL.len(), 11);
        assert_eq!(ParrotVariant::ALL.len(), 5);
        assert_eq!(AxolotlVariant::ALL.len(), 5);
        assert_eq!(RabbitVariant::ALL.len(), 8);
        assert_eq!(HorseColor::ALL.len(), 7);
        assert_eq!(HorseMarking::ALL.len(), 5);
        assert_eq!(HorseArmor::ALL.len(), 4);
        assert_eq!(SheepColor::ALL.len(), 16);
        assert_eq!(VillagerProfession::ALL.len(), 15);
        assert_eq!(VillagerLevel::ALL.len(), 5);
        assert_eq!(LlamaColor::ALL.len(), 4);
        assert_eq!(TropicalFishPattern::ALL.len(), 6);
        let mut checked = 0usize;
        for path in CatVariant::ALL
            .iter()
            .map(|v| v.texture_path())
            .chain(ParrotVariant::ALL.iter().map(|v| v.texture_path()))
            .chain(AxolotlVariant::ALL.iter().map(|v| v.texture_path()))
            .chain(RabbitVariant::ALL.iter().map(|v| v.texture_path()))
            .chain(HorseColor::ALL.iter().map(|v| v.texture_path()))
            .chain(HorseMarking::ALL.iter().filter_map(|v| v.texture_path()))
            .chain(HorseArmor::ALL.iter().map(|v| v.texture_path()))
            .chain(
                VillagerProfession::ALL
                    .iter()
                    .filter_map(|v| v.texture_path()),
            )
            .chain(VillagerLevel::ALL.iter().map(|v| v.texture_path()))
            .chain(VillagerType::ALL.iter().map(|v| v.texture_path()))
            .chain(LlamaColor::ALL.iter().map(|v| v.texture_path()))
            .chain(TropicalFishPattern::ALL.iter().flat_map(|p| {
                [
                    TropicalFishShape::Small.pattern_texture(*p),
                    TropicalFishShape::Large.pattern_texture(*p),
                ]
            }))
        {
            let p = Path::new("./assets").join(path);
            assert!(
                p.is_file(),
                "texture de variante manquante : {}",
                p.display()
            );
            checked += 1;
        }
        // 10 chats, 5 perroquets, 5 axolotls, 8 lapins, 7 chevaux, 4 marques,
        // 4 armures, 14 professions, 5 niveaux, 7 types, 4 lamas, 12 motifs.
        assert!(checked >= 10 + 5 + 5 + 8 + 7 + 4 + 4 + 14 + 5 + 7 + 4 + 12);
    }

    /// Chaque variante résout une texture principale, et une couche overlay
    /// seulement quand Vanilla en a une.
    #[test]
    fn selection_de_texture_et_overlays() {
        // Chat non apprivoisé : aucune couche de collier.
        let stray = EntityVariant::Cat {
            variant: CatVariant::Jellie,
            collar: None,
        };
        assert_eq!(
            stray.texture_path(),
            Some("minecraft/textures/entity/cat/jellie.png")
        );
        assert_eq!(stray.overlay_path(), None);
        // Chat apprivoisé : collier teinté.
        let cat = EntityVariant::Cat {
            variant: CatVariant::Jellie,
            collar: Some(SheepColor::Lime),
        };
        assert_eq!(
            cat.overlay_path(),
            Some("minecraft/textures/entity/cat/cat_collar.png")
        );
        assert_eq!(
            cat.overlay_entries(),
            vec![(CatVariant::collar_texture(), SheepColor::Lime.wool_tint())]
        );

        // Loup : collier seulement s'il est présent (apprivoisé).
        let wild = EntityVariant::Wolf { collar: None };
        assert_eq!(
            wild.texture_path(),
            Some("minecraft/textures/entity/wolf/wolf.png")
        );
        assert_eq!(wild.overlay_path(), None);
        let tamed = EntityVariant::Wolf {
            collar: Some(SheepColor::Cyan),
        };
        assert_eq!(
            tamed.texture_path(),
            Some("minecraft/textures/entity/wolf/wolf_tame.png")
        );
        assert_eq!(
            tamed.overlay_entries(),
            vec![(
                "minecraft/textures/entity/wolf/wolf_collar.png",
                SheepColor::Cyan.wool_tint()
            )]
        );

        let brown = EntityVariant::Mooshroom(
            crate::entity::mob::MooshroomVariant::Brown,
        );
        assert_eq!(
            brown.texture_path(),
            Some("minecraft/textures/entity/cow/brown_mooshroom.png")
        );
        assert_eq!(
            EntityVariant::Mooshroom(crate::entity::mob::MooshroomVariant::Red)
                .texture_path(),
            Some("minecraft/textures/entity/cow/red_mooshroom.png")
        );

        let sheep = EntityVariant::Sheep {
            color: SheepColor::Red,
            sheared: false,
        };
        assert_eq!(
            sheep.texture_path(),
            Some("minecraft/textures/entity/sheep/sheep.png")
        );
        assert_eq!(
            sheep.overlay_path(),
            Some("minecraft/textures/entity/sheep/sheep_fur.png")
        );
        assert_eq!(sheep.tint(), NO_TINT, "la peau n'est pas teintée");
        assert_eq!(sheep.overlay_tint()[0], SheepColor::Red.sheep_fur_rgb()[0]);
        assert_eq!(
            EntityVariant::Sheep {
                color: SheepColor::Red,
                sheared: true,
            }
            .overlay_path(),
            None
        );

        let horse = EntityVariant::Horse {
            color: HorseColor::Black,
            marking: HorseMarking::WhiteDots,
            armor: Some(HorseArmor::Diamond),
        };
        assert_eq!(
            horse.texture_path(),
            Some("minecraft/textures/entity/horse/horse_black.png")
        );
        // Les marques passent avant l'armure, mais les deux couches existent.
        assert_eq!(
            horse.overlay_path(),
            Some("minecraft/textures/entity/horse/horse_markings_whitedots.png")
        );
        assert_eq!(horse.overlay_entries().len(), 2);
        let armored = EntityVariant::Horse {
            color: HorseColor::White,
            marking: HorseMarking::None,
            armor: Some(HorseArmor::Gold),
        };
        assert_eq!(
            armored.overlay_path(),
            Some("minecraft/textures/entity/horse/armor/horse_armor_gold.png")
        );

        let villager = EntityVariant::Villager(VillagerVariant {
            kind: VillagerType::Desert,
            profession: VillagerProfession::Librarian,
            level: VillagerLevel::Master,
        });
        // Peau commune puis 3 couches (`VillagerProfessionLayer`) : type,
        // profession, niveau.
        assert_eq!(
            villager.texture_path(),
            Some("minecraft/textures/entity/villager/villager.png")
        );
        assert_eq!(
            villager.overlay_path(),
            Some("minecraft/textures/entity/villager/profession/librarian.png")
        );
        assert_eq!(
            villager.layers(),
            vec![
                "minecraft/textures/entity/villager/villager.png",
                "minecraft/textures/entity/villager/type/desert.png",
                "minecraft/textures/entity/villager/profession/librarian.png",
                "minecraft/textures/entity/villager/profession_level/diamond.png",
            ]
        );
        assert!(villager.matches_kind(ModelKind::Villager));
        assert!(!villager.matches_kind(ModelKind::Cat));

        // Nitwit : profession rendue, badge de niveau absent (Java).
        let nitwit = EntityVariant::Villager(VillagerVariant {
            kind: VillagerType::Plains,
            profession: VillagerProfession::Nitwit,
            level: VillagerLevel::Master,
        });
        assert_eq!(
            nitwit.overlay_entries(),
            vec![
                ("minecraft/textures/entity/villager/type/plains.png", NO_TINT),
                (
                    "minecraft/textures/entity/villager/profession/nitwit.png",
                    NO_TINT
                ),
            ]
        );
        // Sans profession : ni profession ni badge, seulement le type de base.
        let none = EntityVariant::Villager(VillagerVariant {
            kind: VillagerType::Plains,
            profession: VillagerProfession::None,
            level: VillagerLevel::Master,
        });
        assert_eq!(
            none.overlay_entries(),
            vec![("minecraft/textures/entity/villager/type/plains.png", NO_TINT)]
        );

        let fish = EntityVariant::TropicalFish(TropicalFishVariant {
            shape: TropicalFishShape::Large,
            pattern: TropicalFishPattern::Spotty,
            base_color: SheepColor::Blue,
            pattern_color: SheepColor::Yellow,
        });
        assert_eq!(
            fish.texture_path(),
            Some("minecraft/textures/entity/fish/tropical_b.png")
        );
        assert_eq!(
            fish.overlay_path(),
            Some("minecraft/textures/entity/fish/tropical_b_pattern_6.png")
        );
        assert_eq!(fish.tint(), SheepColor::Blue.wool_tint());
        assert_eq!(fish.overlay_tint(), SheepColor::Yellow.wool_tint());

        // `EntityVisualData::texture_path` retombe sur la famille si la
        // variante ne correspond pas.
        let visuals = EntityVisualData {
            variant: cat,
            ..EntityVisualData::default()
        };
        assert_eq!(
            visuals.texture_path(ModelKind::Cat),
            "minecraft/textures/entity/cat/jellie.png"
        );
        assert_eq!(
            visuals.texture_path(ModelKind::Pig),
            ModelKind::Pig.texture_path()
        );
    }
    /// Shulker : 17 textures (`shulker.png` + 16 couleurs) résolues par
    /// variante et associées à `ModelKind::Shulker`.
    #[test]
    fn variantes_shulker_textures() {
        let plain = EntityVariant::Shulker { color: None };
        assert_eq!(plain.texture_path(), Some("minecraft/textures/entity/shulker/shulker.png"));
        assert!(plain.matches_kind(ModelKind::Shulker));
        assert!(!plain.matches_kind(ModelKind::Zombie));
        for color in SheepColor::ALL {
            let v = EntityVariant::Shulker { color: Some(color) };
            let path = v.texture_path().unwrap();
            assert!(path.starts_with("minecraft/textures/entity/shulker/shulker_"));
            assert!(path.ends_with(".png"));
            let exe_dir = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("assets");
            assert!(exe_dir.join(path).exists(), "texture absente : {path}");
        }
    }
    /// `DyeColor.getTextureDiffuseColors` exact et `Sheep.createSheepColor`
    /// (`blanc = 0.9019608`, autres × 0.75).
    #[test]
    fn couleurs_dye_exactes_et_toison_mouton() {
        let close = |a: f32, b: f32| (a - b).abs() < 1e-6;
        assert!(close(SheepColor::White.rgb()[0], 249.0 / 255.0));
        assert!(close(SheepColor::White.rgb()[1], 255.0 / 255.0));
        assert!(close(SheepColor::White.rgb()[2], 254.0 / 255.0));
        assert!(close(SheepColor::Red.rgb()[0], 176.0 / 255.0));
        assert!(close(SheepColor::Red.rgb()[1], 46.0 / 255.0));
        assert!(close(SheepColor::Red.rgb()[2], 38.0 / 255.0));
        assert!(close(SheepColor::Black.rgb()[0], 29.0 / 255.0));
        // Toison : blanc spécial, autres = diffuse × 0,75.
        for c in SheepColor::ALL {
            if c == SheepColor::White {
                assert!(close(c.sheep_fur_rgb()[0], 0.901_960_8));
            } else {
                let rgb = c.rgb();
                let fur = c.sheep_fur_rgb();
                for i in 0..3 {
                    assert!(close(fur[i], rgb[i] * 0.75), "{c:?}");
                }
            }
        }
    }
}

