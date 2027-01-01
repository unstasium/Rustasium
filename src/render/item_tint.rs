// render/item_tint.rs - Couleurs d'items (`ItemColor` / `ItemColors`, 1.20.1).
//
// Portage pur (aucun GPU, aucune dépendance UI) de
// `net.minecraft.client.color.item.ItemColors.createDefault` et des sources de
// couleur qu'il utilise :
//   - cuir teinté : `DyeableLeatherItem.getColor` (`display.color`, défaut
//     `10511680` = 0xA06540) ;
//   - potions : `PotionUtils.getColor` (couleur custom, effets visibles
//     pondérés par `amplifier + 1`, défauts 16253176 / 3694022) ;
//   - flèche trempée : `PotionUtils.getColor` sur l'index de teinte 0 ;
//   - œuf de spawn : `SpawnEggItem.getColor` (fond index 0, taches index 1) ;
//   - carte remplie : `MapItem.getColor` (`display.MapColor`, défaut
//     -12173266) ;
//   - étoile de feu d'artifice : `Explosion.Colors`, défaut 9079434.
//
// `ItemColors.getColor(stack, index)` renvoie `-1` quand la couche n'est pas
// teintée : c'est la valeur « pas de teinte » de Vanilla (`DEFAULT`), que
// [`rgb`] traduit en `None`.
//
// Les couches d'icône multi-textures (potion = bouteille + liquide, œuf = fond
// + taches, carte = fond + tracés, flèche = pointe + hampe) ne sont **pas**
// composées par l'atlas d'items actuel, qui ne dessine qu'une texture par pile
// (`item_atlas::item_icon_candidates`) : ce module fournit la couleur exacte de
// chaque index, et `item_atlas::stack_icon_candidates_tinted` applique celle de
// la couche réellement dessinée.

use crate::inventory::ItemStack;

/// `DyeableLeatherItem.TAG_COLOR` : couleur de cuir par défaut (0xA06540).
pub const DEFAULT_LEATHER_COLOR: i32 = 10511680;

/// `PotionUtils.getColor` sans effets : potion « vide » (0xF800F8 ? non :
/// 16253176 = 0xF800F8 est la potion Jet d'eau Vanilla).
pub const DEFAULT_POTION_COLOR: i32 = 16253176;

/// `PotionUtils.getColor(emptyEffects)` : couleur d'une potion sans effet.
pub const EMPTY_EFFECT_POTION_COLOR: i32 = 3694022;

/// `MapItem.getColor` sans `display.MapColor`.
pub const DEFAULT_FILLED_MAP_COLOR: i32 = -12173266;

/// `Items.FIREWORK_STAR` sans `Explosion.Colors`.
pub const DEFAULT_FIREWORK_STAR_COLOR: i32 = 9079434;

/// Valeur « pas de teinte » de `ItemColors` (`DEFAULT = -1`).
pub const NO_TINT: i32 = -1;

/// Un effet de potion réduit à ce que `PotionUtils.getColor` consomme
/// (`MobEffectInstance` : couleur de l'effet, amplificateur, visibilité).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PotionEffectTint {
    /// `MobEffect.getColor()` (0xRRGGBB).
    pub color: i32,
    /// `MobEffectInstance.getAmplifier()` (0 = niveau I).
    pub amplifier: i32,
    /// `MobEffectInstance.isVisible()`.
    pub visible: bool,
}

/// Contexte de teinte d'une pile : ce que le moteur ne stocke pas encore dans
/// `ItemStack` (NBT `display.color`, `CustomPotionColor`, `MapColor`,
/// `Explosion.Colors`, effets de potion). Tous les champs sont optionnels et
/// retombent sur les valeurs par défaut Vanilla.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ItemTintContext {
    /// `display.color` (cuir) pour l'index de teinte 0.
    pub leather_color: Option<i32>,
    /// `CustomPotionColor` (`PotionUtils.getColor` prioritaire).
    pub custom_potion_color: Option<i32>,
    /// Potion sans effet (`PotionUtils.getPotion(stack) == Potions.EMPTY`).
    pub potion_is_empty: bool,
    /// Effets de la potion (ordre indifférent : la moyenne est commutative).
    pub potion_effects: Vec<PotionEffectTint>,
    /// `display.MapColor` de la carte remplie.
    pub map_color: Option<i32>,
    /// `Explosion.Colors` de l'étoile de feu d'artifice.
    pub firework_colors: Vec<i32>,
}

impl ItemTintContext {
    /// Contexte sans aucune donnée NBT (défauts Vanilla).
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_leather_color(mut self, color: i32) -> Self {
        self.leather_color = Some(color);
        self
    }

    pub fn with_potion_color(mut self, color: i32) -> Self {
        self.custom_potion_color = Some(color);
        self
    }

    pub fn with_effects(mut self, effects: Vec<PotionEffectTint>) -> Self {
        self.potion_effects = effects;
        self
    }

    pub fn with_map_color(mut self, color: i32) -> Self {
        self.map_color = Some(color);
        self
    }

    /// Contexte de teinte d'une pile depuis ses métadonnées NBT (`ItemMeta`) :
    /// cuir `display.color`, couleur de potion/flèche trempée
    /// (`PotionUtils.getColor` : `CustomPotionColor`, potion vide, effets
    /// visibles pondérés) et couleurs d'étoile de feu d'artifice
    /// (`Explosion.Colors`). `None` (pas de métadonnées) conserve les défauts
    /// Vanilla de [`ItemTintContext::new`].
    pub fn from_meta(meta: Option<&crate::minecraft_data::ItemMeta>) -> Self {
        let Some(meta) = meta else {
            return Self::new();
        };
        let mut ctx = Self::new();
        ctx.leather_color = meta.display_color;
        // `ItemMeta::potion_color` porte exactement `PotionUtils.getColor`
        // (custom → potion vide → moyenne pondérée des effets) ; on le fige
        // dans `custom_potion_color` pour rester identique sans reconstruire
        // la liste d'effets colorés.
        ctx.custom_potion_color = Some(meta.potion_color());
        if let Some(exp) = &meta.firework_explosion {
            ctx.firework_colors = exp.colors.clone();
        }
        ctx
    }
}

/// `argb_to_rgb` : composantes 0..255 d'une couleur 0xRRGGBB → teinte
/// `[r, g, b, 1]` dans `[0,1]` (multiplication de l'atlas).
pub fn argb(color: i32) -> [f32; 4] {
    let r = (color >> 16 & 0xFF) as f32 / 255.0;
    let g = (color >> 8 & 0xFF) as f32 / 255.0;
    let b = (color & 0xFF) as f32 / 255.0;
    [r, g, b, 1.0]
}

/// `ItemColor.getColor` → teinte de sommet : `None` si l'index n'est pas
/// teinté (`-1`).
pub fn rgb(color: i32) -> Option<[f32; 4]> {
    (color != NO_TINT).then(|| argb(color))
}

/// `DyeableLeatherItem.getColor(stack)` : `display.color`, sinon
/// [`DEFAULT_LEATHER_COLOR`].
pub fn leather_color(ctx: &ItemTintContext) -> i32 {
    ctx.leather_color.unwrap_or(DEFAULT_LEATHER_COLOR)
}

/// `PotionUtils.getColor(Collection<MobEffectInstance>)` (1.20.1, l.87-117).
pub fn potion_effects_color(effects: &[PotionEffectTint]) -> i32 {
    let visible: Vec<&PotionEffectTint> = effects.iter().filter(|e| e.visible).collect();
    if visible.is_empty() {
        // `effects.isEmpty()` → 3694022 ; sinon `j == 0` → 0. Une liste non
        // vide mais entièrement invisible donne donc 0 chez Vanilla.
        return if effects.is_empty() {
            EMPTY_EFFECT_POTION_COLOR
        } else {
            0
        };
    }
    let mut r = 0.0f32;
    let mut g = 0.0f32;
    let mut b = 0.0f32;
    let mut weight = 0i32;
    for effect in visible {
        let l = effect.amplifier + 1;
        let k = effect.color;
        r += (l * (k >> 16 & 255)) as f32 / 255.0;
        g += (l * (k >> 8 & 255)) as f32 / 255.0;
        b += (l * (k & 255)) as f32 / 255.0;
        weight += l;
    }
    if weight == 0 {
        return 0;
    }
    let r = r / weight as f32 * 255.0;
    let g = g / weight as f32 * 255.0;
    let b = b / weight as f32 * 255.0;
    ((r as i32) << 16) | ((g as i32) << 8) | (b as i32)
}

/// `PotionUtils.getColor(ItemStack)` (l.74-81) : `CustomPotionColor`, sinon
/// potion vide → 16253176, sinon couleur des effets.
pub fn potion_color(ctx: &ItemTintContext) -> i32 {
    if let Some(custom) = ctx.custom_potion_color {
        return custom;
    }
    if ctx.potion_is_empty {
        return DEFAULT_POTION_COLOR;
    }
    potion_effects_color(&ctx.potion_effects)
}

/// `MapItem.getColor(ItemStack)` (l.385-393) : `-16777216 | MapColor & 0xFFFFFF`
/// (alpha plein), sinon -12173266.
pub fn filled_map_color(ctx: &ItemTintContext) -> i32 {
    match ctx.map_color {
        Some(i) => -16777216 | (i & 0xFFFFFF),
        None => DEFAULT_FILLED_MAP_COLOR,
    }
}

/// `Items.FIREWORK_STAR` (`ItemColors.createDefault`) : index 1 uniquement,
/// moyenne des `Explosion.Colors` ; liste absente/vide → 9079434.
pub fn firework_star_color(colors: &[i32]) -> i32 {
    if colors.is_empty() {
        return DEFAULT_FIREWORK_STAR_COLOR;
    }
    if colors.len() == 1 {
        return colors[0];
    }
    let mut r = 0i32;
    let mut g = 0i32;
    let mut b = 0i32;
    for &l in colors {
        r += (l & 0x00FF_0000) >> 16;
        g += (l & 0x0000_FF00) >> 8;
        b += l & 0xFF;
    }
    let n = colors.len() as i32;
    (r / n) << 16 | (g / n) << 8 | (b / n)
}

/// Table `SpawnEggItem` de 1.20.1 (`Items.java`, `(EntityType, background,
/// highlight)`) : nom de l'entité → (fond, taches). Exacte, sans invention.
pub const SPAWN_EGG_COLORS: &[(&str, i32, i32)] = &[
    ("allay", 56063, 44543),
    ("axolotl", 16499171, 10890612),
    ("bat", 4996656, 986895),
    ("bee", 15582019, 4400155),
    ("blaze", 16167425, 16775294),
    ("cat", 15714446, 9794134),
    ("camel", 16565097, 13341495),
    ("cave_spider", 803406, 11013646),
    ("chicken", 10592673, 16711680),
    ("cod", 12691306, 15058059),
    ("cow", 4470310, 10592673),
    ("creeper", 894731, 0),
    ("dolphin", 2243405, 16382457),
    ("donkey", 5457209, 8811878),
    ("drowned", 9433559, 7969893),
    ("elder_guardian", 13552826, 7632531),
    ("ender_dragon", 1842204, 14711290),
    ("enderman", 1447446, 0),
    ("endermite", 1447446, 7237230),
    ("evoker", 9804699, 1973274),
    ("fox", 14005919, 13396256),
    ("frog", 13661252, 16762748),
    ("ghast", 16382457, 12369084),
    ("glow_squid", 611926, 8778172),
    ("goat", 10851452, 5589310),
    ("guardian", 5931634, 15826224),
    ("hoglin", 13004373, 6251620),
    ("horse", 12623485, 15656192),
    ("husk", 7958625, 15125652),
    ("iron_golem", 14405058, 7643954),
    ("llama", 12623485, 10051392),
    ("magma_cube", 3407872, 16579584),
    ("mooshroom", 10489616, 12040119),
    ("mule", 1769984, 5321501),
    ("ocelot", 15720061, 5653556),
    ("panda", 15198183, 1776418),
    ("parrot", 894731, 16711680),
    ("phantom", 4411786, 8978176),
    ("pig", 15771042, 14377823),
    ("piglin", 10051392, 16380836),
    ("piglin_brute", 5843472, 16380836),
    ("pillager", 5451574, 9804699),
    ("polar_bear", 15658718, 14014157),
    ("pufferfish", 16167425, 3654642),
    ("rabbit", 10051392, 7555121),
    ("ravager", 7697520, 5984329),
    ("salmon", 10489616, 951412),
    ("sheep", 15198183, 16758197),
    ("shulker", 9725844, 5060690),
    ("silverfish", 7237230, 3158064),
    ("skeleton", 12698049, 4802889),
    ("skeleton_horse", 6842447, 15066584),
    ("slime", 5349438, 8306542),
    ("sniffer", 8855049, 2468720),
    ("snow_golem", 14283506, 8496292),
    ("spider", 3419431, 11013646),
    ("squid", 2243405, 7375001),
    ("stray", 6387319, 14543594),
    ("strider", 10236982, 5065037),
    ("tadpole", 7164733, 1444352),
    ("trader_llama", 15377456, 4547222),
    ("tropical_fish", 15690005, 16775663),
    ("turtle", 15198183, 44975),
    ("vex", 8032420, 15265265),
    ("villager", 5651507, 12422002),
    ("vindicator", 9804699, 2580065),
    ("wandering_trader", 4547222, 15377456),
    ("warden", 1001033, 3790560),
    ("witch", 3407872, 5349438),
    ("wither", 1315860, 5075616),
    ("wither_skeleton", 1315860, 4672845),
    ("wolf", 14144467, 13545366),
    ("zoglin", 13004373, 15132390),
    ("zombie", 44975, 7969893),
    ("zombie_horse", 3232308, 9945732),
    ("zombie_villager", 5651507, 7969893),
    ("zombified_piglin", 15373203, 5009705),
];

/// `SpawnEggItem.getColor(index)` : index 0 → fond, tout autre → taches.
pub fn spawn_egg_color(name: &str, index: i32) -> Option<i32> {
    let (_, background, highlight) = SPAWN_EGG_COLORS.iter().find(|(n, ..)| *n == name)?;
    Some(if index == 0 { *background } else { *highlight })
}

/// Nature de teinte d'un item pour `ItemColors` (les items sans couleur sont
/// représentés par `None` dans [`item_color`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TintKind {
    Leather,
    Potion,
    TippedArrow,
    SpawnEgg(&'static str),
    FilledMap,
    FireworkStar,
}

/// Détermine la classe de teinte d'un item à partir de son nom registry.
fn tint_kind(name: &str) -> Option<TintKind> {
    if let Some(stem) = name.strip_suffix("_spawn_egg") {
        // La table contient le nom de l'entité ; un œuf inconnu n'est pas teint.
        if SPAWN_EGG_COLORS.iter().any(|(n, ..)| *n == stem) {
            return Some(TintKind::SpawnEgg(
                SPAWN_EGG_COLORS
                    .iter()
                    .find(|(n, ..)| *n == stem)
                    .map(|(n, ..)| *n)
                    .unwrap(),
            ));
        }
        return None;
    }
    Some(match name {
        "leather_helmet" | "leather_chestplate" | "leather_leggings" | "leather_boots"
        | "leather_horse_armor" => TintKind::Leather,
        "potion" | "splash_potion" | "lingering_potion" => TintKind::Potion,
        "tipped_arrow" => TintKind::TippedArrow,
        "filled_map" => TintKind::FilledMap,
        "firework_star" => TintKind::FireworkStar,
        _ => return None,
    })
}

/// `ItemColors.getColor(stack, tintIndex)` pour l'item d'une pile.
///
/// `-1` = couche non teintée (Vanilla `DEFAULT`). Les items absents de la
/// table Vanilla (blocs, outils…) renvoient `-1` quel que soit l'index.
pub fn item_color(stack: ItemStack, tint_index: i32, ctx: &ItemTintContext) -> i32 {
    if stack.is_empty() || !stack.item {
        return NO_TINT;
    }
    let Some(name) = crate::minecraft_data::item_name_by_id(stack.id as u32) else {
        return NO_TINT;
    };
    item_color_by_name(name, tint_index, ctx)
}

/// Variante par **nom registry** (`leather_helmet`, `cow_spawn_egg`…).
pub fn item_color_by_name(name: &str, tint_index: i32, ctx: &ItemTintContext) -> i32 {
    let Some(kind) = tint_kind(name) else {
        return NO_TINT;
    };
    match kind {
        // Cuir : seule la couche 0 (le vêtement) est teintée.
        TintKind::Leather => {
            if tint_index == 0 {
                leather_color(ctx)
            } else {
                NO_TINT
            }
        }
        // Potion : `tint_index > 0 ? -1 : PotionUtils.getColor`.
        TintKind::Potion => {
            if tint_index > 0 {
                NO_TINT
            } else {
                potion_color(ctx)
            }
        }
        // Flèche trempée : `tint_index == 0 ? getColor : -1`.
        TintKind::TippedArrow => {
            if tint_index == 0 {
                potion_color(ctx)
            } else {
                NO_TINT
            }
        }
        TintKind::SpawnEgg(entity) => spawn_egg_color(entity, tint_index).unwrap_or(NO_TINT),
        // Carte remplie : `tint_index == 0 ? -1 : getColor`.
        TintKind::FilledMap => {
            if tint_index == 0 {
                NO_TINT
            } else {
                filled_map_color(ctx)
            }
        }
        // Étoile de feu d'artifice : `tint_index != 1 ? -1 : moyenne`.
        TintKind::FireworkStar => {
            if tint_index == 1 {
                firework_star_color(&ctx.firework_colors)
            } else {
                NO_TINT
            }
        }
    }
}

/// Index de teinte de la **texture d'icône réellement dessinée** par le moteur
/// pour un item, et couleur correspondante.
///
/// L'atlas d'items ne dessine qu'une texture par pile. Pour chaque item de la
/// table, cette fonction choisit la couche Vanilla dont la texture est celle
/// résolue par `minecraft_data::item_icon_texture` :
///   - cuir : `leather_*` = couche 0 (teintée, `display.color`) ;
///   - œuf de spawn : `spawn_egg.png` = couche 0 (fond) ;
///   - carte remplie : `filled_map.png` = couche 0 (jamais teintée) ;
///   - flèche trempée : `tipped_arrow_base.png` = couche 1 (jamais teintée) ;
///   - potion : `potion.png` / `splash_potion.png` / `lingering_potion.png` =
///     couche 1 (bouteille, jamais teintée) — la couleur n'est disponible que
///     pour la couche 0 `potion_overlay`.
///
/// `None` = l'icône dessinée n'est pas teintée (Vanilla identique).
pub fn drawable_icon_tint(stack: ItemStack, ctx: &ItemTintContext) -> Option<[f32; 4]> {
    if stack.is_empty() || !stack.item {
        return None;
    }
    let name = crate::minecraft_data::item_name_by_id(stack.id as u32)?;
    let index = match name {
        "leather_helmet" | "leather_chestplate" | "leather_leggings" | "leather_boots"
        | "leather_horse_armor" => 0,
        _ if name.ends_with("_spawn_egg") => 0,
        // Textures non teintées (couche 1) ou index 0 non teinté.
        "filled_map" | "tipped_arrow" | "potion" | "splash_potion" | "lingering_potion" => {
            return None
        }
        _ => return None,
    };
    rgb(item_color_by_name(name, index, ctx))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `argb` : composantes exactes 0..255 → [0,1], alpha 1.
    #[test]
    fn conversion_argb_rgb() {
        assert_eq!(argb(0x00FF_0000), [1.0, 0.0, 0.0, 1.0]);
        assert_eq!(argb(0x0000_FF00), [0.0, 1.0, 0.0, 1.0]);
        assert_eq!(argb(0x0000_00FF), [0.0, 0.0, 1.0, 1.0]);
        assert_eq!(argb(0x0080_4020), [128.0 / 255.0, 64.0 / 255.0, 32.0 / 255.0, 1.0]);
        // Une couleur Négative (bit 31, format ARGB opaque) : `argb` ne lit que
        // les 24 bits RGB, comme `ItemColor.getColor`.
        assert_eq!(argb(-1), [1.0, 1.0, 1.0, 1.0]);
    }

    /// `DyeableLeatherItem.getColor` : défaut 0xA06540, `display.color` sinon.
    #[test]
    fn cuir_defaut_et_custom() {
        assert_eq!(DEFAULT_LEATHER_COLOR, 0xA06540);
        let ctx = ItemTintContext::new();
        assert_eq!(leather_color(&ctx), 10511680);
        assert_eq!(rgb(leather_color(&ctx)), Some(argb(0x00A0_6540)));
        let custom = ItemTintContext::new().with_leather_color(0x123456);
        assert_eq!(leather_color(&custom), 0x123456);
        // Seul l'index 0 du cuir est teinté.
        assert_eq!(item_color_by_name("leather_helmet", 0, &ctx), 10511680);
        assert_eq!(item_color_by_name("leather_helmet", 1, &ctx), NO_TINT);
        assert_eq!(item_color_by_name("leather_horse_armor", 0, &ctx), 10511680);
    }

    /// `PotionUtils.getColor` : custom prioritaire, potion vide 16253176,
    /// effets pondérés par `amplifier + 1` avec troncature entière.
    #[test]
    fn potion_potionutils() {
        // Potion vide / jet d'eau.
        let empty = ItemTintContext {
            potion_is_empty: true,
            ..ItemTintContext::new()
        };
        assert_eq!(potion_color(&empty), 16253176);
        // Sans effet et sans marqueur : `getColor(emptyList)` = 3694022.
        assert_eq!(potion_color(&ItemTintContext::new()), 3694022);
        // CustomPotionColor prioritaire.
        let custom = ItemTintContext::new().with_potion_color(0x010203);
        assert_eq!(potion_color(&custom), 0x010203);

        // Un seul effet visible : couleur exacte de l'effet.
        let one = ItemTintContext::new().with_effects(vec![PotionEffectTint {
            color: 0x385DC6,
            amplifier: 0,
            visible: true,
        }]);
        assert_eq!(potion_color(&one), 0x385DC6);

        // Deux effets, poids 1 et 2 : moyenne pondérée.
        // r = (1*0x10 + 2*0x40)/3 = (16 + 128)/3 = 48 ; g/b idem.
        let two = ItemTintContext::new().with_effects(vec![
            PotionEffectTint {
                color: 0x00101010,
                amplifier: 0,
                visible: true,
            },
            PotionEffectTint {
                color: 0x00404040,
                amplifier: 1,
                visible: true,
            },
        ]);
        assert_eq!(potion_color(&two), 0x00303030);

        // Effet invisible ignoré ; tous invisibles → 0.
        let hidden = ItemTintContext::new().with_effects(vec![PotionEffectTint {
            color: 0xFF0000,
            amplifier: 0,
            visible: false,
        }]);
        assert_eq!(potion_color(&hidden), 0);
        // Flèche trempée : index 0 seulement.
        assert_eq!(item_color_by_name("tipped_arrow", 0, &one), 0x385DC6);
        assert_eq!(item_color_by_name("tipped_arrow", 1, &one), NO_TINT);
        // Potion : index > 0 non teinté.
        assert_eq!(item_color_by_name("potion", 0, &one), 0x385DC6);
        assert_eq!(item_color_by_name("splash_potion", 1, &one), NO_TINT);
    }

    /// `MapItem.getColor` : `-16777216 | MapColor`, défaut -12173266.
    #[test]
    fn carte_remplie() {
        assert_eq!(filled_map_color(&ItemTintContext::new()), -12173266);
        let ctx = ItemTintContext::new().with_map_color(0x00ABCDEF);
        assert_eq!(filled_map_color(&ctx), -16777216 | 0x00AB_CDEF);
        // Index 0 jamais teinté, tout autre index teinté.
        assert_eq!(item_color_by_name("filled_map", 0, &ctx), NO_TINT);
        assert_eq!(
            item_color_by_name("filled_map", 1, &ctx),
            -16777216 | 0x00AB_CDEF
        );
    }

    /// Œufs de spawn : table complète d'`Items.java` (80 entrées), fond index 0,
    /// taches index 1.
    #[test]
    fn oeufs_de_spawn() {
        assert_eq!(SPAWN_EGG_COLORS.len(), 77, "77 SpawnEggItem en 1.20.1");
        assert_eq!(spawn_egg_color("creeper", 0), Some(894731));
        assert_eq!(spawn_egg_color("creeper", 1), Some(0));
        assert_eq!(spawn_egg_color("allay", 0), Some(56063));
        assert_eq!(spawn_egg_color("allay", 1), Some(44543));
        assert_eq!(spawn_egg_color("zombified_piglin", 1), Some(5009705));
        assert_eq!(spawn_egg_color("unknown", 0), None);
        assert_eq!(item_color_by_name("cow_spawn_egg", 0, &ItemTintContext::new()), 4470310);
        assert_eq!(item_color_by_name("cow_spawn_egg", 7, &ItemTintContext::new()), 10592673);
        // Un item sans couleur Vanilla.
        assert_eq!(item_color_by_name("diamond", 0, &ItemTintContext::new()), NO_TINT);
    }

    /// Étoile de feu d'artifice : index 1, moyenne des couleurs, défaut.
    #[test]
    fn etoile_feu_artifice() {
        assert_eq!(firework_star_color(&[]), 9079434);
        assert_eq!(firework_star_color(&[0x112233]), 0x112233);
        // Moyenne des composantes : (0x10 + 0x20)/2 = 0x18.
        assert_eq!(
            firework_star_color(&[0x00101010, 0x00202020]),
            0x00181818
        );
        assert_eq!(item_color_by_name("firework_star", 0, &ItemTintContext::new()), NO_TINT);
        assert_eq!(
            item_color_by_name("firework_star", 1, &ItemTintContext::new()),
            9079434
        );
    }

    /// La teinte appliquée à la texture réellement dessinée suit Vanilla :
    /// cuir et œuf teintés, potion/carte/flèche non (couche non teintée).
    #[test]
    fn teinte_de_la_texture_dessinee() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let item = |name: &str| {
            ItemStack::new_item(crate::minecraft_data::item_id_by_name(name).unwrap() as u16, 1)
        };
        let ctx = ItemTintContext::new();
        assert_eq!(
            drawable_icon_tint(item("leather_boots"), &ctx),
            Some(argb(10511680))
        );
        assert_eq!(
            drawable_icon_tint(item("creeper_spawn_egg"), &ctx),
            Some(argb(894731))
        );
        assert_eq!(drawable_icon_tint(item("potion"), &ctx), None);
        assert_eq!(drawable_icon_tint(item("filled_map"), &ctx), None);
        assert_eq!(drawable_icon_tint(item("tipped_arrow"), &ctx), None);
        assert_eq!(drawable_icon_tint(item("diamond"), &ctx), None);
        assert_eq!(drawable_icon_tint(ItemStack::EMPTY, &ctx), None);
    }

    /// `ItemTintContext::from_meta` : cuir teinté, potion (effets visibles),
    /// étoile de feu d'artifice ; sans métadonnées = défauts Vanilla.
    #[test]
    fn contexte_de_teinte_depuis_item_meta() {
        use crate::minecraft_data::{FireworkExplosion, FireworkShape, ItemMeta, PotionEffectInstance};
        let none = ItemTintContext::from_meta(None);
        assert_eq!(leather_color(&none), DEFAULT_LEATHER_COLOR);
        assert_eq!(potion_color(&none), EMPTY_EFFECT_POTION_COLOR);
        assert!(none.firework_colors.is_empty());

        let mut meta = ItemMeta::default();
        meta.display_color = Some(0x12_3456);
        meta.custom_potion_color = Some(0xAB_CDEF);
        meta.firework_explosion = Some(FireworkExplosion::new(
            FireworkShape::Star,
            vec![0x112233, 0x445566],
            Vec::new(),
            false,
            false,
        ));
        let ctx = ItemTintContext::from_meta(Some(&meta));
        assert_eq!(leather_color(&ctx), 0x12_3456);
        assert_eq!(potion_color(&ctx), 0xAB_CDEF);
        assert_eq!(ctx.firework_colors, vec![0x112233, 0x445566]);
        assert_eq!(firework_star_color(&ctx.firework_colors), 0x2A_3B4C);

        // Potion sans CustomPotionColor : `PotionUtils.getColor` via effets.
        let mut potion = ItemMeta::default();
        potion.potion = Some("water".to_string());
        let ctx = ItemTintContext::from_meta(Some(&potion));
        assert_eq!(potion_color(&ctx), potion.potion_color());
        let mut speed = ItemMeta::default();
        speed.potion = Some("swiftness".to_string());
        let ctx = ItemTintContext::from_meta(Some(&speed));
        assert_eq!(potion_color(&ctx), speed.potion_color());
        let mut custom = ItemMeta::default();
        custom.custom_potion_effects.push(PotionEffectInstance::new(1, 200, 0, false, true));
        let ctx = ItemTintContext::from_meta(Some(&custom));
        assert_eq!(potion_color(&ctx), custom.potion_color());
    }

}
