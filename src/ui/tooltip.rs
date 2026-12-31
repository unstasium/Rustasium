// ui/tooltip.rs — Infobulles d'items (tooltips) fidèles à Minecraft 1.20.1.
//
// Références :
//   · `GuiGraphics.renderTooltip` / `renderTooltipInternal` : mesure, `z = 400`,
//     ordre de dessin (fond puis texte) ;
//   · `DefaultTooltipPositioner` : ancre `(souris + 12, souris − 12)`, bascule à
//     gauche quand ça dépasse (`x − 24 − largeur`, plancher 4) et remontée quand
//     ça dépasse en bas (`hauteur + 3`) ;
//   · `TooltipRenderUtil.renderTooltipBackground` : fond `0xF0100010`, lignes
//     externes, bordure dégradée `0x505000FF` (haut) → `0x5028007F` (bas) ;
//   · `ClientTextTooltip` : hauteur 10 px par ligne, 2 px de plus après la
//     première ligne ;
//   · `ItemStack.getTooltipLines` : nom coloré par la rareté (`Rarity`) puis
//     enchantements (`Enchantment.getFullname`), incassable et durabilité ;
//     mode « advanced tooltips » (`F3+H`, `options.advancedItemTooltips`) :
//     durabilité, identifiant `minecraft:<nom>` puis nombre de tags NBT.
//
// Écarts assumés (données absentes du modèle Rust, documentés) :
//   · `ItemMeta` ne porte ni `CanDestroy`/`CanPlaceOn`, ni couleur de
//     cuir, ni modificateurs d'attribut : ces lignes sont omises (aucune valeur
//     inventée). Le lore (`display.Lore`) est porté en texte brut (styles des
//     composants résolus à la lecture) et rendu en violet foncé ; l'italique
//     de `LORE_STYLE` n'est pas rendu par la police bitmap. `HideFlags` est
//     porté et masque bien les sections
//     `ADDITIONAL` (motifs de bannière), `ENCHANTMENTS` et `UNBREAKABLE`, comme
//     `ItemStack.addDetailsToTooltip` ;
//   · le compte de tags NBT couvre les tags connus d'`ItemMeta` (le modèle ne
//     conserve pas les tags inconnus d'une pile importée) ;
//   · pas d'italique dans la police bitmap : un nom personnalisé garde la
//     couleur de rareté mais n'est pas incliné ;
//   · les effets de nourriture ne sont pas des lignes de tooltip en 1.20.1
//     (seul le ragoût suspect les affiche en créatif) : omis.

use std::sync::atomic::{AtomicBool, Ordering};

use crate::inventory::ItemStack;
use crate::minecraft_data::{lang, max_level, ItemMeta};
use crate::render::gui::GuiRenderer;

/// Décalage de l'ancre par rapport au curseur (`TooltipRenderUtil.MOUSE_OFFSET`).
pub const MOUSE_OFFSET: f32 = 12.0;
/// Marge intérieure du fond (`TooltipRenderUtil.PADDING`).
pub const PADDING: f32 = 3.0;
/// Hauteur d'une ligne de texte (`ClientTextTooltip.getHeight`).
pub const LINE_HEIGHT: f32 = 10.0;
/// Espace supplémentaire après la première ligne (`renderTooltipInternal`).
pub const FIRST_LINE_GAP: f32 = 2.0;

/// Fond du tooltip : `0xF0100010` (`BACKGROUND_COLOR`).
pub const BACKGROUND: [f32; 4] = [
    0x10 as f32 / 255.0,
    0.0,
    0x10 as f32 / 255.0,
    0xF0 as f32 / 255.0,
];
/// Bordure haute : `0x505000FF` (`BORDER_COLOR_TOP`, ARGB → R=0x50, G=0x00,
/// B=0xFF, A=0x50).
pub const BORDER_TOP: [f32; 4] = [
    0x50 as f32 / 255.0,
    0x00 as f32 / 255.0,
    0xFF as f32 / 255.0,
    0x50 as f32 / 255.0,
];
/// Bordure basse : `0x5028007F` (`BORDER_COLOR_BOTTOM`, ARGB → R=0x28, G=0x00,
/// B=0x7F, A=0x50).
pub const BORDER_BOTTOM: [f32; 4] = [
    0x28 as f32 / 255.0,
    0x00 as f32 / 255.0,
    0x7F as f32 / 255.0,
    0x50 as f32 / 255.0,
];

/// Masques `ItemStack.TooltipPart` (`1 << ordinal`).
const HIDE_ENCHANTMENTS: i32 = 1;
const HIDE_UNBREAKABLE: i32 = 1 << 2;
const HIDE_ADDITIONAL: i32 = 1 << 5;

/// `ItemStack.shouldShowInTooltip` : une section est visible si son bit est
/// absent de `HideFlags`.
fn tooltip_part_visible(hide_flags: i32, part: i32) -> bool {
    hide_flags & part == 0
}

/// Couleurs `ChatFormatting` utilisées par les tooltips (sRGB opaques).
pub mod color {
    use super::srgb;
    pub const WHITE: [f32; 4] = srgb(0xFFFFFF);
    pub const GRAY: [f32; 4] = srgb(0xAAAAAA);
    pub const RED: [f32; 4] = srgb(0xFF5555);
    pub const BLUE: [f32; 4] = srgb(0x5555FF);
    pub const YELLOW: [f32; 4] = srgb(0xFFFF55);
    pub const AQUA: [f32; 4] = srgb(0x55FFFF);
    pub const LIGHT_PURPLE: [f32; 4] = srgb(0xFF55FF);
    /// `ChatFormatting.DARK_GRAY` (identifiant et compte NBT avancés).
    pub const DARK_GRAY: [f32; 4] = srgb(0x555555);
    /// `ChatFormatting.DARK_PURPLE` (`ItemStack.LORE_STYLE`).
    pub const DARK_PURPLE: [f32; 4] = srgb(0xAA00AA);
}

/// `Options.advancedItemTooltips` (bascule `F3+H`). Le réglage vit dans
/// `options.txt` ; ce drapeau global permet au rendu des tooltips (GUI,
/// conteneurs) de le lire sans faire transiter un paramètre dans chaque appel.
/// Même approche que `ui::set_forced_gui_scale` / `mesher::set_fancy_graphics`.
static ADVANCED_TOOLTIPS: AtomicBool = AtomicBool::new(false);

/// Applique l'état du mode infobulles avancées (`Options.advancedItemTooltips`).
pub fn set_advanced_tooltips(on: bool) {
    ADVANCED_TOOLTIPS.store(on, Ordering::Relaxed);
}

/// État courant du mode infobulles avancées.
pub fn advanced_tooltips() -> bool {
    ADVANCED_TOOLTIPS.load(Ordering::Relaxed)
}

const fn srgb(hex: u32) -> [f32; 4] {
    [
        ((hex >> 16) & 0xFF) as f32 / 255.0,
        ((hex >> 8) & 0xFF) as f32 / 255.0,
        (hex & 0xFF) as f32 / 255.0,
        1.0,
    ]
}

/// Une ligne de tooltip : texte + couleur ARGB (couleur `ChatFormatting`).
#[derive(Debug, Clone, PartialEq)]
pub struct TooltipLine {
    pub text: String,
    pub color: [f32; 4],
}

impl TooltipLine {
    pub fn new(text: impl Into<String>, color: [f32; 4]) -> Self {
        Self {
            text: text.into(),
            color,
        }
    }

    /// Ligne blanche sans style (tooltips génériques : livre, effets, villageois).
    pub fn plain(text: impl Into<String>) -> Self {
        Self::new(text, color::WHITE)
    }
}

/// Rareté d'item 1.20.1 (`Rarity`), couleur du nom dans le tooltip.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Rarity {
    Common,
    Uncommon,
    Rare,
    Epic,
}

impl Rarity {
    /// Couleur `ChatFormatting` de la rareté (`Rarity.color`).
    pub fn color(self) -> [f32; 4] {
        match self {
            Self::Common => color::WHITE,
            Self::Uncommon => color::YELLOW,
            Self::Rare => color::AQUA,
            Self::Epic => color::LIGHT_PURPLE,
        }
    }

    /// `Item.getRarity(ItemStack)` : un item enchanté monte d'un cran
    /// (`COMMON`/`UNCOMMON` → `RARE`, `RARE` → `EPIC`).
    pub fn if_enchanted(self) -> Self {
        match self {
            Self::Common | Self::Uncommon => Self::Rare,
            Self::Rare => Self::Epic,
            Self::Epic => Self::Epic,
        }
    }
}

/// Rareté de base d'un item, d'après les `Item.Properties().rarity(...)` de
/// `Items.java` (1.20.1). Tout le reste est `COMMON`.
///
/// Les noms sont les identifiants de registre (`golden_apple`,
/// `music_disc_13`, `dragon_egg`…).
pub fn base_rarity(name: &str) -> Rarity {
    match name {
        "dragon_egg" | "command_block" | "barrier" | "light" | "repeating_command_block"
        | "chain_command_block" | "structure_void" | "structure_block" | "jigsaw"
        | "enchanted_golden_apple" | "command_block_minecart" | "knowledge_book"
        | "debug_stick" | "mojang_banner_pattern" => Rarity::Epic,

        "beacon" | "conduit" | "golden_apple" | "end_crystal" | "music_disc_13"
        | "music_disc_cat" | "music_disc_blocks" | "music_disc_chirp" | "music_disc_far"
        | "music_disc_mall" | "music_disc_mellohi" | "music_disc_stal" | "music_disc_strad"
        | "music_disc_ward" | "music_disc_11" | "music_disc_wait" | "music_disc_otherside"
        | "music_disc_relic" | "music_disc_5" | "music_disc_pigstep" => Rarity::Rare,

        "elytra" | "experience_bottle" | "skeleton_skull" | "wither_skeleton_skull"
        | "player_head" | "zombie_head" | "creeper_head" | "dragon_head" | "piglin_head"
        | "nether_star" | "enchanted_book" | "dragon_breath" | "totem_of_undying"
        | "heart_of_the_sea" | "creeper_banner_pattern" | "skull_banner_pattern" => {
            Rarity::Uncommon
        }

        _ => Rarity::Common,
    }
}

/// Nom de registre d'une pile (bloc ou item pur), `None` si inconnu.
fn registry_name(stack: ItemStack) -> Option<&'static str> {
    if stack.item {
        crate::minecraft_data::item_registry_name(stack.id)
    } else {
        let name = crate::minecraft_data::block_name(stack.id);
        (!name.is_empty() && name != "unknown").then_some(name)
    }
}

/// Rareté effective d'une pile (`Item.getRarity` : base + enchantement).
pub fn item_rarity(stack: ItemStack, meta: Option<&ItemMeta>) -> Rarity {
    let base = registry_name(stack)
        .map(base_rarity)
        .unwrap_or(Rarity::Common);
    let enchanted = meta.is_some_and(|m| !m.enchantments.is_empty())
        // Un livre enchanté stocke ses enchantements dans `StoredEnchantments`,
        // pas dans `Enchantments` : `isEnchanted()` reste faux en Vanilla.
        && registry_name(stack) != Some("enchanted_book");
    if enchanted {
        base.if_enchanted()
    } else {
        base
    }
}

/// Nom court d'un enchantement (`minecraft:sharpness` → `sharpness`).
fn short_id(id: &str) -> &str {
    id.strip_prefix("minecraft:").unwrap_or(id)
}

/// Vrai pour les deux malédictions Vanilla (`Enchantment.isCurse`).
fn is_curse(id: &str) -> bool {
    matches!(short_id(id), "binding_curse" | "vanishing_curse")
}

/// Nom localisé d'un enchantement (`Enchantment.getDescriptionId`).
fn enchantment_name(id: &str) -> String {
    let short = short_id(id);
    let key = format!("enchantment.minecraft.{short}");
    let translated = lang(&key);
    if !translated.is_empty() {
        return translated.to_string();
    }
    // Repli lisible si la table de langue n'est pas chargée.
    short
        .split('_')
        .filter(|w| !w.is_empty())
        .map(|w| {
            let mut chars = w.chars();
            match chars.next() {
                Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
                None => String::new(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// Niveau en chiffres romains (`enchantment.level.N`), repli pour N > 10.
fn level_name(level: i32) -> String {
    let key = format!("enchantment.level.{level}");
    let translated = lang(&key);
    if !translated.is_empty() {
        return translated.to_string();
    }
    roman(level)
}

/// Chiffres romains (repli de `enchantment.level.N` au-delà de X).
fn roman(mut value: i32) -> String {
    const TABLE: &[(i32, &str)] = &[
        (1000, "M"),
        (900, "CM"),
        (500, "D"),
        (400, "CD"),
        (100, "C"),
        (90, "XC"),
        (50, "L"),
        (40, "XL"),
        (10, "X"),
        (9, "IX"),
        (5, "V"),
        (4, "IV"),
        (1, "I"),
    ];
    let mut out = String::new();
    for &(n, s) in TABLE {
        while value >= n {
            out.push_str(s);
            value -= n;
        }
    }
    out
}

/// `Enchantment.getFullname` : nom gris (rouge pour une malédiction) suivi du
/// niveau sauf si le niveau vaut 1 et que l'enchantement est de niveau max 1.
pub fn enchantment_line(id: &str, level: i32) -> TooltipLine {
    let color = if is_curse(id) { color::RED } else { color::GRAY };
    let mut text = enchantment_name(id);
    let max = max_level(short_id(id));
    if level != 1 || max != 1 {
        text.push(' ');
        text.push_str(&level_name(level));
    }
    TooltipLine::new(text, color)
}

/// Lignes de `ItemStack.getTooltipLines` pour les données disponibles :
/// nom (rareté), enchantements, incassable, puis — en mode avancé — durabilité,
/// identifiant de registre et nombre de tags NBT.
///
/// Utilise le drapeau global [`advanced_tooltips`] (`options.advancedItemTooltips`,
/// bascule `F3+H`). Pour un test déterministe, préférez
/// [`item_lines_with`] avec le booléen explicite.
pub fn item_lines(stack: ItemStack, meta: Option<&ItemMeta>) -> Vec<TooltipLine> {
    item_lines_with(stack, meta, advanced_tooltips())
}

/// Variante paramétrée de [`item_lines`] (`TooltipFlag.isAdvanced()`).
pub fn item_lines_with(
    stack: ItemStack,
    meta: Option<&ItemMeta>,
    advanced: bool,
) -> Vec<TooltipLine> {
    if stack.is_empty() {
        return Vec::new();
    }
    let rarity = item_rarity(stack, meta);
    let written_book = stack.item
        && crate::minecraft_data::item_name_by_id(stack.id as u32) == Some("written_book");
    // `WrittenBookItem.getName` : titre du livre écrit s'il n'est pas vide
    // (le nom personnalisé reste prioritaire via `getHoverName`).
    let written_title = if written_book {
        meta.and_then(|m| m.book_title.as_deref())
            .filter(|t| !t.is_empty())
            .map(str::to_string)
    } else {
        None
    };
    let name = meta
        .and_then(|m| m.custom_name.clone())
        .or(written_title)
        .unwrap_or_else(|| crate::ui::container::stack_display_name_meta(stack, meta));
    let mut lines = vec![TooltipLine::new(name, rarity.color())];

    // `InstrumentItem.appendHoverText` : ligne grise
    // `instrument.minecraft.<id>` (résolue sur le tag ou repli
    // `ponder_goat_horn`), présente même sans métadonnées ; Vanilla ne la
    // masque pas avec `HideFlags`.
    if stack.item
        && crate::minecraft_data::item_name_by_id(stack.id as u32) == Some("goat_horn")
    {
        let instrument = crate::world::instrument::resolve_horn(meta);
        let key = format!("instrument.minecraft.{}", instrument.id);
        lines.push(TooltipLine::new(
            crate::ui::lang_or(&key, instrument.id),
            color::GRAY,
        ));
    }

    // `BundleItem.appendHoverText` : ligne grise `item.minecraft.bundle.fullness`
    // (`poids/64`), toujours présente pour un sac (même vide).
    if stack.item
        && crate::minecraft_data::item_name_by_id(stack.id as u32) == Some("bundle")
    {
        let weight = meta.map_or(0, |m| m.bundle_content_weight());
        let fmt = crate::ui::lang_or("item.minecraft.bundle.fullness", "%s/%s");
        let text = fmt
            .replacen("%s", &weight.to_string(), 1)
            .replacen("%s", "64", 1);
        lines.push(TooltipLine::new(text, color::GRAY));
    }

    let Some(meta) = meta else {
        // Pile sans métadonnées : seuls les champs portés par `ItemStack`
        // peuvent apparaître (dégâts importés du monde par exemple). Vanilla
        // n'affiche la durabilité et le compte NBT qu'en mode avancé.
        if advanced {
            add_advanced_info(
                &mut lines,
                stack,
                stack.damage as i32,
                if stack.damage > 0 { 1 } else { 0 },
            );
        }
        return lines;
    };

    // `BannerItem.appendHoverTextFromBannerBlockEntityTag` : une ligne grise
    // `block.minecraft.banner.<motif>.<couleur>` par motif (6 au plus),
    // seulement si `HideFlags` ne masque pas `ADDITIONAL`.
    if tooltip_part_visible(meta.hide_flags, HIDE_ADDITIONAL) {
        for pattern in meta.patterns.iter().take(6) {
            let Some(name) = crate::container::loom::pattern_registry_name(&pattern.pattern) else {
                continue;
            };
            let key = format!(
                "block.minecraft.banner.{name}.{}",
                crate::container::loom::dye_name(pattern.color)
            );
            lines.push(TooltipLine::new(
                crate::ui::lang_or(&key, &key),
                color::GRAY,
            ));
        }
    }

    // `WrittenBookItem.appendHoverText` : auteur (`book.byAuthor`, gris) puis
    // génération (`book.generation.<n>`, gris) — présents dès que le tag
    // existe, masqués avec `HideFlags.ADDITIONAL`.
    if written_book && tooltip_part_visible(meta.hide_flags, HIDE_ADDITIONAL) {
        if let Some(author) = &meta.book_author {
            if !author.is_empty() {
                let fmt = crate::ui::lang_or("book.byAuthor", "by %1$s");
                lines.push(TooltipLine::new(
                    fmt.replace("%1$s", author),
                    color::GRAY,
                ));
            }
        }
        let gen = meta.book_generation;
        let fallback = match gen {
            0 => "Original",
            1 => "Copy of original",
            2 => "Copy of a copy",
            _ => "Tattered",
        };
        let key = format!("book.generation.{gen}");
        lines.push(TooltipLine::new(
            crate::ui::lang_or(&key, fallback),
            color::GRAY,
        ));
    }

    if tooltip_part_visible(meta.hide_flags, HIDE_ENCHANTMENTS) {
        for ench in &meta.enchantments {
            lines.push(enchantment_line(&ench.id, ench.level));
        }
    }

    // `display.Lore` : `ItemStack.getTooltipLines` ajoute chaque ligne après
    // les enchantements, avec `LORE_STYLE` (violet foncé, italique).
    for line in &meta.lore {
        lines.push(TooltipLine::new(line.clone(), color::DARK_PURPLE));
    }

    if meta.unbreakable && tooltip_part_visible(meta.hide_flags, HIDE_UNBREAKABLE) {
        lines.push(TooltipLine::new(
            crate::ui::lang_or("item.unbreakable", "Unbreakable"),
            color::BLUE,
        ));
    }

    if advanced {
        add_advanced_info(&mut lines, stack, meta.damage, meta.nbt_tag_count());
    }
    lines
}

/// Lignes de la section `TooltipFlag.isAdvanced()` d'`ItemStack.getTooltipLines`
/// (1.20.1), dans l'ordre Vanilla : durabilité (`item.durability`, blanche),
/// identifiant de registre (`minecraft:<nom>`, gris foncé), puis nombre de tags
/// NBT (`item.nbt_tags`, gris foncé).
fn add_advanced_info(
    lines: &mut Vec<TooltipLine>,
    stack: ItemStack,
    damage: i32,
    nbt_tags: usize,
) {
    add_durability(lines, stack, damage);
    if let Some(name) = registry_name(stack) {
        lines.push(TooltipLine::new(
            format!("minecraft:{name}"),
            color::DARK_GRAY,
        ));
    }
    if nbt_tags > 0 {
        let fmt = crate::ui::lang_or("item.nbt_tags", "NBT: %s tag(s)");
        let text = fmt.replacen("%s", &nbt_tags.to_string(), 1);
        lines.push(TooltipLine::new(text, color::DARK_GRAY));
    }
}

/// Ligne `item.durability` (« Durability: 12 / 100 »), blanche, si endommagé.
fn add_durability(lines: &mut Vec<TooltipLine>, stack: ItemStack, damage: i32) {
    let max = stack.max_damage() as i32;
    if max <= 0 || damage <= 0 {
        return;
    }
    let remaining = (max - damage).max(0);
    let fmt = crate::ui::lang_or("item.durability", "Durability: %s / %s");
    let text = fmt.replacen("%s", &remaining.to_string(), 1);
    let text = text.replacen("%s", &max.to_string(), 1);
    lines.push(TooltipLine::new(text, color::WHITE));
}

/// Taille du contenu (texte) du tooltip, en pixels physiques.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TooltipSize {
    pub width: f32,
    pub height: f32,
}

/// Mesure Vanilla : largeur max des lignes ; hauteur `10 × nb lignes`, sauf
/// une seule ligne qui mesure 8 px (`renderTooltipInternal` : `j = −2 + 10`).
pub fn measure(gui: &GuiRenderer, scale: f32, lines: &[TooltipLine]) -> TooltipSize {
    let width = lines
        .iter()
        .map(|l| gui.text_width(&l.text, scale))
        .fold(0.0f32, f32::max);
    TooltipSize {
        width,
        height: content_height(lines.len(), scale),
    }
}

/// Hauteur du contenu texte (`j2` de `renderTooltipInternal`).
pub fn content_height(line_count: usize, scale: f32) -> f32 {
    match line_count {
        0 => 0.0,
        1 => 8.0 * scale,
        n => n as f32 * LINE_HEIGHT * scale,
    }
}

/// Position du **texte** (ancre) selon `DefaultTooltipPositioner`.
///
/// `x = souris.x + 12` ; si `x + largeur > écran`, `x = max(x − 24 − largeur, 4)`.
/// `y = souris.y − 12` ; si `y + hauteur + 3 > écran`, `y = écran − hauteur − 3`.
pub fn position(
    mouse: (f32, f32),
    size: TooltipSize,
    screen: (f32, f32),
    scale: f32,
) -> (f32, f32) {
    let mut x = mouse.0 + MOUSE_OFFSET * scale;
    let mut y = mouse.1 - MOUSE_OFFSET * scale;
    if x + size.width > screen.0 {
        x = (x - 2.0 * MOUSE_OFFSET * scale - size.width).max(4.0 * scale);
    }
    let below = size.height + PADDING * scale;
    if y + below > screen.1 {
        y = screen.1 - below;
    }
    (x, y)
}

/// Rectangle du fond (texte + marge de 3 px de chaque côté).
pub fn background_rect(origin: (f32, f32), size: TooltipSize, scale: f32) -> [f32; 4] {
    let pad = PADDING * scale;
    [
        origin.0 - pad,
        origin.1 - pad,
        size.width + 2.0 * pad,
        size.height + 2.0 * pad,
    ]
}

/// Y du texte de la ligne `index` : 10 px par ligne, +2 après la première.
fn line_y(origin_y: f32, scale: f32, index: usize) -> f32 {
    let mut y = origin_y;
    for i in 0..index {
        y += LINE_HEIGHT * scale;
        if i == 0 {
            y += FIRST_LINE_GAP * scale;
        }
    }
    y
}

/// Dégradé vertical d'un pixel de large (bordure du tooltip).
fn fill_gradient_v(
    gui: &mut GuiRenderer,
    x: f32,
    y: f32,
    width: f32,
    height: f32,
    top: [f32; 4],
    bottom: [f32; 4],
) {
    let rows = height.round().max(1.0) as i32;
    for i in 0..rows {
        let t = if rows > 1 {
            i as f32 / (rows - 1) as f32
        } else {
            0.0
        };
        let color = [
            top[0] + (bottom[0] - top[0]) * t,
            top[1] + (bottom[1] - top[1]) * t,
            top[2] + (bottom[2] - top[2]) * t,
            top[3] + (bottom[3] - top[3]) * t,
        ];
        gui.draw_rect([x, y + i as f32, width, 1.0], color);
    }
}

/// Dessine le fond 1.20.1 (`TooltipRenderUtil.renderTooltipBackground`).
pub fn draw_background(
    gui: &mut GuiRenderer,
    origin: (f32, f32),
    size: TooltipSize,
    scale: f32,
) {
    let s = scale;
    let bg = background_rect(origin, size, scale);
    let [x, y, w, h] = bg;

    // Lignes externes (une au-dessus, une en dessous) + rectangle intérieur.
    gui.draw_rect([x, y - s, w, s], BACKGROUND);
    gui.draw_rect([x, y + h, w, s], BACKGROUND);
    gui.draw_rect([x, y, w, h], BACKGROUND);
    // Colonnes externes gauche/droite.
    gui.draw_rect([x - s, y, s, h], BACKGROUND);
    gui.draw_rect([x + w, y, s, h], BACKGROUND);

    // Bordure : dégradé vertical sur les côtés, extrémités unies.
    fill_gradient_v(
        gui,
        x,
        y + s,
        s,
        (h - 2.0 * s).max(s),
        BORDER_TOP,
        BORDER_BOTTOM,
    );
    fill_gradient_v(
        gui,
        x + w - s,
        y + s,
        s,
        (h - 2.0 * s).max(s),
        BORDER_TOP,
        BORDER_BOTTOM,
    );
    gui.draw_rect([x, y - s, w, s], BORDER_TOP);
    gui.draw_rect([x, y + h - 2.0 * s, w, s], BORDER_BOTTOM);
}

/// Dessine un tooltip complet (fond + lignes colorées), à `z` au-dessus du GUI.
pub fn draw(gui: &mut GuiRenderer, scale: f32, mouse: (f32, f32), lines: &[TooltipLine]) {
    if lines.is_empty() {
        return;
    }
    let size = measure(gui, scale, lines);
    let origin = position(mouse, size, gui.screen, scale);
    draw_background(gui, origin, size, scale);
    // `renderTooltipInternal` : `pose.translate(0, 0, 400)` puis texte dessiné
    // avec ombre (`drawInBatch(..., true, ...)`).
    for (i, line) in lines.iter().enumerate() {
        gui.draw_text(
            &line.text,
            origin.0,
            line_y(origin.1, scale, i),
            scale,
            line.color,
        );
    }
}

/// Tooltip générique blanc (livre de recettes, effets, offres villageoises).
pub fn draw_plain(gui: &mut GuiRenderer, scale: f32, mouse: (f32, f32), lines: &[String]) {
    let styled: Vec<TooltipLine> = lines.iter().map(TooltipLine::plain).collect();
    draw(gui, scale, mouse, &styled);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::inventory::ItemStack;

    fn init() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
    }

    fn item(name: &str) -> ItemStack {
        let id = crate::minecraft_data::item_id_by_name(name).expect("item connu") as u16;
        ItemStack::new_item(id, 1)
    }

    #[test]
    fn rarete_suit_la_table_vanilla() {
        assert_eq!(base_rarity("dirt"), Rarity::Common);
        assert_eq!(base_rarity("golden_apple"), Rarity::Rare);
        assert_eq!(base_rarity("enchanted_golden_apple"), Rarity::Epic);
        assert_eq!(base_rarity("elytra"), Rarity::Uncommon);
        assert_eq!(base_rarity("music_disc_13"), Rarity::Rare);
        assert_eq!(base_rarity("dragon_egg"), Rarity::Epic);
        // Couleurs `ChatFormatting`.
        assert_eq!(Rarity::Common.color(), [1.0, 1.0, 1.0, 1.0]);
        assert_eq!(Rarity::Uncommon.color(), color::YELLOW);
        assert_eq!(Rarity::Rare.color(), color::AQUA);
        assert_eq!(Rarity::Epic.color(), color::LIGHT_PURPLE);
    }

    #[test]
    fn nom_et_rarete_d_un_item_enrichi() {
        init();
        let stack = item("golden_apple");
        assert_eq!(item_rarity(stack, None), Rarity::Rare);

        // `Item.getRarity` : RARE enchanté → EPIC.
        let mut meta = ItemMeta::new();
        assert!(meta.add("mending", 1));
        assert_eq!(item_rarity(stack, Some(&meta)), Rarity::Epic);
        let lines = item_lines(stack, Some(&meta));
        assert_eq!(lines[0].text, "Golden Apple");
        assert_eq!(lines[0].color, Rarity::Epic.color());
        assert_eq!(lines[1].text, "Mending");
        assert_eq!(lines[1].color, color::GRAY);
    }

    #[test]
    fn lignes_enchantement_endommage_et_incassable() {
        init();
        let sword = item("diamond_sword");
        let mut meta = ItemMeta::new();
        assert!(meta.add("sharpness", 5));
        assert!(meta.add("mending", 1));
        meta.damage = 20;
        meta.unbreakable = true;

        // Sans `F3+H`, la durabilité et les lignes avancées sont absentes.
        let basic = item_lines_with(sword, Some(&meta), false);
        assert_eq!(basic.len(), 4, "{basic:?}");
        assert_eq!(basic[3].text, "Unbreakable");
        assert!(!basic.iter().any(|l| l.text.starts_with("Durability")));
        assert!(!basic.iter().any(|l| l.text.starts_with("minecraft:")));
        assert!(!basic.iter().any(|l| l.text.starts_with("NBT:")));

        let lines = item_lines_with(sword, Some(&meta), true);
        assert_eq!(lines[0].text, "Diamond Sword");
        // Épée commune enchantée → RARE (aqua).
        assert_eq!(lines[0].color, color::AQUA);
        assert_eq!(lines[1].text, "Sharpness V");
        assert_eq!(lines[1].color, color::GRAY);
        // Mending est de niveau max 1 : pas de suffixe.
        assert_eq!(lines[2].text, "Mending");
        assert_eq!(lines[3].text, "Unbreakable");
        assert_eq!(lines[3].color, color::BLUE);
        let max = sword.max_damage();
        // `item.durability` : durabilité **restante** / max (`getMaxDamage() - getDamageValue()`).
        assert_eq!(
            lines[4].text,
            format!("Durability: {} / {}", max as i32 - 20, max)
        );
        assert_eq!(lines[4].color, color::WHITE);
        // Puis l'identifiant de registre et le compte de tags NBT, gris foncé.
        assert_eq!(lines[5].text, "minecraft:diamond_sword");
        assert_eq!(lines[5].color, color::DARK_GRAY);
        // Enchantments + Damage + Unbreakable = 3 tags de premier niveau.
        assert_eq!(lines[6].text, "NBT: 3 tag(s)");
        assert_eq!(lines[6].color, color::DARK_GRAY);
        assert_eq!(lines.len(), 7);
    }

    /// Ordre exact de `getTooltipLines` en mode avancé : le nom d'abord, puis
    /// `item.durability`, l'identifiant et `item.nbt_tags` en dernier.
    #[test]
    fn ordre_des_lignes_avancees_et_non_endommage() {
        init();
        let pick = item("diamond_pickaxe");
        let meta = ItemMeta::new();
        // Item neuf : pas de durabilité, ID et aucun tag NBT.
        let lines = item_lines_with(pick, Some(&meta), true);
        assert_eq!(lines.len(), 2, "{lines:?}");
        assert_eq!(lines[1].text, "minecraft:diamond_pickaxe");
        assert_eq!(lines[1].color, color::DARK_GRAY);

        let mut damaged = ItemMeta::new();
        damaged.damage = 1;
        let lines = item_lines_with(pick, Some(&damaged), true);
        assert_eq!(lines[1].text, "Durability: 1560 / 1561");
        assert_eq!(lines[1].color, color::WHITE);
        assert_eq!(lines[2].text, "minecraft:diamond_pickaxe");
        assert_eq!(lines[3].text, "NBT: 1 tag(s)");
        assert_eq!(lines.len(), 4);
    }

    /// `nbt_tag_count` compte les tags de premier niveau réellement écrits
    /// (`Enchantments`, `display`, `Damage`…), pas les champs vides.
    #[test]
    fn compte_de_tags_nbt_de_premier_niveau() {
        let mut meta = ItemMeta::new();
        assert_eq!(meta.nbt_tag_count(), 0);
        meta.damage = 7;
        assert_eq!(meta.nbt_tag_count(), 1);
        assert!(meta.add("sharpness", 2));
        meta.custom_name = Some("Lame".to_string());
        meta.unbreakable = true;
        meta.hide_flags = 1;
        // Enchantments, display, Damage, Unbreakable, HideFlags.
        assert_eq!(meta.nbt_tag_count(), 5);
    }

    #[test]
    fn maledictions_en_rouge_et_niveaux_romains() {
        init();
        let mut meta = ItemMeta::new();
        assert!(meta.add("binding_curse", 1));
        let line = enchantment_line("binding_curse", 1);
        assert_eq!(line.text, "Curse of Binding");
        assert_eq!(line.color, color::RED);
        assert_eq!(level_name(11), "XI");
    }

    #[test]
    fn position_bascule_et_clampe_comme_vanilla() {
        let scale = 1.0;
        let size = TooltipSize {
            width: 100.0,
            height: 10.0,
        };
        // Cas normal : +12 / −12.
        assert_eq!(position((50.0, 50.0), size, (800.0, 600.0), scale), (62.0, 38.0));
        // Trop à droite : x − 24 − largeur, plancher 4.
        assert_eq!(
            position((750.0, 50.0), size, (800.0, 600.0), scale),
            (638.0, 38.0)
        );
        assert_eq!(
            position((10.0, 50.0), size, (105.0, 600.0), scale),
            (4.0, 38.0)
        );
        // Trop bas : écran − (hauteur + 3).
        assert_eq!(
            position((50.0, 600.0), size, (800.0, 600.0), scale),
            (62.0, 587.0)
        );
        // Échelle 2 : toutes les distances GUI sont doublées.
        assert_eq!(
            position((50.0, 50.0), size, (800.0, 600.0), 2.0),
            (74.0, 26.0)
        );
    }

    #[test]
    fn taille_du_fond_et_espacement_des_lignes() {
        assert_eq!(
            background_rect((20.0, 30.0), TooltipSize { width: 40.0, height: 10.0 }, 1.0),
            [17.0, 27.0, 46.0, 16.0]
        );
        // `line_y` : 0, 12, 22, 32 (2 px après la première ligne).
        assert_eq!(line_y(0.0, 1.0, 0), 0.0);
        assert_eq!(line_y(0.0, 1.0, 1), 12.0);
        assert_eq!(line_y(0.0, 1.0, 2), 22.0);
        assert_eq!(line_y(0.0, 1.0, 3), 32.0);
        // `renderTooltipInternal` : une ligne = 8 px, deux lignes = 20 px.
        assert_eq!(content_height(1, 1.0), 8.0);
        assert_eq!(content_height(2, 1.0), 20.0);
        assert_eq!(content_height(3, 1.0), 30.0);
        assert_eq!(content_height(2, 2.0), 40.0);
    }

    #[test]
    fn pile_vide_sans_ligne() {
        assert!(item_lines(ItemStack::EMPTY, None).is_empty());
    }

    /// `HideFlags` (`ItemStack.addDetailsToTooltip`) : `ADDITIONAL` masque les
    /// motifs de bannière, `ENCHANTMENTS` les enchantements, `UNBREAKABLE`
    /// la ligne « Unbreakable ».
    #[test]
    fn hide_flags_masquent_les_sections_vanilla() {
        init();
        let banner = item("white_banner");
        let mut meta = ItemMeta::new();
        meta.patterns
            .push(crate::minecraft_data::BannerPatternInstance::new("cre", 14));
        meta.enchantments
            .push(crate::minecraft_data::EnchantmentInstance::new("mending", 1));
        meta.unbreakable = true;
        let visible = item_lines(banner, Some(&meta));
        assert!(visible.iter().any(|l| l.text.contains("Creeper")));
        assert!(visible.iter().any(|l| l.text == "Mending"));
        assert!(visible.iter().any(|l| l.text == "Unbreakable"));

        meta.hide_flags = 1 | (1 << 2) | (1 << 5);
        let hidden = item_lines(banner, Some(&meta));
        assert_eq!(hidden.len(), 1, "seul le nom reste : {hidden:?}");
    }

    #[test]
    fn infobulle_livre_ecrit_titre_auteur_generation() {
        init();
        let book = item("written_book");
        let meta = ItemMeta {
            book_pages: vec![r#"{"text":"p"}"#.to_string()],
            book_title: Some("Mon carnet".to_string()),
            book_author: Some("Alice".to_string()),
            book_generation: 1,
            ..ItemMeta::default()
        };
        let lines = item_lines_with(book, Some(&meta), false);
        assert_eq!(lines[0].text, "Mon carnet", "WrittenBookItem.getName");
        assert_eq!(lines[1].text, "by Alice");
        assert_eq!(lines[1].color, color::GRAY);
        assert_eq!(lines[2].text, "Copy of original");
        assert_eq!(lines[2].color, color::GRAY);
        // Sans titre : nom d'item standard, lignes auteur/génération gardées.
        let untitled = ItemMeta {
            book_title: Some(String::new()),
            ..meta.clone()
        };
        let lines = item_lines_with(book, Some(&untitled), false);
        assert_eq!(lines[0].text, crate::ui::container::stack_display_name(book));
        // `HideFlags.ADDITIONAL` masque auteur et génération.
        let hidden = ItemMeta {
            hide_flags: HIDE_ADDITIONAL,
            ..meta
        };
        let lines = item_lines_with(book, Some(&hidden), false);
        assert_eq!(lines.len(), 1);
        assert_eq!(lines[0].text, "Mon carnet");
    }

    /// Couleurs ARGB exactes de `TooltipRenderUtil`.
    #[test]
    fn couleurs_de_bordure_argb() {
        assert_eq!(BORDER_TOP, [0x50 as f32 / 255.0, 0.0, 1.0, 0x50 as f32 / 255.0]);
        assert_eq!(
            BORDER_BOTTOM,
            [0x28 as f32 / 255.0, 0.0, 0x7F as f32 / 255.0, 0x50 as f32 / 255.0]
        );
    }

    /// Corne de chèvre : `InstrumentItem.appendHoverText` ajoute la ligne
    /// grise `instrument.minecraft.<id>` après le nom, même sans tag
    /// (`ponder_goat_horn` par défaut), et `HideFlags` ne la masque pas.
    #[test]
    fn corne_de_chevre_affiche_l_instrument() {
        init();
        let horn = item("goat_horn");
        let lines = item_lines_with(horn, None, false);
        assert_eq!(lines.len(), 2, "{lines:?}");
        assert_eq!(lines[0].text, "Goat Horn");
        assert_eq!(lines[1].text, "Ponder");
        assert_eq!(lines[1].color, color::GRAY);

        let call = ItemMeta {
            instrument: Some("minecraft:call_goat_horn".to_string()),
            ..ItemMeta::default()
        };
        let lines = item_lines_with(horn, Some(&call), false);
        assert_eq!(lines[1].text, "Call");
        assert_eq!(lines[1].color, color::GRAY);

        let hidden = ItemMeta {
            instrument: Some("minecraft:dream_goat_horn".to_string()),
            hide_flags: HIDE_ADDITIONAL,
            ..ItemMeta::default()
        };
        let lines = item_lines_with(horn, Some(&hidden), false);
        assert!(lines.iter().any(|l| l.text == "Dream"), "{lines:?}");
    }

    /// Boussole magnétisée : nom `item.minecraft.lodestone_compass` et reflet
    /// `CompassItem.isFoil` (déduit du `ItemMeta`, plus d'un booléen séparé).
    #[test]
    fn boussole_magnetisee_nom_et_reflet() {
        init();
        let compass = ItemStack::new_item(
            crate::minecraft_data::item_id_u16("compass").unwrap(),
            1,
        );
        let mut meta = ItemMeta::new();
        meta.set_lodestone([1, 100, 2], "minecraft:overworld");
        let lines = item_lines_with(compass, Some(&meta), false);
        let expected = if lang("item.minecraft.lodestone_compass").is_empty() {
            "Lodestone Compass".to_string()
        } else {
            lang("item.minecraft.lodestone_compass").to_string()
        };
        assert_eq!(lines[0].text, expected);
        assert!(crate::render::entity::glint::is_foil(Some("compass"), Some(&meta)));
        assert!(!crate::render::entity::glint::is_foil(
            Some("compass"),
            Some(&ItemMeta::new())
        ));
        // La boussole ordinaire garde son nom.
        let plain = item_lines_with(compass, None, false);
        assert_eq!(
            plain[0].text,
            crate::ui::container::stack_display_name(compass)
        );
    }

    #[test]
    fn lore_affiche_en_violet_apres_enchantements_avant_incassable() {
        init();
        let sword = item("diamond_sword");
        let meta = ItemMeta {
            enchantments: vec![crate::minecraft_data::EnchantmentInstance::new("sharpness", 2)],
            lore: vec!["Ligne 1".to_string(), "Ligne 2".to_string()],
            unbreakable: true,
            ..ItemMeta::default()
        };
        let lines = item_lines_with(sword, Some(&meta), false);
        let pos_sharp = lines.iter().position(|l| l.text == "Sharpness II").unwrap();
        let pos_l1 = lines.iter().position(|l| l.text == "Ligne 1").unwrap();
        let pos_l2 = lines.iter().position(|l| l.text == "Ligne 2").unwrap();
        let pos_unbreak = lines.iter().position(|l| l.text == "Unbreakable").unwrap();
        assert!(pos_sharp < pos_l1 && pos_l1 < pos_l2 && pos_l2 < pos_unbreak);
        assert_eq!(lines[pos_l1].color, color::DARK_PURPLE);
        assert_eq!(lines[pos_l2].color, color::DARK_PURPLE);
    }
}
