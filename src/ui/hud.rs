// ui/hud.rs — HUD in-game (hotbar, cœurs, armure, faim, air), chat, debug (F3), liste des joueurs (Tab).
use crate::command::components::TextSegment;
use crate::entity::boss::{BossBarColor, BossBarOverlay, BossBarState};
use crate::entity::breath::{Breath, BubbleState};
use crate::entity::effect::{ActiveEffect, ActiveEffects};
use crate::entity::experience::Experience;
use crate::entity::health::PLAYER_MAX_HEALTH;
use crate::entity::hunger::{FoodData, MAX_FOOD};
use crate::inventory::{Inventory, ItemStack, HOTBAR_SIZE};
use crate::render::gui::GuiRenderer;
use crate::ui::container::draw_stack_count;
use crate::ui::WHITE;

/// Nombre d'icônes par barre (cœurs / faim / armure / air) —
/// `Gui.renderPlayerHealth`.
pub const BAR_ICONS: usize = 10;
/// Seuil de faim de la secousse du HUD (`foodLevel ≤ 6`).
pub const SHAKE_FOOD_LEVEL: i32 = 6;

/// Largeur/position Vanilla de la barre d'XP (182×5 GUI, au-dessus de la hotbar).
pub const XP_BAR_WIDTH: f32 = 182.0;
pub const XP_BAR_HEIGHT: f32 = 5.0;
/// Espace entre le bas de la barre d'XP et le haut de la hotbar (GUI px).
pub const XP_BAR_GAP: f32 = 2.0;
/// Hotbar : hauteur Vanilla 22, collée au bas de l'écran
/// (`Gui.renderHotbar` : `screenHeight - 22`).
pub const HOTBAR_HEIGHT: f32 = 22.0;
pub const HOTBAR_BOTTOM_MARGIN: f32 = 0.0;

// ── Indicateur d'attaque (`AttackIndicatorStatus`, `Gui.renderCrosshair` /
//    `Gui.renderHotbar`, 1.20.1) ────────────────────────────────────────────
/// `AttackIndicatorStatus` : 0 = OFF, 1 = CROSSHAIR, 2 = HOTBAR
/// (`Options.attackIndicator`, défaut CROSSHAIR).
pub const ATTACK_INDICATOR_OFF: usize = 0;
pub const ATTACK_INDICATOR_CROSSHAIR: usize = 1;
pub const ATTACK_INDICATOR_HOTBAR: usize = 2;

/// État de l'indicateur d'attaque pour une frame (aucun GPU) : option,
/// progression du coup et cible vivante.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AttackIndicatorState {
    /// Valeur de `AttackIndicatorStatus` (`Options.attackIndicator`).
    pub mode: usize,
    /// `LocalPlayer.getAttackStrengthScale(0.0)` : 0 = coup à l'instant,
    /// 1 = arme rechargée.
    pub strength: f32,
    /// `getCurrentItemAttackStrengthDelay()` en ticks.
    pub delay: f32,
    /// `crosshairPickEntity instanceof LivingEntity && isAlive()`.
    pub pick_living: bool,
    /// `mainHand == LEFT` (`Options.mainHand`), inverse le côté hotbar.
    pub main_hand_left: bool,
}

impl Default for AttackIndicatorState {
    fn default() -> Self {
        Self {
            mode: ATTACK_INDICATOR_CROSSHAIR,
            strength: 1.0,
            delay: 5.0,
            pick_living: false,
            main_hand_left: false,
        }
    }
}

/// Barres de l'indicateur d'attaque de la hotbar (`Gui.renderHotbar`) :
/// fond 18×18 à `(k2, j2)`, remplissage vertical 18×`l1` à
/// `(k2, j2 + 18 − l1)` avec `l1 = (int)(f × 19)`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HotbarAttackLayout {
    /// Destination écran du fond (`icons.png` (0, 94)).
    pub background: [f32; 4],
    /// Destination écran du remplissage `(18, 112 − l1, 18, l1)`.
    pub progress: Option<[f32; 4]>,
    /// Rect source du remplissage, en pixels d'`icons.png`.
    pub progress_src: [f32; 4],
}

/// Géométrie pure de l'indicateur de hotbar (aucun GPU).
///
/// `f = getAttackStrengthScale(0.0)` ; rien si `f >= 1` (rechargé). La barre
/// est à gauche de la hotbar pour `mainHand = RIGHT` (`i − 91 − 22`), sinon à
/// droite (`i + 91 + 6`), avec `i = (screenWidth − 182) / 2` en GUI px.
pub fn hotbar_attack_layout(
    width: f32,
    height: f32,
    scale: f32,
    strength: f32,
    main_hand_left: bool,
) -> Option<HotbarAttackLayout> {
    let f = strength.clamp(0.0, 1.0);
    if f >= 1.0 {
        return None;
    }
    let i = (width / scale - 182.0) / 2.0;
    let k2 = if main_hand_left {
        i + 91.0 + 6.0
    } else {
        i - 91.0 - 22.0
    };
    let j2 = height / scale - 20.0;
    let l1 = (f * 19.0) as i32 as f32;
    let background = [k2 * scale, j2 * scale, 18.0 * scale, 18.0 * scale];
    let progress = if l1 > 0.0 {
        Some([
            k2 * scale,
            (j2 + 18.0 - l1) * scale,
            18.0 * scale,
            l1 * scale,
        ])
    } else {
        None
    };
    Some(HotbarAttackLayout {
        background,
        progress,
        progress_src: [18.0, 112.0 - l1, 18.0, l1],
    })
}

/// Indicateur autour du viseur (`Gui.renderCrosshair`) : icône pleine quand
/// une entité vivante est visée avec l'arme rechargée et un délai > 5 ticks ;
/// sinon barre horizontale de progression sous le viseur.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum CrosshairAttackLayout {
    /// Icône pleine 16×16 (`icons.png` (68, 94)).
    Full([f32; 4]),
    /// Fond 16×4 (`icons.png` (36, 94)) + remplissage 16×`l`
    /// (`icons.png` (52, 94)) avec `l = (int)(f × 17)`.
    Progress {
        background: [f32; 4],
        progress: Option<[f32; 4]>,
        progress_src: [f32; 4],
    },
}

/// Géométrie pure de l'indicateur du viseur (aucun GPU).
///
/// `k = screenWidth / 2 − 8`, `j = screenHeight / 2 − 7 + 16` (GUI px).
pub fn crosshair_attack_layout(
    width: f32,
    height: f32,
    scale: f32,
    strength: f32,
    delay: f32,
    pick_living: bool,
) -> Option<CrosshairAttackLayout> {
    let f = strength.clamp(0.0, 1.0);
    let k = (width / scale) / 2.0 - 8.0;
    let j = (height / scale) / 2.0 - 7.0 + 16.0;
    if pick_living && f >= 1.0 && delay > 5.0 {
        return Some(CrosshairAttackLayout::Full([
            k * scale,
            j * scale,
            16.0 * scale,
            16.0 * scale,
        ]));
    }
    if f >= 1.0 {
        return None;
    }
    let l = (f * 17.0) as i32 as f32;
    let background = [k * scale, j * scale, 16.0 * scale, 4.0 * scale];
    let progress = if l > 0.0 {
        Some([k * scale, j * scale, l * scale, 4.0 * scale])
    } else {
        None
    };
    Some(CrosshairAttackLayout::Progress {
        background,
        progress,
        progress_src: [52.0, 94.0, l, 4.0],
    })
}

/// Dessine l'indicateur d'attaque du viseur (`Gui.renderCrosshair`, branche
/// `AttackIndicatorStatus.CROSSHAIR`). À appeler avec le viseur visible.
pub fn draw_crosshair_attack_indicator(
    gui: &mut GuiRenderer,
    scale: f32,
    state: &AttackIndicatorState,
) {
    if state.mode != ATTACK_INDICATOR_CROSSHAIR {
        return;
    }
    let (w, h) = gui.screen;
    match crosshair_attack_layout(w, h, scale, state.strength, state.delay, state.pick_living) {
        Some(CrosshairAttackLayout::Full(dst)) => gui.draw_region(
            "minecraft_textures_gui_icons",
            dst,
            [68.0, 94.0, 16.0, 16.0],
            WHITE,
        ),
        Some(CrosshairAttackLayout::Progress {
            background,
            progress,
            progress_src,
        }) => {
            gui.draw_region(
                "minecraft_textures_gui_icons",
                background,
                [36.0, 94.0, 16.0, 4.0],
                WHITE,
            );
            if let Some(dst) = progress {
                gui.draw_region(
                    "minecraft_textures_gui_icons",
                    dst,
                    progress_src,
                    WHITE,
                );
            }
        }
        None => {}
    }
}

/// Dessine l'indicateur d'attaque de la hotbar (`Gui.renderHotbar`, branche
/// `AttackIndicatorStatus.HOTBAR`).
fn draw_hotbar_attack_indicator(
    gui: &mut GuiRenderer,
    scale: f32,
    state: &AttackIndicatorState,
) {
    if state.mode != ATTACK_INDICATOR_HOTBAR {
        return;
    }
    let (w, h) = gui.screen;
    if let Some(layout) =
        hotbar_attack_layout(w, h, scale, state.strength, state.main_hand_left)
    {
        gui.draw_region(
            "minecraft_textures_gui_icons",
            layout.background,
            [0.0, 94.0, 18.0, 18.0],
            WHITE,
        );
        if let Some(dst) = layout.progress {
            gui.draw_region(
                "minecraft_textures_gui_icons",
                dst,
                layout.progress_src,
                WHITE,
            );
        }
    }
}
/// Nombre maximal d'icônes d'effets affichées (évite le chevauchement).
pub const MAX_EFFECT_LINES: usize = 8;

/// Taille Vanilla d'une icône d'effet (`Gui.renderEffects`, 1.20.1) : 24×24 GUI px.
pub const EFFECT_ICON_SIZE: f32 = 24.0;
/// Espacement entre deux icônes, et marge droite/haut : 1 GUI px.
pub const EFFECT_ICON_SPACING: f32 = 1.0;
/// Taille source des PNG `textures/mob_effect/*.png` en 1.20.1 (18×18,
/// agrandis à 24×24 à l'écran comme Vanilla).
pub const EFFECT_TEXTURE_SIZE: f32 = 18.0;
/// Échelle du texte de durée : petit, comme Vanilla sur le badge.
pub const EFFECT_DURATION_SCALE: f32 = 0.5;

/// Sprites de la barre d'XP dans `assets/minecraft/textures/gui/icons.png`
/// (`Gui.renderExperienceBar`, 1.20.1) : fond `(0, 64, 182, 5)`, remplissage
/// `(0, 69, k, 5)` avec `k = floor(experienceProgress × 183)`.
pub const XP_BAR_REGION: &str = "minecraft_textures_gui_icons";
pub const XP_BAR_BG_SRC: [f32; 4] = [0.0, 64.0, 182.0, 5.0];
pub const XP_BAR_FILL_Y: f32 = 69.0;
/// Couleur du nombre de niveau (`drawString(..., 8453920)` = `0x80FF20`),
/// identique quel que soit le niveau ou la progression.
pub const XP_LEVEL_TEXT: [f32; 4] = [0x80 as f32 / 255.0, 1.0, 0x20 as f32 / 255.0, 1.0];

/// Type de cœur de `Gui.HeartType` (texture `icons.png`, 1.20.1).
///
/// `getX` : `16 + (index * 2 + demi + (clignotement && canBlink ? 2 : 0)) * 9`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HeartType {
    Container,
    Normal,
    Poisoned,
    Withered,
    Absorbing,
    Frozen,
}

impl HeartType {
    /// `HeartType.index` (`CONTAINER` traité à part dans `getX`).
    fn index(self) -> i32 {
        match self {
            HeartType::Container => 0,
            HeartType::Normal => 2,
            HeartType::Poisoned => 4,
            HeartType::Withered => 6,
            HeartType::Absorbing => 8,
            HeartType::Frozen => 9,
        }
    }

    /// `HeartType.canBlink` : seuls les cœurs « vivants » ont une texture de
    /// clignotement (les cœurs d'absorption et gelés n'en ont pas).
    fn can_blink(self) -> bool {
        matches!(
            self,
            HeartType::Normal | HeartType::Poisoned | HeartType::Withered
        )
    }

    /// `Gui.HeartType.getX(boolean half, boolean blink)` — abscisse exacte
    /// dans `icons.png`.
    pub fn texture_x(self, half: bool, blink: bool) -> f32 {
        let offset = if self == HeartType::Container {
            // `CONTAINER` ne lit que le second paramètre (`blink`).
            i32::from(blink)
        } else {
            i32::from(half) + if self.can_blink() && blink { 2 } else { 0 }
        };
        16.0 + (self.index() * 2 + offset) as f32 * 9.0
    }
}

/// État des cœurs pour une frame (`Gui.renderPlayerHealth` + `renderHearts`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PlayerHearts {
    /// `LivingEntity.getHealth` (fractionnaire).
    pub health: f32,
    /// `Attributes.MAX_HEALTH` (`20 + 4 × (amplifier + 1)` avec Health Boost).
    pub max_health: f32,
    /// `Gui.displayHealth` (PV entiers lissés, clignotement des dégâts).
    pub display_health: i32,
    /// `Mth.ceil(getAbsorptionAmount())` (cœurs jaunes).
    pub absorption: i32,
    /// `Gui.healthBlinkTime > tickCount && (…) / 3 % 2 == 1`.
    pub blink: bool,
    /// `player.hasEffect(MobEffects.REGENERATION)` : cœur qui saute de 2 px.
    pub regeneration: bool,
    /// `HeartType.forPlayer` (Poison → Wither → Frozen → Normal).
    pub kind: HeartType,
}

/// `Mth.ceil(player.getAbsorptionAmount())` : chaque niveau d'Absorption rend
/// `4 × (amplifier + 1)` points (`AbsoptionMobEffect.addAttributeModifiers`).
pub fn absorption_amount(effects: &ActiveEffects) -> i32 {
    effects
        .get("minecraft:absorption")
        .map_or(0, |e| 4 * (e.amplifier + 1))
}

/// `Attributes.MAX_HEALTH` : 20 de base + `4 × (amplifier + 1)` par niveau de
/// Health Boost (`AttributeModifier` de `HealthBoostMobEffect`).
pub fn max_health_with_effects(effects: &ActiveEffects) -> f32 {
    let boost = effects
        .get("minecraft:health_boost")
        .map_or(0, |e| 4 * (e.amplifier + 1));
    PLAYER_MAX_HEALTH + boost as f32
}

/// `Gui.HeartType.forPlayer` : Poison, puis Wither, puis Frozen
/// (`Player.isFullyFrozen()`, transmis par l'appelant), sinon Normal.
pub fn heart_type_for_effects(effects: &ActiveEffects, fully_frozen: bool) -> HeartType {
    if effects.get("minecraft:poison").is_some() {
        HeartType::Poisoned
    } else if effects.get("minecraft:wither").is_some() {
        HeartType::Withered
    } else if fully_frozen {
        HeartType::Frozen
    } else {
        HeartType::Normal
    }
}

/// `Gui.renderPlayerHealth` : `i2 = ceil((maxHealth + absorption) / 2 / 10)`
/// rangées de cœurs (la barre de faim reste sur la rangée du bas).
pub fn heart_rows(max_health: f32, absorption: i32) -> i32 {
    ((max_health.max(0.0) + absorption.max(0) as f32) / 2.0 / 10.0).ceil() as i32
}

/// `Gui.renderPlayerHealth` : `j2 = max(10 − (rows − 2), 3)` pixels GUI entre
/// deux rangées de cœurs.
pub fn heart_row_spacing(rows: i32) -> f32 {
    (10 - (rows - 2)).max(3) as f32
}

/// `Gui.renderPlayerHealth` : `j3 = tickCount % ceil(maxHealth + 5)` quand le
/// joueur a Régénération (cœur surélevé de 2 px dans `renderHearts`).
pub fn regeneration_heart_index(tick: i64, max_health: f32) -> i32 {
    let period = (max_health.max(0.0) + 5.0).ceil() as i64;
    if period <= 0 {
        0
    } else {
        tick.rem_euclid(period) as i32
    }
}

/// `renderHearts` : les cœurs tremblent quand `health + absorption ≤ 4`.
pub fn hearts_shake(health: i32, absorption: i32) -> bool {
    health + absorption <= 4
}

/// Décalages verticaux (`random.nextInt(2)`, 0..1) des cœurs pour un tick.
///
/// La graine est `tickCount * 312871` (`renderPlayerHealth`) et les tirages
/// suivent l'ordre de dessin Vanilla, de `i1 = total − 1` à `0`.
pub fn heart_shake_offsets(total: i32, active: bool, tick: i64) -> Vec<i32> {
    let total = total.max(0) as usize;
    let mut offsets = vec![0i32; total];
    if !active {
        return offsets;
    }
    let seed = (tick as i32).wrapping_mul(312_871) as i64;
    let mut rng = JavaRandom::new(seed);
    for offset in offsets.iter_mut().rev() {
        *offset = rng.next_int(2);
    }
    offsets
}

/// Alpha du nom d'item tenu (`Gui.renderSelectedItemName`) :
/// `l = (int)(timer × 256 / 10)`, plafonné à 255 ; 0 si le timer est épuisé.
pub fn selected_item_name_alpha(timer: i32) -> u8 {
    if timer <= 0 {
        return 0;
    }
    ((timer as f32 * 256.0 / 10.0) as i32).min(255) as u8
}

/// Le nom de l'item tenu est-il dessiné ? (`renderSelectedItemName` est appelé
/// hors spectateur, et seulement si `toolHighlightTimer > 0` et pile non vide.)
pub fn selected_item_name_visible(timer: i32, empty: bool, spectator: bool) -> bool {
    timer > 0 && !empty && !spectator
}

/// Géométrie du nom d'item tenu, en pixels physiques.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SelectedItemNameGeometry {
    /// Position du texte (`j`, `k` de `renderSelectedItemName`).
    pub x: f32,
    pub y: f32,
    /// Fond `fill(j − 2, k − 2, j + i + 2, k + 9 + 2)`.
    pub background: [f32; 4],
}

/// Calcule la position Vanilla : texte centré, `y = hauteur − 59` GUI px,
/// `+ 14` quand `!gameMode.canHurtPlayer()` (créatif/spectateur).
pub fn selected_item_name_geometry(
    screen_w: f32,
    screen_h: f32,
    scale: f32,
    text_width: f32,
    can_hurt: bool,
) -> SelectedItemNameGeometry {
    let gui_h = screen_h / scale;
    let y = (gui_h - 59.0 + if can_hurt { 0.0 } else { 14.0 }) * scale;
    let x = (screen_w - text_width) / 2.0;
    SelectedItemNameGeometry {
        x,
        y,
        background: [
            x - 2.0 * scale,
            y - 2.0 * scale,
            text_width + 4.0 * scale,
            13.0 * scale,
        ],
    }
}

/// `Gui.renderSelectedItemName` : nom de l'item tenu centré au-dessus de la
/// hotbar, alpha `timer × 256 / 10` (255 max), couleur de rareté.
///
/// `background` = opacité du fond (`options.getBackgroundColor(0)`) quand
/// l'option « Text Background » vaut « Everywhere » ; `None` en mode « Chat »
/// (valeur par défaut, fond entièrement transparent).
pub fn draw_selected_item_name(
    gui: &mut GuiRenderer,
    scale: f32,
    timer: i32,
    name: &str,
    color: [f32; 4],
    can_hurt: bool,
    background: Option<f32>,
) {
    let alpha = selected_item_name_alpha(timer);
    if alpha == 0 || name.is_empty() {
        return;
    }
    let text_w = gui.text_width(name, scale);
    let g = selected_item_name_geometry(gui.screen.0, gui.screen.1, scale, text_w, can_hurt);
    if let Some(opacity) = background {
        let a = (opacity * 255.0).clamp(0.0, 255.0) as u8;
        if a > 0 {
            gui.draw_rect(g.background, [0.0, 0.0, 0.0, a as f32 / 255.0]);
        }
    }
    gui.draw_text(
        name,
        g.x,
        g.y,
        scale,
        [color[0], color[1], color[2], alpha as f32 / 255.0],
    );
}

// ── Indicateur de sauvegarde automatique (`Gui.renderSavingIndicator` /
//    `Gui.tickAutosaveIndicator`, 1.20.1) ──────────────────────────────────

/// `Gui.AUTOSAVE_FADE_SPEED_FACTOR` : lissage 20 Hz de la valeur d'indicateur.
pub const AUTOSAVE_FADE_SPEED_FACTOR: f32 = 0.2;
/// `Gui.SAVING_TEXT` : clé de traduction du texte affiché en bas à droite.
pub const SAVING_TEXT_KEY: &str = "menu.savingLevel";
/// Repli `en_us` si les traductions ne sont pas chargées.
pub const SAVING_TEXT_FALLBACK: &str = "Saving world";

/// État de l'indicateur d'autosave (`Gui.autosaveIndicatorValue` et
/// `Gui.lastAutosaveIndicatorValue`). `saving` reflète
/// `MinecraftServer.isCurrentlySaving()`.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct AutosaveIndicator {
    value: f32,
    last_value: f32,
    saving: bool,
}

impl AutosaveIndicator {
    pub fn new() -> Self {
        Self::default()
    }

    /// Valeur courante (`Gui.autosaveIndicatorValue`).
    pub fn value(&self) -> f32 {
        self.value
    }

    /// Valeur au tick précédent (`Gui.lastAutosaveIndicatorValue`).
    pub fn last_value(&self) -> f32 {
        self.last_value
    }

    /// `MinecraftServer.isCurrentlySaving()`.
    pub fn is_saving(&self) -> bool {
        self.saving
    }

    pub fn set_saving(&mut self, saving: bool) {
        self.saving = saving;
    }

    /// `Gui.tickAutosaveIndicator` : mémorise l'ancienne valeur puis lisse vers
    /// `1` pendant une sauvegarde et vers `0` sinon, au facteur `0.2`.
    pub fn tick(&mut self) {
        let target = if self.saving { 1.0 } else { 0.0 };
        self.last_value = self.value;
        self.value += AUTOSAVE_FADE_SPEED_FACTOR * (target - self.value);
    }

    /// `Gui.renderSavingIndicator` : opacité `floor(255 × clamp(lerp(frameTime,
    /// last, value), 0, 1))` ; le texte n'est dessiné que si `alpha > 8`.
    pub fn alpha(&self, frame_time: f32) -> u8 {
        let t = frame_time.clamp(0.0, 1.0);
        let lerped = self.last_value + t * (self.value - self.last_value);
        (255.0 * lerped.clamp(0.0, 1.0)).floor() as u8
    }

    /// Remet l'indicateur à zéro (changement de monde).
    pub fn reset(&mut self) {
        *self = Self::default();
    }
}

/// Position en **pixels** du coin haut-gauche du texte « Saving world » :
/// `screenWidth − j − 10`, `screenHeight − 15` en unités GUI, multiplié par
/// `scale` (le `j` de Vanilla est la largeur du texte en GUI px, donc
/// `text_width_px = j × scale`).
pub fn saving_indicator_text_pos(
    screen_w: f32,
    screen_h: f32,
    scale: f32,
    text_width_px: f32,
) -> [f32; 2] {
    [
        screen_w - text_width_px - 10.0 * scale,
        screen_h - 15.0 * scale,
    ]
}

/// Texte « Saving world » dans la langue active (repli `en_us`).
fn saving_text() -> &'static str {
    let s = crate::minecraft_data::lang(SAVING_TEXT_KEY);
    if s.is_empty() {
        SAVING_TEXT_FALLBACK
    } else {
        s
    }
}

/// Dessine l'indicateur d'autosave (`Gui.renderSavingIndicator`) : texte blanc
/// avec ombre en bas à droite, alpha interpolé, seulement si l'option
/// `showAutosaveIndicator` est active et `alpha > 8`.
pub fn draw_saving_indicator(
    gui: &mut GuiRenderer,
    scale: f32,
    enabled: bool,
    indicator: &AutosaveIndicator,
    frame_time: f32,
) {
    if !enabled || (indicator.value() <= 0.0 && indicator.last_value() <= 0.0) {
        return;
    }
    let alpha = indicator.alpha(frame_time);
    if alpha <= 8 {
        return;
    }
    let text = saving_text();
    let text_w = gui.text_width(text, scale);
    let (sw, sh) = gui.screen;
    let [x, y] = saving_indicator_text_pos(sw, sh, scale, text_w);
    gui.draw_text(
        text,
        x,
        y,
        scale,
        [1.0, 1.0, 1.0, alpha as f32 / 255.0],
    );
}

/// Dessine le HUD in-game : hotbar, cœurs, armure, faim, air, sélection.
///
/// La barre de vie suit les PV réels (`PlayerHealth.health`, régénérés par
/// `FoodData`) et la barre de faim le `FoodData` du joueur : `foodLevel` entier
/// 0..20 en **demi-unités** (`Gui.renderPlayerHealth`), avec la **secousse**
/// basse-faim (offset aléatoire Vanilla, graine `tick * 312871`).
///
/// `armor_points` = `LivingEntity.getArmorValue` (somme des pièces équipées,
/// `Inventory::armor_points`) : 10 icônes d'armure 10 px GUI au-dessus des
/// cœurs (`k2 = k1 − (rows − 1) × j2 − 10`), rien si 0. `breath` = air
/// (`Entity.getAirSupply`) : 10 bulles 20 px au-dessus des cœurs
/// (`l2 = k1 − 20`), visibles seulement si les yeux sont dans l'eau ou l'air
/// entamé (`isEyeInFluid || air < max`).
pub fn draw_hud(
    gui: &mut GuiRenderer,
    inv: &Inventory,
    scale: f32,
    hearts: PlayerHearts,
    food: &FoodData,
    armor_points: i32,
    breath: &Breath,
    tick: i64,
    mode: crate::gamerules::GameMode,
    attack: &AttackIndicatorState,
) {
    // Spectateur : aucun HUD (`Gui.render` ne dessine pas la hotbar).
    if mode == crate::gamerules::GameMode::Spectator {
        return;
    }
    let (w, h) = gui.screen;

    // ── Hotbar (widgets.png : barre à (0,0) 182x22) ──
    let hb_w = 182.0 * scale;
    let hb_h = 22.0 * scale;
    let hb_x = (w - hb_w) / 2.0;
    // Vanilla : hotbar à `screenHeight - 22` GUI px.
    let hb_y = h - hb_h;
    gui.draw_region(
        "minecraft_textures_gui_widgets",
        [hb_x, hb_y, hb_w, hb_h],
        [0.0, 0.0, 182.0, 22.0],
        WHITE,
    );

    // Case sélectionnée (0,22) 24x24
    let sel = inv.selected_slot();
    let slot_w = 20.0 * scale; // largeur d'une case (vanilla : 20px, sans gap)
    let inner_x = hb_x + 3.0 * scale;
    // Vanilla : sélection 24×22 à `hb_x - 1 + 20*sel`, `h - 23`.
    let sel_x = hb_x - 1.0 * scale + sel as f32 * slot_w;
    let sel_y = h - 23.0 * scale;
    gui.draw_region(
        "minecraft_textures_gui_widgets",
        [sel_x, sel_y, 24.0 * scale, 22.0 * scale],
        [0.0, 22.0, 24.0, 24.0],
        WHITE,
    );

    // Icônes : vraie texture d'atlas (item pur → texture d'item, bloc →
    // registre de rendu), teintée pour herbe/feuilles.
    for i in 0..HOTBAR_SIZE {
        let stack = inv.hotbar_slot(i);
        if stack.is_empty() {
            continue;
        }
        // Vanilla : icône à `hb_x + 3 + 20*i`, `h - 19`, taille 16.
        let s = 16.0 * scale;
        let icon_rect = [
            hb_x + 3.0 * scale + i as f32 * slot_w,
            h - 19.0 * scale,
            s,
            s,
        ];
        // Métadonnées empruntées (aucun clone par case et par frame).
        let icon_meta = inv.meta(i);
        if !gui.draw_stack_icon(icon_rect, stack, icon_meta, 1.0) {
            let c = block_color(stack.id);
            let s2 = 12.0 * scale;
            let cx = icon_rect[0] + 8.0 * scale;
            let cy = icon_rect[1] + 8.0 * scale;
            gui.draw_rect([cx - s2 / 2.0, cy - s2 / 2.0, s2, s2], c);
        }
        // Compteur de stack (>1) en bas à droite du slot (blanc + ombre).
        if stack.count > 1 {
            draw_stack_count(gui, scale, icon_rect, stack.count);
        }
        // Barre d'item (`Gui.renderItemDecorations`) : durabilité des outils et
        // armures endommagés, remplissage d'un sac (`BundleItem.isBarVisible`).
        draw_item_bar(gui, scale, icon_rect, stack, inv.meta(i));
    }

    // Indicateur d'attaque de la hotbar (`Gui.renderHotbar`, après les slots
    // et l'offhand) : visible seulement si `f < 1` et l'option HOTBAR.
    draw_hotbar_attack_indicator(gui, scale, attack);

    // Créatif : hotbar seulement (`Gui.render` masque vie/faim/armure/air).
    if mode.is_creative_like() {
        return;
    }

    // ── Cœurs + Faim + Armure + Air (icons.png) ──
    let bar_x = (w - 182.0 * scale) / 2.0;
    // Vanilla `Gui.renderPlayerHealth` : rangée de cœurs à `h - 39`.
    let bar_y = h - 39.0 * scale;

    // Cœurs : `Gui.renderPlayerHealth` → `renderHearts`. Les PV et
    // l'absorption sont des demi-unités ; `rows`/`j2` sont ceux de Vanilla.
    let hp = hearts.health.max(0.0).ceil() as i32;
    let absorption = hearts.absorption.max(0);
    let max_health = hearts
        .max_health
        .max(hearts.display_health as f32)
        .max(hp as f32);
    let normal_hearts = (max_health / 2.0).ceil() as i32;
    let absorption_hearts = (absorption as f32 / 2.0).ceil() as i32;
    let total_hearts = normal_hearts + absorption_hearts;
    let rows = heart_rows(max_health, absorption).max(1);
    let row_spacing = heart_row_spacing(rows);
    let shake_active = hearts_shake(hp, absorption);
    let shake = heart_shake_offsets(total_hearts, shake_active, tick);
    let regen_index = hearts
        .regeneration
        .then(|| regeneration_heart_index(tick, max_health));
    for i1 in (0..total_hearts).rev() {
        let row = i1 / 10;
        let col = i1 % 10;
        let hx = bar_x + col as f32 * 8.0 * scale;
        let mut hy = bar_y - row as f32 * row_spacing * scale;
        if shake_active {
            hy += shake[i1 as usize] as f32 * scale;
        }
        // `if (i1 < j && i1 == regenerationIndex) i2 -= 2;`
        if i1 < normal_hearts && regen_index == Some(i1) {
            hy -= 2.0 * scale;
        }
        // Conteneur (16,0) ; (25,0) pendant le clignotement des dégâts.
        draw_icon(
            gui,
            hx,
            hy,
            scale,
            [HeartType::Container.texture_x(false, hearts.blink), 0.0],
            WHITE,
        );
        if i1 >= normal_hearts {
            // `k2 = j2 - l` : cœur d'absorption (jaune), ou WITHERED si le
            // joueur est flétri (`gui$hearttype == WITHERED ? … : ABSORBING`).
            let k2 = (i1 - normal_hearts) * 2;
            if k2 < absorption {
                let half = k2 + 1 == absorption;
                let kind = if hearts.kind == HeartType::Withered {
                    HeartType::Withered
                } else {
                    HeartType::Absorbing
                };
                draw_icon(gui, hx, hy, scale, [kind.texture_x(half, false), 0.0], WHITE);
            }
        } else {
            let j2 = i1 * 2;
            // Cœur clignotant (PV perdus, `displayHealth`), puis cœur réel.
            if hearts.blink && j2 < hearts.display_health {
                let half = j2 + 1 == hearts.display_health;
                draw_icon(
                    gui,
                    hx,
                    hy,
                    scale,
                    [hearts.kind.texture_x(half, true), 0.0],
                    WHITE,
                );
            }
            if j2 < hp {
                let half = j2 + 1 == hp;
                draw_icon(
                    gui,
                    hx,
                    hy,
                    scale,
                    [hearts.kind.texture_x(half, false), 0.0],
                    WHITE,
                );
            }
        }
    }

    // Armure (`Gui.renderPlayerHealth` :
    // `k2 = k1 − (rows − 1) × j2 − 10`) : 10 icônes pleines (34,9), demies
    // (25,9), vides (16,9) — rien si `armorValue == 0`.
    let armor = armor_points.max(0);
    if armor > 0 {
        let ay = bar_y - (rows - 1) as f32 * row_spacing * scale - 10.0 * scale;
        for i in 0..BAR_ICONS {
            let ax = bar_x + i as f32 * 8.0 * scale;
            let uv = match icon_state(armor, i) {
                2 => [34.0, 9.0],
                1 => [25.0, 9.0],
                _ => [16.0, 9.0],
            };
            draw_icon(gui, ax, ay, scale, uv, WHITE);
        }
    }

    // Faim : `foodLevel` entier (0..20), secousse basse-faim appliquée à
    // chaque icône. Vanilla dessine `j1 - i4*8 - 9` (icône 0 = bord droit,
    // les icônes restantes sont donc à droite) : `173 - i*8` depuis `bar_x`.
    let food_level = food.food_level().clamp(0, MAX_FOOD);
    let shake = hunger_shake_offsets(food_level, tick);
    for i in 0..BAR_ICONS {
        let fx = bar_x + (173.0 - i as f32 * 8.0) * scale;
        let fy = bar_y + shake[i] as f32 * scale;
        draw_icon(gui, fx, fy, scale, [16.0, 27.0], WHITE);
        match icon_state(food_level, i) {
            2 => draw_icon(gui, fx, fy, scale, [52.0, 27.0], WHITE),
            1 => draw_icon(gui, fx, fy, scale, [61.0, 27.0], WHITE),
            _ => {}
        }
    }

    // Air (`Gui.renderPlayerHealth`, branche « air » : `l2 = k1 − 20`) :
    // bulles depuis le bord droit (`j1 − j5*8 − 9`), pleines (16,18) puis
    // « qui éclatent » (25,18) — visibles si les yeux sont dans l'eau ou
    // l'air entamé.
    if breath.show_hud() {
        let ay = bar_y - 20.0 * scale;
        let bubbles = breath.hud_bubbles();
        for i in 0..BAR_ICONS {
            let ax = bar_x + (173.0 - (BAR_ICONS - 1 - i) as f32 * 8.0) * scale;
            match bubbles[i] {
                BubbleState::Full => draw_icon(gui, ax, ay, scale, [16.0, 18.0], WHITE),
                BubbleState::Popping => draw_icon(gui, ax, ay, scale, [25.0, 18.0], WHITE),
                BubbleState::Empty => {}
            }
        }
    }
}

// ─────────────────────────── Titres (`/title`, `Gui`) ───────────────────────

/// Durées Vanilla par défaut de l'animation de titre (`Gui.resetTitleTimes`) :
/// 10 ticks d'apparition, 70 de maintien, 20 de disparition.
pub const TITLE_DEFAULT_FADE_IN: i32 = 10;
pub const TITLE_DEFAULT_STAY: i32 = 70;
pub const TITLE_DEFAULT_FADE_OUT: i32 = 20;
/// Durée d'affichage d'un message d'action bar (`Gui.setOverlayMessage` : 60).
pub const ACTIONBAR_TIME: i32 = 60;

/// État des titres/action bar du HUD — miroir des champs `Gui`
/// (`title`, `subtitle`, `titleTime`, `titleFadeInTime`, `titleStayTime`,
/// `titleFadeOutTime`, `overlayMessageString`, `overlayMessageTime`).
///
/// Le texte est stocké en segments déjà convertis depuis le composant JSON de
/// la commande (`/title ... <composant>`).
#[derive(Clone, Debug, PartialEq)]
pub struct TitleDisplay {
    /// `Gui.title` (`ClientboundSetTitleTextPacket`).
    pub title: Option<Vec<TextSegment>>,
    /// `Gui.subtitle` (`ClientboundSetSubtitleTextPacket`).
    pub subtitle: Option<Vec<TextSegment>>,
    /// `Gui.overlayMessageString` (action bar).
    pub actionbar: Option<Vec<TextSegment>>,
    /// `Gui.titleTime` : ticks restants du titre principal.
    pub time: i32,
    /// `Gui.overlayMessageTime` : ticks restants de l'action bar.
    pub actionbar_time: i32,
    /// `Gui.titleFadeInTime`.
    pub fade_in: i32,
    /// `Gui.titleStayTime`.
    pub stay: i32,
    /// `Gui.titleFadeOutTime`.
    pub fade_out: i32,
}

impl Default for TitleDisplay {
    fn default() -> Self {
        Self {
            title: None,
            subtitle: None,
            actionbar: None,
            time: 0,
            actionbar_time: 0,
            fade_in: TITLE_DEFAULT_FADE_IN,
            stay: TITLE_DEFAULT_STAY,
            fade_out: TITLE_DEFAULT_FADE_OUT,
        }
    }
}

impl TitleDisplay {
    /// `Gui.tick` : décrémente les deux compteurs (20 Hz), puis efface le
    /// titre et le sous-titre quand `titleTime` atteint 0.
    pub fn tick(&mut self) {
        if self.actionbar_time > 0 {
            self.actionbar_time -= 1;
        }
        if self.time > 0 {
            self.time -= 1;
            if self.time <= 0 {
                self.title = None;
                self.subtitle = None;
            }
        }
    }

    /// `Gui.resetTitleTimes` (10 / 70 / 20).
    pub fn reset_times(&mut self) {
        self.fade_in = TITLE_DEFAULT_FADE_IN;
        self.stay = TITLE_DEFAULT_STAY;
        self.fade_out = TITLE_DEFAULT_FADE_OUT;
    }

    /// `Gui.setTimes` : seules les valeurs ≥ 0 sont prises, et la durée d'un
    /// titre en cours est recalculée.
    pub fn set_times(&mut self, fade_in: i32, stay: i32, fade_out: i32) {
        if fade_in >= 0 {
            self.fade_in = fade_in;
        }
        if stay >= 0 {
            self.stay = stay;
        }
        if fade_out >= 0 {
            self.fade_out = fade_out;
        }
        if self.time > 0 {
            self.time = self.fade_in + self.stay + self.fade_out;
        }
    }

    /// `Gui.setTitle` : le titre réarme l'animation complète.
    pub fn set_title(&mut self, title: Vec<TextSegment>) {
        self.title = Some(title);
        self.time = self.fade_in + self.stay + self.fade_out;
    }

    /// `Gui.setSubtitle` : n'arme pas le compteur (il suit le titre).
    pub fn set_subtitle(&mut self, subtitle: Vec<TextSegment>) {
        self.subtitle = Some(subtitle);
    }

    /// `Gui.setOverlayMessage` (action bar) : 60 ticks (`ACTIONBAR_TIME`).
    pub fn set_actionbar(&mut self, actionbar: Vec<TextSegment>) {
        self.actionbar = Some(actionbar);
        self.actionbar_time = ACTIONBAR_TIME;
    }

    /// `Gui.clear` : efface titre + sous-titre + compteur.
    pub fn clear(&mut self) {
        self.title = None;
        self.subtitle = None;
        self.time = 0;
    }

    /// `ClientboundClearTitlesPacket(resetTimes = true)` : `clear()` puis
    /// `resetTitleTimes()`.
    pub fn reset(&mut self) {
        self.clear();
        self.reset_times();
    }

    /// `Gui.render` : alpha 0..255 du titre pour `partial_tick` (interpolation
    /// entre deux ticks). Reproduit l'ordre des deux conditions Vanilla.
    pub fn alpha(&self, partial_tick: f32) -> i32 {
        title_alpha(
            self.fade_in,
            self.stay,
            self.fade_out,
            self.time,
            partial_tick,
        )
    }
}

/// Alpha du titre (`Gui.render`, branche `titleAndSubtitle`) : fondu entrant
/// sur `fade_in`, maintien, puis fondu sortant sur `fade_out`.
pub fn title_alpha(fade_in: i32, stay: i32, fade_out: i32, time: i32, partial_tick: f32) -> i32 {
    let f4 = time as f32 - partial_tick;
    let mut alpha = 255;
    if time > fade_out + stay {
        // `fade_in + stay + fade_out` ticks au total.
        let f6 = (fade_in + stay + fade_out) as f32 - f4;
        alpha = if fade_in > 0 {
            (f6 * 255.0 / fade_in as f32) as i32
        } else {
            255
        };
    }
    if time <= fade_out {
        alpha = if fade_out > 0 {
            (f4 * 255.0 / fade_out as f32) as i32
        } else {
            0
        };
    }
    alpha.clamp(0, 255)
}

/// Largeur (pixels physiques) d'une ligne de segments à `font_scale`.
fn segments_width(gui: &GuiRenderer, segments: &[TextSegment], font_scale: f32) -> f32 {
    segments
        .iter()
        .map(|s| gui.text_width(&s.text, font_scale))
        .sum()
}

/// Dessine des segments centrés horizontalement autour de `center_x`, avec
/// l'alpha global `alpha` (0..1), et renvoie leur largeur.
fn draw_segments_centered(
    gui: &mut GuiRenderer,
    segments: &[TextSegment],
    center_x: f32,
    y: f32,
    font_scale: f32,
    alpha: f32,
) -> f32 {
    let width = segments_width(gui, segments, font_scale);
    let mut cursor = center_x - width / 2.0;
    for segment in segments {
        let color = segment.color.unwrap_or([1.0, 1.0, 1.0]);
        gui.draw_text(
            &segment.text,
            cursor,
            y,
            font_scale,
            [color[0], color[1], color[2], alpha],
        );
        cursor += gui.text_width(&segment.text, font_scale);
    }
    width
}

/// Rendu `Gui.render` des titres et de l'action bar.
///
/// `background` = opacité du fond (`options.getBackgroundColor(0)`), `None`
/// quand l'option « Text Background » vaut « Chat » (aucun fond).
pub fn draw_title_overlay(
    gui: &mut GuiRenderer,
    scale: f32,
    state: &TitleDisplay,
    partial_tick: f32,
    background: Option<f32>,
) {
    let (sw, sh) = gui.screen;

    // `overlayMessageString` (action bar) : avancement `f3 = time - partial`,
    // alpha `f3 × 255 / 20`, texte à `(sw/2, sh − 68)`, y = −4.
    if let Some(segments) = &state.actionbar {
        if state.actionbar_time > 0 {
            let f3 = state.actionbar_time as f32 - partial_tick;
            let alpha = ((f3 * 255.0 / 20.0) as i32).min(255);
            if alpha > 8 {
                let a = alpha as f32 / 255.0;
                let width = segments_width(gui, segments, scale);
                let x = sw / 2.0 - width / 2.0;
                let y = sh - 72.0 * scale;
                if let Some(opacity) = background {
                    gui.draw_rect(
                        [x - 2.0 * scale, y - 2.0 * scale, width + 4.0 * scale, 13.0 * scale],
                        [0.0, 0.0, 0.0, opacity * a],
                    );
                }
                draw_segments_centered(gui, segments, sw / 2.0, y, scale, a);
            }
        }
    }

    // Titre (échelle ×4) + sous-titre (×2), au centre de l'écran.
    let alpha = state.alpha(partial_tick);
    if state.title.is_some() && state.time > 0 && alpha > 8 {
        let a = alpha as f32 / 255.0;
        let center_x = sw / 2.0;
        let center_y = sh / 2.0;

        if let Some(title) = &state.title {
            let font_scale = scale * 4.0;
            let width = segments_width(gui, title, font_scale);
            let y = center_y - 10.0 * font_scale;
            if let Some(opacity) = background {
                gui.draw_rect(
                    [
                        center_x - width / 2.0 - 2.0 * font_scale,
                        y - 2.0 * font_scale,
                        width + 4.0 * font_scale,
                        13.0 * font_scale,
                    ],
                    [0.0, 0.0, 0.0, opacity * a],
                );
            }
            draw_segments_centered(gui, title, center_x, y, font_scale, a);
        }

        if let Some(subtitle) = &state.subtitle {
            let font_scale = scale * 2.0;
            let width = segments_width(gui, subtitle, font_scale);
            let y = center_y + 5.0 * font_scale;
            if let Some(opacity) = background {
                gui.draw_rect(
                    [
                        center_x - width / 2.0 - 2.0 * font_scale,
                        y - 2.0 * font_scale,
                        width + 4.0 * font_scale,
                        13.0 * font_scale,
                    ],
                    [0.0, 0.0, 0.0, opacity * a],
                );
            }
            draw_segments_centered(gui, subtitle, center_x, y, font_scale, a);
        }
    }
}

// ─────────────────────────────── XP / effets ───────────────────────────────

/// Géométrie pure de la barre d'XP (aucun GPU) : centrée comme la hotbar,
/// immédiatement au-dessus, largeur 182 px GUI.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct XpBarLayout {
    /// Rectangle écran du fond de la barre (`icons.png (0,64,182,5)`).
    pub bar: [f32; 4],
    /// Largeur écran remplie (`k × scale`), 0 si vide.
    pub fill_width: f32,
    /// Largeur source du remplissage en pixels d'`icons.png` :
    /// `k = floor(progress × 183)` (`Gui.renderExperienceBar`).
    pub fill_src_width: f32,
    /// Abscisse centrale du nombre de niveau.
    pub level_center_x: f32,
    /// Ordonnée du nombre de niveau (`screenHeight − 35` GUI, soit 6 px
    /// au-dessus du haut de la barre).
    pub level_y: f32,
}

/// Quads de la barre d'XP (région + source + destination), sans GPU.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct XpBarQuads {
    pub background_region: &'static str,
    pub background_dst: [f32; 4],
    pub background_src: [f32; 4],
    pub fill_region: &'static str,
    pub fill_dst: Option<[f32; 4]>,
    pub fill_src: Option<[f32; 4]>,
}

/// Géométrie exacte des deux `blit` de `Gui.renderExperienceBar` : fond
/// `(0,64,182,5)` puis remplissage `(0,69,k,5)` si `k > 0`.
pub fn xp_bar_quads(layout: &XpBarLayout) -> XpBarQuads {
    let fill = if layout.fill_src_width > 0.0 && layout.fill_width > 0.0 {
        Some((
            [
                layout.bar[0],
                layout.bar[1],
                layout.fill_width,
                layout.bar[3],
            ],
            [
                0.0,
                XP_BAR_FILL_Y,
                layout.fill_src_width,
                XP_BAR_BG_SRC[3],
            ],
        ))
    } else {
        None
    };
    XpBarQuads {
        background_region: XP_BAR_REGION,
        background_dst: layout.bar,
        background_src: XP_BAR_BG_SRC,
        fill_region: XP_BAR_REGION,
        fill_dst: fill.map(|f| f.0),
        fill_src: fill.map(|f| f.1),
    }
}

/// `Gui.renderExperienceBar` : Vanilla dessine toujours la barre (même vide)
/// tant que `xpNeeded > 0`, y compris au niveau 0.
pub fn xp_bar_visible(_xp: &Experience) -> bool {
    true
}

/// Calcule la barre d'XP pour un écran et une échelle GUI donnés.
///
/// La géométrie suit la hotbar de [`draw_hud`] : barre de 182×5 GUI centrée,
/// à `5 + 2` px GUI au-dessus du haut de la hotbar. La progression est bornée
/// à `[0, 1]` et convertie en pixels (troncature comme Vanilla).
pub fn xp_bar_layout(screen_w: f32, screen_h: f32, scale: f32, xp: &Experience) -> XpBarLayout {
    let width = XP_BAR_WIDTH * scale;
    let height = XP_BAR_HEIGHT * scale;
    let x = (screen_w - width) / 2.0;
    let hotbar_y = screen_h - (HOTBAR_HEIGHT + HOTBAR_BOTTOM_MARGIN) * scale;
    let y = hotbar_y - (XP_BAR_HEIGHT + XP_BAR_GAP) * scale;
    let progress = if xp.progress.is_finite() {
        xp.progress.clamp(0.0, 1.0)
    } else {
        0.0
    };
    // `int k = (int)(experienceProgress * 183.0F)` : nombre entier de pixels
    // source. La barre visible fait 182 px ; le 183ᵉ texel de la rangée 69 est
    // transparent, on borne donc k à 182 (barre pleine).
    let k = ((progress * 183.0).floor()).clamp(0.0, 182.0);
    XpBarLayout {
        bar: [x, y, width, height],
        fill_width: k * scale,
        fill_src_width: k,
        level_center_x: screen_w / 2.0,
        level_y: y - 6.0 * scale,
    }
}

/// Barre d'XP Vanilla : fond sombre, remplissage vert, niveau centré au-dessus.
///
/// L'XP importée d'un monde Java est **affichée telle quelle** (aucun gain ni
/// consommation simulé). À appeler après [`draw_hud`] ; les écrans de conteneur
/// (`Inventory`/`Crafting`/`Furnace`) la gardent aussi, comme les cœurs.
pub fn draw_xp_bar(gui: &mut GuiRenderer, scale: f32, xp: &Experience) {
    if !xp_bar_visible(xp) {
        return;
    }
    let (w, h) = gui.screen;
    let layout = xp_bar_layout(w, h, scale, xp);
    let quads = xp_bar_quads(&layout);
    // `blit(GUI_ICONS_LOCATION, i, l, 0, 64, 182, 5)` : sprite complet du fond.
    gui.draw_region(
        quads.background_region,
        quads.background_dst,
        quads.background_src,
        WHITE,
    );
    // `blit(GUI_ICONS_LOCATION, i, l, 0, 69, k, 5)` : remplissage vert.
    if let (Some(dst), Some(src)) = (quads.fill_dst, quads.fill_src) {
        gui.draw_region(quads.fill_region, dst, src, WHITE);
    }
    // Nombre de niveau (`experienceLevel > 0`) : contour noir 4 directions
    // sans ombre portée puis texte `0x80FF20` sans ombre (`drawString(...,
    // 8453920, false)`), centré au-dessus de la barre.
    if xp.level > 0 {
        let text = xp.level.to_string();
        let tw = gui.text_width(&text, scale);
        let x = layout.level_center_x - tw / 2.0;
        let y = layout.level_y;
        let black = [0.0, 0.0, 0.0, 1.0];
        for (dx, dy) in [
            (scale, 0.0),
            (-scale, 0.0),
            (0.0, scale),
            (0.0, -scale),
        ] {
            gui.draw_text_no_shadow(&text, x + dx, y + dy, scale, black);
        }
        gui.draw_text_no_shadow(&text, x, y, scale, XP_LEVEL_TEXT);
    }
}

/// Liste texte de débogage des effets actifs, **triée par identifiant** et
/// limitée à [`MAX_EFFECT_LINES`] lignes : `Speed II 02:30`, `Night Vision I ∞`.
///
/// Le HUD n'affiche plus ces libellés (icônes Vanilla, cf.
/// [`draw_active_effects`]) ; cette fonction reste utilisée par les tests
/// d'import de joueur Java.
///
/// Les durées sont celles importées (ticks) : aucun tick d'effet n'est simulé.
pub fn effect_lines(effects: &ActiveEffects) -> Vec<String> {
    let mut list: Vec<&ActiveEffect> = effects.iter().collect();
    list.sort_by(|a, b| a.id.cmp(&b.id));
    list.into_iter()
        .take(MAX_EFFECT_LINES)
        .map(|effect| {
            format!(
                "{} {} {}",
                effect_name(&effect.id),
                roman_amplifier(effect.amplifier),
                format_duration(effect.duration)
            )
        })
        .collect()
}

/// Nom affichable d'un effet : `minecraft:night_vision` → `Night Vision`.
pub fn effect_name(id: &str) -> String {
    let base = id.strip_prefix("minecraft:").unwrap_or(id);
    base.split('_')
        .filter(|part| !part.is_empty())
        .map(|part| {
            let mut chars = part.chars();
            match chars.next() {
                Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
                None => String::new(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// Chiffres romains de l'amplificateur Vanilla (`0` → `I`, `1` → `II`, …).
///
/// Au-delà de 3999 (impossible en jeu), repli décimal pour ne jamais boucler.
pub fn roman_amplifier(amplifier: i32) -> String {
    const TABLE: [(i32, &str); 13] = [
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
    let mut n = amplifier.max(0).saturating_add(1);
    if n > 3999 {
        return n.to_string();
    }
    let mut out = String::new();
    for (value, numeral) in TABLE {
        while n >= value {
            out.push_str(numeral);
            n -= value;
        }
    }
    out
}

/// Durée restante au format Vanilla, ou `effect.duration.infinite` (« ∞ »).
///
/// `MobEffectUtil.formatDuration` : `ticks / 20` puis
/// `StringUtil.formatTickDuration` (`MM:SS`, ou `HH:MM:SS` au-delà d'une
/// heure, toujours sur deux chiffres). Une durée négative autre que `-1`
/// (infinie) est affichée comme `00:00` (instance expirée, jamais conservée
/// par le modèle).
pub fn format_duration(duration: i32) -> String {
    if duration == -1 {
        return crate::ui::lang_or("effect.duration.infinite", "∞");
    }
    let seconds = duration.max(0) as i64 / 20;
    let minutes = seconds / 60;
    let secs = seconds % 60;
    let hours = minutes / 60;
    let mins = minutes % 60;
    if hours > 0 {
        format!("{hours:02}:{mins:02}:{secs:02}")
    } else {
        format!("{mins:02}:{secs:02}")
    }
}

/// Nom d'atlas de l'icône Vanilla d'un effet :
/// `minecraft:speed` → `minecraft_textures_mob_effect_speed`
/// (`assets/minecraft/textures/mob_effect/speed.png`).
pub fn effect_icon_texture(id: &str) -> String {
    let base = id.strip_prefix("minecraft:").unwrap_or(id);
    format!("minecraft_textures_mob_effect_{base}")
}

/// Rectangle écran d'une icône d'effet, en haut à droite.
///
/// `Gui.renderEffects` (1.20.1) : icônes 24×24 GUI px, marge droite/haut de
/// 1 px. Les effets **bénéfiques** occupent la ligne `y = 1` et les autres la
/// ligne `y = 27` (`j += 26`), empilés vers la gauche par pas de 25 px
/// (`column_index` = rang dans la colonne).
pub fn effect_icon_layout(
    screen_w: f32,
    scale: f32,
    beneficial: bool,
    column_index: usize,
) -> [f32; 4] {
    let step = (EFFECT_ICON_SIZE + EFFECT_ICON_SPACING) * scale;
    let x = screen_w - step * (column_index as f32 + 1.0);
    let row = if beneficial {
        EFFECT_ICON_SPACING
    } else {
        EFFECT_ICON_SPACING + EFFECT_ICON_SIZE + 2.0
    };
    let y = row * scale;
    [x, y, EFFECT_ICON_SIZE * scale, EFFECT_ICON_SIZE * scale]
}

/// `MobEffect.isBeneficial()` : catégorie `BENEFICIAL` de `MobEffects.java`.
/// Les effets `NEUTRAL` (`glowing`, `bad_omen`) suivent la ligne « non
/// bénéfique », comme `isBeneficial() == false`.
pub fn effect_is_beneficial(id: &str) -> bool {
    matches!(
        id.strip_prefix("minecraft:").unwrap_or(id),
        "speed"
            | "haste"
            | "strength"
            | "instant_health"
            | "jump_boost"
            | "regeneration"
            | "resistance"
            | "fire_resistance"
            | "water_breathing"
            | "invisibility"
            | "night_vision"
            | "health_boost"
            | "absorption"
            | "saturation"
            | "luck"
            | "slow_falling"
            | "conduit_power"
            | "dolphins_grace"
            | "hero_of_the_village"
    )
}

/// Position (x, y) du texte de durée, petit, au coin inférieur droit de l'icône.
///
/// `text_width` est la largeur déjà calculée à l'échelle [`EFFECT_DURATION_SCALE`].
pub fn effect_duration_layout(icon: [f32; 4], text_width: f32, scale: f32) -> [f32; 2] {
    let text_scale = scale * EFFECT_DURATION_SCALE;
    let inset = EFFECT_ICON_SPACING * scale;
    [
        icon[0] + icon[2] - text_width - inset,
        icon[1] + icon[3] - 8.0 * text_scale - inset,
    ]
}

/// Effets réellement affichés : `showIcon`, texture présente, triés dans
/// l'ordre du HUD (`Ordering.natural().reverse()` de `Gui.renderEffects`,
/// départage par `id` pour rester déterministe), 8 maximum. `has_texture`
/// reçoit le nom d'atlas (cf. [`effect_icon_texture`]) ; une icône absente est
/// ignorée (aucun carré coloré ni texte de remplacement).
pub fn visible_effects<'a, F>(effects: &'a ActiveEffects, has_texture: F) -> Vec<&'a ActiveEffect>
where
    F: Fn(&str) -> bool,
{
    let mut list = visible_effects_all(effects, has_texture);
    list.sort_by(|a, b| compare_effects(b, a).then_with(|| a.id.cmp(&b.id)));
    list.truncate(MAX_EFFECT_LINES);
    list
}

/// Même filtre que [`visible_effects`] **sans plafond** : l'écran d'inventaire
/// (`EffectRenderingInventoryScreen`) affiche toutes les instances actives, en
/// comprimant l'espacement au-delà de 5. Le HUD applique une limite moteur de
/// 8 icônes (pas une constante Vanilla).
pub fn visible_effects_all<'a, F>(
    effects: &'a ActiveEffects,
    has_texture: F,
) -> Vec<&'a ActiveEffect>
where
    F: Fn(&str) -> bool,
{
    // Un seul Vec : filtre icône + texture avant le tri (l'ancien code
    // allouait deux listes par frame de HUD).
    let mut list: Vec<&ActiveEffect> = effects
        .iter()
        .filter(|e| e.show_icon && has_texture(&effect_icon_texture(&e.id)))
        .collect();
    list.sort_by(|a, b| a.id.cmp(&b.id));
    list
}

/// Couleur de `MobEffect.getColor()` (registre `MobEffects`, 1.20.1).
///
/// Utilisée uniquement comme dernier critère du tri `Ordering.natural()` de
/// `MobEffectInstance.compareTo` ; un identifiant inconnu vaut `0` (aucune
/// couleur inventée, l'ordre reste alors stable sur les autres champs).
pub fn effect_color(id: &str) -> i32 {
    let base = id.strip_prefix("minecraft:").unwrap_or(id);
    match base {
        "speed" => 3_402_751,
        "slowness" => 9_154_528,
        "haste" => 14_270_531,
        "mining_fatigue" => 4_866_583,
        "strength" => 16_762_624,
        "instant_health" => 16_262_179,
        "instant_damage" => 11_101_546,
        "jump_boost" => 16_646_020,
        "nausea" => 5_578_058,
        "regeneration" => 13_458_603,
        "resistance" => 9_520_880,
        "fire_resistance" => 16_750_848,
        "water_breathing" => 10_017_472,
        "invisibility" => 16_185_078,
        "blindness" => 2_039_587,
        "night_vision" => 12_779_366,
        "hunger" => 5_797_459,
        "weakness" => 4_738_376,
        "poison" => 8_889_187,
        "wither" => 7_561_558,
        "health_boost" => 16_284_963,
        "absorption" => 2_445_989,
        "saturation" => 16_262_179,
        "glowing" => 9_740_385,
        "levitation" => 13_565_951,
        "luck" => 5_882_118,
        "unluck" => 12_624_973,
        "slow_falling" => 15_978_425,
        "conduit_power" => 1_950_417,
        "dolphins_grace" => 8_954_814,
        "bad_omen" => 745_784,
        "hero_of_the_village" => 4_521_796,
        "darkness" => 2_696_993,
        _ => 0,
    }
}

/// `MobEffectInstance.compareTo` (= `Ordering.natural()`) : ambiant (faux
/// d'abord), durée infinie (faux d'abord), durée, puis couleur — sauf quand les
/// deux instances sont ambiantes **et** de durée > 32147 ticks, où seuls
/// l'ambiance et la couleur comptent.
pub fn compare_effects(a: &ActiveEffect, b: &ActiveEffect) -> std::cmp::Ordering {
    let both_long_ambient = a.duration > 32147 && b.duration > 32147 && a.ambient && b.ambient;
    if !both_long_ambient {
        a.ambient
            .cmp(&b.ambient)
            .then(a.is_infinite().cmp(&b.is_infinite()))
            .then(a.duration.cmp(&b.duration))
            .then(effect_color(&a.id).cmp(&effect_color(&b.id)))
    } else {
        a.ambient
            .cmp(&b.ambient)
            .then(effect_color(&a.id).cmp(&effect_color(&b.id)))
    }
}

/// Nom de `EffectRenderingInventoryScreen.getEffectName` : nom d'affichage,
/// suivi du niveau (`enchantment.level.<amplifier+1>`) **seulement** pour un
/// amplificateur 1..=9. L'amplificateur 0 n'ajoute aucun « I » et au-delà de 9
/// Vanilla n'ajoute rien non plus.
pub fn effect_display_name(effect: &ActiveEffect) -> String {
    let base = effect.id.strip_prefix("minecraft:").unwrap_or(&effect.id);
    let translated = crate::minecraft_data::lang(&format!("effect.minecraft.{base}"));
    let mut name = if translated.is_empty() {
        effect_name(&effect.id)
    } else {
        translated.to_string()
    };
    if (1..=9).contains(&effect.amplifier) {
        name.push(' ');
        // `enchantment.level.N` (N = amplificateur + 1), repli romain si la
        // table de langue n'est pas chargée.
        let key = format!("enchantment.level.{}", effect.amplifier + 1);
        let level = crate::minecraft_data::lang(&key);
        if level.is_empty() {
            name.push_str(&roman_amplifier(effect.amplifier));
        } else {
            name.push_str(level);
        }
    }
    name
}

/// Icônes d'effets actifs en haut à droite, comme Vanilla (`Gui.renderEffects`) :
/// icône 24×24 GUI px, durée `m:ss` (ou `**:**`) en petit en bas à droite.
///
/// Pas de panneau ni de nom : uniquement les textures réelles
/// `mob_effect/<id>.png`, triées par `id`, 8 maximum. Une texture manquante est
/// simplement ignorée.
///
/// **Aucun tick n'est appliqué ici** : les durées importées restent figées
/// jusqu'au prochain chargement de monde.
pub fn draw_active_effects(gui: &mut GuiRenderer, scale: f32, effects: &ActiveEffects) {
    let visible = visible_effects(effects, |name| gui.has_region(name));
    if visible.is_empty() {
        return;
    }
    let screen_w = gui.screen.0;
    // Deux colonnes : bénéfiques en haut, les autres une ligne plus bas.
    let mut beneficial_index = 0usize;
    let mut other_index = 0usize;
    for effect in &visible {
        let beneficial = effect_is_beneficial(&effect.id);
        let index = if beneficial {
            let index = beneficial_index;
            beneficial_index += 1;
            index
        } else {
            let index = other_index;
            other_index += 1;
            index
        };
        let icon = effect_icon_layout(screen_w, scale, beneficial, index);
        let texture = effect_icon_texture(&effect.id);
        // HUD Vanilla : icône seule, pas de nom ni de durée (la durée n'apparaît
        // que dans l'inventaire). Aucun panneau/texte ajouté.
        gui.draw_region(
            &texture,
            icon,
            [0.0, 0.0, EFFECT_TEXTURE_SIZE, EFFECT_TEXTURE_SIZE],
            WHITE,
        );
    }
}

/// Barre de durabilité d'une pile dans un slot — `Gui.renderItemDecorations` :
/// fond noir 13×2 à (2,13) du slot, remplissage `Item.getBarWidth()` × 1 px
/// avec `Item.getBarColor()` (rouge → vert).
pub fn draw_durability_bar(gui: &mut GuiRenderer, scale: f32, rect: [f32; 4], stack: ItemStack) {
    let x = rect[0] + 2.0 * scale;
    let y = rect[1] + 13.0 * scale;
    gui.draw_rect([x, y, 13.0 * scale, 2.0 * scale], [0.0, 0.0, 0.0, 1.0]);
    let width = stack.bar_width().clamp(0, 13) as f32;
    if width > 0.0 {
        gui.draw_rect([x, y, width * scale, 1.0 * scale], stack.bar_color());
    }
}

/// Barre d'état d'une pile : durabilité (`Item.isBarVisible` endommagé) ou
/// remplissage d'un sac (`BundleItem.isBarVisible` / `getBarWidth` /
/// `getBarColor`), au même emplacement `(2, 13)`.
pub fn draw_item_bar(
    gui: &mut GuiRenderer,
    scale: f32,
    rect: [f32; 4],
    stack: ItemStack,
    meta: Option<&crate::minecraft_data::ItemMeta>,
) {
    if stack.is_damaged() {
        draw_durability_bar(gui, scale, rect, stack);
        return;
    }
    if crate::container::bundle::is_bundle_stack(stack)
        && crate::container::bundle::bar_visible(meta)
    {
        let x = rect[0] + 2.0 * scale;
        let y = rect[1] + 13.0 * scale;
        gui.draw_rect([x, y, 13.0 * scale, 2.0 * scale], [0.0, 0.0, 0.0, 1.0]);
        let width = crate::container::bundle::bar_width(meta).clamp(0, 13) as f32;
        if width > 0.0 {
            gui.draw_rect(
                [x, y, width * scale, 1.0 * scale],
                crate::container::bundle::bar_color(),
            );
        }
    }
}

/// Teinte des icônes vides (fond sombre, comme l'ancien HUD).
const DIM: [f32; 4] = [0.25, 0.25, 0.25, 1.0];

/// Une icône 9×9 d'`icons.png` (`u`, `v` en pixels de la planche).
fn draw_icon(gui: &mut GuiRenderer, x: f32, y: f32, scale: f32, uv: [f32; 2], tint: [f32; 4]) {
    gui.draw_region(
        "minecraft_textures_gui_icons",
        [x, y, 9.0 * scale, 9.0 * scale],
        [uv[0], uv[1], 9.0, 9.0],
        tint,
    );
}

/// État d'une icône de barre Vanilla : 2 = pleine, 1 = demi, 0 = vide.
///
/// `Gui.renderPlayerHealth` : pleine si `2i+1 < valeur`, demi si `2i+1 == valeur`.
pub fn icon_state(value: i32, index: usize) -> u8 {
    let threshold = index as i32 * 2 + 1;
    if threshold < value {
        2
    } else if threshold == value {
        1
    } else {
        0
    }
}

/// Décalages verticaux (-1..=1, unités GUI) des 10 icônes de faim au tick donné.
///
/// Secousse dès que `foodLevel ≤ 6` (consigne du lot) — Vanilla 1.20.1 secoue
/// quand `saturationLevel ≤ 0` (`Gui.renderPlayerHealth`), avec le même offset
/// aléatoire `random.nextInt(3) - 1` toutes les `foodLevel * 3 + 1` ticks et la
/// graine `tickCount * 312871` (`java.util.Random`, porté ci-dessous).
pub fn hunger_shake_offsets(food_level: i32, tick: i64) -> [i32; BAR_ICONS] {
    let mut offsets = [0i32; BAR_ICONS];
    if food_level > SHAKE_FOOD_LEVEL {
        return offsets;
    }
    let period = (food_level.clamp(0, MAX_FOOD) * 3 + 1) as i64;
    if tick.rem_euclid(period) != 0 {
        return offsets;
    }
    // Graine Vanilla : `(int)tickCount * 312871` (multiplication `int`, wrap).
    let seed = (tick as i32).wrapping_mul(312_871) as i64;
    let mut rng = JavaRandom::new(seed);
    // Vanilla dessine les icônes de droite à gauche (`j1 - i4*8 - 9`) :
    // l'offset de l'icône la plus à droite (index 0) vient du premier
    // `nextInt(3)`.
    for i4 in 0..BAR_ICONS {
        offsets[i4] = rng.next_int(3) - 1;
    }
    offsets
}

/// `java.util.Random` (LCG 48 bits) — offset de secousse exact de Vanilla
/// (`setSeed(tickCount * 312871)` puis `nextInt(3)`).
struct JavaRandom {
    seed: u64,
}

impl JavaRandom {
    const MULTIPLIER: u64 = 0x5DEECE66D;
    const ADDEND: u64 = 0xB;
    const MASK: u64 = (1 << 48) - 1;

    fn new(seed: i64) -> Self {
        Self {
            seed: ((seed as u64) ^ Self::MULTIPLIER) & Self::MASK,
        }
    }

    fn next(&mut self, bits: u32) -> i32 {
        self.seed = self
            .seed
            .wrapping_mul(Self::MULTIPLIER)
            .wrapping_add(Self::ADDEND)
            & Self::MASK;
        (self.seed >> (48 - bits)) as i32
    }

    /// `Random.nextInt(bound)` (boucle de rejet comprise) — `bound > 0`.
    fn next_int(&mut self, bound: i32) -> i32 {
        debug_assert!(bound > 0);
        let mut r = self.next(31);
        let m = bound - 1;
        if bound & m == 0 {
            ((bound as i64 * r as i64) >> 31) as i32
        } else {
            loop {
                let u = r;
                r = u % bound;
                if u.wrapping_sub(r).wrapping_add(m) >= 0 {
                    break;
                }
                r = self.next(31);
            }
            r
        }
    }
}

/// (texture d'atlas, teinte) pour l'icône d'un bloc dans la hotbar — via le registre.
pub fn block_icon(id: u16) -> (Option<&'static str>, [f32; 4]) {
    if let Some(name) = crate::registry::icon(id) {
        let t = crate::registry::tint(id, 0);
        return (Some(name), [t[0], t[1], t[2], 1.0]);
    }
    (None, WHITE)
}

/// Couleur approximative d'un bloc pour les icônes (fallback).
pub fn block_color(_id: u16) -> [f32; 4] {
    [1.0, 0.0, 1.0, 1.0]
}

/// Chat : messages empilés au-dessus de la hotbar + ligne de saisie.
///
/// Délègue au rendu `ChatComponent` de [`crate::chatscreen`] (options Vanilla
/// par défaut : `chatScale`/`chatWidth`/`chatHeight*`, wraps, `chatColors`…).
/// Pour les options réelles de l'application, appeler directement
/// `chatscreen::draw_chat_screen_with_options` avec
/// `ChatOptions::from_options(&self.opts)`.
pub fn draw_chat(
    gui: &mut GuiRenderer,
    scale: f32,
    messages: &[crate::chatscreen::ChatLine],
    input: &str,
    chat_open: bool,
) {
    crate::chatscreen::draw_chat_screen_with_options(
        gui,
        scale,
        messages,
        input,
        chat_open,
        0,
        false,
        0.0,
        &crate::chatscreen::ChatOptions::default(),
    );
}

/// Écran de debug (F3), `DebugScreenOverlay.renderLines` : colonne de gauche,
/// fond noir translucide `(l−1, m−1, l+w+1, m+8)` puis texte `0xE0E0E0` en
/// `(2, 2 + 9·i)`. Les lignes vides sont ignorées (pas de fond).
pub fn draw_debug(gui: &mut GuiRenderer, scale: f32, lines: &[String]) {
    draw_debug_column(gui, scale, lines, false);
}

/// `DebugScreenOverlay.renderLines` pour une colonne : `right = true` place la
/// colonne système à `guiWidth − 2 − largeur` (colonne de droite), sinon à 2.
/// Le texte est dessiné **sans ombre** (`drawString(..., false)`).
pub fn draw_debug_column(gui: &mut GuiRenderer, scale: f32, lines: &[String], right: bool) {
    // Vanilla `fill(..., -1873784752)` = 0x90505050.
    let bg = [80.0 / 255.0, 80.0 / 255.0, 80.0 / 255.0, 144.0 / 255.0];
    let color = [224.0 / 255.0, 224.0 / 255.0, 224.0 / 255.0, 1.0];
    let gui_w = gui.screen.0 / scale;
    for (i, l) in lines.iter().enumerate() {
        if l.is_empty() {
            continue;
        }
        let w = gui.text_width(l, scale) / scale;
        let x = if right { gui_w - 2.0 - w } else { 2.0 };
        let y = 2.0 + 9.0 * i as f32;
        gui.draw_rect(
            [(x - 1.0) * scale, (y - 1.0) * scale, (w + 2.0) * scale, 9.0 * scale],
            bg,
        );
        gui.draw_text_no_shadow(l, x * scale, y * scale, scale, color);
    }
}

/// `Mth.wrapDegrees` : ramène un angle dans `[-180, 180)`.
pub fn wrap_degrees(degrees: f32) -> f32 {
    let mut f = degrees % 360.0;
    if f >= 180.0 {
        f -= 360.0;
    }
    if f < -180.0 {
        f += 360.0;
    }
    f
}

/// `Entity.getDirection` / `Direction.fromYRot` : `floor(yaw/90 + 0.5) & 3`.
/// `Direction.toString()` est en minuscules ; la parenthèse est le libellé
/// `Towards …` de `DebugScreenOverlay`.
pub fn direction_from_yaw(yaw: f32) -> (&'static str, &'static str) {
    let index = ((yaw as f64 / 90.0 + 0.5).floor() as i32) & 3;
    match index {
        0 => ("south", "Towards positive Z"),
        1 => ("west", "Towards negative X"),
        2 => ("north", "Towards negative Z"),
        _ => ("east", "Towards positive X"),
    }
}

/// Ligne `Facing: …` exacte (`Mth.wrapDegrees` sur les deux angles).
pub fn debug_facing_line(yaw: f32, pitch: f32) -> String {
    let (dir, towards) = direction_from_yaw(yaw);
    format!(
        "Facing: {} ({}) ({:.1} / {:.1})",
        dir,
        towards,
        wrap_degrees(yaw),
        wrap_degrees(pitch)
    )
}

/// Ligne `Block: …` (`blockPos` et coordonnées locales `& 15`).
pub fn debug_block_line(x: i32, y: i32, z: i32) -> String {
    format!(
        "Block: {} {} {} [{} {} {}]",
        x,
        y,
        z,
        x & 15,
        y & 15,
        z & 15
    )
}

/// Ligne `Chunk: …` (`ChunkPos` + `SectionPos.blockToSectionCoord(y)` +
/// `getRegionLocal/Region` : `& 31` / `>> 5`).
pub fn debug_chunk_line(chunk_x: i32, block_y: i32, chunk_z: i32) -> String {
    format!(
        "Chunk: {} {} {} [{} {} in r.{}.{}.mca]",
        chunk_x,
        block_y >> 4,
        chunk_z,
        chunk_x & 31,
        chunk_z & 31,
        chunk_x >> 5,
        chunk_z >> 5
    )
}

/// Ligne `XYZ: %.3f / %.5f / %.3f`.
pub fn debug_xyz_line(x: f64, y: f64, z: f64) -> String {
    format!("XYZ: {:.3} / {:.5} / {:.3}", x, y, z)
}

/// Ligne `Client Light: …` (`getRawBrightness` + sky/block).
pub fn debug_client_light_line(raw: i32, sky: i32, block: i32) -> String {
    format!("Client Light: {} ({} sky, {} block)", raw, sky, block)
}

/// `Minecraft.fpsString` : `%d fps T: %s%s%s%s B: %d%s`. `T` vaut « inf »
/// au-delà de 259 fps (`getFramerateLimit`), puis vsync/graphics/clouds et le
/// rayon de mélange de biomes ; le suffixe GPU reste vide (pas de mesure GPU).
pub fn debug_fps_string(
    fps: i32,
    max_framerate: i32,
    vsync: bool,
    graphics: &str,
    clouds: &str,
    biome_blend: i32,
) -> String {
    let limit = if max_framerate >= 260 {
        "inf".to_string()
    } else {
        max_framerate.to_string()
    };
    let clouds = match clouds {
        "off" => "",
        "fast" => " fast-clouds",
        "fancy" => " fancy-clouds",
        other => other,
    };
    format!(
        "{} fps T: {}{}{}{} B: {}",
        fps,
        limit,
        if vsync { " vsync" } else { "" },
        graphics,
        clouds,
        biome_blend
    )
}

/// Ligne `C: …` (`LevelRenderer.getChunkStatistics`) avec les champs dont on
/// dispose : chunks dessinés/total, culling intelligent et distance de vue.
/// La file du `ChunkRenderDispatcher` (pC/pU/aB) n'a pas d'équivalent suivi ici.
pub fn debug_chunk_stats_line(
    drawn: usize,
    total: usize,
    smart_cull: bool,
    view_distance: i32,
) -> String {
    format!(
        "C: {}/{} {}D: {}",
        drawn,
        total,
        if smart_cull { "(s) " } else { "" },
        view_distance
    )
}

/// Ligne `E: …` (`LevelRenderer.getEntityStatistics`).
pub fn debug_entity_stats_line(
    rendered: usize,
    total: usize,
    culled: usize,
    simulation_distance: i32,
) -> String {
    format!(
        "E: {}/{}, B: {}, SD: {}",
        rendered, total, culled, simulation_distance
    )
}

/// Ligne `P: … . T: …` (`DebugScreenOverlay`).
pub fn debug_particle_line(particles: usize, entity_count: usize) -> String {
    format!("P: {}. T: {}", particles, entity_count)
}

/// Table `DimensionType.MOON_BRIGHTNESS_PER_PHASE`.
const MOON_BRIGHTNESS_PER_PHASE: [f32; 8] = [1.0, 0.75, 0.5, 0.25, 0.0, 0.25, 0.5, 0.75];

/// `LevelTimeAccess.getMoonBrightness` : phase = `(dayTime/24000) mod 8`
/// (positif), puis table des phases de l'Overworld.
pub fn moon_brightness(day_time: i64) -> f32 {
    let phase = (day_time.div_euclid(24000).rem_euclid(8)) as usize;
    MOON_BRIGHTNESS_PER_PHASE[phase]
}

/// `Mth.clamp(v, min, max)` (f32).
fn clamp_f32(value: f32, min: f32, max: f32) -> f32 {
    value.max(min).min(max)
}

/// `DifficultyInstance` : `(effectiveDifficulty, specialMultiplier)`.
///
/// `difficulty` est l'identifiant Vanilla (0 paisible, 1 facile, 2 normal,
/// 3 difficile), `day_time` = `level.getDayTime()`, `inhabited_time` celui du
/// chunk (`0` pour un chunk natif, Vanilla initialise à 0) et `moon_brightness`
/// la valeur de [`moon_brightness`].
pub fn difficulty_instance(
    difficulty: i32,
    day_time: i64,
    inhabited_time: i64,
    moon_brightness: f32,
) -> (f32, f32) {
    if difficulty == 0 {
        return (0.0, 0.0);
    }
    let hard = difficulty == 3;
    let mut f = 0.75f32;
    let f1 = clamp_f32((day_time as f32 - 72000.0) / 1_440_000.0, 0.0, 1.0) * 0.25;
    f += f1;
    let mut f2 = 0.0f32;
    f2 += clamp_f32(inhabited_time as f32 / 3_600_000.0, 0.0, 1.0)
        * if hard { 1.0 } else { 0.75 };
    f2 += clamp_f32(moon_brightness * 0.25, 0.0, f1);
    if difficulty == 1 {
        f2 *= 0.5;
    }
    f += f2;
    let effective = difficulty as f32 * f;
    let special = if effective < 2.0 {
        0.0
    } else if effective > 4.0 {
        1.0
    } else {
        (effective - 2.0) / 2.0
    };
    (effective, special)
}

/// Ligne `Local Difficulty: %.2f // %.2f (Day %d)` (`Day = dayTime / 24000`).
pub fn debug_local_difficulty_line(effective: f32, special: f32, day_time: i64) -> String {
    format!(
        "Local Difficulty: {:.2} // {:.2} (Day {})",
        effective,
        special,
        day_time / 24000
    )
}

/// Photo des données réelles assemblées par `app/gui.rs` pour
/// `DebugScreenOverlay.getGameInformation` (colonne de gauche).
pub struct DebugGameInfo<'a> {
    /// `Minecraft.showOnlyReducedInfo()` : gamerule `reducedDebugInfo` ou
    /// option client `reducedDebugInfo` (colonne réduite de
    /// `DebugScreenOverlay.getGameInformation`).
    pub reduced: bool,
    pub fps: i32,
    pub max_framerate: i32,
    pub vsync: bool,
    pub graphics: &'a str,
    pub clouds: &'a str,
    pub biome_blend: i32,
    pub drawn_chunks: usize,
    pub total_chunks: usize,
    pub view_distance: i32,
    pub rendered_entities: usize,
    pub entity_count: usize,
    pub culled_entities: usize,
    pub simulation_distance: i32,
    pub particles: usize,
    pub dimension: &'a str,
    pub forced_chunks: usize,
    pub x: f64,
    pub y: f64,
    pub z: f64,
    pub block_x: i32,
    pub block_y: i32,
    pub block_z: i32,
    pub yaw: f32,
    pub pitch: f32,
    pub client_light: i32,
    pub sky_light: i32,
    pub block_light: i32,
    pub biome: &'a str,
    pub local_difficulty: Option<(f32, f32, i64)>,
}

/// Colonne de gauche de `getGameInformation`, dans l'ordre exact de Vanilla,
/// limitée aux lignes calculables avec l'état du port (pas de « Mode », pas de
/// « Time », pas de « Targeted Block » à gauche).
pub fn debug_game_information(info: &DebugGameInfo<'_>) -> Vec<String> {
    if info.reduced {
        // `DebugScreenOverlay.getGameInformation` branche `showOnlyReducedInfo` :
        // version, fps, stats de chunks/entités, P/T, ligne vide, puis
        // `Chunk-relative: %d %d %d` sur `blockPos & 15` (X, Y et Z).
        return vec![
            "Minecraft 1.20.1 (1.20.1/vanilla)".to_string(),
            debug_fps_string(
                info.fps,
                info.max_framerate,
                info.vsync,
                info.graphics,
                info.clouds,
                info.biome_blend,
            ),
            debug_chunk_stats_line(
                info.drawn_chunks,
                info.total_chunks,
                true,
                info.view_distance,
            ),
            debug_entity_stats_line(
                info.rendered_entities,
                info.entity_count,
                info.culled_entities,
                info.simulation_distance,
            ),
            debug_particle_line(info.particles, info.entity_count),
            String::new(),
            format!(
                "Chunk-relative: {} {} {}",
                info.block_x & 15,
                info.block_y & 15,
                info.block_z & 15
            ),
        ];
    }
    let mut lines = vec![
        "Minecraft 1.20.1 (1.20.1/vanilla)".to_string(),
        debug_fps_string(
            info.fps,
            info.max_framerate,
            info.vsync,
            info.graphics,
            info.clouds,
            info.biome_blend,
        ),
        debug_chunk_stats_line(
            info.drawn_chunks,
            info.total_chunks,
            true,
            info.view_distance,
        ),
        debug_entity_stats_line(
            info.rendered_entities,
            info.entity_count,
            info.culled_entities,
            info.simulation_distance,
        ),
        debug_particle_line(info.particles, info.entity_count),
        format!("{} FC: {}", info.dimension, info.forced_chunks),
        String::new(),
        debug_xyz_line(info.x, info.y, info.z),
        debug_block_line(info.block_x, info.block_y, info.block_z),
        debug_chunk_line(
            info.block_x >> 4,
            info.block_y,
            info.block_z >> 4,
        ),
        debug_facing_line(info.yaw, info.pitch),
        debug_client_light_line(info.client_light, info.sky_light, info.block_light),
        format!("Biome: {}", info.biome),
    ];
    if let Some((effective, special, day_time)) = info.local_difficulty {
        lines.push(debug_local_difficulty_line(effective, special, day_time));
    }
    lines
}

/// Colonne système (`getSystemInformation`) : `Display`/`GPU` réels puis
/// `Targeted Block` (Vanilla l'ajoute après les informations d'environnement).
pub fn debug_system_information(
    target: Option<(i32, i32, i32, &str)>,
    gpu: Option<&str>,
    display: Option<(u32, u32)>,
    reduced: bool,
) -> Vec<String> {
    let mut lines = Vec::new();
    if let Some((w, h)) = display {
        lines.push(format!("Display: {}x{}", w, h));
    }
    if let Some(gpu) = gpu {
        lines.push(format!("GPU: {}", gpu));
    }
    if reduced {
        // `showOnlyReducedInfo` : la cible (bloc/fluide/entité) n'est pas
        // collectée ni affichée.
        return lines;
    }
    if let Some((x, y, z, name)) = target {
        lines.push(String::new());
        lines.push(format!("Targeted Block: {}, {}, {}", x, y, z));
        lines.push(name.to_string());
    }
    lines
}

// ── Liste des joueurs (Tab) — `PlayerTabOverlay` (1.20.1) ───────────────────
//
// Port fidèle de `PlayerTabOverlay.render` / `renderTablistScore` /
// `renderPingIcon` :
//   - joueurs triés par `PLAYER_COMPARATOR` (spectateur, nom d'équipe, nom
//     insensible à la casse) et plafonnés à 80 ;
//   - nom formaté par `PlayerTeam.formatNameForTeam` (préfixe + nom + suffixe,
//     couleur d'équipe), spectateur en blanc translucide `0x90FFFFFF` ;
//   - objectif `DisplaySlot::List` : score jaune (`ChatFormatting.YELLOW`)
//     aligné à droite pour `RenderType.INTEGER`, ou cœurs (`RenderType.HEARTS`
//     du critère `health`, colonne de 90 px) ;
//   - header/footer centrés avec panneau `Integer.MIN_VALUE` (0x80000000) et
//     fonds de ligne `getBackgroundColor(0x20FFFFFF)` ;
//   - colonnes de 20 lignes max (`MAX_ROWS_PER_COL`), largeur
//     `min(colonnes × (9 + nom + score + 13), écran − 50) / colonnes`,
//     décalage de 9 px pour la tête (skin absent de l'atlas du port, la
//     géométrie Vanilla est conservée) ;
//   - ping `renderPingIcon` : seuils `<0`, `<150`, `<300`, `<600`, `<1000` →
//     icônes `icons.png` (0, 176 + m×8) ;
//   - `DisplaySlot::BelowName` (extension « liste Tab secondaire ») : ligne
//     `below_name` sous le pseudo, ligne de 18 px par joueur si présente.
//
// `Gui.render` n'affiche la liste solo (1 joueur) que `Tab` tenu ET objectif
// `list` (ou header/footer) présent : voir [`TabListHud::should_render`].

/// Nombre maximal de lignes par colonne (`PlayerTabOverlay.MAX_ROWS_PER_COL`).
pub const TAB_MAX_ROWS_PER_COL: usize = 20;
/// Largeur de la colonne des cœurs (`RenderType.HEARTS` : `90`).
pub const TAB_HEARTS_COLUMN_WIDTH: f32 = 90.0;
/// Fond des panneaux header/corps/footer (`Integer.MIN_VALUE`).
const TAB_PANEL_BG: [f32; 4] = [0.0, 0.0, 0.0, 128.0 / 255.0];
/// Fond d'une ligne (`options.getBackgroundColor(553648127)` = 0x20FFFFFF).
const TAB_ROW_BG: [f32; 4] = [1.0, 1.0, 1.0, 32.0 / 255.0];
/// Score d'objectif INTEGER (`ChatFormatting.YELLOW` = 0xFFFF55).
const TAB_SCORE_YELLOW: [f32; 4] = [1.0, 1.0, 85.0 / 255.0, 1.0];
/// Nom d'un joueur spectateur (`0x90FFFFFF`).
const TAB_SPECTATOR_WHITE: [f32; 4] = [1.0, 1.0, 1.0, 144.0 / 255.0];

/// Joueur listé dans le Tab (`PlayerInfo` + état local utile au port).
#[derive(Debug, Clone, PartialEq)]
pub struct TabPlayerInfo {
    pub name: String,
    /// `PlayerInfo.getLatency()` en ms (`None` = inconnu, icône pleine).
    pub latency_ms: Option<i32>,
    /// `GameType.SPECTATOR` : nom en italique/translucide, pas de score.
    pub spectator: bool,
    /// Santé courante si connue (critère `health` en BelowName).
    pub health: Option<f32>,
}

impl TabPlayerInfo {
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            latency_ms: Some(0),
            spectator: false,
            health: None,
        }
    }
}

/// Score affiché à droite d'une ligne (`PlayerTabOverlay.renderTablistScore`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TabScore {
    /// `ObjectiveCriteria.RenderType.INTEGER` : nombre jaune.
    Integer(i32),
    /// `ObjectiveCriteria.RenderType.HEARTS` (critère `health`) : cœurs.
    Hearts(i32),
}

/// Ligne `DisplaySlot::BelowName` : `PlayerRenderer.renderNameTag` (score +
/// nom d'objectif) ou `♥` + santé pour le critère `health`.
#[derive(Debug, Clone, PartialEq)]
pub struct BelowNameHud {
    pub text: String,
    pub color: [f32; 4],
    pub score: i32,
    pub objective: String,
    /// Vrai si l'objectif est le critère `health` (rendu `♥ <ceil>`).
    pub health: bool,
}

/// Construit la ligne `below_name` d'une entité : `None` si aucun objectif
/// n'est affiché dans `DisplaySlot::BelowName`. `health` alimente le critère
/// `health` (sinon le score de l'objectif sert de repli) ; les autres critères
/// affichent `<score> <nom objectif>` (rouge si le score est négatif).
pub fn below_name_hud(
    sb: &crate::world::scoreboard::Scoreboard,
    entity: &str,
    health: Option<f32>,
) -> Option<BelowNameHud> {
    use crate::world::scoreboard::{DisplaySlot, ScoreboardCriterion};
    let objective_name = sb.display_objective(&DisplaySlot::BelowName)?;
    let objective = sb.objective(objective_name)?;
    let score = objective.scores.get(entity).copied().unwrap_or(0);
    let red = crate::command::components::RED;
    let red = [red[0], red[1], red[2], 1.0];
    if matches!(objective.criterion, ScoreboardCriterion::Health) {
        let hp = health.unwrap_or(score as f32).max(0.0).ceil() as i32;
        return Some(BelowNameHud {
            text: format!("♥ {hp}"),
            color: red,
            score: hp,
            objective: objective.display_name.clone(),
            health: true,
        });
    }
    let label = if objective.display_name.is_empty() {
        objective.name.clone()
    } else {
        objective.display_name.clone()
    };
    let text = if label.is_empty() {
        score.to_string()
    } else {
        format!("{score} {label}")
    };
    Some(BelowNameHud {
        text,
        color: if score < 0 { red } else { WHITE },
        score,
        objective: label,
        health: false,
    })
}

/// Ligne préparée de la liste Tab.
#[derive(Debug, Clone, PartialEq)]
pub struct TabListRow {
    /// Nom affiché (préfixe + nom + suffixe d'équipe).
    pub name: String,
    /// Couleur du texte (couleur d'équipe, blanc sans équipe).
    pub color: [f32; 4],
    /// Score de l'objectif `DisplaySlot::List` (absent sans objectif).
    pub score: Option<TabScore>,
    /// Index d'icône de ping `0..=5` (`renderPingIcon`).
    pub ping_icon: u8,
    pub latency_ms: Option<i32>,
    pub spectator: bool,
    /// Ligne secondaire `DisplaySlot::BelowName` si un objectif y est affiché.
    pub below_name: Option<BelowNameHud>,
}

/// Photo de la liste Tab à dessiner (données pures, testable sans GPU).
#[derive(Debug, Clone, PartialEq)]
pub struct TabListHud {
    pub header: Option<String>,
    pub footer: Option<String>,
    pub rows: Vec<TabListRow>,
    /// Nom affiché de l'objectif `DisplaySlot::List` (`None` sans objectif).
    pub objective_title: Option<String>,
    /// Vrai si l'objectif `DisplaySlot::List` utilise `RenderType.HEARTS`.
    pub objective_hearts: bool,
}

impl TabListHud {
    /// `Gui.render` : la liste n'est dessinée que `Tab` tenu, et en solo
    /// (`localServer`, ≤ 1 joueur) seulement si un objectif `list` (ou un
    /// header/footer, ou plusieurs joueurs) existe — sinon Vanilla la masque.
    pub fn should_render(&self, tab_open: bool) -> bool {
        tab_open
            && (self.rows.len() > 1
                || self.objective_title.is_some()
                || self.header.is_some()
                || self.footer.is_some())
    }

    /// Vrai si au moins une ligne porte une ligne `below_name` (hauteur de
    /// ligne 18 px au lieu de 9).
    pub fn has_below_name(&self) -> bool {
        self.rows.iter().any(|row| row.below_name.is_some())
    }
}

/// `PlayerTabOverlay.renderPingIcon` : index d'icône selon la latence.
pub fn ping_icon_index(latency_ms: Option<i32>) -> u8 {
    let Some(latency) = latency_ms else {
        return 0;
    };
    if latency < 0 {
        5
    } else if latency < 150 {
        0
    } else if latency < 300 {
        1
    } else if latency < 600 {
        2
    } else if latency < 1000 {
        3
    } else {
        4
    }
}

/// `ObjectiveCriteria` par défaut d'un critère : `HEALTH` → `HEARTS`,
/// tout le reste → `INTEGER`.
pub fn objective_is_hearts(objective: &crate::world::scoreboard::ScoreboardObjective) -> bool {
    matches!(
        objective.criterion,
        crate::world::scoreboard::ScoreboardCriterion::Health
    )
}

/// Construit la photo de la liste Tab depuis le scoreboard
/// (`PlayerTabOverlay.render` + `Gui.render`), sans header/footer (le moteur
/// n'a pas de paquet `SetTabListHeaderAndFooter`).
pub fn player_list_hud(
    sb: &crate::world::scoreboard::Scoreboard,
    players: &[TabPlayerInfo],
) -> TabListHud {
    player_list_hud_with_header(sb, players, None, None)
}

/// Variante avec header/footer (`PlayerTabOverlay.setHeader/setFooter`).
pub fn player_list_hud_with_header(
    sb: &crate::world::scoreboard::Scoreboard,
    players: &[TabPlayerInfo],
    header: Option<&str>,
    footer: Option<&str>,
) -> TabListHud {
    use crate::world::scoreboard::DisplaySlot;
    let objective = sb
        .display_objective(&DisplaySlot::List)
        .and_then(|name| sb.objective(name));
    let objective_hearts = objective.is_some_and(objective_is_hearts);
    let objective_title = objective.map(|objective| {
        if objective.display_name.is_empty() {
            objective.name.clone()
        } else {
            objective.display_name.clone()
        }
    });
    // `PLAYER_COMPARATOR` : spectateur, nom d'équipe (vide si aucune), nom
    // insensible à la casse.
    let mut sorted: Vec<(&TabPlayerInfo, String)> = players
        .iter()
        .map(|player| {
            let team_name = sb
                .player_team(&player.name)
                .map(|team| team.name.clone())
                .unwrap_or_default();
            (player, team_name)
        })
        .collect();
    sorted.sort_by(|(a, ta), (b, tb)| {
        (a.spectator as u8)
            .cmp(&(b.spectator as u8))
            .then_with(|| ta.cmp(tb))
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
    sorted.truncate(80);
    let rows = sorted
        .into_iter()
        .map(|(player, _)| {
            let team = sb.player_team(&player.name);
            let (name, color) = match team {
                Some(team) => (
                    team.formatted_member_name(&player.name),
                    team_text_color(&team.color),
                ),
                None => (player.name.clone(), WHITE),
            };
            let score = objective.map(|objective| {
                let value = objective.scores.get(&player.name).copied().unwrap_or(0);
                if objective_hearts {
                    TabScore::Hearts(value)
                } else {
                    TabScore::Integer(value)
                }
            });
            TabListRow {
                name,
                color,
                score,
                ping_icon: ping_icon_index(player.latency_ms),
                latency_ms: player.latency_ms,
                spectator: player.spectator,
                below_name: below_name_hud(sb, &player.name, player.health),
            }
        })
        .collect();
    let normalize = |text: Option<&str>| {
        text.filter(|text| !text.is_empty())
            .map(str::to_string)
    };
    TabListHud {
        header: normalize(header),
        footer: normalize(footer),
        rows,
        objective_title,
        objective_hearts,
    }
}

/// `StringSplitter.splitLines` simplifié : `\n` puis retour à la ligne au
/// caractère pour tenir dans `max_width` (unités GUI).
pub fn wrap_tab_text(
    text: &str,
    max_width: f32,
    measure: &dyn Fn(&str) -> f32,
) -> Vec<String> {
    let mut out = Vec::new();
    for paragraph in text.split('\n') {
        if paragraph.is_empty() {
            out.push(String::new());
            continue;
        }
        let mut line = String::new();
        for ch in paragraph.chars() {
            let mut trial = line.clone();
            trial.push(ch);
            if !line.is_empty() && measure(&trial) > max_width {
                out.push(std::mem::take(&mut line));
                line.push(ch);
            } else {
                line = trial;
            }
        }
        out.push(line);
    }
    out
}

/// Ligne positionnée de la liste Tab (unités GUI).
#[derive(Debug, Clone, PartialEq)]
pub struct TabRowLayout {
    pub index: usize,
    /// Fond de ligne `(x, y, colonne_i1, hauteur_ligne − 1)`.
    pub background: [f32; 4],
    /// Position du nom (décalée de la tête, 9 px).
    pub name_pos: [f32; 2],
    /// Position de la ligne `below_name` (sous le nom).
    pub below_pos: Option<[f32; 2]>,
    /// Zone du score INTEGER `(gauche, droite)`.
    pub score_span: Option<(f32, f32)>,
    /// Position de la zone des cœurs (`RenderType.HEARTS`, largeur 90).
    pub hearts_left: Option<f32>,
    /// Coin haut-gauche de l'icône de ping (`x + i1 − 11`, `y`).
    pub ping_pos: [f32; 2],
}

/// Géométrie pure de la liste Tab (`PlayerTabOverlay.render`), en unités GUI.
#[derive(Debug, Clone, PartialEq)]
pub struct TabListLayout {
    pub header_bg: Option<[f32; 4]>,
    pub header_text: Vec<String>,
    pub header_pos: Vec<[f32; 2]>,
    pub body_bg: [f32; 4],
    pub rows: Vec<TabRowLayout>,
    pub footer_bg: Option<[f32; 4]>,
    pub footer_text: Vec<String>,
    pub footer_pos: Vec<[f32; 2]>,
    pub column_width: f32,
    pub panel_width: f32,
    pub columns: usize,
    pub rows_per_column: usize,
    pub row_height: f32,
}

/// Calcule la géométrie de la liste Tab sans GPU (`measure` = largeur texte
/// en GUI px). Reproduit `PlayerTabOverlay.render` : colonnes au-delà de 20
/// lignes, centrage horizontal, header/footer et colonnes de score.
pub fn tab_list_layout(
    screen_w: f32,
    hud: &TabListHud,
    measure: &dyn Fn(&str) -> f32,
) -> TabListLayout {
    let name_w = hud
        .rows
        .iter()
        .map(|row| {
            let below_w = row
                .below_name
                .as_ref()
                .map(|below| measure(&below.text))
                .unwrap_or(0.0);
            measure(&row.name).max(below_w)
        })
        .fold(0.0f32, f32::max);
    // `j` = largeur de `" " + score` (seulement pour RenderType.INTEGER).
    let score_col = if hud.objective_title.is_some() && !hud.objective_hearts {
        hud.rows
            .iter()
            .filter_map(|row| row.score.as_ref())
            .map(|score| match score {
                TabScore::Integer(value) => measure(&format!(" {value}")),
                TabScore::Hearts(_) => 0.0,
            })
            .fold(0.0f32, f32::max)
    } else {
        0.0
    };
    let score_width = if hud.objective_title.is_none() {
        0.0
    } else if hud.objective_hearts {
        TAB_HEARTS_COLUMN_WIDTH
    } else {
        score_col
    };
    // `flag` = localServer || encrypted : 9 px réservés au visage.
    let head_slot = 9.0;
    let count = hud.rows.len();
    let mut rows_per_column = count;
    let mut columns = 1usize;
    while rows_per_column > TAB_MAX_ROWS_PER_COL {
        columns += 1;
        rows_per_column = (count + columns - 1) / columns;
    }
    let content_w = head_slot + name_w + score_width + 13.0;
    let column_width =
        (columns as f32 * content_w).min((screen_w - 50.0).max(1.0)) / columns as f32;
    let grid_w = column_width * columns as f32 + (columns as f32 - 1.0) * 5.0;
    let start_x = screen_w / 2.0 - grid_w / 2.0;
    let row_height = if hud.has_below_name() { 18.0 } else { 9.0 };
    let text_max = (screen_w - 50.0).max(1.0);
    let header_text = hud
        .header
        .as_ref()
        .map(|header| wrap_tab_text(header, text_max, measure))
        .unwrap_or_default();
    let footer_text = hud
        .footer
        .as_ref()
        .map(|footer| wrap_tab_text(footer, text_max, measure))
        .unwrap_or_default();
    let mut panel_width = grid_w;
    for line in header_text.iter().chain(footer_text.iter()) {
        panel_width = panel_width.max(measure(line));
    }
    let panel_left = screen_w / 2.0 - panel_width / 2.0 - 1.0;
    let panel_right = screen_w / 2.0 + panel_width / 2.0 + 1.0;
    let panel_w = panel_right - panel_left;

    let mut y = 10.0;
    let mut header_bg = None;
    let mut header_pos = Vec::new();
    if !header_text.is_empty() {
        let height = header_text.len() as f32 * 9.0;
        header_bg = Some([panel_left, y - 1.0, panel_w, height + 1.0]);
        for line in &header_text {
            let width = measure(line);
            header_pos.push([screen_w / 2.0 - width / 2.0, y]);
            y += 9.0;
        }
        y += 1.0;
    }

    let body_top = y;
    let body_height = rows_per_column as f32 * row_height;
    let body_bg = [panel_left, body_top - 1.0, panel_w, body_height + 1.0];
    let mut rows = Vec::with_capacity(count);
    let per_col = rows_per_column.max(1);
    for (index, row) in hud.rows.iter().enumerate() {
        let col = index / per_col;
        let row_in_col = index % per_col;
        let x = start_x + col as f32 * column_width + col as f32 * 5.0;
        let row_y = body_top + row_in_col as f32 * row_height;
        let name_x = x + head_slot;
        let score_span = if hud.objective_title.is_some() && !hud.objective_hearts {
            let left = name_x + name_w + 1.0;
            Some((left, left + score_width))
        } else {
            None
        };
        let hearts_left = if hud.objective_title.is_some() && hud.objective_hearts {
            Some(name_x + name_w + 1.0)
        } else {
            None
        };
        rows.push(TabRowLayout {
            index,
            background: [x, row_y, column_width, row_height - 1.0],
            name_pos: [name_x, row_y],
            below_pos: row
                .below_name
                .as_ref()
                .map(|_| [name_x, row_y + 9.0]),
            score_span,
            hearts_left,
            ping_pos: [x + column_width - 11.0, row_y],
        });
    }

    let mut footer_bg = None;
    let mut footer_pos = Vec::new();
    if !footer_text.is_empty() {
        let mut fy = body_top + body_height + 1.0;
        let height = footer_text.len() as f32 * 9.0;
        footer_bg = Some([panel_left, fy - 1.0, panel_w, height + 1.0]);
        for line in &footer_text {
            let width = measure(line);
            footer_pos.push([screen_w / 2.0 - width / 2.0, fy]);
            fy += 9.0;
        }
    }

    TabListLayout {
        header_bg,
        header_text,
        header_pos,
        body_bg,
        rows,
        footer_bg,
        footer_text,
        footer_pos,
        column_width,
        panel_width,
        columns,
        rows_per_column,
        row_height,
    }
}

/// Cœurs d'une ligne Tab (`PlayerTabOverlay.renderTablistHearts`, sans état
/// d'animation : `displayed = score`).
#[derive(Debug, Clone, PartialEq)]
pub struct TabHeartsLayout {
    /// Cœurs dessinés (`ceil(max(hp, displayed) / 2)`).
    pub hearts: usize,
    /// Cœurs de la rangée (`max(hp, max(displayed, 20)) / 2`).
    pub total: usize,
    /// Espacement en pixels GUI (`floor(min((largeur − 4) / total, 9))`).
    pub spacing: f32,
    /// Texte compact `« xhp »` quand l'espacement ≤ 3.
    pub compact_text: Option<String>,
    /// Dernier cœur à moitié (score impair).
    pub half_heart: bool,
}

/// Géométrie des cœurs de la liste Tab (`renderTablistHearts`).
pub fn tab_hearts_layout(score: i32, displayed: i32, left: f32, right: f32) -> TabHeartsLayout {
    let hp = score.max(0) as usize;
    let shown = displayed.max(0) as usize;
    let hearts = (hp.max(shown) + 1) / 2;
    let total = hp.max(shown.max(20)) / 2;
    let spacing = if total == 0 {
        9.0
    } else {
        (((right - left - 4.0) / total as f32).min(9.0)).floor().max(0.0)
    };
    let compact_text = if spacing <= 3.0 {
        Some(format!("{:.1}hp", score.max(0) as f32 / 2.0))
    } else {
        None
    };
    TabHeartsLayout {
        hearts,
        total,
        spacing,
        compact_text,
        half_heart: hp % 2 == 1,
    }
}

/// Dessine la liste des joueurs (Tab) à partir de la photo [`TabListHud`]
/// (`PlayerTabOverlay.render`). Les skins ne sont pas disponibles dans
/// l'atlas du port : le décalage de 9 px de la tête est conservé.
pub fn draw_player_list(gui: &mut GuiRenderer, scale: f32, hud: &TabListHud) {
    let (sw_px, _) = gui.screen;
    let screen_w = sw_px / scale;
    let layout = {
        let measure = |text: &str| gui.text_width(text, scale) / scale;
        tab_list_layout(screen_w, hud, &measure)
    };
    let rect = |r: [f32; 4]| {
        [
            r[0] * scale,
            r[1] * scale,
            r[2] * scale,
            r[3] * scale,
        ]
    };
    if let Some(bg) = layout.header_bg {
        gui.draw_rect(rect(bg), TAB_PANEL_BG);
    }
    for (line, pos) in layout.header_text.iter().zip(layout.header_pos.iter()) {
        gui.draw_text(line, pos[0] * scale, pos[1] * scale, scale, WHITE);
    }
    gui.draw_rect(rect(layout.body_bg), TAB_PANEL_BG);
    for row_layout in &layout.rows {
        let row = &hud.rows[row_layout.index];
        gui.draw_rect(rect(row_layout.background), TAB_ROW_BG);
        let name_color = if row.spectator {
            TAB_SPECTATOR_WHITE
        } else {
            row.color
        };
        gui.draw_text(
            &row.name,
            row_layout.name_pos[0] * scale,
            row_layout.name_pos[1] * scale,
            scale,
            name_color,
        );
        if let (Some(below), Some(pos)) = (&row.below_name, row_layout.below_pos) {
            gui.draw_text_no_shadow(
                &below.text,
                pos[0] * scale,
                pos[1] * scale,
                scale,
                below.color,
            );
        }
        if !row.spectator {
            match row.score.as_ref() {
                Some(TabScore::Integer(value)) => {
                    if let Some((_left, right)) = row_layout.score_span {
                        let text = value.to_string();
                        let width = gui.text_width(&text, scale) / scale;
                        gui.draw_text(
                            &text,
                            (right - width) * scale,
                            row_layout.name_pos[1] * scale,
                            scale,
                            TAB_SCORE_YELLOW,
                        );
                    }
                }
                Some(TabScore::Hearts(hp)) => {
                    if let Some(left) = row_layout.hearts_left {
                        draw_tab_hearts(
                            gui,
                            scale,
                            *hp,
                            *hp,
                            left,
                            left + TAB_HEARTS_COLUMN_WIDTH,
                            row_layout.name_pos[1],
                        );
                    }
                }
                None => {}
            }
        }
        let src_y = 176.0 + row.ping_icon as f32 * 8.0;
        gui.draw_region(
            "minecraft_textures_gui_icons",
            [
                row_layout.ping_pos[0] * scale,
                row_layout.ping_pos[1] * scale,
                10.0 * scale,
                8.0 * scale,
            ],
            [0.0, src_y, 10.0, 8.0],
            WHITE,
        );
    }
    if let Some(bg) = layout.footer_bg {
        gui.draw_rect(rect(bg), TAB_PANEL_BG);
    }
    for (line, pos) in layout.footer_text.iter().zip(layout.footer_pos.iter()) {
        gui.draw_text(line, pos[0] * scale, pos[1] * scale, scale, WHITE);
    }
}

/// Cœurs de la liste Tab (`renderTablistHearts`) : cœurs vides
/// `icons.png (16,0)`, pleins `(52,0)` / dorés `(160,0)`, moitiés
/// `(61,0)` / `(169,0)` ; texte `xhp` dégradé rouge→vert si l'espacement ≤ 3.
fn draw_tab_hearts(
    gui: &mut GuiRenderer,
    scale: f32,
    score: i32,
    displayed: i32,
    left: f32,
    right: f32,
    y: f32,
) {
    let layout = tab_hearts_layout(score, displayed, left, right);
    if layout.hearts == 0 {
        return;
    }
    if let Some(text) = &layout.compact_text {
        let fraction = (score.max(0) as f32 / 20.0).clamp(0.0, 1.0);
        let color = [1.0 - fraction, fraction, 0.0, 1.0];
        let width = gui.text_width(text, scale) / scale;
        gui.draw_text(
            text,
            ((left + right - width) / 2.0) * scale,
            y * scale,
            scale,
            color,
        );
        return;
    }
    let x_for = |index: usize| (left + index as f32 * layout.spacing) * scale;
    for index in layout.hearts..layout.total {
        gui.draw_region(
            "minecraft_textures_gui_icons",
            [x_for(index), y * scale, 9.0 * scale, 9.0 * scale],
            [16.0, 0.0, 9.0, 9.0],
            WHITE,
        );
    }
    for index in 0..layout.hearts {
        let half = index * 2 + 1 == score.max(0) as usize;
        let src_x = if half {
            if index >= 10 { 169.0 } else { 61.0 }
        } else if index >= 10 {
            160.0
        } else {
            52.0
        };
        gui.draw_region(
            "minecraft_textures_gui_icons",
            [x_for(index), y * scale, 9.0 * scale, 9.0 * scale],
            [src_x, 0.0, 9.0, 9.0],
            WHITE,
        );
    }
}

// ── Nametags monde (`EntityRenderer.renderNameTag` / `PlayerRenderer`) ─────

/// Distance maximale d'affichage d'un nametag (`LivingEntityRenderer` :
/// `64` blocs, au carré).
pub const NAME_TAG_MAX_DISTANCE_SQ: f32 = 64.0 * 64.0;

/// Nametag monde prêt à projeter (nom formaté par l'équipe + ligne
/// `below_name` éventuelle).
#[derive(Debug, Clone, PartialEq)]
pub struct WorldNameTag {
    /// Point d'ancrage au-dessus de l'entité (monde).
    pub position: [f32; 3],
    pub name: String,
    pub color: [f32; 4],
    pub below_name: Option<BelowNameHud>,
    /// Distance² à la caméra (tri et culling 64 blocs).
    pub distance_sq: f32,
}

/// Projette un point monde en coordonnées GUI via la matrice MVP caméra
/// (colonne-majeure `mvp[colonne][ligne]`, même convention que
/// `Frustum::from_mvp`). `None` derrière la caméra ou hors écran.
pub fn project_world_to_gui(
    mvp: &[[f32; 4]; 4],
    position: [f32; 3],
    screen_w: f32,
    screen_h: f32,
) -> Option<[f32; 2]> {
    let row = |index: usize| [mvp[0][index], mvp[1][index], mvp[2][index], mvp[3][index]];
    let p = [position[0], position[1], position[2], 1.0];
    let dot = |r: [f32; 4]| r[0] * p[0] + r[1] * p[1] + r[2] * p[2] + r[3] * p[3];
    let w = dot(row(3));
    if w <= 1.0e-4 {
        return None;
    }
    let ndc_x = dot(row(0)) / w;
    let ndc_y = dot(row(1)) / w;
    if !(-1.0..=1.0).contains(&ndc_x) || !(-1.0..=1.0).contains(&ndc_y) {
        return None;
    }
    Some([
        (ndc_x * 0.5 + 0.5) * screen_w,
        (0.5 - ndc_y * 0.5) * screen_h,
    ])
}

/// Dessine les nametags monde dans la passe GUI (projetés par `mvp`, au-dessus
/// du HUD selon l'ordre d'appel) : fond noir alpha 0.25
/// (`getBackgroundColor(0.25F)`), nom coloré par l'équipe, puis
/// `below_name` sur la ligne du dessous.
pub fn draw_world_name_tags(
    gui: &mut GuiRenderer,
    scale: f32,
    mvp: &[[f32; 4]; 4],
    tags: &[WorldNameTag],
) {
    let (sw_px, sh_px) = gui.screen;
    let sw = sw_px / scale;
    let sh = sh_px / scale;
    for tag in tags {
        if tag.distance_sq > NAME_TAG_MAX_DISTANCE_SQ {
            continue;
        }
        let Some(pos) = project_world_to_gui(mvp, tag.position, sw, sh) else {
            continue;
        };
        let name_w = gui.text_width(&tag.name, scale) / scale;
        let below_w = tag
            .below_name
            .as_ref()
            .map(|below| gui.text_width(&below.text, scale) / scale)
            .unwrap_or(0.0);
        let width = name_w.max(below_w);
        let height = if tag.below_name.is_some() { 20.0 } else { 10.0 };
        gui.draw_rect(
            [
                (pos[0] - width / 2.0 - 2.0) * scale,
                (pos[1] - 2.0) * scale,
                (width + 4.0) * scale,
                height * scale,
            ],
            [0.0, 0.0, 0.0, 0.25],
        );
        gui.draw_text_no_shadow(
            &tag.name,
            (pos[0] - name_w / 2.0) * scale,
            pos[1] * scale,
            scale,
            tag.color,
        );
        if let Some(below) = &tag.below_name {
            gui.draw_text_no_shadow(
                &below.text,
                (pos[0] - below_w / 2.0) * scale,
                (pos[1] + 10.0) * scale,
                scale,
                below.color,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Coordonnées exactes d'`icons.png` pour `Gui.HeartType.getX` :
    /// `16 + (index × 2 + demi + clignotement) × 9`.
    #[test]
    fn coordonnees_coeurs_vanilla() {
        // NORMAL (index 2) : plein 52, demi 61, clignotant 70/79.
        assert_eq!(HeartType::Normal.texture_x(false, false), 52.0);
        assert_eq!(HeartType::Normal.texture_x(true, false), 61.0);
        assert_eq!(HeartType::Normal.texture_x(false, true), 70.0);
        assert_eq!(HeartType::Normal.texture_x(true, true), 79.0);
        // POISONED (4) / WITHERED (6) / FROZEN (9, sans clignotement).
        assert_eq!(HeartType::Poisoned.texture_x(false, false), 88.0);
        assert_eq!(HeartType::Poisoned.texture_x(true, false), 97.0);
        assert_eq!(HeartType::Poisoned.texture_x(false, true), 106.0);
        assert_eq!(HeartType::Withered.texture_x(false, false), 124.0);
        assert_eq!(HeartType::Withered.texture_x(true, false), 133.0);
        assert_eq!(HeartType::Withered.texture_x(false, true), 142.0);
        assert_eq!(HeartType::Frozen.texture_x(false, false), 178.0);
        assert_eq!(HeartType::Frozen.texture_x(true, false), 187.0);
        // ABSORBING (8) : plein 160, demi 169 — jamais clignotant.
        assert_eq!(HeartType::Absorbing.texture_x(false, false), 160.0);
        assert_eq!(HeartType::Absorbing.texture_x(true, false), 169.0);
        // CONTAINER (0) : (16,0), (25,0) pendant le clignotement.
        assert_eq!(HeartType::Container.texture_x(false, false), 16.0);
        assert_eq!(HeartType::Container.texture_x(false, true), 25.0);
    }

    /// Secousse des cœurs : `health + absorption ≤ 4` ; offsets `nextInt(2)`
    /// tirés dans l'ordre de dessin (index le plus haut d'abord), graine
    /// `tickCount × 312871`.
    #[test]
    fn secousse_des_coeurs_vanilla() {
        assert!(!hearts_shake(5, 0));
        assert!(hearts_shake(4, 0));
        assert!(hearts_shake(3, 1));
        assert!(!hearts_shake(4, 1));

        // Au-dessus du seuil : aucun offset, quel que soit le tick.
        assert_eq!(heart_shake_offsets(10, false, 1), vec![0; 10]);
        // Tick 0 : tirages [1,1,0,1,1,0,1,0,1,1] (i1 = 9 → 0), donc index
        // croissant = ordre inverse.
        assert_eq!(
            heart_shake_offsets(10, true, 0),
            vec![1, 1, 0, 1, 0, 1, 1, 0, 1, 1]
        );
        // Tick 1 : tirages [1,0,0,1,1,0,0,0,0,0].
        assert_eq!(
            heart_shake_offsets(10, true, 1),
            vec![0, 0, 0, 0, 0, 1, 1, 0, 0, 1]
        );
        // Déterministe et borné 0..1.
        let a = heart_shake_offsets(12, true, 19);
        assert_eq!(a, heart_shake_offsets(12, true, 19));
        assert!(a.iter().all(|&o| (0..=1).contains(&o)));
    }

    /// Rangées de cœurs (`Gui.renderPlayerHealth`) : 20 PV = 1 rangée
    /// (espacement 11) ; 20 + 4 d'absorption = 2 rangées (espacement 10) ;
    /// 40 PV = 2 rangées.
    #[test]
    fn rangees_de_coeurs_vanilla() {
        assert_eq!(heart_rows(20.0, 0), 1);
        assert_eq!(heart_row_spacing(1), 11.0);
        assert_eq!(heart_rows(20.0, 4), 2);
        assert_eq!(heart_row_spacing(2), 10.0);
        assert_eq!(heart_rows(40.0, 0), 2);
        assert_eq!(heart_rows(30.0, 0), 2);
        assert_eq!(heart_row_spacing(3), 9.0);
    }

    /// Index du cœur de régénération : `tick % ceil(maxHealth + 5)`.
    #[test]
    fn index_regeneration_vanilla() {
        assert_eq!(regeneration_heart_index(0, 20.0), 0);
        assert_eq!(regeneration_heart_index(24, 20.0), 24);
        assert_eq!(regeneration_heart_index(25, 20.0), 0);
        assert_eq!(regeneration_heart_index(26, 20.0), 1);
        assert_eq!(regeneration_heart_index(-1, 20.0), 24, "modulo positif");
    }

    /// Effets → cœurs : absorption `4 × (amp+1)`, Health Boost `+4 × (amp+1)`,
    /// priorité Poison > Wither.
    #[test]
    fn etat_des_coeurs_depuis_les_effets() {
        let mut effects = ActiveEffects::default();
        assert_eq!(absorption_amount(&effects), 0);
        assert_eq!(max_health_with_effects(&effects), PLAYER_MAX_HEALTH);
        assert_eq!(heart_type_for_effects(&effects, false), HeartType::Normal);

        effects.add(ActiveEffect {
            id: "minecraft:absorption".to_string(),
            amplifier: 1,
            duration: 100,
            ambient: false,
            show_particles: true,
            show_icon: true,
        });
        assert_eq!(absorption_amount(&effects), 8);

        effects.add(ActiveEffect {
            id: "minecraft:health_boost".to_string(),
            amplifier: 0,
            duration: 100,
            ambient: false,
            show_particles: true,
            show_icon: true,
        });
        assert_eq!(max_health_with_effects(&effects), 24.0);

        effects.add(ActiveEffect {
            id: "minecraft:wither".to_string(),
            amplifier: 0,
            duration: 100,
            ambient: false,
            show_particles: true,
            show_icon: true,
        });
        assert_eq!(heart_type_for_effects(&effects, false), HeartType::Withered);
        effects.add(ActiveEffect {
            id: "minecraft:poison".to_string(),
            amplifier: 0,
            duration: 100,
            ambient: false,
            show_particles: true,
            show_icon: true,
        });
        assert_eq!(heart_type_for_effects(&effects, false), HeartType::Poisoned);
        // Gelé : Poison/Wither priment encore sur Frozen ; sinon Frozen.
        assert_eq!(heart_type_for_effects(&effects, true), HeartType::Poisoned);
        effects.remove("minecraft:poison");
        effects.remove("minecraft:wither");
        assert_eq!(heart_type_for_effects(&effects, true), HeartType::Frozen);
        assert_eq!(heart_type_for_effects(&effects, false), HeartType::Normal);
    }

    /// Indicateur de hotbar : côté gauche pour main droite (`i − 91 − 22`),
    /// barre 18×18, remplissage vertical `l1 = (int)(f × 19)`.
    #[test]
    fn geometrie_indicateur_attaque_hotbar() {
        // 854×480 à l'échelle 2 → 427×240 GUI. i = 122,5 ; j2 = 220.
        // Main droite : k2 = 122,5 − 113 = 9,5 → x = 19 px.
        let l = hotbar_attack_layout(854.0, 480.0, 2.0, 0.5, false).expect("f < 1");
        assert_eq!(l.background, [19.0, 440.0, 36.0, 36.0]);
        // l1 = (int)9,5 = 9 → y = (220 + 18 − 9) × 2 = 458, h = 18.
        assert_eq!(l.progress, Some([19.0, 458.0, 36.0, 18.0]));
        assert_eq!(l.progress_src, [18.0, 103.0, 18.0, 9.0]);
        // Main gauche : k2 = 122,5 + 97 = 219,5 → x = 439 px.
        let l = hotbar_attack_layout(854.0, 480.0, 2.0, 0.25, true).expect("f < 1");
        assert_eq!(l.background[0], 439.0);
        // f = 0 : fond seul, remplissage nul.
        let l = hotbar_attack_layout(854.0, 480.0, 2.0, 0.0, false).unwrap();
        assert_eq!(l.progress, None);
        assert_eq!(l.progress_src, [18.0, 112.0, 18.0, 0.0]);
        // Rechargé : rien.
        assert!(hotbar_attack_layout(854.0, 480.0, 2.0, 1.0, false).is_none());
    }

    /// Indicateur du viseur : `k = w/2 − 8`, `j = h/2 − 7 + 16` ;
    /// progression `l = (int)(f × 17)`, icône pleine seulement si cible
    /// vivante, `f >= 1` et délai > 5 ticks.
    #[test]
    fn geometrie_indicateur_attaque_viseur() {
        // 854×480 à l'échelle 2 → 427×240 GUI. k = 205,5 ; j = 129.
        match crosshair_attack_layout(854.0, 480.0, 2.0, 0.5, 12.5, false) {
            Some(CrosshairAttackLayout::Progress {
                background,
                progress,
                progress_src,
            }) => {
                assert_eq!(background, [411.0, 258.0, 32.0, 8.0]);
                // l = (int)8,5 = 8 → largeur 16 px.
                assert_eq!(progress, Some([411.0, 258.0, 16.0, 8.0]));
                assert_eq!(progress_src, [52.0, 94.0, 8.0, 4.0]);
            }
            other => panic!("progression attendue, obtenu {other:?}"),
        }
        // Cible vivante + arme rechargée + délai > 5 : icône pleine.
        assert_eq!(
            crosshair_attack_layout(854.0, 480.0, 2.0, 1.0, 12.5, true),
            Some(CrosshairAttackLayout::Full([411.0, 258.0, 32.0, 32.0]))
        );
        // Délai ≤ 5 (arme rapide) : pas d'icône pleine.
        assert!(crosshair_attack_layout(854.0, 480.0, 2.0, 1.0, 5.0, true).is_none());
        // Pas de cible : rien une fois rechargé.
        assert!(crosshair_attack_layout(854.0, 480.0, 2.0, 1.0, 12.5, false).is_none());
        // f = 0 : fond seul.
        match crosshair_attack_layout(854.0, 480.0, 2.0, 0.0, 12.5, false) {
            Some(CrosshairAttackLayout::Progress { progress, .. }) => assert_eq!(progress, None),
            other => panic!("fond attendu, obtenu {other:?}"),
        }
    }

    /// Demi-unités : `2i+1 < valeur` → pleine, `== valeur` → demi (Vanilla
    /// `Gui.renderPlayerHealth`, cœurs comme faim).
    #[test]
    fn icones_en_demi_unites() {
        // 20 : 10 icônes pleines, aucun demi.
        for i in 0..BAR_ICONS {
            assert_eq!(icon_state(20, i), 2);
        }
        // 17 PV : pleines i=0..7, demi au i=8, vide au i=9.
        assert_eq!(icon_state(17, 7), 2);
        assert_eq!(icon_state(17, 8), 1);
        assert_eq!(icon_state(17, 9), 0);
        // 1 : demi au premier, vide ensuite.
        assert_eq!(icon_state(1, 0), 1);
        assert_eq!(icon_state(1, 1), 0);
        // 0 : tout vide.
        for i in 0..BAR_ICONS {
            assert_eq!(icon_state(0, i), 0);
        }
        // Faim impaire : 3 → plein, demi, vide.
        assert_eq!(icon_state(3, 0), 2);
        assert_eq!(icon_state(3, 1), 1);
        assert_eq!(icon_state(3, 2), 0);
    }

    /// Secousse : nulle au-dessus du seuil (`foodLevel > 6`), bornée à
    /// -1..=1 en dessous, déterministe pour un tick donné.
    #[test]
    fn secousse_bornee_et_declenchee() {
        for tick in [0i64, 1, 7, 20, 12_345] {
            assert_eq!(hunger_shake_offsets(20, tick), [0; BAR_ICONS], "food 20");
            assert_eq!(hunger_shake_offsets(7, tick), [0; BAR_ICONS], "food 7 > 6");
        }
        // Faim 6 : période 6*3+1 = 19 → secousse aux ticks multiples de 19.
        assert!(hunger_shake_offsets(6, 1).iter().all(|&o| o == 0));
        let offsets = hunger_shake_offsets(6, 19);
        assert!(offsets.iter().all(|o| (-1..=1).contains(o)), "offset borné");
        assert_eq!(hunger_shake_offsets(6, 19), offsets, "déterministe");
        // Faim 0 : période 1 → secousse à chaque tick, toujours bornée.
        let z = hunger_shake_offsets(0, 0);
        assert!(z.iter().all(|o| (-1..=1).contains(o)));
        // Faim hors bornes : pas de panique, comportement borné.
        assert_eq!(hunger_shake_offsets(-5, 0), z);
    }

    /// Offset exact de `java.util.Random` (graine `tickCount * 312871`) :
    /// vecteurs vérifiés contre Java 17 (`new Random(); setSeed(tick * 312871)`).
    #[test]
    fn offset_aleatoire_identique_a_java() {
        let attendu_tick_1 = [1, 1, 2, 0, 0, 0, 2, 2, 2, 1];
        let mut rng = JavaRandom::new(312_871);
        let mut values = [0i32; BAR_ICONS];
        for v in values.iter_mut() {
            *v = rng.next_int(3);
        }
        assert_eq!(values, attendu_tick_1);
        // `hunger_shake_offsets` applique `nextInt(3) - 1` dans l'ordre de
        // dessin Vanilla (index 0 = icône de droite).
        let mut attendu = [0i32; BAR_ICONS];
        for i4 in 0..BAR_ICONS {
            attendu[i4] = attendu_tick_1[i4] - 1;
        }
        assert_eq!(hunger_shake_offsets(0, 1), attendu);
    }

    /// Barre d'armure : mêmes demi-unités que les cœurs (`2i+1 < armure` →
    /// pleine, `==` → demie, sinon vide) — 15 points = 7 pleines + 1 demie.
    #[test]
    fn icones_armure_en_demi_unites() {
        for i in 0..BAR_ICONS {
            assert_eq!(icon_state(20, i), 2, "20 : toutes pleines");
        }
        assert_eq!(icon_state(15, 6), 2);
        assert_eq!(icon_state(15, 7), 1, "15 : 7 pleines + 1 demie");
        assert_eq!(icon_state(15, 8), 0);
        assert_eq!(icon_state(1, 0), 1);
        assert_eq!(icon_state(1, 1), 0);
        for i in 0..BAR_ICONS {
            assert_eq!(icon_state(0, i), 0, "0 : rien");
        }
    }

    /// Positions Vanilla des rangées (`Gui.renderPlayerHealth`) : cœurs
    /// `i1 + i*8` ; faim et air `j1 − j5*8 − 9` (bulles de droite à gauche,
    /// `101 + i*8` en partant du bord gauche) ; armure/air à −10/−20 px GUI.
    #[test]
    fn positions_vanilla_des_barres() {
        let bar_x = 100.0f32;
        let scale = 1.0f32;
        let heart_x = |i: usize| bar_x + i as f32 * 8.0 * scale;
        assert_eq!(heart_x(0), 100.0);
        assert_eq!(heart_x(9), 172.0);
        // Air : `i` de gauche à droite ↔ `j5 = 9 − i`.
        let air_x = |i: usize| bar_x + (173.0 - (BAR_ICONS - 1 - i) as f32 * 8.0) * scale;
        assert_eq!(air_x(0), 201.0, "101 depuis bar_x");
        assert_eq!(air_x(9), 273.0, "bord droit de la barre (182)");
        // Faim : `j1 − i*8 − 9` (index 0 = bord droit) ; l'air est indexé de
        // gauche à droite mais occupe les mêmes abscisses.
        let food_x = |i: usize| bar_x + (173.0 - i as f32 * 8.0) * scale;
        assert_eq!(food_x(0), air_x(9), "bord droit");
        assert_eq!(food_x(9), air_x(0), "bord gauche");
    }

    /// Chiffres romains de l'amplificateur (`amplifier + 1`), y compris les
    /// formes soustractives et le repli décimal au-delà de 3999.
    #[test]
    fn roman_amplifier_vanilla() {
        assert_eq!(roman_amplifier(0), "I");
        assert_eq!(roman_amplifier(1), "II");
        assert_eq!(roman_amplifier(2), "III");
        assert_eq!(roman_amplifier(3), "IV");
        assert_eq!(roman_amplifier(4), "V");
        assert_eq!(roman_amplifier(8), "IX");
        assert_eq!(roman_amplifier(9), "X");
        assert_eq!(roman_amplifier(39), "XL");
        assert_eq!(roman_amplifier(255), "CCLVI");
        // Amplificateur négatif (NBT corrompu) : traité comme I.
        assert_eq!(roman_amplifier(-5), "I");
        assert_eq!(roman_amplifier(4000), "4001", "repli décimal");
    }

    /// `StringUtil.formatTickDuration` (`MM:SS` / `HH:MM:SS`) et
    /// `effect.duration.infinite` pour la durée infinie `-1`.
    #[test]
    fn format_duration_mm_ss_et_infini() {
        assert_eq!(format_duration(-1), "∞");
        assert_eq!(format_duration(0), "00:00");
        assert_eq!(format_duration(19), "00:00", "moins d'une seconde");
        assert_eq!(format_duration(20), "00:01");
        assert_eq!(format_duration(1199), "00:59");
        assert_eq!(format_duration(1200), "01:00");
        assert_eq!(format_duration(3000), "02:30");
        assert_eq!(format_duration(6000), "05:00");
        assert_eq!(format_duration(72_000), "01:00:00", "heures ajoutées");
        assert_eq!(format_duration(-7), "00:00", "durée invalide expirée");
    }

    /// Chemin de la texture réelle, sans namespace : `mob_effect/<id>.png`.
    #[test]
    fn texture_icone_effet_vanilla() {
        assert_eq!(
            effect_icon_texture("minecraft:speed"),
            "minecraft_textures_mob_effect_speed"
        );
        assert_eq!(
            effect_icon_texture("minecraft:fire_resistance"),
            "minecraft_textures_mob_effect_fire_resistance"
        );
        assert_eq!(
            effect_icon_texture("night_vision"),
            "minecraft_textures_mob_effect_night_vision"
        );
    }

    /// Icônes 24×24 GUI px, alignées à droite (marge 1 px), pas vertical de
    /// 25 px — échelles GUI 1 et 2.
    #[test]
    fn icones_effets_deux_lignes_alignees_a_droite() {
        // Échelle 1 : 320 px de large → x = 320 − 25, bord droit à 319.
        let first = effect_icon_layout(320.0, 1.0, true, 0);
        assert_eq!(first, [295.0, 1.0, 24.0, 24.0]);
        assert_eq!(first[0] + first[2], 319.0);
        // Bénéfiques sur la même ligne, empilés vers la gauche.
        assert_eq!(effect_icon_layout(320.0, 1.0, true, 1), [270.0, 1.0, 24.0, 24.0]);
        assert_eq!(effect_icon_layout(320.0, 1.0, true, 2), [245.0, 1.0, 24.0, 24.0]);
        // Autres effets : ligne `y = 1 + 26`.
        assert_eq!(effect_icon_layout(320.0, 1.0, false, 0), [295.0, 27.0, 24.0, 24.0]);
        assert_eq!(effect_icon_layout(320.0, 1.0, false, 1), [270.0, 27.0, 24.0, 24.0]);

        // Échelle 2 : toute la géométrie est doublée.
        let l2 = effect_icon_layout(320.0, 2.0, true, 0);
        assert_eq!(l2, [270.0, 2.0, 48.0, 48.0]);
        assert_eq!(l2[0] + l2[2], 318.0, "marge de 1 GUI px");
        assert_eq!(effect_icon_layout(320.0, 2.0, true, 1), [220.0, 2.0, 48.0, 48.0]);
        assert_eq!(effect_icon_layout(320.0, 2.0, false, 0), [270.0, 54.0, 48.0, 48.0]);
    }

    /// Catégories `MobEffects.java` : `glowing`/`bad_omen` sont neutres et
    /// suivent la ligne non bénéfique.
    #[test]
    fn categories_benefiques_vanilla() {
        for id in ["speed", "regeneration", "conduit_power", "hero_of_the_village"] {
            assert!(effect_is_beneficial(id), "{id}");
        }
        for id in ["slowness", "poison", "darkness", "glowing", "bad_omen"] {
            assert!(!effect_is_beneficial(id), "{id}");
        }
    }

    /// La durée est ancrée au coin inférieur droit de l'icône (petite échelle).
    #[test]
    fn duree_au_coin_inferieur_droit_de_licone() {
        let icon = effect_icon_layout(320.0, 1.0, true, 0);
        // Texte 10 px de large, 8×0.5 = 4 px de haut, marge 1 px.
        assert_eq!(effect_duration_layout(icon, 10.0, 1.0), [308.0, 20.0]);

        let icon2 = effect_icon_layout(320.0, 2.0, true, 0);
        assert_eq!(effect_duration_layout(icon2, 20.0, 2.0), [296.0, 40.0]);
    }

    /// Ordre du HUD (départagé par `id`), `showIcon` respecté, limite de 8
    /// après filtrage.
    #[test]
    fn effets_visibles_tries_et_limites() {
        let mut effects = ActiveEffects::default();
        for i in (0..10).rev() {
            effects.add(ActiveEffect {
                id: format!("minecraft:effet_{i:02}"),
                amplifier: 0,
                duration: 20,
                ambient: false,
                show_particles: true,
                show_icon: true,
            });
        }
        let visible = visible_effects(&effects, |_| true);
        assert_eq!(visible.len(), MAX_EFFECT_LINES);
        assert_eq!(visible[0].id, "minecraft:effet_00");
        assert_eq!(visible[7].id, "minecraft:effet_07");
    }

    /// Texture absente → icône ignorée, sans carré coloré ni texte.
    #[test]
    fn icone_sans_texture_ignoree() {
        let mut effects = ActiveEffects::default();
        for (id, duration) in [
            ("minecraft:speed", 3000),
            ("minecraft:poison", 100),
            ("minecraft:effet_inconnu", 20),
        ] {
            effects.add(ActiveEffect {
                id: id.to_string(),
                amplifier: 0,
                duration,
                ambient: false,
                show_particles: true,
                show_icon: true,
            });
        }
        let visible = visible_effects(&effects, |name| {
            name == "minecraft_textures_mob_effect_speed"
        });
        assert_eq!(visible.len(), 1);
        assert_eq!(visible[0].id, "minecraft:speed");
        // Sans filtre, les trois effets sont candidats.
        assert_eq!(visible_effects(&effects, |_| true).len(), 3);
    }

    /// Aucun effet (ou tous masqués) → rien à dessiner.
    #[test]
    fn effets_vides_ne_dessinent_rien() {
        let empty = ActiveEffects::default();
        assert!(visible_effects(&empty, |_| true).is_empty());

        let mut hidden = ActiveEffects::default();
        hidden.add(ActiveEffect {
            id: "minecraft:speed".to_string(),
            amplifier: 0,
            duration: 3000,
            ambient: false,
            show_particles: true,
            show_icon: false,
        });
        assert!(visible_effects(&hidden, |_| true).is_empty());
    }

    /// Géométrie de la barre d'XP : centrée au-dessus de la hotbar, remplissage
    /// proportionnel, échelle GUI appliquée (320×240 en échelle 1 et 2).
    #[test]
    fn xp_bar_geometrie_et_progression() {
        let xp = Experience {
            level: 5,
            progress: 0.5,
            total: 100,
        };
        let l = xp_bar_layout(320.0, 240.0, 1.0, &xp);
        assert_eq!(l.bar, [69.0, 211.0, 182.0, 5.0]);
        assert_eq!(l.fill_width, 91.0);
        assert_eq!(l.fill_src_width, 91.0); // floor(0.5 × 183) = 91
        assert_eq!(l.level_center_x, 160.0);
        assert_eq!(l.level_y, 205.0);
        assert!(xp_bar_visible(&xp));

        // Échelle 2 : mêmes proportions, géométrie doublée.
        let l2 = xp_bar_layout(320.0, 240.0, 2.0, &xp);
        assert_eq!(l2.bar, [-22.0, 182.0, 364.0, 10.0]);
        assert_eq!(l2.fill_width, 182.0);
        assert_eq!(l2.fill_src_width, 91.0);
        assert_eq!(l2.level_center_x, 160.0);
        assert_eq!(l2.level_y, 170.0);

        // `k = floor(progress × 183)` (troncature, pas proportionnel flottant).
        let dixieme = Experience {
            level: 0,
            progress: 0.1,
            total: 0,
        };
        let ld = xp_bar_layout(320.0, 240.0, 1.0, &dixieme);
        assert_eq!(ld.fill_src_width, 18.0, "floor(0.1 × 183) = 18");
        assert_eq!(ld.fill_width, 18.0);
        let petit = Experience {
            level: 0,
            progress: 0.01,
            total: 0,
        };
        assert_eq!(
            xp_bar_layout(320.0, 240.0, 1.0, &petit).fill_src_width,
            1.0,
            "floor(0.01 × 183) = 1"
        );

        // Progression bornée à [0, 1], y compris NaN.
        let plein = Experience {
            level: 3,
            progress: 1.0,
            total: 20,
        };
        assert_eq!(xp_bar_layout(320.0, 240.0, 1.0, &plein).fill_width, 182.0);
        assert_eq!(xp_bar_layout(320.0, 240.0, 1.0, &plein).fill_src_width, 182.0);
        let deborde = Experience {
            level: 3,
            progress: 2.5,
            total: 20,
        };
        assert_eq!(xp_bar_layout(320.0, 240.0, 1.0, &deborde).fill_width, 182.0);
        let negatif = Experience {
            level: 0,
            progress: -0.5,
            total: 0,
        };
        assert_eq!(xp_bar_layout(320.0, 240.0, 1.0, &negatif).fill_width, 0.0);
        let nan = Experience {
            level: 1,
            progress: f32::NAN,
            total: 0,
        };
        assert_eq!(xp_bar_layout(320.0, 240.0, 1.0, &nan).fill_width, 0.0);
    }

    /// Sprites XP : `Gui.renderExperienceBar` blit `icons.png` (0,64,182,5)
    /// pour le fond et (0,69,k,5) pour le remplissage, avec k = floor(p×183).
    /// Vérifie aussi que l'image réelle contient bien ces deux bandes.
    #[test]
    fn xp_bar_sprites_icons_png() {
        let xp = Experience {
            level: 5,
            progress: 0.5,
            total: 100,
        };
        let layout = xp_bar_layout(320.0, 240.0, 1.0, &xp);
        let quads = xp_bar_quads(&layout);
        assert_eq!(quads.background_region, "minecraft_textures_gui_icons");
        assert_eq!(quads.background_src, [0.0, 64.0, 182.0, 5.0]);
        assert_eq!(quads.background_dst, [69.0, 211.0, 182.0, 5.0]);
        assert_eq!(quads.fill_region, "minecraft_textures_gui_icons");
        assert_eq!(quads.fill_src, Some([0.0, 69.0, 91.0, 5.0]));
        assert_eq!(quads.fill_dst, Some([69.0, 211.0, 91.0, 5.0]));
        // Barre vide : aucun blit de remplissage (k = 0).
        let vide = Experience {
            level: 0,
            progress: 0.0,
            total: 0,
        };
        let q0 = xp_bar_quads(&xp_bar_layout(320.0, 240.0, 1.0, &vide));
        assert_eq!(q0.fill_dst, None);
        assert_eq!(q0.fill_src, None);
        assert_eq!(q0.background_src, [0.0, 64.0, 182.0, 5.0]);

        // L'image `icons.png` fournit réellement les deux sprites.
        let img = image::open("assets/minecraft/textures/gui/icons.png")
            .expect("icons.png")
            .to_rgba8();
        let opaque_count = |x0: u32, x1: u32, y0: u32, y1: u32| -> u32 {
            let mut n = 0;
            for y in y0..y1 {
                for x in x0..x1 {
                    if img.get_pixel(x, y)[3] > 0 {
                        n += 1;
                    }
                }
            }
            n
        };
        assert!(opaque_count(0, 182, 64, 69) > 150, "sprite fond absent");
        assert!(opaque_count(0, 92, 69, 74) > 80, "sprite remplissage absent");
        // Le remplissage est vert (canal G dominant le rouge/bleu).
        let (mut r, mut g, mut b, mut n) = (0u32, 0u32, 0u32, 0u32);
        for y in 70..73 {
            for x in 10..80 {
                let p = img.get_pixel(x, y);
                if p[3] > 128 {
                    r += p[0] as u32;
                    g += p[1] as u32;
                    b += p[2] as u32;
                    n += 1;
                }
            }
        }
        assert!(n > 0);
        assert!(
            g > r && g * 2 > b * 3,
            "remplissage non vert : {r}/{g}/{b} (n={n})"
        );
        // Couleur du nombre de niveau : 0x80FF20.
        assert!((XP_LEVEL_TEXT[0] * 255.0 - 0x80 as f32).abs() < 0.5);
        assert!((XP_LEVEL_TEXT[1] * 255.0 - 0xFF as f32).abs() < 0.5);
        assert!((XP_LEVEL_TEXT[2] * 255.0 - 0x20 as f32).abs() < 0.5);
    }

    /// Vanilla dessine toujours la barre d'XP, même vide au niveau 0.
    #[test]
    fn xp_bar_toujours_visible() {
        assert!(xp_bar_visible(&Experience::default()));
        assert!(xp_bar_visible(&Experience {
            level: 1,
            progress: 0.0,
            total: 7
        }));
        assert!(xp_bar_visible(&Experience {
            level: 0,
            progress: 0.2,
            total: 1
        }));
    }

    /// Lignes d'effets : noms lisibles, tri par `id`, 8 lignes maximum.
    #[test]
    fn lignes_effets_triees_et_limitees() {
        let mut effects = ActiveEffects::default();
        for (id, amplifier, duration) in [
            ("minecraft:night_vision", 0, -1),
            ("minecraft:speed", 1, 3000),
            ("minecraft:regeneration", 2, 100),
        ] {
            effects.add(ActiveEffect {
                id: id.to_string(),
                amplifier,
                duration,
                ambient: false,
                show_particles: true,
                show_icon: true,
            });
        }
        assert_eq!(
            effect_lines(&effects),
            vec![
                "Night Vision I ∞",
                "Regeneration III 00:05",
                "Speed II 02:30"
            ]
        );

        // 10 effets → 8 lignes, triées par identifiant.
        let mut many = ActiveEffects::default();
        for i in 0..10 {
            many.add(ActiveEffect {
                id: format!("minecraft:effet_{i}"),
                amplifier: 0,
                duration: 20,
                ambient: false,
                show_particles: true,
                show_icon: true,
            });
        }
        let lines = effect_lines(&many);
        assert_eq!(lines.len(), MAX_EFFECT_LINES);
        assert_eq!(lines[0], "Effet 0 I 00:01");
    }

    /// Nom d'inventaire (`getEffectName`) : pas de « I » à l'amplificateur 0,
    /// niveau romain pour 1..=9, rien au-delà.
    #[test]
    fn nom_effet_inventaire_comme_vanilla() {
        let effect = |amplifier| ActiveEffect {
            id: "minecraft:speed".to_string(),
            amplifier,
            duration: 3000,
            ambient: false,
            show_particles: true,
            show_icon: true,
        };
        assert_eq!(effect_display_name(&effect(0)), "Speed");
        assert_eq!(effect_display_name(&effect(1)), "Speed II");
        assert_eq!(effect_display_name(&effect(9)), "Speed X");
        assert_eq!(effect_display_name(&effect(10)), "Speed");
        assert_eq!(effect_display_name(&effect(-1)), "Speed");
    }

    /// `MobEffectInstance.compareTo` : ambiant d'abord, infini ensuite, puis
    /// durée, puis couleur.
    #[test]
    fn tri_naturel_des_effets() {
        let effect = |id: &str, duration: i32, ambient: bool| ActiveEffect {
            id: format!("minecraft:{id}"),
            amplifier: 0,
            duration,
            ambient,
            show_particles: true,
            show_icon: true,
        };
        let mut list = vec![
            effect("speed", 3000, false),
            effect("poison", 100, false),
            effect("night_vision", -1, false),
            effect("haste", 3000, true),
        ];
        list.sort_by(compare_effects);
        // Ambiant en dernier (faux d'abord), puis durée croissante, l'infini
        // après les durées finies.
        assert_eq!(list[0].id, "minecraft:poison");
        assert_eq!(list[1].id, "minecraft:speed");
        assert_eq!(list[2].id, "minecraft:night_vision");
        assert_eq!(list[3].id, "minecraft:haste");
    }

    /// Aucun plafond pour l'inventaire (contrairement au HUD).
    #[test]
    fn effets_inventaire_sans_plafond() {
        let mut effects = ActiveEffects::default();
        for i in 0..10 {
            effects.add(ActiveEffect {
                id: format!("minecraft:effet_{i:02}"),
                amplifier: 0,
                duration: 20,
                ambient: false,
                show_particles: true,
                show_icon: true,
            });
        }
        assert_eq!(visible_effects_all(&effects, |_| true).len(), 10);
        assert_eq!(visible_effects(&effects, |_| true).len(), MAX_EFFECT_LINES);
    }

    /// `Mth.wrapDegrees` et `Direction.fromYRot`.
    #[test]
    fn orientation_debug_vanilla() {
        assert_eq!(wrap_degrees(0.0), 0.0);
        assert_eq!(wrap_degrees(180.0), -180.0);
        assert_eq!(wrap_degrees(190.0), -170.0);
        assert_eq!(wrap_degrees(-190.0), 170.0);
        assert_eq!(wrap_degrees(540.0), -180.0);
        assert_eq!(direction_from_yaw(0.0).0, "south");
        assert_eq!(direction_from_yaw(90.0).0, "west");
        assert_eq!(direction_from_yaw(180.0).0, "north");
        assert_eq!(direction_from_yaw(270.0).0, "east");
        assert_eq!(direction_from_yaw(-90.0).0, "east");
        assert_eq!(debug_facing_line(90.0, -10.0), "Facing: west (Towards negative X) (90.0 / -10.0)");
    }

    /// Lignes de debug : formats exacts de `DebugScreenOverlay`.
    #[test]
    fn lignes_debug_formats_vanilla() {
        assert_eq!(debug_xyz_line(1.23456, 64.0, -2.0), "XYZ: 1.235 / 64.00000 / -2.000");
        assert_eq!(
            debug_block_line(16, 64, -1),
            "Block: 16 64 -1 [0 0 15]"
        );
        assert_eq!(
            debug_chunk_line(1, 64, -1),
            "Chunk: 1 4 -1 [1 31 in r.0.-1.mca]"
        );
        assert_eq!(
            debug_client_light_line(15, 15, 0),
            "Client Light: 15 (15 sky, 0 block)"
        );
        assert_eq!(
            debug_chunk_stats_line(12, 30, true, 12),
            "C: 12/30 (s) D: 12"
        );
        assert_eq!(
            debug_entity_stats_line(5, 9, 2, 12),
            "E: 5/9, B: 2, SD: 12"
        );
        assert_eq!(debug_particle_line(42, 9), "P: 42. T: 9");
        assert_eq!(
            debug_fps_string(60, 260, true, "fancy", "fast", 2),
            "60 fps T: inf vsyncfancy fast-clouds B: 2"
        );
        assert_eq!(
            debug_fps_string(60, 120, false, "fast", "off", 0),
            "60 fps T: 120fast B: 0"
        );
    }

    /// `DifficultyInstance` : paisible = 0, journée/nuit par phase de lune, et
    /// multiplicateur spécial borné.
    #[test]
    fn difficulte_locale_vanilla() {
        assert_eq!(difficulty_instance(0, 100_000, 0, 1.0), (0.0, 0.0));
        // Normal (id 2), jour 0, chunk neuf, pleine lune : 0.75 × 2 = 1.5.
        let (effective, special) = difficulty_instance(2, 0, 0, 1.0);
        assert!((effective - 1.5).abs() < 1e-6, "{effective}");
        assert_eq!(special, 0.0);
        // Difficile, temps avancé, lune montante → > 3, multiplicateur borné à 1.
        let (hard, special) = difficulty_instance(3, 5_000_000, 3_600_000, 0.5);
        assert!(hard > 3.0);
        assert_eq!(special, 1.0);
        assert_eq!(debug_local_difficulty_line(2.0, 0.5, 50_000), "Local Difficulty: 2.00 // 0.50 (Day 2)");
        assert_eq!(moon_brightness(0), 1.0);
        assert_eq!(moon_brightness(24000 * 4), 0.0);
        assert_eq!(moon_brightness(24000 * 8), 1.0);
    }

    /// La colonne de gauche suit l'ordre Vanilla, sans « Mode »/« Time » ni
    /// « Targeted Block ».
    #[test]
    fn colonne_debug_gauche_ordre_vanilla() {
        let info = DebugGameInfo {
            reduced: false,
            fps: 60,
            max_framerate: 260,
            vsync: true,
            graphics: "fancy",
            clouds: "fancy",
            biome_blend: 2,
            drawn_chunks: 10,
            total_chunks: 20,
            view_distance: 12,
            rendered_entities: 3,
            entity_count: 7,
            culled_entities: 1,
            simulation_distance: 12,
            particles: 0,
            dimension: "minecraft:overworld",
            forced_chunks: 0,
            x: 0.0,
            y: 64.0,
            z: 0.0,
            block_x: 0,
            block_y: 64,
            block_z: 0,
            yaw: 0.0,
            pitch: 0.0,
            client_light: 15,
            sky_light: 15,
            block_light: 0,
            biome: "minecraft:plains",
            local_difficulty: Some((2.0, 0.0, 0)),
        };
        let lines = debug_game_information(&info);
        assert_eq!(lines[0], "Minecraft 1.20.1 (1.20.1/vanilla)");
        assert!(lines[1].starts_with("60 fps T: "));
        assert_eq!(lines[2], "C: 10/20 (s) D: 12");
        assert_eq!(lines[3], "E: 3/7, B: 1, SD: 12");
        assert_eq!(lines[4], "P: 0. T: 7");
        assert_eq!(lines[5], "minecraft:overworld FC: 0");
        assert_eq!(lines[6], "");
        assert_eq!(lines[10], "Facing: south (Towards positive Z) (0.0 / 0.0)");
        assert_eq!(lines[11], "Client Light: 15 (15 sky, 0 block)");
        assert_eq!(lines[12], "Biome: minecraft:plains");
        assert_eq!(lines[13], "Local Difficulty: 2.00 // 0.00 (Day 0)");
        assert!(!lines.iter().any(|l| l.starts_with("Mode:") || l.starts_with("Time:")));
        assert!(!lines.iter().any(|l| l.starts_with("Targeted Block:")));
    }

    /// Colonne système : `Display`/`GPU` (données réelles) puis le bloc visé,
    /// précédé d'une ligne vide (ordre `getSystemInformation`).
    #[test]
    fn colonne_debug_systeme_bloc_vise() {
        assert!(debug_system_information(None, None, None, false).is_empty());
        assert_eq!(
            debug_system_information(
                Some((1, 2, 3, "minecraft:stone")),
                None,
                None,
                false
            ),
            vec![
                String::new(),
                "Targeted Block: 1, 2, 3".to_string(),
                "minecraft:stone".to_string()
            ]
        );
        assert_eq!(
            debug_system_information(None, Some("Test GPU"), Some((1280, 720)), false),
            vec![
                "Display: 1280x720".to_string(),
                "GPU: Test GPU".to_string()
            ]
        );
    }

    /// `reducedDebugInfo` : colonne réduite exacte de `DebugScreenOverlay`
    /// (`Chunk-relative` seulement, pas de cible ni de coordonnées/biome).
    #[test]
    fn colonne_debug_reduite_vanilla() {
        let info = DebugGameInfo {
            reduced: true,
            fps: 60,
            max_framerate: 260,
            vsync: true,
            graphics: "fancy",
            clouds: "fancy",
            biome_blend: 2,
            drawn_chunks: 10,
            total_chunks: 20,
            view_distance: 12,
            rendered_entities: 3,
            entity_count: 7,
            culled_entities: 1,
            simulation_distance: 12,
            particles: 0,
            dimension: "minecraft:overworld",
            forced_chunks: 0,
            x: -1.25,
            y: 64.9,
            z: 17.5,
            block_x: -2,
            block_y: 64,
            block_z: 17,
            yaw: 0.0,
            pitch: 0.0,
            client_light: 15,
            sky_light: 15,
            block_light: 0,
            biome: "minecraft:plains",
            local_difficulty: Some((2.0, 0.0, 0)),
        };
        let lines = debug_game_information(&info);
        assert_eq!(lines.len(), 7);
        assert_eq!(lines[0], "Minecraft 1.20.1 (1.20.1/vanilla)");
        assert!(lines[1].starts_with("60 fps T: "));
        assert_eq!(lines[2], "C: 10/20 (s) D: 12");
        assert_eq!(lines[3], "E: 3/7, B: 1, SD: 12");
        assert_eq!(lines[4], "P: 0. T: 7");
        assert_eq!(lines[5], "");
        // `-2 & 15 = 14`, `64 & 15 = 0`, `17 & 15 = 1`.
        assert_eq!(lines[6], "Chunk-relative: 14 0 1");
        assert_eq!(
            debug_system_information(
                Some((1, 2, 3, "minecraft:stone")),
                Some("Test GPU"),
                Some((1280, 720)),
                true
            ),
            vec![
                "Display: 1280x720".to_string(),
                "GPU: Test GPU".to_string()
            ]
        );
    }
}

// ─────────────────────── Barres de boss (`BossHealthOverlay`) ───────────────
//
// Port fidèle de `BossHealthOverlay.render` / `drawBar` (1.20.1) :
//   · texture `textures/gui/bars.png` : 182×5 par barre ;
//   · ligne de couleur = `color.ordinal() * 5 * 2` (fond) + `5` (remplissage) ;
//   · overlay (sauf `PROGRESS`) = `80 + (overlay.ordinal() - 1) * 5 * 2`
//     (+ `5` pour le remplissage), soit les découpes 6/10/12/20 segments ;
//   · largeur remplie `i = (int)(progress * 183.0F)`, rien si `i <= 0` ;
//   · nom centré 9 px GUI au-dessus de la barre, texte blanc avec ombre ;
//   · empilement depuis `y = 12` GUI, pas de 19 GUI (`10 + 9`), arrêt après
//     incrément si `y >= guiHeight / 3`.
//
// Écart documenté : la progression est prise telle quelle (pas
// d'interpolation `LerpingBossEvent` sur 100 ms) et il n'y a pas de fondu
// d'apparition/disparition dans `BossHealthOverlay` 1.20.1.

/// Largeur d'une barre de boss en pixels GUI (`BossHealthOverlay.BAR_WIDTH`).
pub const BOSS_BAR_WIDTH: f32 = 182.0;
/// Hauteur d'une barre de boss en pixels GUI (`BAR_HEIGHT`).
pub const BOSS_BAR_HEIGHT: f32 = 5.0;
/// Ordonnée GUI de la première barre (`BossHealthOverlay.render` : `j = 12`).
pub const BOSS_BAR_TOP: f32 = 12.0;
/// Pas vertical entre deux barres en pixels GUI (`j += 10 + 9`).
pub const BOSS_BAR_SPACING: f32 = 19.0;
/// Décalage vertical du nom au-dessus de la barre (`j1 = j - 9`).
pub const BOSS_BAR_NAME_OFFSET: f32 = 9.0;
/// Multiplicateur de la largeur de remplissage (`(int)(progress * 183.0F)`).
pub const BOSS_BAR_FILL_MULTIPLIER: f32 = 183.0;
/// Nom d'atlas de `textures/gui/bars.png`.
pub const BOSS_BAR_TEXTURE: &str = "minecraft_textures_gui_bars";

/// Quad texturé d'une barre de boss (coordonnées écran physiques + source en
/// pixels de `bars.png`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BossBarQuad {
    pub texture: &'static str,
    pub dst: [f32; 4],
    pub src: [f32; 4],
}

/// Géométrie complète d'une barre de boss pour le HUD (sans GPU, testable).
#[derive(Debug, Clone, PartialEq)]
pub struct BossBarLayout {
    /// Nom affiché (déjà résolu depuis le composant/la clé de traduction).
    pub name: String,
    /// Centre horizontal du nom (pixels écran).
    pub name_center_x: f32,
    /// Haut du texte du nom (pixels écran).
    pub name_y: f32,
    pub color: BossBarColor,
    pub overlay: BossBarOverlay,
    /// Progression bornée `[0, 1]`.
    pub progress: f32,
    /// Quads dans l'ordre de dessin Vanilla : fond, overlay fond, remplissage,
    /// overlay remplissage.
    pub quads: Vec<BossBarQuad>,
}

/// Calcule les barres de boss visibles (`BossHealthOverlay.render`).
///
/// `screen_w`/`screen_h` sont en pixels physiques, `scale` = pixels physiques
/// par pixel GUI. Les barres `visible == false` sont ignorées (le client ne
/// reçoit jamais d'événement invisible). `name_center_x` est le centre de
/// l'écran ; l'appelant centre le texte avec sa largeur mesurée.
pub fn boss_bar_layouts(
    screen_w: f32,
    screen_h: f32,
    scale: f32,
    bars: &[BossBarState],
) -> Vec<BossBarLayout> {
    let mut out = Vec::new();
    if bars.is_empty() || scale <= 0.0 {
        return out;
    }
    let gui_h = screen_h / scale;
    let limit = gui_h / 3.0;
    let mut y_gui = BOSS_BAR_TOP;
    let bar_w = BOSS_BAR_WIDTH * scale;
    let bar_h = BOSS_BAR_HEIGHT * scale;
    let x = (screen_w - bar_w) / 2.0;
    for bar in bars {
        if !bar.visible {
            continue;
        }
        let progress = if bar.progress.is_finite() {
            bar.progress.clamp(0.0, 1.0)
        } else {
            0.0
        };
        let y = y_gui * scale;
        let color_row = bar.color.ordinal() as f32 * 5.0 * 2.0;
        let overlay_row = if bar.overlay == BossBarOverlay::Progress {
            None
        } else {
            Some(80.0 + (bar.overlay.ordinal() as f32 - 1.0) * 5.0 * 2.0)
        };
        let fill_gui = (progress * BOSS_BAR_FILL_MULTIPLIER).floor();
        let mut quads = Vec::with_capacity(4);
        // Fond (`passOffset = 0`), couleur puis overlay.
        quads.push(BossBarQuad {
            texture: BOSS_BAR_TEXTURE,
            dst: [x, y, bar_w, bar_h],
            src: [0.0, color_row, BOSS_BAR_WIDTH, BOSS_BAR_HEIGHT],
        });
        if let Some(oy) = overlay_row {
            quads.push(BossBarQuad {
                texture: BOSS_BAR_TEXTURE,
                dst: [x, y, bar_w, bar_h],
                src: [0.0, oy, BOSS_BAR_WIDTH, BOSS_BAR_HEIGHT],
            });
        }
        // Remplissage (`passOffset = 5`) seulement si `i > 0` dans Vanilla
        // (`progress * 183` tronqué).
        if fill_gui > 0.0 {
            let fill_w = fill_gui * scale;
            quads.push(BossBarQuad {
                texture: BOSS_BAR_TEXTURE,
                dst: [x, y, fill_w, bar_h],
                src: [0.0, color_row + 5.0, fill_gui, BOSS_BAR_HEIGHT],
            });
            if let Some(oy) = overlay_row {
                quads.push(BossBarQuad {
                    texture: BOSS_BAR_TEXTURE,
                    dst: [x, y, fill_w, bar_h],
                    src: [0.0, oy + 5.0, fill_gui, BOSS_BAR_HEIGHT],
                });
            }
        }
        out.push(BossBarLayout {
            name: bar.name.clone(),
            name_center_x: screen_w / 2.0,
            name_y: y - BOSS_BAR_NAME_OFFSET * scale,
            color: bar.color,
            overlay: bar.overlay,
            progress,
            quads,
        });
        y_gui += BOSS_BAR_SPACING;
        if y_gui >= limit {
            break;
        }
    }
    out
}

/// Barres de vie des boss (Vanilla `BossHealthOverlay` / `Gui.renderBossBar`) :
/// couleur, remplissage, overlay notched, nom centré et empilement en haut de
/// l'écran.
pub fn draw_boss_bars(gui: &mut GuiRenderer, scale: f32, bars: &[BossBarState]) {
    let (w, h) = gui.screen;
    let layouts = boss_bar_layouts(w, h, scale, bars);
    for layout in &layouts {
        for quad in &layout.quads {
            gui.draw_region(quad.texture, quad.dst, quad.src, WHITE);
        }
        let tw = gui.text_width(&layout.name, scale);
        gui.draw_text(
            &layout.name,
            layout.name_center_x - tw / 2.0,
            layout.name_y,
            scale,
            WHITE,
        );
    }
}

// ─────────────────────── Scoreboard sidebar (`Gui`) ────────────────────────
//
// Port fidèle de `Gui.displayScoreboardSidebar` (1.20.1, voir
// mcp_reborn/.../client/gui/Gui.java) :
//   * objectif affiché : `sidebar.team.<couleur>` de l'équipe du joueur s'il
//     existe, sinon `sidebar` ;
//   * lignes triées `Score.SCORE_COMPARATOR` (ascendant, puis propriétaire
//     décroissant) : le moteur stocke l'ordre d'affichage **haut → bas**
//     (score décroissant, nom croissant) qui est l'inverse exact ;
//   * plafond 15 lignes : Vanilla garde les 15 dernières de l'ordre ascendant
//     (donc les 15 meilleurs scores) ;
//   * nom formaté par l'équipe (`prefix + nom + suffix`, couleur d'équipe) ;
//   * géométrie : `j2 = screenH/2 + n*9/3`, lignes de bas en haut
//     (`k1 = j2 - l*9`), fond `fill` noir alpha 0.3 (ligne) / 0.4 (titre),
//     largeur `j = max(titre, nom + ": " + score)`, marge droite de 3 px ;
//   * titre dessiné au-dessus de la dernière ligne (en haut), centré sur `j` ;
//   * textes blancs **sans ombre**, score en rouge (`ChatFormatting.RED`).

/// Une ligne du sidebar : nom formaté par l'équipe + score.
#[derive(Debug, Clone, PartialEq)]
pub struct SidebarRow {
    /// Nom affiché (préfixe/suffixe d'équipe inclus).
    pub text: String,
    /// Couleur du texte (couleur d'équipe, blanc sans équipe).
    pub color: [f32; 4],
    pub score: i32,
}

/// Photo du sidebar à dessiner : titre + lignes déjà triées et plafonnées.
#[derive(Debug, Clone, PartialEq)]
pub struct SidebarHud {
    pub title: String,
    pub rows: Vec<SidebarRow>,
}

/// Objectif du sidebar pour un joueur (`Gui.renderScoreboardSidebar`) :
/// l'emplacement `sidebar.team.<couleur>` de son équipe d'abord, puis
/// `sidebar`. `None` si aucun objectif n'est affiché.
pub fn sidebar_objective<'a>(
    sb: &'a crate::world::scoreboard::Scoreboard,
    player: &str,
) -> Option<&'a crate::world::scoreboard::ScoreboardObjective> {
    let team = sb
        .teams
        .values()
        .find(|team| team.members.iter().any(|member| member == player));
    if let Some(team) = team {
        let slot = crate::world::scoreboard::DisplaySlot::SidebarTeam(team.color.clone());
        if let Some(name) = sb.display_objective(&slot) {
            if let Some(objective) = sb.objective(name) {
                return Some(objective);
            }
        }
    }
    let name = sb.display_objective(&crate::world::scoreboard::DisplaySlot::Sidebar)?;
    sb.objective(name)
}

/// Couleur d'équipe (`ChatFormatting.getByName`) → RGBA. Une couleur inconnue
/// ou vide vaut `RESET` (texture blanche, comme le texte non stylé).
pub fn team_text_color(color: &str) -> [f32; 4] {
    crate::command::components::NAMED_COLORS
        .iter()
        .find(|(name, _, _)| *name == color)
        .map(|(_, _, rgb)| [rgb[0], rgb[1], rgb[2], 1.0])
        .unwrap_or(WHITE)
}

/// Construit la photo du sidebar pour le joueur (`Gui.displayScoreboardSidebar`
/// + `Score.SCORE_COMPARATOR`). `None` sans objectif affiché ou sans ligne
/// (Vanilla ne dessine alors rien, pas même le titre).
pub fn sidebar_hud(
    sb: &crate::world::scoreboard::Scoreboard,
    player: &str,
) -> Option<SidebarHud> {
    let objective = sidebar_objective(sb, player)?;
    // `sorted_scores` = ordre d'affichage haut → bas (inverse du comparateur
    // Vanilla) ; le plafond garde les 15 meilleurs scores.
    let rows: Vec<SidebarRow> = objective
        .sorted_scores()
        .into_iter()
        .take(SIDEBAR_MAX_ROWS)
        .map(|(owner, score)| {
            let team = sb
                .teams
                .values()
                .find(|team| team.members.iter().any(|member| *member == owner));
            match team {
                Some(team) => SidebarRow {
                    // `PlayerTeam.getFormattedName` : préfixe + nom + suffixe.
                    text: format!("{}{}{}", team.prefix, owner, team.suffix),
                    color: team_text_color(&team.color),
                    score,
                },
                None => SidebarRow {
                    text: owner,
                    color: WHITE,
                    score,
                },
            }
        })
        .collect();
    if rows.is_empty() {
        return None;
    }
    let title = if objective.display_name.is_empty() {
        objective.name.clone()
    } else {
        objective.display_name.clone()
    };
    Some(SidebarHud { title, rows })
}

/// Nombre maximal de lignes du sidebar (`Gui.displayScoreboardSidebar`, `15`).
pub const SIDEBAR_MAX_ROWS: usize = 15;
/// Alpha du fond des lignes (`options.getBackgroundColor(0.3F)`).
const SIDEBAR_ROW_BG: [f32; 4] = [0.0, 0.0, 0.0, 76.0 / 255.0];
/// Alpha du fond du titre (`options.getBackgroundColor(0.4F)`).
const SIDEBAR_TITLE_BG: [f32; 4] = [0.0, 0.0, 0.0, 102.0 / 255.0];

/// Géométrie du sidebar (unités GUI), extraite pour les tests :
/// `(largeur j, gauche l2, droite l1, milieu j2)`.
pub fn sidebar_metrics(
    screen_w: i32,
    screen_h: i32,
    title_w: i32,
    row_widths: &[i32],
) -> (i32, i32, i32, i32) {
    let j = row_widths.iter().copied().max().unwrap_or(0).max(title_w);
    let height = row_widths.len() as i32 * 9;
    let j2 = screen_h / 2 + height / 3;
    let l2 = screen_w - j - 3;
    let l1 = screen_w - 3 + 2;
    (j, l2, l1, j2)
}

/// Dessine la sidebar du scoreboard (`Gui.displayScoreboardSidebar`).
/// `hud` vient de [`sidebar_hud`] (photo prise hors verrou du monde).
pub fn draw_scoreboard_sidebar(gui: &mut GuiRenderer, scale: f32, hud: &SidebarHud) {
    let (sw_px, sh_px) = gui.screen;
    let sw = (sw_px / scale) as i32;
    let sh = (sh_px / scale) as i32;
    let width_gui = |gui: &GuiRenderer, text: &str| gui.text_width(text, scale) / scale;

    // Largeur des scores : `Component.literal(score).getString()`.
    let colon = width_gui(gui, ": ").ceil() as i32;
    let title_w = width_gui(gui, &hud.title).ceil() as i32;
    let row_widths: Vec<i32> = hud
        .rows
        .iter()
        .map(|row| {
            width_gui(gui, &row.text).ceil() as i32
                + colon
                + width_gui(gui, &row.score.to_string()).ceil() as i32
        })
        .collect();
    let (j, l2, l1, j2) = sidebar_metrics(sw, sh, title_w, &row_widths);
    let bg_w = (l1 - (l2 - 2)) as f32;
    let red = crate::command::components::RED;
    let score_color = [red[0], red[1], red[2], 1.0];

    for (index, row) in hud.rows.iter().enumerate() {
        // Vanilla dessine de bas en haut : la 1re ligne de la liste est en bas.
        // Notre liste est haut → bas, donc la ligne du bas est la dernière.
        let from_bottom = hud.rows.len() - index;
        let k1 = j2 - from_bottom as i32 * 9;
        gui.draw_rect(
            [
                (l2 - 2) as f32 * scale,
                k1 as f32 * scale,
                bg_w * scale,
                9.0 * scale,
            ],
            SIDEBAR_ROW_BG,
        );
        gui.draw_text_no_shadow(
            &row.text,
            l2 as f32 * scale,
            k1 as f32 * scale,
            scale,
            row.color,
        );
        let score = row.score.to_string();
        let score_w = width_gui(gui, &score);
        gui.draw_text_no_shadow(
            &score,
            (l1 as f32 - score_w) * scale,
            k1 as f32 * scale,
            scale,
            score_color,
        );
        // En-tête au-dessus de la ligne du haut (dernier dessin de Vanilla).
        if index == 0 {
            gui.draw_rect(
                [
                    (l2 - 2) as f32 * scale,
                    (k1 - 10) as f32 * scale,
                    bg_w * scale,
                    9.0 * scale,
                ],
                SIDEBAR_TITLE_BG,
            );
            gui.draw_rect(
                [
                    (l2 - 2) as f32 * scale,
                    (k1 - 1) as f32 * scale,
                    bg_w * scale,
                    scale,
                ],
                SIDEBAR_ROW_BG,
            );
            let title_off = j / 2 - title_w / 2;
            gui.draw_text_no_shadow(
                &hud.title,
                (l2 + title_off) as f32 * scale,
                (k1 - 9) as f32 * scale,
                scale,
                WHITE,
            );
        }
    }
}

#[cfg(test)]
mod selected_item_name_tests {
    use super::*;

    /// `Gui.renderSelectedItemName` : `l = (int)(timer × 256 / 10)`, cap 255.
    #[test]
    fn alpha_du_nom_selectionne() {
        assert_eq!(selected_item_name_alpha(40), 255);
        assert_eq!(selected_item_name_alpha(10), 255);
        assert_eq!(selected_item_name_alpha(9), 230);
        assert_eq!(selected_item_name_alpha(5), 128);
        assert_eq!(selected_item_name_alpha(1), 25);
        assert_eq!(selected_item_name_alpha(0), 0);
        assert_eq!(selected_item_name_alpha(-3), 0);
    }

    /// Le timer vaut `40 × notificationDisplayTime` ; `Gui.tick` le décrémente
    /// d'un tick par tick tant que l'item et son nom ne changent pas.
    #[test]
    fn duree_et_decrementation() {
        let mut timer = (40.0 * 1.0) as i32;
        assert_eq!(timer, 40);
        timer -= 1;
        assert_eq!(timer, 39);
        assert_eq!(selected_item_name_alpha(timer), 255);
        // À 0, plus rien n'est dessiné (le timer n'est pas décrémenté plus bas).
        timer = 1;
        if timer > 0 {
            timer -= 1;
        }
        assert_eq!(timer, 0);
        assert_eq!(selected_item_name_alpha(timer), 0);
    }

    #[test]
    fn affichage_hors_spectateur_et_pile_vide() {
        assert!(selected_item_name_visible(40, false, false));
        // Créatif : bien affiché (Vanilla ne l'exclut pas ; y +14 seulement).
        assert!(!selected_item_name_visible(0, false, false));
        assert!(!selected_item_name_visible(40, true, false));
        assert!(!selected_item_name_visible(40, false, true));
    }

    /// `k = height − 59`, `+14` si `!canHurtPlayer` ; texte centré ;
    /// fond `(j−2, k−2, i+4, 13)`.
    #[test]
    fn geometrie_vanilla() {
        // 854×480 à l'échelle 2 → 427×240 GUI px.
        let g = selected_item_name_geometry(854.0, 480.0, 2.0, 50.0, true);
        assert_eq!(g.x, (854.0 - 50.0) / 2.0);
        assert_eq!(g.y, (240.0 - 59.0) * 2.0);
        assert_eq!(
            g.background,
            [g.x - 4.0, g.y - 4.0, 50.0 + 8.0, 26.0]
        );

        // Créatif : jeu de 14 px GUI vers le bas.
        let creative = selected_item_name_geometry(854.0, 480.0, 2.0, 50.0, false);
        assert_eq!(creative.y, (240.0 - 45.0) * 2.0);
        assert_eq!(creative.y - g.y, 28.0);
    }
}

#[cfg(test)]
mod sidebar_tests {
    use super::*;
    use crate::world::scoreboard::{
        DisplaySlot, Scoreboard, ScoreboardCriterion, Team,
    };

    fn sidebar_scoreboard() -> Scoreboard {
        let mut sb = Scoreboard::new();
        sb.add_objective("kills", ScoreboardCriterion::Dummy, "Kills");
        sb.set_score("kills", "Alice", 5);
        sb.set_score("kills", "Bob", 2);
        sb.set_display(DisplaySlot::Sidebar, "kills".to_string());
        sb
    }

    #[test]
    fn sidebar_prend_l_objectif_affiche() {
        let sb = sidebar_scoreboard();
        let objective = sidebar_objective(&sb, "Alice").expect("objectif sidebar");
        assert_eq!(objective.name, "kills");
    }

    #[test]
    fn sidebar_sans_objectif_affiche_est_vide() {
        let mut sb = sidebar_scoreboard();
        sb.clear_display(&DisplaySlot::Sidebar);
        assert!(sidebar_objective(&sb, "Alice").is_none());
        assert!(sidebar_hud(&sb, "Alice").is_none());
    }

    #[test]
    fn sidebar_objectif_sans_score_n_affiche_rien() {
        let mut sb = Scoreboard::new();
        sb.add_objective("vide", ScoreboardCriterion::Dummy, "Vide");
        sb.set_display(DisplaySlot::Sidebar, "vide".to_string());
        // Vanilla ne dessine pas le titre sans ligne.
        assert!(sidebar_hud(&sb, "Alice").is_none());
    }

    #[test]
    fn sidebar_trie_descendant_et_plafonne_a_15() {
        let mut sb = Scoreboard::new();
        sb.add_objective("obj", ScoreboardCriterion::Dummy, "Obj");
        for i in 0..20 {
            sb.set_score("obj", &format!("p{i:02}"), i);
        }
        sb.set_display(DisplaySlot::Sidebar, "obj".to_string());
        let hud = sidebar_hud(&sb, "p00").expect("sidebar");
        assert_eq!(hud.rows.len(), SIDEBAR_MAX_ROWS);
        // Les 15 meilleurs scores (19 → 5), du plus haut au plus bas.
        assert_eq!(hud.rows.first().unwrap().score, 19);
        assert_eq!(hud.rows.last().unwrap().score, 5);
        // Ordre strictement décroissant.
        assert!(hud.rows.windows(2).all(|w| w[0].score >= w[1].score));
    }

    #[test]
    fn sidebar_equipe_prefixe_suffixe_et_couleur() {
        let mut sb = sidebar_scoreboard();
        sb.add_team(Team {
            name: "reds".to_string(),
            display_name: "Reds".to_string(),
            prefix: "[R] ".to_string(),
            suffix: "!".to_string(),
            color: "red".to_string(),
            members: vec!["Alice".to_string()],
            ..Default::default()
        });
        let hud = sidebar_hud(&sb, "Alice").expect("sidebar");
        let alice = hud.rows.iter().find(|r| r.text.contains("Alice")).unwrap();
        assert_eq!(alice.text, "[R] Alice!");
        // `ChatFormatting.RED` = 0xFF5555.
        assert_eq!(alice.color, [1.0, 85.0 / 255.0, 85.0 / 255.0, 1.0]);
        // Sans équipe : blanc.
        let bob = hud.rows.iter().find(|r| r.text.contains("Bob")).unwrap();
        assert_eq!(bob.color, WHITE);
    }

    #[test]
    fn sidebar_emplacement_equipe_prioritaire() {
        let mut sb = sidebar_scoreboard();
        sb.add_objective("teams", ScoreboardCriterion::Dummy, "Teams");
        sb.set_score("teams", "Alice", 1);
        sb.set_display(
            DisplaySlot::SidebarTeam("red".to_string()),
            "teams".to_string(),
        );
        sb.add_team(Team {
            name: "reds".to_string(),
            display_name: "Reds".to_string(),
            prefix: String::new(),
            suffix: String::new(),
            color: "red".to_string(),
            members: vec!["Alice".to_string()],
            ..Default::default()
        });
        let objective = sidebar_objective(&sb, "Alice").expect("sidebar équipe");
        assert_eq!(objective.name, "teams");
        // Un joueur sans équipe garde le sidebar global.
        let objective = sidebar_objective(&sb, "Bob").expect("sidebar global");
        assert_eq!(objective.name, "kills");
    }

    #[test]
    fn sidebar_metriques_vanilla() {
        // `Gui.displayScoreboardSidebar` à 300×200 GUI px, titre 20, lignes 30/40 :
        // j = 40 ; j2 = 200/2 + 2*9/3 = 106 ; l2 = 300 - 40 - 3 = 257 ; l1 = 299.
        let (j, l2, l1, j2) = sidebar_metrics(300, 200, 20, &[30, 40]);
        assert_eq!((j, l2, l1, j2), (40, 257, 299, 106));
        // Sans ligne, le titre fixe la largeur.
        assert_eq!(sidebar_metrics(100, 100, 33, &[]), (33, 64, 99, 50));
    }
}

#[cfg(test)]
mod title_display_tests {
    use super::*;

    fn title(text: &str) -> Vec<TextSegment> {
        vec![TextSegment::plain(text)]
    }

    /// `Gui.render` : fondu entrant, maintien, fondu sortant (10 / 70 / 20).
    #[test]
    fn alpha_fade_in_stay_fade_out() {
        // Durées par défaut : 100 ticks au total.
        assert_eq!(title_alpha(10, 70, 20, 100, 0.0), 0);
        assert_eq!(title_alpha(10, 70, 20, 95, 0.0), 127); // 5 × 255 / 10
        assert_eq!(title_alpha(10, 70, 20, 90, 0.0), 255);
        assert_eq!(title_alpha(10, 70, 20, 20, 0.0), 255);
        assert_eq!(title_alpha(10, 70, 20, 10, 0.0), 127); // 10 × 255 / 20
        assert_eq!(title_alpha(10, 70, 20, 1, 0.0), 12); // arrondi tronqué
        assert_eq!(title_alpha(10, 70, 20, 0, 0.0), 0);
        // Interpolation entre deux ticks.
        assert_eq!(title_alpha(10, 70, 20, 100, 5.0), 127);
    }

    /// `Gui.setTitle` arme le compteur, `tick` efface à zéro ; `clear`/`reset`.
    #[test]
    fn set_title_tick_clear_reset() {
        let mut state = TitleDisplay::default();
        assert_eq!(
            (state.fade_in, state.stay, state.fade_out),
            (10, 70, 20)
        );
        state.set_title(title("Hi"));
        state.set_subtitle(title("Sub"));
        assert_eq!(state.time, 100);
        for _ in 0..100 {
            state.tick();
        }
        assert_eq!(state.time, 0);
        assert!(state.title.is_none());
        assert!(state.subtitle.is_none());

        state.set_title(title("Again"));
        state.clear();
        assert!(state.title.is_none());
        assert_eq!(state.time, 0);
        assert_eq!(state.fade_in, 10, "clear ne touche pas aux durées");

        state.set_times(3, 4, 5);
        assert_eq!((state.fade_in, state.stay, state.fade_out), (3, 4, 5));
        state.set_title(title("X"));
        assert_eq!(state.time, 12);
        // `setTimes` recalcule la durée d'un titre en cours.
        state.set_times(1, 1, 1);
        assert_eq!(state.time, 3);
        state.reset();
        assert_eq!((state.fade_in, state.stay, state.fade_out), (10, 70, 20));
        assert_eq!(state.time, 0);
    }

    /// Action bar : 60 ticks (`Gui.setOverlayMessage`).
    #[test]
    fn actionbar_duree() {
        let mut state = TitleDisplay::default();
        state.set_actionbar(title("Bar"));
        assert_eq!(state.actionbar_time, 60);
        for _ in 0..59 {
            state.tick();
        }
        assert_eq!(state.actionbar_time, 1);
        state.tick();
        assert_eq!(state.actionbar_time, 0);
        // Le texte reste mémorisé, seul le compteur décide de l'affichage.
        assert!(state.actionbar.is_some());
    }
}

#[cfg(test)]
mod boss_bar_tests {
    use super::*;

    fn bar(
        name: &str,
        color: BossBarColor,
        overlay: BossBarOverlay,
        progress: f32,
    ) -> BossBarState {
        BossBarState {
            name: name.to_string(),
            progress,
            color,
            overlay,
            darken_screen: false,
            play_boss_music: false,
            create_world_fog: false,
            visible: true,
        }
    }

    /// `BossHealthOverlay.render` : 854×480 à l'échelle 2 → barre de 364×10
    /// centrée en x=245, première à y=24, pas de 19 GUI (38 px), nom à y−18.
    /// Couleur/remplissage : `progress * 183` tronqué (0,5 → 91).
    #[test]
    fn geometrie_vanilla_des_barres() {
        let bars = vec![
            bar("Dragon", BossBarColor::Pink, BossBarOverlay::Progress, 0.5),
            bar("Raid", BossBarColor::Red, BossBarOverlay::Notched10, 0.0),
        ];
        let layouts = boss_bar_layouts(854.0, 480.0, 2.0, &bars);
        assert_eq!(layouts.len(), 2);

        let first = &layouts[0];
        assert_eq!(first.name, "Dragon");
        assert_eq!(first.name_center_x, 427.0);
        assert_eq!(first.name_y, 6.0);
        assert_eq!(first.color, BossBarColor::Pink);
        assert_eq!(first.overlay, BossBarOverlay::Progress);
        assert_eq!(first.progress, 0.5);
        assert_eq!(first.quads.len(), 2);
        assert_eq!(first.quads[0].texture, BOSS_BAR_TEXTURE);
        assert_eq!(first.quads[0].dst, [245.0, 24.0, 364.0, 10.0]);
        assert_eq!(first.quads[0].src, [0.0, 0.0, 182.0, 5.0]);
        // Remplissage : `(int)(0.5 × 183) = 91`, ligne de remplissage +5.
        assert_eq!(first.quads[1].dst, [245.0, 24.0, 182.0, 10.0]);
        assert_eq!(first.quads[1].src, [0.0, 5.0, 91.0, 5.0]);

        let second = &layouts[1];
        assert_eq!(second.name, "Raid");
        assert_eq!(second.name_y, 44.0, "62 px − 9 GUI × 2");
        assert_eq!(second.quads.len(), 2, "progression 0 : pas de remplissage");
        // Rouge = ordinal 2 → ligne 20 ; notched_10 = ordinal 2 → ligne 90.
        assert_eq!(second.quads[0].src, [0.0, 20.0, 182.0, 5.0]);
        assert_eq!(second.quads[0].dst, [245.0, 62.0, 364.0, 10.0]);
        assert_eq!(second.quads[1].src, [0.0, 90.0, 182.0, 5.0]);
    }

    /// Overlay notched : ordre fond, overlay fond, remplissage, overlay
    /// remplissage (`+5` sur chaque ligne de remplissage).
    #[test]
    fn ordre_des_quads_et_overlay_notched() {
        let bars = vec![bar(
            "Boss",
            BossBarColor::Purple,
            BossBarOverlay::Notched10,
            0.25,
        )];
        let layout = &boss_bar_layouts(400.0, 300.0, 2.0, &bars)[0];
        assert_eq!(layout.quads.len(), 4);
        // Pourpre = ordinal 5 → ligne 50 ; notched_10 → ligne 90.
        // Remplissage : floor(0.25 × 183) = 45.
        assert_eq!(layout.quads[0].src, [0.0, 50.0, 182.0, 5.0]);
        assert_eq!(layout.quads[1].src, [0.0, 90.0, 182.0, 5.0]);
        assert_eq!(layout.quads[2].src, [0.0, 55.0, 45.0, 5.0]);
        assert_eq!(layout.quads[3].src, [0.0, 95.0, 45.0, 5.0]);
        assert_eq!(layout.quads[2].dst, [18.0, 24.0, 90.0, 10.0]);
        assert_eq!(layout.quads[3].dst, layout.quads[2].dst);
    }

    /// Les 7 couleurs et 5 styles de `BossEvent.java` (1.20.1) : lignes de
    /// `bars.png` et nombres de découpes 6/10/12/20.
    #[test]
    fn couleurs_et_overlays_vanilla() {
        let expected_colors = [
            (BossBarColor::Pink, 0.0, "red"),
            (BossBarColor::Blue, 10.0, "blue"),
            (BossBarColor::Red, 20.0, "dark_red"),
            (BossBarColor::Green, 30.0, "green"),
            (BossBarColor::Yellow, 40.0, "yellow"),
            (BossBarColor::Purple, 50.0, "dark_blue"),
            (BossBarColor::White, 60.0, "white"),
        ];
        assert_eq!(BossBarColor::ALL.len(), expected_colors.len());
        for (index, (color, row, formatting)) in expected_colors.iter().enumerate() {
            assert_eq!(color.ordinal() as usize, index);
            assert_eq!(color.formatting(), *formatting);
            let state = bar("B", *color, BossBarOverlay::Progress, 1.0);
            let layout = &boss_bar_layouts(320.0, 240.0, 1.0, &[state])[0];
            assert_eq!(layout.quads[0].src, [0.0, *row, 182.0, 5.0]);
            assert_eq!(layout.quads[1].src, [0.0, row + 5.0, 183.0, 5.0]);
            assert_eq!(layout.quads[1].dst[2], 183.0);
        }

        let expected_overlays = [
            (BossBarOverlay::Progress, None, None),
            (BossBarOverlay::Notched6, Some(80.0), Some(6)),
            (BossBarOverlay::Notched10, Some(90.0), Some(10)),
            (BossBarOverlay::Notched12, Some(100.0), Some(12)),
            (BossBarOverlay::Notched20, Some(110.0), Some(20)),
        ];
        assert_eq!(BossBarOverlay::ALL.len(), expected_overlays.len());
        for (index, (overlay, row, notches)) in expected_overlays.iter().enumerate() {
            assert_eq!(overlay.ordinal() as usize, index);
            assert_eq!(overlay.notches(), *notches);
            let state = bar("B", BossBarColor::White, *overlay, 0.5);
            let layout = &boss_bar_layouts(320.0, 240.0, 1.0, &[state])[0];
            match row {
                None => assert_eq!(layout.quads.len(), 2, "progress : fond + fill"),
                Some(oy) => {
                    assert_eq!(layout.quads.len(), 4);
                    assert_eq!(layout.quads[1].src, [0.0, *oy, 182.0, 5.0]);
                    assert_eq!(layout.quads[3].src, [0.0, oy + 5.0, 91.0, 5.0]);
                }
            }
        }
    }

    /// Progression bornée, invisible ignoré, `NaN` sans remplissage.
    #[test]
    fn progression_bornee_et_visibilite() {
        let state = |progress| bar("B", BossBarColor::Green, BossBarOverlay::Progress, progress);
        assert!(boss_bar_layouts(320.0, 240.0, 1.0, &[state(-1.0)])[0]
            .quads
            .len()
            == 1);
        assert_eq!(
            boss_bar_layouts(320.0, 240.0, 1.0, &[state(2.0)])[0].quads[1].src[2],
            183.0
        );
        assert_eq!(
            boss_bar_layouts(320.0, 240.0, 1.0, &[state(f32::NAN)])[0].progress,
            0.0
        );
        let mut hidden = state(0.5);
        hidden.visible = false;
        assert!(boss_bar_layouts(320.0, 240.0, 1.0, &[hidden]).is_empty());
        assert!(boss_bar_layouts(320.0, 240.0, 1.0, &[]).is_empty());
    }

    /// Empilement : pas de 19 GUI depuis y=12 ; Vanilla s'arrête quand le
    /// prochain `j` atteint `guiHeight / 3`.
    #[test]
    fn empilement_et_coupure_vanilla() {
        let bars: Vec<BossBarState> = (0..5)
            .map(|i| bar(&format!("B{i}"), BossBarColor::Pink, BossBarOverlay::Progress, 1.0))
            .collect();
        let all = boss_bar_layouts(320.0, 1000.0, 1.0, &bars);
        assert_eq!(all.len(), 5);
        assert_eq!(
            all.iter().map(|l| l.quads[0].dst[1]).collect::<Vec<_>>(),
            vec![12.0, 31.0, 50.0, 69.0, 88.0]
        );

        // guiHeight = 60 → limite 20 : la première barre (y=12) est dessinée,
        // puis j=31 >= 20 coupe la suite.
        assert_eq!(boss_bar_layouts(320.0, 60.0, 1.0, &bars).len(), 1);
        // guiHeight = 120 → limite 40 : y=12 puis j=31 < 40 → seconde barre
        // dessinée à y=31, puis j=50 >= 40.
        assert_eq!(boss_bar_layouts(320.0, 120.0, 1.0, &bars).len(), 2);
    }
}

#[cfg(test)]
mod tab_list_tests {
    use super::*;
    use crate::world::scoreboard::{
        DisplaySlot, Scoreboard, ScoreboardCriterion, Team, Visibility,
    };

    fn measure(text: &str) -> f32 {
        text.chars().count() as f32 * 6.0
    }

    #[test]
    fn ping_icone_seuils_vanilla() {
        assert_eq!(ping_icon_index(None), 0);
        assert_eq!(ping_icon_index(Some(-1)), 5);
        assert_eq!(ping_icon_index(Some(0)), 0);
        assert_eq!(ping_icon_index(Some(149)), 0);
        assert_eq!(ping_icon_index(Some(150)), 1);
        assert_eq!(ping_icon_index(Some(299)), 1);
        assert_eq!(ping_icon_index(Some(300)), 2);
        assert_eq!(ping_icon_index(Some(599)), 2);
        assert_eq!(ping_icon_index(Some(600)), 3);
        assert_eq!(ping_icon_index(Some(999)), 3);
        assert_eq!(ping_icon_index(Some(1000)), 4);
    }

    #[test]
    fn below_name_score_et_sante() {
        let mut sb = Scoreboard::new();
        // Aucun objectif below_name : rien.
        assert!(below_name_hud(&sb, "Alice", None).is_none());

        sb.add_objective("kills", ScoreboardCriterion::Dummy, "Kills");
        sb.set_score("kills", "Alice", 5);
        sb.set_score("kills", "Bob", -2);
        sb.set_display(DisplaySlot::BelowName, "kills".to_string());
        let alice = below_name_hud(&sb, "Alice", None).expect("ligne below_name");
        assert_eq!(alice.text, "5 Kills");
        assert_eq!(alice.score, 5);
        assert_eq!(alice.color, WHITE);
        assert!(!alice.health);
        let bob = below_name_hud(&sb, "Bob", None).expect("ligne below_name");
        assert_eq!(bob.text, "-2 Kills");
        assert_eq!(
            bob.color,
            [
                crate::command::components::RED[0],
                crate::command::components::RED[1],
                crate::command::components::RED[2],
                1.0
            ]
        );

        // Critère health : `♥` + ceil(santé) (santé fournie sinon score).
        sb.add_objective("vie", ScoreboardCriterion::Health, "Vie");
        sb.set_score("vie", "Alice", 15);
        sb.set_display(DisplaySlot::BelowName, "vie".to_string());
        let health = below_name_hud(&sb, "Alice", Some(15.2)).expect("santé");
        assert_eq!(health.text, "♥ 16");
        assert_eq!(health.score, 16);
        assert!(health.health);
        let fallback = below_name_hud(&sb, "Alice", None).expect("score santé");
        assert_eq!(fallback.text, "♥ 15");
    }

    #[test]
    fn tab_list_tri_equipe_couleur_score_et_ping() {
        let mut sb = Scoreboard::new();
        sb.add_objective("kills", ScoreboardCriterion::Dummy, "Kills");
        sb.set_score("kills", "Alice", 12);
        sb.set_score("kills", "Bob", -3);
        sb.set_display(DisplaySlot::List, "kills".to_string());
        sb.add_team(Team {
            name: "bleu".to_string(),
            display_name: "Bleu".to_string(),
            prefix: "[R] ".to_string(),
            suffix: "!".to_string(),
            color: "red".to_string(),
            members: vec!["Alice".to_string()],
            ..Default::default()
        });
        let players = vec![
            TabPlayerInfo {
                name: "Alice".to_string(),
                latency_ms: Some(200),
                spectator: false,
                health: None,
            },
            TabPlayerInfo {
                name: "Bob".to_string(),
                latency_ms: Some(1500),
                spectator: false,
                health: None,
            },
            TabPlayerInfo {
                name: "Carol".to_string(),
                latency_ms: Some(-1),
                spectator: true,
                health: None,
            },
        ];
        let hud = player_list_hud(&sb, &players);
        assert_eq!(hud.objective_title.as_deref(), Some("Kills"));
        assert!(!hud.objective_hearts);
        // `PLAYER_COMPARATOR` : équipe vide (Bob) avant "bleu" (Alice), puis
        // spectateur (Carol).
        let order: Vec<&str> = hud.rows.iter().map(|r| r.name.as_str()).collect();
        assert_eq!(order, vec!["Bob", "[R] Alice!", "Carol"]);
        let bob = &hud.rows[0];
        assert_eq!(bob.color, WHITE);
        assert_eq!(bob.score, Some(TabScore::Integer(-3)));
        assert_eq!(bob.ping_icon, 4);
        let alice = &hud.rows[1];
        // `ChatFormatting.RED` = 0xFF5555.
        assert_eq!(alice.color, [1.0, 85.0 / 255.0, 85.0 / 255.0, 1.0]);
        assert_eq!(alice.score, Some(TabScore::Integer(12)));
        assert_eq!(alice.ping_icon, 1);
        let carol = &hud.rows[2];
        assert!(carol.spectator);
        assert_eq!(carol.ping_icon, 5);
        assert_eq!(carol.latency_ms, Some(-1));

        // Sans objectif List, pas de score mais les lignes restent.
        let mut no_obj = sb.clone();
        no_obj.clear_display(&DisplaySlot::List);
        let hud_no = player_list_hud(&no_obj, &players);
        assert!(hud_no.objective_title.is_none());
        assert!(hud_no.rows.iter().all(|r| r.score.is_none()));

        // Objectif health → `RenderType.HEARTS`.
        let mut hearts = Scoreboard::new();
        hearts.add_objective("hp", ScoreboardCriterion::Health, "Health");
        hearts.set_score("hp", "Alice", 15);
        hearts.set_display(DisplaySlot::List, "hp".to_string());
        let hud_hearts = player_list_hud(&hearts, &players);
        assert!(hud_hearts.objective_hearts);
        let alice_hearts = hud_hearts
            .rows
            .iter()
            .find(|r| r.name == "Alice")
            .expect("Alice");
        assert_eq!(alice_hearts.score, Some(TabScore::Hearts(15)));
    }

    #[test]
    fn tab_list_header_footer_et_should_render() {
        let mut sb = Scoreboard::new();
        let players = vec![TabPlayerInfo::new("Player")];
        // Solo sans objectif List : `Gui.render` masque la liste même Tab tenu.
        let plain = player_list_hud(&sb, &players);
        assert!(!plain.should_render(true));
        assert!(!plain.should_render(false));
        // Header/footer : normalisés (chaînes vides = None).
        let with_header =
            player_list_hud_with_header(&sb, &players, Some("Header"), Some(""));
        assert_eq!(with_header.header.as_deref(), Some("Header"));
        assert_eq!(with_header.footer, None);
        assert!(with_header.should_render(true));
        let with_footer =
            player_list_hud_with_header(&sb, &players, Some(""), Some("Footer"));
        assert_eq!(with_footer.header, None);
        assert_eq!(with_footer.footer.as_deref(), Some("Footer"));
        assert!(with_footer.should_render(true));
        // Objectif List présent : visible.
        sb.add_objective("kills", ScoreboardCriterion::Dummy, "Kills");
        sb.set_display(DisplaySlot::List, "kills".to_string());
        let with_obj = player_list_hud(&sb, &players);
        assert!(with_obj.should_render(true));
        assert!(!with_obj.should_render(false));
        // Plusieurs joueurs : visible en solo/multi.
        let two = player_list_hud(&sb, &[TabPlayerInfo::new("A"), TabPlayerInfo::new("B")]);
        assert!(two.should_render(true));

        // BelowName : ligne secondaire sous le pseudo.
        sb.add_objective("deaths", ScoreboardCriterion::DeathCount, "Deaths");
        sb.set_score("deaths", "Player", 3);
        sb.set_display(DisplaySlot::BelowName, "deaths".to_string());
        let with_below = player_list_hud(&sb, &players);
        assert!(with_below.has_below_name());
        assert_eq!(
            with_below.rows[0].below_name.as_ref().unwrap().text,
            "3 Deaths"
        );
        assert!(plain.rows[0].below_name.is_none());
    }

    #[test]
    fn tab_list_plafond_80_et_colonnes_20() {
        let sb = Scoreboard::new();
        let players: Vec<TabPlayerInfo> = (0..85)
            .map(|i| TabPlayerInfo::new(format!("p{i:02}")))
            .collect();
        let hud = player_list_hud(&sb, &players);
        assert_eq!(hud.rows.len(), 80);

        // 25 joueurs → 2 colonnes de 13 (`(25 + 2 − 1) / 2`).
        let twenty_five: Vec<TabPlayerInfo> = (0..25)
            .map(|i| TabPlayerInfo::new(format!("P{i:02}")))
            .collect();
        let mut sb_obj = Scoreboard::new();
        sb_obj.add_objective("kills", ScoreboardCriterion::Dummy, "Kills");
        sb_obj.set_display(DisplaySlot::List, "kills".to_string());
        let hud25 = player_list_hud(&sb_obj, &twenty_five);
        let layout = tab_list_layout(320.0, &hud25, &measure);
        assert_eq!(layout.columns, 2);
        assert_eq!(layout.rows_per_column, 13);
        assert_eq!(layout.rows.len(), 25);
        assert_eq!(layout.row_height, 9.0);
        assert_eq!(layout.body_bg[1], 9.0);
        assert_eq!(layout.rows[0].name_pos[1], 10.0);
        // 1re colonne : x = start_x + 9 ; 2e colonne : + column_width + 5.
        let col0_x = layout.rows[0].name_pos[0] - 9.0;
        let col1_x = layout.rows[13].name_pos[0] - 9.0;
        assert!((col1_x - (col0_x + layout.column_width + 5.0)).abs() < 1e-3);
        assert_eq!(layout.rows[13].name_pos[1], 10.0, "en-tête de 2e colonne");
        // 13e ligne de la colonne 1 : y = 10 + 12×9.
        assert_eq!(layout.rows[12].name_pos[1], 10.0 + 12.0 * 9.0);
        // Score jaune aligné à droite dans la zone (name_x + largeur nom + 1).
        let span = layout.rows[0].score_span.expect("colonne score");
        assert!(span.1 > span.0);
        let max_name_w = hud25
            .rows
            .iter()
            .map(|r| measure(&r.name))
            .fold(0.0f32, f32::max);
        assert!(
            (span.0 - (layout.rows[0].name_pos[0] + max_name_w + 1.0)).abs() < 1e-3
        );
        // Ping à x + i1 − 11.
        assert!((layout.rows[0].ping_pos[0] - (col0_x + layout.column_width - 11.0)).abs() < 1e-3);
    }

    #[test]
    fn tab_list_layout_header_footer_et_below_name() {
        let mut sb = Scoreboard::new();
        sb.add_objective("deaths", ScoreboardCriterion::DeathCount, "Deaths");
        sb.set_score("deaths", "Player", 3);
        sb.set_display(DisplaySlot::BelowName, "deaths".to_string());
        let players = vec![TabPlayerInfo::new("Player")];
        let hud = player_list_hud_with_header(
            &sb,
            &players,
            Some("Hello\nWorld"),
            Some("Footer"),
        );
        let layout = tab_list_layout(320.0, &hud, &measure);
        // Header 2 lignes de 9 px à partir de y=10, puis +1 avant le corps.
        assert_eq!(layout.header_text, vec!["Hello", "World"]);
        assert_eq!(layout.header_pos[0][1], 10.0);
        assert_eq!(layout.header_pos[1][1], 19.0);
        // y = 10 + 18 + 1 = 29 ; fond du corps à y − 1 = 28.
        assert_eq!(layout.body_bg[1], 28.0);
        // BelowName : hauteur de ligne 18, ligne secondaire à y+9.
        assert_eq!(layout.row_height, 18.0);
        assert_eq!(layout.rows[0].below_pos.unwrap()[1], layout.rows[0].name_pos[1] + 9.0);
        assert_eq!(layout.rows[0].background[3], 17.0);
        // Footer après le corps (`body_top + body_height + 1`).
        let body_top = layout.rows[0].name_pos[1];
        assert_eq!(
            layout.footer_bg.unwrap()[1] + 1.0,
            body_top + 18.0 + 1.0
        );
        // Centrage du header : x = (320 − largeur)/2.
        assert_eq!(layout.header_pos[0][0], (320.0 - measure("Hello")) / 2.0);
        assert_eq!(layout.header_pos[1][0], (320.0 - measure("World")) / 2.0);
        // Ligne seul avec header/footer : `panel_width` = largeur du pied.
        assert!(layout.panel_width >= measure("Footer"));
        // Pas de below_name : hauteur 9.
        let plain = tab_list_layout(320.0, &player_list_hud(&sb, &players), &measure);
        // Ici below_name existe toujours (objectif BelowName actif).
        assert_eq!(plain.row_height, 18.0);
        sb.clear_display(&DisplaySlot::BelowName);
        let plain = tab_list_layout(320.0, &player_list_hud(&sb, &players), &measure);
        assert_eq!(plain.row_height, 9.0);
        assert!(plain.header_bg.is_none());
        assert!(plain.footer_bg.is_none());
    }

    #[test]
    fn tab_hearts_layout_vanilla() {
        let full = tab_hearts_layout(20, 20, 0.0, 90.0);
        assert_eq!(full.hearts, 10);
        assert_eq!(full.total, 10);
        assert_eq!(full.spacing, 8.0);
        assert_eq!(full.compact_text, None);
        assert!(!full.half_heart);

        let half = tab_hearts_layout(15, 15, 0.0, 90.0);
        assert_eq!(half.hearts, 8);
        assert_eq!(half.total, 10);
        assert_eq!(half.spacing, 8.0);
        assert!(half.half_heart);

        let empty = tab_hearts_layout(0, 0, 0.0, 90.0);
        assert_eq!(empty.hearts, 0);
        assert_eq!(empty.total, 10);

        // Colonne étroite : espacement ≤ 3 → texte « xhp ».
        let compact = tab_hearts_layout(40, 40, 0.0, 20.0);
        assert!(compact.spacing <= 3.0);
        assert_eq!(compact.compact_text.as_deref(), Some("20.0hp"));
    }

    #[test]
    fn projection_monde_vers_gui() {
        let identity = [
            [1.0, 0.0, 0.0, 0.0],
            [0.0, 1.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
            [0.0, 0.0, 0.0, 1.0],
        ];
        // Centre de l'écran (320×240 GUI).
        assert_eq!(
            project_world_to_gui(&identity, [0.0, 0.0, 0.0], 320.0, 240.0),
            Some([160.0, 120.0])
        );
        // Coin haut-gauche NDC (−1, +1) → (0, 0) ; coin bas-droit (+1, −1).
        assert_eq!(
            project_world_to_gui(&identity, [-1.0, 1.0, 0.0], 320.0, 240.0),
            Some([0.0, 0.0])
        );
        assert_eq!(
            project_world_to_gui(&identity, [1.0, -1.0, 0.0], 320.0, 240.0),
            Some([320.0, 240.0])
        );
        // Hors écran : rejeté.
        assert_eq!(
            project_world_to_gui(&identity, [2.0, 0.0, 0.0], 320.0, 240.0),
            None
        );
        // w = −z (caméra vers −Z) : derrière la caméra (z > 0) → None ;
        // devant (z < 0) → projeté.
        let cam = [
            [1.0, 0.0, 0.0, 0.0],
            [0.0, 1.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, -1.0],
            [0.0, 0.0, 0.0, 0.0],
        ];
        assert_eq!(
            project_world_to_gui(&cam, [0.0, 0.0, 1.0], 320.0, 240.0),
            None
        );
        let front = project_world_to_gui(&cam, [0.0, 0.0, -2.0], 320.0, 240.0)
            .expect("devant la caméra");
        assert!((front[0] - 160.0).abs() < 1e-4);
        assert!((front[1] - 120.0).abs() < 1e-4);
    }

    /// Indicateur d'autosave : lissage `Mth.lerp(0.2, value, cible)`, alpha
    /// `floor(255 × lerp(frameTime, last, value))`, seuil de dessin > 8,
    /// position GUI `(screenWidth − largeur − 10, screenHeight − 15)`.
    #[test]
    fn indicateur_autosave_lissage_alpha_et_position() {
        let mut ind = AutosaveIndicator::new();
        assert_eq!(ind.value(), 0.0);
        assert_eq!(ind.alpha(0.0), 0);
        assert_eq!(ind.alpha(1.0), 0);

        // Sauvegarde en cours : 0 → 0.2 au premier tick, last = 0.
        ind.set_saving(true);
        ind.tick();
        assert!((ind.value() - 0.2).abs() < 1e-6);
        assert_eq!(ind.last_value(), 0.0);
        assert_eq!(ind.alpha(0.0), 0);
        assert_eq!(ind.alpha(0.5), 25); // floor(255 × 0.1) = 25
        assert_eq!(ind.alpha(1.0), 51); // floor(255 × 0.2) = 51
        assert!(ind.alpha(1.0) > 8);

        // Deuxième tick : 0.2 + 0.2 × 0.8 = 0.36, last = 0.2.
        ind.tick();
        assert!((ind.value() - 0.36).abs() < 1e-6);
        assert!((ind.last_value() - 0.2).abs() < 1e-6);
        assert_eq!(ind.alpha(1.0), 91);

        // Fin de sauvegarde : décroît vers 0 (0.36 × 0.8 = 0.288).
        ind.set_saving(false);
        ind.tick();
        assert!((ind.value() - 0.288).abs() < 1e-6);
        assert!((ind.last_value() - 0.36).abs() < 1e-6);
        assert!(ind.alpha(0.0) > 8);

        // Asymptotique : jamais négatif, alpha nul après reset.
        for _ in 0..200 {
            ind.tick();
        }
        assert!(ind.value() >= 0.0 && ind.value() < 1e-6);
        ind.reset();
        assert_eq!(ind, AutosaveIndicator::new());
        assert_eq!(ind.alpha(0.0), 0);

        // Position : GUI (width − largeur − 10, height − 15) × scale.
        // Écran 427×240 GUI à scale 3 → 1281×720 px, texte 54 GUI px (162 px).
        assert_eq!(
            saving_indicator_text_pos(1281.0, 720.0, 3.0, 162.0),
            [1281.0 - 162.0 - 30.0, 720.0 - 45.0]
        );
        assert_eq!(SAVING_TEXT_KEY, "menu.savingLevel");
        assert_eq!(SAVING_TEXT_FALLBACK, "Saving world");
        assert!((AUTOSAVE_FADE_SPEED_FACTOR - 0.2).abs() < f32::EPSILON);
    }

}
