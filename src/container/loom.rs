// container/loom.rs - Logique pure du métier à tisser.
//
// Portage fidèle de `LoomMenu` (Minecraft Java 1.20.1) :
//   · bannière (0), teinture (1), motif (2) et résultat (3) ;
//   · liste des motifs sélectionnables : tag `banner_pattern/no_item_required`
//     quand aucun motif n'est fourni, sinon le tag du motif porté par l'item
//     (`creeper`, `skull`, `flower`, `mojang`, `globe`, `piglin`) ;
//   · index sélectionné (`DataSlot selectedBannerPatternIndex`, `-1` = aucun) ;
//   · limite Vanilla de 6 motifs sur une bannière ;
//   · consommation d'une bannière + une teinture à la prise (le motif n'est
//     pas consommé) ;
//   · défilement de la grille 4×4 (`LoomScreen`).
//
// Les motifs vivent dans l'`ItemMeta` de la bannière (`BlockEntityTag.Patterns`,
// format Java exact) : la bannière d'entrée apporte ses couches et le résultat
// les porte à son tour, si bien qu'ils survivent à la fermeture du menu et à la
// pose du bloc. `BannerLayer` n'est plus qu'une vue résolue pour l'aperçu.

use crate::inventory::ItemStack;
use crate::minecraft_data::{BannerPatternInstance, ItemMeta};

/// Indices Vanilla (`LoomMenu` : `bannerSlot`, `dyeSlot`, `patternSlot`,
/// `resultSlot`).
pub const BANNER_SLOT: usize = 0;
pub const DYE_SLOT: usize = 1;
pub const PATTERN_SLOT: usize = 2;
pub const RESULT_SLOT: usize = 3;

/// Colonnes/lignes de la liste (`LoomScreen.PATTERN_COLUMNS`/`_ROWS`).
pub const PATTERN_COLUMNS: usize = 4;
pub const PATTERN_ROWS: usize = 4;
/// Nombre maximal de motifs sur une bannière (`LoomMenu.slotsChanged` : 6).
pub const MAX_PATTERNS: usize = 6;

/// Couche de motif d'une bannière (`Pattern` + `Color` du NBT 1.20.1).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BannerLayer {
    /// Nom de hachage Vanilla (`b`, `bo`, `cre`…).
    pub pattern: &'static str,
    /// Id `DyeColor` (0 = blanc … 15 = noir).
    pub color: u8,
}

/// Définition d'un motif : hashname, texture et item qui l'apporte.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PatternDef {
    pub hash: &'static str,
    /// Item `*_banner_pattern` qui débloque le motif (`None` = sans item).
    pub item: Option<&'static str>,
    /// Texture `entity/banner/<motif>.png`.
    pub texture: &'static str,
}

/// Les 41 motifs Vanilla, dans l'ordre de `BannerPatterns.bootstrap`.
pub const PATTERNS: [PatternDef; 41] = [
    PatternDef {
        hash: "b",
        item: None,
        texture: "minecraft_textures_entity_banner_base",
    },
    PatternDef {
        hash: "bl",
        item: None,
        texture: "minecraft_textures_entity_banner_square_bottom_left",
    },
    PatternDef {
        hash: "br",
        item: None,
        texture: "minecraft_textures_entity_banner_square_bottom_right",
    },
    PatternDef {
        hash: "tl",
        item: None,
        texture: "minecraft_textures_entity_banner_square_top_left",
    },
    PatternDef {
        hash: "tr",
        item: None,
        texture: "minecraft_textures_entity_banner_square_top_right",
    },
    PatternDef {
        hash: "bs",
        item: None,
        texture: "minecraft_textures_entity_banner_stripe_bottom",
    },
    PatternDef {
        hash: "ts",
        item: None,
        texture: "minecraft_textures_entity_banner_stripe_top",
    },
    PatternDef {
        hash: "ls",
        item: None,
        texture: "minecraft_textures_entity_banner_stripe_left",
    },
    PatternDef {
        hash: "rs",
        item: None,
        texture: "minecraft_textures_entity_banner_stripe_right",
    },
    PatternDef {
        hash: "cs",
        item: None,
        texture: "minecraft_textures_entity_banner_stripe_center",
    },
    PatternDef {
        hash: "ms",
        item: None,
        texture: "minecraft_textures_entity_banner_stripe_middle",
    },
    PatternDef {
        hash: "drs",
        item: None,
        texture: "minecraft_textures_entity_banner_stripe_downright",
    },
    PatternDef {
        hash: "dls",
        item: None,
        texture: "minecraft_textures_entity_banner_stripe_downleft",
    },
    PatternDef {
        hash: "ss",
        item: None,
        texture: "minecraft_textures_entity_banner_small_stripes",
    },
    PatternDef {
        hash: "cr",
        item: None,
        texture: "minecraft_textures_entity_banner_cross",
    },
    PatternDef {
        hash: "sc",
        item: None,
        texture: "minecraft_textures_entity_banner_straight_cross",
    },
    PatternDef {
        hash: "bt",
        item: None,
        texture: "minecraft_textures_entity_banner_triangle_bottom",
    },
    PatternDef {
        hash: "tt",
        item: None,
        texture: "minecraft_textures_entity_banner_triangle_top",
    },
    PatternDef {
        hash: "bts",
        item: None,
        texture: "minecraft_textures_entity_banner_triangles_bottom",
    },
    PatternDef {
        hash: "tts",
        item: None,
        texture: "minecraft_textures_entity_banner_triangles_top",
    },
    PatternDef {
        hash: "ld",
        item: None,
        texture: "minecraft_textures_entity_banner_diagonal_left",
    },
    PatternDef {
        hash: "rd",
        item: None,
        texture: "minecraft_textures_entity_banner_diagonal_up_right",
    },
    PatternDef {
        hash: "lud",
        item: None,
        texture: "minecraft_textures_entity_banner_diagonal_up_left",
    },
    PatternDef {
        hash: "rud",
        item: None,
        texture: "minecraft_textures_entity_banner_diagonal_right",
    },
    PatternDef {
        hash: "mc",
        item: None,
        texture: "minecraft_textures_entity_banner_circle",
    },
    PatternDef {
        hash: "mr",
        item: None,
        texture: "minecraft_textures_entity_banner_rhombus",
    },
    PatternDef {
        hash: "vh",
        item: None,
        texture: "minecraft_textures_entity_banner_half_vertical",
    },
    PatternDef {
        hash: "hh",
        item: None,
        texture: "minecraft_textures_entity_banner_half_horizontal",
    },
    PatternDef {
        hash: "vhr",
        item: None,
        texture: "minecraft_textures_entity_banner_half_vertical_right",
    },
    PatternDef {
        hash: "hhb",
        item: None,
        texture: "minecraft_textures_entity_banner_half_horizontal_bottom",
    },
    PatternDef {
        hash: "bo",
        item: None,
        texture: "minecraft_textures_entity_banner_border",
    },
    PatternDef {
        hash: "cbo",
        item: None,
        texture: "minecraft_textures_entity_banner_curly_border",
    },
    PatternDef {
        hash: "gra",
        item: None,
        texture: "minecraft_textures_entity_banner_gradient",
    },
    PatternDef {
        hash: "gru",
        item: None,
        texture: "minecraft_textures_entity_banner_gradient_up",
    },
    PatternDef {
        hash: "bri",
        item: None,
        texture: "minecraft_textures_entity_banner_bricks",
    },
    PatternDef {
        hash: "glb",
        item: Some("globe_banner_pattern"),
        texture: "minecraft_textures_entity_banner_globe",
    },
    PatternDef {
        hash: "cre",
        item: Some("creeper_banner_pattern"),
        texture: "minecraft_textures_entity_banner_creeper",
    },
    PatternDef {
        hash: "sku",
        item: Some("skull_banner_pattern"),
        texture: "minecraft_textures_entity_banner_skull",
    },
    PatternDef {
        hash: "flo",
        item: Some("flower_banner_pattern"),
        texture: "minecraft_textures_entity_banner_flower",
    },
    PatternDef {
        hash: "moj",
        item: Some("mojang_banner_pattern"),
        texture: "minecraft_textures_entity_banner_mojang",
    },
    PatternDef {
        hash: "pig",
        item: Some("piglin_banner_pattern"),
        texture: "minecraft_textures_entity_banner_piglin",
    },
];

/// `BannerPatternTags.NO_ITEM_REQUIRED` (ordre du tag Vanilla).
pub const NO_ITEM_REQUIRED: [&str; 35] = [
    "b", "bl", "br", "tl", "tr", "bs", "ts", "ls", "rs", "cs", "ms", "drs", "dls", "ss", "cr",
    "sc", "bt", "tt", "bts", "tts", "ld", "rd", "lud", "rud", "mc", "mr", "vh", "hh", "vhr", "hhb",
    "bo", "cbo", "gra", "gru", "bri",
];

/// Motif par hashname.
pub fn pattern_def(hash: &str) -> Option<&'static PatternDef> {
    PATTERNS.iter().find(|p| p.hash == hash)
}

/// Identifiant de registre d'un motif (`base`, `creeper`…), utilisé par les
/// clés de traduction `block.minecraft.banner.<nom>.<couleur>`.
pub fn pattern_registry_name(hash: &str) -> Option<&'static str> {
    pattern_def(hash)?
        .texture
        .strip_prefix("minecraft_textures_entity_banner_")
}

/// Clé d'atlas de la texture d'un motif sur un **bouclier**
/// (`Sheets.getShieldMaterial` : `entity/shield/<motif>.png`).
///
/// L'atlas plat préfixe ce dossier en `minecraft_textures_entity_shield_pattern_`
/// pour ne pas entrer en collision avec `entity/shield_base.png`
/// (`minecraft_textures_entity_shield_base`).
pub fn shield_texture(hash: &str) -> Option<String> {
    let texture = pattern_def(hash)?.texture;
    let name = texture.strip_prefix("minecraft_textures_entity_banner_")?;
    Some(format!("minecraft_textures_entity_shield_pattern_{name}"))
}

/// Le motif apporté par un item `*_banner_pattern`.
pub fn pattern_for_item(name: &str) -> Option<&'static str> {
    PATTERNS
        .iter()
        .find(|p| p.item == Some(name))
        .map(|p| p.hash)
}

/// Noms des `DyeColor` dans l'ordre de `getId()` (0 = blanc … 15 = noir).
pub const DYE_COLORS: [&str; 16] = [
    "white",
    "orange",
    "magenta",
    "light_blue",
    "yellow",
    "lime",
    "pink",
    "gray",
    "light_gray",
    "cyan",
    "purple",
    "blue",
    "brown",
    "green",
    "red",
    "black",
];

/// Nom Vanilla d'une couleur (`DyeColor.getName`), `white` hors bornes.
pub fn dye_name(color: u8) -> &'static str {
    DYE_COLORS.get(color as usize).copied().unwrap_or("white")
}

/// Couleur de base d'une bannière depuis son nom de bloc/item
/// (`red_banner`, `black_wall_banner` → id `DyeColor`).
pub fn banner_color(name: &str) -> Option<u8> {
    let base = name
        .strip_suffix("_wall_banner")
        .or_else(|| name.strip_suffix("_banner"))?;
    DYE_COLORS
        .iter()
        .position(|c| *c == base)
        .map(|i| i as u8)
}

/// Couleur d'une teinture (`DyeItem.getDyeColor().getId()`), 0..=15.
pub fn dye_color(name: &str) -> Option<u8> {
    let color = name.strip_suffix("_dye")?;
    Some(match color {
        "white" => 0,
        "orange" => 1,
        "magenta" => 2,
        "light_blue" => 3,
        "yellow" => 4,
        "lime" => 5,
        "pink" => 6,
        "gray" => 7,
        "light_gray" => 8,
        "cyan" => 9,
        "purple" => 10,
        "blue" => 11,
        "brown" => 12,
        "green" => 13,
        "red" => 14,
        "black" => 15,
        _ => return None,
    })
}

/// Vrai si l'item est une bannière (`BannerItem`).
pub fn is_banner(stack: ItemStack) -> bool {
    item_name(stack).is_some_and(|n| n.ends_with("_banner"))
}

/// Vrai si l'item est une teinture (`DyeItem`).
pub fn is_dye(stack: ItemStack) -> bool {
    item_name(stack).is_some_and(|n| dye_color(n).is_some())
}

/// Vrai si l'item est un motif (`BannerPatternItem`).
pub fn is_pattern_item(stack: ItemStack) -> bool {
    item_name(stack).is_some_and(|n| pattern_for_item(n).is_some())
}

fn item_name(stack: ItemStack) -> Option<&'static str> {
    if stack.is_empty() {
        return None;
    }
    if stack.item {
        crate::minecraft_data::item_name_by_id(stack.id as u32)
    } else {
        Some(crate::minecraft_data::block_name(stack.id))
    }
}

/// État du métier à tisser.
#[derive(Debug, Clone, PartialEq)]
pub struct LoomState {
    pub banner: ItemStack,
    pub dye: ItemStack,
    pub pattern: ItemStack,
    pub result: ItemStack,
    /// `ItemMeta` de la bannière d'entrée (ses `patterns` font foi).
    pub banner_meta: Option<ItemMeta>,
    /// `ItemMeta` du résultat (bannière + nouveau motif).
    pub result_meta: Option<ItemMeta>,
    /// Motifs sélectionnables (`getSelectablePatterns`).
    pub selectable: Vec<&'static str>,
    /// `selectedBannerPatternIndex` (`-1` = aucun).
    pub selected: i32,
    /// Défilement (`LoomScreen.scrollOffs` / `startRow`).
    pub scroll_offs: f32,
    pub start_row: usize,
}

impl Default for LoomState {
    fn default() -> Self {
        Self::new()
    }
}

impl LoomState {
    pub fn new() -> Self {
        Self {
            banner: ItemStack::EMPTY,
            dye: ItemStack::EMPTY,
            pattern: ItemStack::EMPTY,
            result: ItemStack::EMPTY,
            banner_meta: None,
            result_meta: None,
            selectable: Vec::new(),
            selected: -1,
            scroll_offs: 0.0,
            start_row: 0,
        }
    }

    /// Écrit un slot d'entrée (0/1/2) puis rejoue `slotsChanged`.
    pub fn set_slot(&mut self, slot: usize, stack: ItemStack) {
        match slot {
            BANNER_SLOT => {
                if !stack.same_kind(self.banner) || stack.is_empty() {
                    self.banner_meta = None;
                }
                self.banner = stack;
            }
            DYE_SLOT => self.dye = stack,
            PATTERN_SLOT => self.pattern = stack,
            _ => return,
        }
        self.refresh();
    }

    /// `ItemMeta` de la bannière d'entrée (NBT de l'item déposé). Un item sans
    /// métadonnées remet la bannière unie.
    pub fn set_banner_meta(&mut self, meta: Option<ItemMeta>) {
        self.banner_meta = if self.banner.is_empty() { None } else { meta };
        self.refresh();
    }

    /// Motifs de la bannière d'entrée (`getPatterns` sans la base).
    pub fn banner_patterns(&self) -> &[BannerPatternInstance] {
        self.banner_meta
            .as_ref()
            .map_or(&[], |m| m.patterns.as_slice())
    }

    /// Vue résolue des couches du résultat pour l'aperçu 2D (`LoomScreen`).
    /// Les hashnames inconnus (datapacks) restent dans le NBT mais ne sont pas
    /// dessinés, faute de texture.
    pub fn result_layers(&self) -> Vec<BannerLayer> {
        self.result_meta
            .as_ref()
            .map(|m| {
                m.patterns
                    .iter()
                    .filter_map(|p| {
                        pattern_def(&p.pattern).map(|def| BannerLayer {
                            pattern: def.hash,
                            color: p.color,
                        })
                    })
                    .collect()
            })
            .unwrap_or_default()
    }

    pub fn refresh(&mut self) {
        let banner = self.banner;
        let dye = self.dye;
        let pattern = self.pattern;
        if banner.is_empty() || dye.is_empty() {
            self.result = ItemStack::EMPTY;
            self.result_meta = None;
            self.selectable.clear();
            self.selected = -1;
            return;
        }

        let previous = self.selected;
        let old_list = self.selectable.clone();
        let valid = previous >= 0 && (previous as usize) < old_list.len();
        self.selectable = Self::selectable_patterns_for(pattern);

        let holder: Option<&'static str>;
        if self.selectable.len() == 1 {
            self.selected = 0;
            holder = self.selectable.first().copied();
        } else if !valid {
            self.selected = -1;
            holder = None;
        } else {
            let old = old_list[previous as usize];
            match self.selectable.iter().position(|p| *p == old) {
                Some(index) => {
                    holder = Some(old);
                    self.selected = index as i32;
                }
                None => {
                    holder = None;
                    self.selected = -1;
                }
            }
        }

        let Some(holder) = holder else {
            self.result = ItemStack::EMPTY;
            self.result_meta = None;
            return;
        };
        if self.has_max_patterns() {
            self.selected = -1;
            self.result = ItemStack::EMPTY;
            self.result_meta = None;
            return;
        }
        self.setup_result(holder);
    }

    /// `LoomMenu.setupResultSlot` : copie de la bannière + couche du motif.
    pub fn setup_result(&mut self, pattern: &'static str) {
        if self.banner.is_empty() || self.dye.is_empty() {
            self.result = ItemStack::EMPTY;
            self.result_meta = None;
            return;
        }
        let Some(color) = item_name(self.dye).and_then(dye_color) else {
            self.result = ItemStack::EMPTY;
            self.result_meta = None;
            return;
        };
        // `BlockItem.getBlockEntityData(itemstack)` puis ajout de la couche :
        // les autres champs de l'`ItemMeta` de la bannière (nom, etc.) sont
        // conservés.
        let mut meta = self.banner_meta.clone().unwrap_or_default();
        meta.patterns
            .push(BannerPatternInstance::new(pattern, color));
        let mut result = self.banner;
        result.count = 1;
        self.result_meta = Some(meta);
        self.result = result;
    }

    /// `LoomMenu.getSelectablePatterns`.
    pub fn selectable_patterns_for(pattern: ItemStack) -> Vec<&'static str> {
        if pattern.is_empty() {
            return NO_ITEM_REQUIRED.to_vec();
        }
        match item_name(pattern).and_then(pattern_for_item) {
            Some(hash) => vec![hash],
            None => Vec::new(),
        }
    }

    /// `LoomMenu.clickMenuButton` : sélectionne un index valide.
    pub fn select(&mut self, index: usize) -> bool {
        if index >= self.selectable.len() {
            return false;
        }
        self.selected = index as i32;
        let pattern = self.selectable[index];
        if !self.has_max_patterns() {
            self.setup_result(pattern);
        }
        true
    }

    /// Nombre de motifs déjà posés sur la bannière (`getPatternCount`).
    pub fn pattern_count(&self) -> usize {
        self.banner_patterns().len()
    }

    /// `hasMaxPatterns` : 6 motifs ou plus.
    pub fn has_max_patterns(&self) -> bool {
        self.pattern_count() >= MAX_PATTERNS
    }

    /// `LoomScreen.displayPatterns` : liste dessinée seulement si la bannière
    /// et la teinture sont présentes, sous la limite et avec des motifs.
    pub fn display_patterns(&self) -> bool {
        !self.banner.is_empty()
            && !self.dye.is_empty()
            && !self.has_max_patterns()
            && !self.selectable.is_empty()
    }

    /// `LoomMenu.resultSlot.onTake` : consomme une bannière et une teinture.
    /// Le motif n'est pas consommé.
    pub fn take(&mut self) -> Option<ItemStack> {
        if self.result.is_empty() || self.banner.is_empty() || self.dye.is_empty() {
            return None;
        }
        let out = self.result;
        self.result = ItemStack::EMPTY;
        Self::decrement(&mut self.banner);
        Self::decrement(&mut self.dye);
        if self.banner.is_empty() || self.dye.is_empty() {
            self.selected = -1;
            self.banner_meta = None;
        }
        self.result_meta = None;
        self.refresh();
        Some(out)
    }

    fn decrement(stack: &mut ItemStack) {
        if stack.count > 1 {
            stack.count -= 1;
        } else {
            *stack = ItemStack::EMPTY;
        }
    }

    /// Nombre de lignes totales (`Mth.positiveCeilDiv(size, 4)`).
    pub fn total_row_count(&self) -> usize {
        self.selectable.len().div_ceil(PATTERN_COLUMNS)
    }

    /// Défilement maximal (`totalRowCount - 4`).
    pub fn max_start_row(&self) -> usize {
        self.total_row_count().saturating_sub(PATTERN_ROWS)
    }

    /// `LoomScreen.mouseScrolled`.
    pub fn scroll(&mut self, delta: f32) -> bool {
        let max_row = self.max_start_row();
        if !self.display_patterns() || max_row == 0 {
            return false;
        }
        let step = delta / max_row as f32;
        self.scroll_offs = (self.scroll_offs - step).clamp(0.0, 1.0);
        self.start_row = ((self.scroll_offs * max_row as f32 + 0.5) as usize).max(0);
        true
    }

    /// `LoomScreen.mouseClicked` sur la piste (fraction 0..=1).
    pub fn scroll_to_fraction(&mut self, fraction: f32) -> bool {
        let max_row = self.max_start_row();
        if !self.display_patterns() || max_row == 0 {
            return false;
        }
        self.scroll_offs = fraction.clamp(0.0, 1.0);
        self.start_row = ((self.scroll_offs * max_row as f32 + 0.5) as usize).max(0);
        true
    }

    /// Motif visible à la case `(row, col)` de la grille 4×4.
    pub fn visible_pattern(&self, row: usize, col: usize) -> Option<&'static str> {
        let index = (row + self.start_row) * PATTERN_COLUMNS + col;
        self.selectable.get(index).copied()
    }
}

/// Couleur ARGB Vanilla d'un `DyeColor` (`DyeColor.getTextureDiffuseColor`),
/// utilisée pour teinter l'aperçu de bannière.
pub fn dye_rgb(color: u8) -> [f32; 4] {
    // `DyeColor` 1.20.1 : texture diffuse (0xRRGGBB).
    let rgb = match color {
        0 => 0xF9FFFE,
        1 => 0xF9801D,
        2 => 0xC74EBD,
        3 => 0x3AB3DA,
        4 => 0xFED83D,
        5 => 0x80C71F,
        6 => 0xF38BAA,
        7 => 0x474F52,
        8 => 0x9D9D97,
        9 => 0x169C9C,
        10 => 0x8932B8,
        11 => 0x3C44AA,
        12 => 0x835432,
        13 => 0x5E7C16,
        14 => 0xB02E26,
        _ => 0x1D1D21,
    };
    [
        ((rgb >> 16) & 0xFF) as f32 / 255.0,
        ((rgb >> 8) & 0xFF) as f32 / 255.0,
        (rgb & 0xFF) as f32 / 255.0,
        1.0,
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn data() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
    }

    fn item(name: &str, count: u8) -> ItemStack {
        let id = crate::minecraft_data::item_id_u16(name)
            .unwrap_or_else(|| panic!("item `{name}` absent"));
        ItemStack::new_item(id, count)
    }

    #[test]
    fn motif_sans_item_requis_et_selection() {
        data();
        let mut state = LoomState::new();
        state.set_slot(BANNER_SLOT, item("white_banner", 1));
        state.set_slot(DYE_SLOT, item("red_dye", 1));
        // 35 motifs du tag `no_item_required`, aucun sélectionné par défaut.
        assert_eq!(state.selectable.len(), NO_ITEM_REQUIRED.len());
        assert_eq!(state.selected, -1);
        assert!(state.result.is_empty());

        assert!(state.select(0));
        assert_eq!(state.selected, 0);
        assert_eq!(state.result, item("white_banner", 1));
        assert_eq!(
            state.result_meta.as_ref().unwrap().patterns.last(),
            Some(&BannerPatternInstance::new("b", 14))
        );
        assert_eq!(state.result_layers().last().map(|l| l.pattern), Some("b"));
    }

    #[test]
    fn item_de_motif_dedie_selectionne_automatiquement() {
        data();
        let mut state = LoomState::new();
        state.set_slot(BANNER_SLOT, item("blue_banner", 1));
        state.set_slot(DYE_SLOT, item("white_dye", 1));
        state.set_slot(PATTERN_SLOT, item("flower_banner_pattern", 1));
        assert_eq!(state.selectable, vec!["flo"]);
        assert_eq!(state.selected, 0);
        assert_eq!(
            state.result_meta.as_ref().unwrap().patterns.last(),
            Some(&BannerPatternInstance::new("flo", 0))
        );
    }

    #[test]
    fn limite_de_six_motifs() {
        data();
        let mut state = LoomState::new();
        state.set_slot(BANNER_SLOT, item("white_banner", 1));
        state.set_slot(DYE_SLOT, item("black_dye", 1));
        // `BlockEntityTag.Patterns` de la bannière d'entrée : six couches.
        state.banner_meta = Some(ItemMeta {
            patterns: vec![
                BannerPatternInstance::new("b", 0),
                BannerPatternInstance::new("bo", 1),
                BannerPatternInstance::new("bri", 2),
                BannerPatternInstance::new("cr", 3),
                BannerPatternInstance::new("cs", 4),
                BannerPatternInstance::new("ld", 5),
            ],
            ..ItemMeta::default()
        });
        state.refresh();
        assert!(state.has_max_patterns());
        assert!(!state.display_patterns());
        assert!(state.result.is_empty());
        assert_eq!(state.selected, -1);
    }

    #[test]
    fn prise_consomme_banniere_et_teinture_pas_le_motif() {
        data();
        let mut state = LoomState::new();
        state.set_slot(BANNER_SLOT, item("white_banner", 2));
        state.set_slot(DYE_SLOT, item("red_dye", 1));
        state.set_slot(PATTERN_SLOT, item("creeper_banner_pattern", 1));
        assert_eq!(state.selected, 0);
        let out = state.take().expect("résultat");
        assert_eq!(out, item("white_banner", 1));
        assert_eq!(state.banner.count, 1);
        assert!(state.dye.is_empty(), "une seule teinture consommée");
        assert_eq!(state.pattern, item("creeper_banner_pattern", 1));
        assert_eq!(state.selected, -1, "teinture épuisée → aucun motif");
    }

    #[test]
    fn resultat_porte_les_motifs_dans_block_entity_tag() {
        data();
        let mut state = LoomState::new();
        state.set_slot(BANNER_SLOT, item("white_banner", 1));
        state.set_slot(DYE_SLOT, item("red_dye", 1));
        // Bannière d'entrée déjà ornée : ses couches viennent de l'`ItemMeta`.
        state.set_banner_meta(Some(ItemMeta {
            patterns: vec![BannerPatternInstance::new("bo", 1)],
            custom_name: Some("Drapeau".to_string()),
            ..ItemMeta::default()
        }));
        assert_eq!(state.pattern_count(), 1);
        assert!(state.select(0));
        let meta = state.result_meta.clone().expect("métadonnées résultat");
        assert_eq!(
            meta.patterns,
            vec![
                BannerPatternInstance::new("bo", 1),
                BannerPatternInstance::new("b", 14),
            ]
        );
        // Le nom de la bannière d'entrée est conservé.
        assert_eq!(meta.custom_name.as_deref(), Some("Drapeau"));
        // Aller-retour NBT : c'est exactement `BlockEntityTag.Patterns`.
        let nbt = meta.to_nbt();
        assert_eq!(ItemMeta::from_nbt(&nbt), meta);
        let list = nbt
            .get("BlockEntityTag")
            .and_then(|t| t.as_compound())
            .and_then(|b| b.iter().find(|(k, _)| k == "Patterns"))
            .and_then(|(_, v)| v.as_list())
            .expect("Patterns");
        assert_eq!(list.len(), 2);
        // La prise rend une pile sans NBT mais le curseur porte les motifs.
        let out = state.take().expect("résultat");
        assert_eq!(out, item("white_banner", 1));
        assert!(state.result_meta.is_none());
    }

    #[test]
    fn banniere_sans_motif_reste_une_banniere_unie() {
        data();
        let mut state = LoomState::new();
        state.set_slot(BANNER_SLOT, item("blue_banner", 1));
        state.set_slot(DYE_SLOT, item("yellow_dye", 1));
        assert_eq!(state.pattern_count(), 0);
        assert!(state.select(0));
        let meta = state.result_meta.clone().unwrap();
        assert_eq!(meta.patterns, vec![BannerPatternInstance::new("b", 4)]);
    }

    #[test]
    fn defilement_borne_et_deterministe() {
        data();
        let mut state = LoomState::new();
        state.set_slot(BANNER_SLOT, item("white_banner", 1));
        state.set_slot(DYE_SLOT, item("red_dye", 1));
        assert!(state.display_patterns());
        assert_eq!(state.total_row_count(), 9);
        assert_eq!(state.max_start_row(), 5);
        assert!(state.scroll(-1.0));
        assert!(state.scroll(-100.0));
        assert_eq!(state.start_row, 5);
        assert!(state.scroll(100.0));
        assert_eq!(state.start_row, 0);
        // Le même état produit les mêmes motifs visibles.
        let first: Vec<_> = (0..4)
            .flat_map(|r| (0..4).map(move |c| (r, c)))
            .filter_map(|(r, c)| state.visible_pattern(r, c))
            .collect();
        let second: Vec<_> = (0..4)
            .flat_map(|r| (0..4).map(move |c| (r, c)))
            .filter_map(|(r, c)| state.visible_pattern(r, c))
            .collect();
        assert_eq!(first, second);
    }
}
