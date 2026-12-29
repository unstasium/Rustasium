// ui/container.rs — Fenêtres de conteneur (inventaire joueur, établi, fourneau)
// façon Vanilla.
//
// Positions et couleurs : `AbstractContainerScreen` (titre à `titleLabelX/Y`,
// couleur 4210752 = 0x404040), `InventoryScreen` (titleLabelX = 97),
// `CraftingScreen` (titleLabelX = 29), `AbstractFurnaceScreen` (titre centré,
// flamme + flèche de cuisson).
use crate::container::recipe_book::{self, BookGeometry, BookView, RecipeBookType};
use crate::container::{Container, ContainerKind, SlotRef};
use crate::entity::effect::ActiveEffects;
use crate::inventory::{Inventory, ItemStack};
use crate::render::gui::GuiRenderer;
use crate::ui::hud;
use crate::ui::tooltip;
use crate::ui::WHITE;
use std::cell::Cell;

thread_local! {
    /// Indice du premier sommet GUI de la **couche avant** du conteneur
    /// (slots, icônes, textes, tooltips). Tout ce qui précède est la couche
    /// de fond (texture + libellés), sous l'aperçu du joueur. Renseigné par
    /// [`draw_container`], consommé par `app/frame.rs` puis le renderer.
    static PLAYER_PREVIEW_SPLIT: Cell<Option<usize>> = const { Cell::new(None) };
}

/// Récupère (et efface) la frontière fond/avant de l'aperçu joueur enregistrée
/// par le dernier [`draw_container`]. `None` si l'écran n'a pas d'aperçu.
pub fn take_player_preview_split() -> Option<usize> {
    PLAYER_PREVIEW_SPLIT.with(|slot| slot.take())
}

fn reset_player_preview_split() {
    PLAYER_PREVIEW_SPLIT.with(|slot| slot.set(None));
}

fn record_player_preview_split(vertex_index: usize) {
    PLAYER_PREVIEW_SPLIT.with(|slot| slot.set(Some(vertex_index)));
}

/// Couleur des titres/libellés de conteneur (`AbstractContainerScreen` :
/// `font.draw(..., 4210752)` = 0x404040).
pub const LABEL_COLOR: [f32; 4] = [0.25098, 0.25098, 0.25098, 1.0];
/// Fond des tooltips (`TooltipRenderUtil` : `0xF0100010`).
pub const TOOLTIP_BG: [f32; 4] = crate::ui::tooltip::BACKGROUND;
/// Bordure des tooltips (`0x505000FF` haut / `0x5028007F` bas).
pub const TOOLTIP_BORDER: [f32; 4] = crate::ui::tooltip::BORDER_TOP;

/// Un slot cliquable : sa référence + le rectangle (16×16) de son icône, en pixels.
pub struct GuiSlot {
    pub slot: SlotRef,
    pub rect: [f32; 4],
}

/// Sprites animés du fourneau (`AbstractFurnaceScreen.renderBg`) : rectangles
/// **pleins** en pixels, ancrés en haut à gauche.
pub struct FurnaceSprites {
    /// Flamme (`leftPos+56, topPos+36`, 14×14) — la partie allumée est en bas.
    pub flame: [f32; 4],
    /// Flèche de cuisson (`leftPos+79, topPos+34`, 24×16) — se remplit à gauche.
    pub arrow: [f32; 4],
}

/// Géométrie de la liste de commerce (`MerchantScreen`) : lignes d'offres,
/// piste de défilement et barre d'XP.
pub struct MerchantSprites {
    /// Rectangle des 7 lignes visibles (`5, 18 + i*20`, 88×20).
    pub rows: Vec<[f32; 4]>,
    /// Piste du curseur (`94, 18`, 6×139).
    pub scrollbar_track: [f32; 4],
    /// Barre d'XP (`136, 16`, 102×5).
    pub xp_bar: [f32; 4],
    /// En-tête du métier à droite (`x` centré, `y = 6`), calculé au rendu.
    pub title_y: f32,
}

/// Une partie du fond (`renderBg` découpe le PNG en deux blits pour le coffre :
/// la zone des rangées, puis la partie « inventaire joueur »).
pub struct BackgroundPart {
    /// Décalage (unités GUI) depuis le coin haut-gauche du panneau.
    pub offset: [f32; 2],
    /// Taille (unités GUI).
    pub size: [f32; 2],
    /// Sous-rectangle source dans la texture (pixels).
    pub src: [f32; 4],
}

/// Layout d'une fenêtre de conteneur (fond, slots, titre, libellé).
pub struct ContainerLayout {
    pub panel: [f32; 4],
    /// Parties du fond à dessiner (1 ou 2 blits, cf. `ContainerScreen.renderBg`).
    pub background: Vec<BackgroundPart>,
    pub slots: Vec<GuiSlot>,
    pub title: String,
    pub title_pos: [f32; 2],
    /// Libellé « Inventory » du bloc joueur (`container.inventory`).
    pub inventory_label: String,
    pub inventory_label_pos: [f32; 2],
    pub texture: &'static str,
    /// Fourneau uniquement : flamme + flèche.
    pub furnace_sprites: Option<FurnaceSprites>,
    /// Villageois uniquement : liste d'offres, défilement et XP.
    pub merchant_sprites: Option<MerchantSprites>,
}

/// Blit supplémentaire de `HorseInventoryScreen.renderBg` : l'extension 3×5
/// du coffre, à `(left + 79, top + 17)`, source `(0, imageHeight, columns×18,
/// 54)` (`horse.png`, `imageHeight` = 166). Le cheval n'en a que si
/// `AbstractChestedHorse.hasChest()`.
pub fn horse_chest_extension() -> BackgroundPart {
    horse_chest_extension_columns(crate::world::vehicle::HORSE_CHEST_COLUMNS)
}

/// [`horse_chest_extension`] pour `columns` colonnes
/// (`AbstractChestedHorse.getInventoryColumns()` : 1..=5 pour un lama).
pub fn horse_chest_extension_columns(columns: usize) -> BackgroundPart {
    let width = columns as f32 * 18.0;
    BackgroundPart {
        offset: [79.0, 17.0],
        size: [width, 54.0],
        src: [0.0, 166.0, width, 54.0],
    }
}

/// Icônes de selle et d'armure dessinées **dans le fond** par
/// `HorseInventoryScreen.renderBg` : selle `(7, 35 − 18)` si `isSaddleable()`,
/// armure `(7, 35)` si `canWearArmor()` ; sources `(18, 220)` et `(0, 220)`.
/// (`Llama` utilise `(36, 220)` pour son tapis, cf. `HorseState::is_llama`.)
pub fn horse_slot_icons(c: &Container) -> Vec<BackgroundPart> {
    let Some(horse) = &c.horse else {
        return Vec::new();
    };
    let mut parts = Vec::new();
    if horse.saddleable {
        parts.push(BackgroundPart {
            offset: [7.0, 17.0],
            size: [18.0, 18.0],
            src: [18.0, 220.0, 18.0, 18.0],
        });
    }
    if horse.can_wear_armor {
        let src_x = if horse.is_llama { 36.0 } else { 0.0 };
        parts.push(BackgroundPart {
            offset: [7.0, 35.0],
            size: [18.0, 18.0],
            src: [src_x, 220.0, 18.0, 18.0],
        });
    }
    parts
}

// ─────────────────────────── Commerce de villageois ──────────────────────────

/// Nom traduit du métier (`entity.minecraft.villager.<id>`).
fn villager_profession_name(profession: crate::minecraft_data::Profession) -> String {
    let key = format!("entity.minecraft.villager.{}", profession.id());
    crate::ui::lang_or(&key, profession.id())
}

/// En-têtes de `MerchantScreen.renderLabels` : niveau/nom du métier à droite
/// (centré sur la zone de 138 px), « Trades » à gauche (déjà dessiné par
/// `draw_container`), libellé d'inventaire à (107, 72).
fn draw_merchant_labels(
    gui: &mut GuiRenderer,
    scale: f32,
    c: &Container,
    layout: &ContainerLayout,
) {
    let Some(merchant) = &c.merchant else {
        return;
    };
    let level = merchant.villager.level();
    let right = if (1..=5).contains(&level) {
        let key = format!("merchant.level.{level}");
        format!("{}{}", " - ", crate::ui::lang_or(&key, &level.to_string()))
    } else {
        villager_profession_name(merchant.villager.profession())
    };
    let right_width = gui.text_width(&right, scale);
    let right_x = layout.panel[0] + (49.0 + 138.0) * scale - right_width / 2.0;
    gui.draw_text(
        &right,
        right_x,
        layout.panel[1] + 6.0 * scale,
        scale,
        LABEL_COLOR,
    );

    // « Trades » : centré dans la colonne gauche de 99 px.
    let trades = crate::ui::lang_or("merchant.trades", "Trades");
    let trades_width = gui.text_width(&trades, scale);
    gui.draw_text(
        &trades,
        layout.panel[0] + 53.0 * scale - trades_width / 2.0,
        layout.panel[1] + 6.0 * scale,
        scale,
        LABEL_COLOR,
    );
}

/// Barre d'XP du marchand (barre de niveau, source `villager2.png`).
fn draw_merchant_xp(
    gui: &mut GuiRenderer,
    scale: f32,
    c: &Container,
    layout: &ContainerLayout,
    bar: [f32; 4],
) {
    let Some(merchant) = &c.merchant else {
        return;
    };
    let level = merchant.villager.level();
    let xp = merchant.villager.xp();
    gui.draw_region(layout.texture, bar, [0.0, 186.0, 102.0, 5.0], WHITE);
    let Some(next) = crate::minecraft_data::VillagerData::xp_to_next_level(level) else {
        return;
    };
    let prev = if level <= 1 {
        0
    } else {
        crate::minecraft_data::VillagerData::xp_to_next_level(level - 1).unwrap_or(0)
    };
    let span = next.saturating_sub(prev).max(1);
    let progress = xp.saturating_sub(prev).min(span);
    if progress == 0 {
        return;
    }
    // `Mth.ceil` comme Vanilla ; la source verte fait 5 px de haut.
    let width = ((progress as f32 / span as f32) * 102.0)
        .ceil()
        .clamp(0.0, 102.0);
    let fill = [bar[0], bar[1], width * scale, bar[3]];
    gui.draw_region(
        layout.texture,
        fill,
        [0.0, 191.0, width.max(1.0), 5.0],
        WHITE,
    );
}

/// Icône + compteur d'un paiement/vente de la liste.
fn draw_merchant_stack(gui: &mut GuiRenderer, scale: f32, rect: [f32; 4], stack: ItemStack) {
    draw_stack(gui, scale, rect, stack);
}

/// Liste des offres (7 lignes), sélection, flèches et curseur de défilement.
fn draw_merchant_list(
    gui: &mut GuiRenderer,
    scale: f32,
    c: &Container,
    layout: &ContainerLayout,
    _mouse: (f32, f32),
) {
    let Some(merchant) = &c.merchant else {
        return;
    };
    let Some(sprites) = &layout.merchant_sprites else {
        return;
    };
    draw_merchant_xp(gui, scale, c, layout, sprites.xp_bar);

    // Résultat assombri quand l'offre sélectionnée est épuisée
    // (`MerchantScreen.renderBg` : sprite (311,0), 28×21).
    if merchant.is_out_of_stock(merchant.selected) {
        let overlay = [
            layout.panel[0] + 182.0 * scale,
            layout.panel[1] + 35.0 * scale,
            28.0 * scale,
            21.0 * scale,
        ];
        gui.draw_region(layout.texture, overlay, [311.0, 0.0, 28.0, 21.0], WHITE);
    }

    let visible = merchant.visible_count();
    for row in 0..visible {
        let index = merchant.scroll + row;
        let Some(offer) = merchant.offer(index) else {
            continue;
        };
        let Some(rect) = sprites.rows.get(row).copied() else {
            continue;
        };
        if index == merchant.selected {
            gui.draw_rect(rect, [1.0, 1.0, 1.0, 0.28]);
        }
        let item_y = rect[1] + 1.0 * scale;
        let buy1 = merchant.cost1(index);
        // `MerchantScreen.renderAndDecorateCostA` : quand le prix effectif
        // diffère du prix de base (demande / remise), le prix de base barré et
        // le prix effectif sont dessinés côte à côte (décalage de 14 px).
        let base = offer.buy;
        if base.count != buy1.count && !base.is_empty() {
            let base_rect = [rect[0] + 5.0 * scale, item_y, 16.0 * scale, 16.0 * scale];
            draw_merchant_stack(gui, scale, base_rect, base);
            if base.count == 1 {
                draw_stack_count(gui, scale, base_rect, 1);
            }
            let mod_rect = [
                rect[0] + 19.0 * scale,
                item_y,
                16.0 * scale,
                16.0 * scale,
            ];
            draw_merchant_stack(gui, scale, mod_rect, buy1);
            if buy1.count == 1 {
                draw_stack_count(gui, scale, mod_rect, 1);
            }
            // Petit trait de remplacement (`villager2.png` (0,176), 9×2).
            gui.draw_region(
                layout.texture,
                [
                    rect[0] + 12.0 * scale,
                    item_y + 12.0 * scale,
                    9.0 * scale,
                    2.0 * scale,
                ],
                [0.0, 176.0, 9.0, 2.0],
                WHITE,
            );
        } else {
            draw_merchant_stack(
                gui,
                scale,
                [rect[0] + 5.0 * scale, item_y, 16.0 * scale, 16.0 * scale],
                buy1,
            );
        }
        let buy2 = merchant.cost2(index);
        if !buy2.is_empty() {
            draw_merchant_stack(
                gui,
                scale,
                [rect[0] + 40.0 * scale, item_y, 16.0 * scale, 16.0 * scale],
                buy2,
            );
        }
        // Flèche / croix rouge (`renderButtonArrows`).
        let arrow = [
            rect[0] + 60.0 * scale,
            rect[1] + 4.0 * scale,
            10.0 * scale,
            9.0 * scale,
        ];
        let src = if merchant.is_out_of_stock(index) {
            [25.0, 171.0, 10.0, 9.0]
        } else {
            [15.0, 171.0, 10.0, 9.0]
        };
        gui.draw_region(layout.texture, arrow, src, WHITE);
        draw_merchant_stack(
            gui,
            scale,
            [rect[0] + 73.0 * scale, item_y, 16.0 * scale, 16.0 * scale],
            offer.sell,
        );
    }

    // Curseur de défilement (`renderScroller`) : désactivé ≤ 7 offres.
    let track = sprites.scrollbar_track;
    let (src_x, thumb_y) = if merchant.offer_count() > crate::container::VISIBLE_TRADES {
        let extra = merchant.offer_count() + 1 - crate::container::VISIBLE_TRADES;
        let px5 = 139usize - (27 + (extra - 1) * 139 / extra);
        let px6 = 1 + px5 / extra + 139 / extra;
        let offset = if merchant.scroll == extra - 1 {
            113
        } else {
            (merchant.scroll * px6).min(113)
        };
        (0.0, offset as f32 * scale)
    } else {
        (6.0, 0.0)
    };
    gui.draw_region(
        layout.texture,
        [track[0], track[1] + thumb_y, track[2], 27.0 * scale],
        [src_x, 199.0, 6.0, 27.0],
        WHITE,
    );
}

/// `ItemMeta` d'une offre du marchand, y compris le nom traduit d'une carte
/// au trésor avant résolution de sa cible (`setHoverName`).
fn merchant_offer_meta(
    offer: &crate::minecraft_data::TradeOffer,
) -> Option<crate::minecraft_data::ItemMeta> {
    if let Some(meta) = offer.sell_meta() {
        return Some(meta);
    }
    if let crate::minecraft_data::TradeSellTag::TreasureMap { kind, .. } = offer.sell_tag {
        let fallback = match kind {
            crate::minecraft_data::TreasureMapKind::OceanExplorer => "Ocean Explorer Map",
            crate::minecraft_data::TreasureMapKind::WoodlandExplorer => {
                "Woodland Explorer Map"
            }
        };
        let mut meta = crate::minecraft_data::ItemMeta::default();
        meta.custom_name = Some(crate::ui::lang_or(kind.display_name(), fallback));
        return Some(meta);
    }
    None
}

/// Tooltip d'une ligne d'offre : coûts puis vente (nom, enchantements,
/// potion / nom de carte), comme les noms d'items Vanilla.
fn merchant_tooltip(
    c: &Container,
    layout: &ContainerLayout,
    mouse: (f32, f32),
) -> Option<Vec<tooltip::TooltipLine>> {
    let merchant = c.merchant.as_ref()?;
    let sprites = layout.merchant_sprites.as_ref()?;
    for row in 0..merchant.visible_count() {
        let rect = *sprites.rows.get(row)?;
        if !crate::ui::hit(rect, mouse.0, mouse.1) {
            continue;
        }
        let index = merchant.scroll + row;
        let offer = merchant.offer(index)?;
        let mut lines = Vec::new();
        let cost1 = merchant.cost1(index);
        if !cost1.is_empty() {
            lines.push(tooltip::TooltipLine::plain(if cost1.count > 1 {
                format!("{} x{}", stack_display_name(cost1), cost1.count)
            } else {
                stack_display_name(cost1)
            }));
        }
        let cost2 = merchant.cost2(index);
        if !cost2.is_empty() {
            lines.push(tooltip::TooltipLine::plain(if cost2.count > 1 {
                format!("{} x{}", stack_display_name(cost2), cost2.count)
            } else {
                stack_display_name(cost2)
            }));
        }
        let sell = offer.sell;
        if !sell.is_empty() {
            let meta = merchant_offer_meta(offer);
            let mut sell_lines = tooltip::item_lines(sell, meta.as_ref());
            if sell.count > 1 {
                if let Some(first) = sell_lines.first_mut() {
                    first.text = format!("{} x{}", first.text, sell.count);
                }
            }
            lines.extend(sell_lines);
        }
        if merchant.is_out_of_stock(index) {
            lines.push(tooltip::TooltipLine::plain(crate::ui::lang_or(
                "merchant.deprecated",
                "Villagers restock up to two times per day.",
            )));
        }
        return Some(lines);
    }
    None
}

/// Construit le layout d'un conteneur avec les coordonnées Vanilla exactes
/// (`InventoryMenu` 2×2 / `CraftingMenu` 3×3 / `AbstractFurnaceMenu` /
/// `ChestMenu` / `HopperMenu`).
pub fn container_layout(kind: ContainerKind, sw: f32, sh: f32, scale: f32) -> ContainerLayout {
    container_layout_ex(kind, false, sw, sh, scale)
}

/// Rectangle (pixels physiques) de l'aperçu du joueur, ou `None` si l'écran
/// n'est pas l'inventaire joueur.
///
/// Vanilla `InventoryScreen.renderBg` : `renderEntityInInventoryFollowsMouse`
/// à `(leftPos + 51, topPos + 75)` avec une échelle de 30. Aucun nouveau
/// bouton/texte : seul le cadre 3D est exposé au renderer.
pub fn player_preview_rect(c: &Container, sw: f32, sh: f32, scale: f32) -> Option<[f32; 4]> {
    // L'inventaire créatif n'affiche pas d'aperçu dans Vanilla
    // (`CreativeModeInventoryScreen` ne redéfinit pas `renderBg`).
    if c.kind != ContainerKind::PlayerInventory || c.sign_editor() || c.creative.is_some() {
        return None;
    }
    let layout = container_layout_ex(c.kind, c.chest_double(), sw, sh, scale);
    // `InventoryScreen.renderBg` : `renderEntityInInventoryFollowsMouse(
    // left + 26, top + 8, left + 75, top + 78, 30, ...)`. Le cadre couvre donc
    // le trou noir de `inventory.png` (26, 8) → (75, 78), et non un carré
    // 30×30 au-dessus de la grille — l'ancien rectangle plaçait le modèle sous
    // le trou, à cheval sur le libellé « Inventory ».
    Some([
        layout.panel[0] + 26.0 * scale,
        layout.panel[1] + 8.0 * scale,
        49.0 * scale,
        70.0 * scale,
    ])
}

/// Géométrie du panneau d'effets d'inventaire
/// (`EffectRenderingInventoryScreen.renderEffects`), en unités GUI.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EffectsPanelLayout {
    /// `leftPos + imageWidth + 2`.
    pub left: f32,
    /// `topPos`.
    pub top: f32,
    /// Pas vertical (`k`) : 33, ou `132 / (n − 1)` au-delà de 5 effets.
    pub step: f32,
    /// `j >= 120` : fond large 120×32 + noms/durées, sinon 32×32 + tooltip.
    pub wide: bool,
}

/// Calcule le panneau d'effets, ou `None` si `width − (leftPos+imageWidth+2)`
/// est inférieur à 32 (`canSeeEffects`). `panel_left`/`screen_w` sont en pixels
/// physiques ; `image_width` en unités GUI (176 inventaire, 195 créatif).
pub fn effects_panel_layout(
    panel_left: f32,
    panel_top: f32,
    image_width: f32,
    screen_w: f32,
    scale: f32,
    count: usize,
) -> Option<EffectsPanelLayout> {
    let left = panel_left / scale + image_width + 2.0;
    let available = screen_w / scale - left;
    if count == 0 || available < 32.0 {
        return None;
    }
    let step = if count > 5 {
        132.0 / (count - 1) as f32
    } else {
        33.0
    };
    Some(EffectsPanelLayout {
        left,
        top: panel_top / scale,
        step,
        wide: available >= 120.0,
    })
}

/// Texture du panneau (`INVENTORY_LOCATION`) et sources Vanilla des fonds.
const EFFECTS_TEXTURE: &str = "minecraft_textures_gui_container_inventory";
const EFFECT_BG_WIDE: [f32; 4] = [0.0, 166.0, 120.0, 32.0];
const EFFECT_BG_NARROW: [f32; 4] = [0.0, 198.0, 32.0, 32.0];
/// Blanc des noms (16777215) et gris des durées (8355711) de `renderLabels`.
const EFFECT_NAME_COLOR: [f32; 4] = [1.0, 1.0, 1.0, 1.0];
const EFFECT_DURATION_COLOR: [f32; 4] = [127.0 / 255.0, 127.0 / 255.0, 127.0 / 255.0, 1.0];

/// Panneau d'effets de l'inventaire joueur/créatif
/// (`EffectRenderingInventoryScreen`) : fonds `inventory.png`, icônes 18×18,
/// noms + durées en mode large, tooltip au survol en mode étroit.
///
/// `panel_left`/`panel_top` = `leftPos`/`topPos` en pixels physiques.
/// L'ordre est `Ordering.natural()` (`MobEffectInstance.compareTo`), pas l'id.
pub fn draw_effects_panel(
    gui: &mut GuiRenderer,
    scale: f32,
    effects: &ActiveEffects,
    panel_left: f32,
    panel_top: f32,
    image_width: f32,
    mouse: (f32, f32),
) {
    let mut visible = hud::visible_effects_all(effects, |name| gui.has_region(name));
    visible.sort_by(|a, b| hud::compare_effects(a, b));
    let (sw, _) = gui.screen;
    let Some(layout) = effects_panel_layout(
        panel_left,
        panel_top,
        image_width,
        sw,
        scale,
        visible.len(),
    ) else {
        return;
    };

    for (i, effect) in visible.iter().enumerate() {
        let y = layout.top + i as f32 * layout.step;
        let bg = if layout.wide {
            EFFECT_BG_WIDE
        } else {
            EFFECT_BG_NARROW
        };
        gui.draw_region(
            EFFECTS_TEXTURE,
            [layout.left * scale, y * scale, bg[2] * scale, bg[3] * scale],
            bg,
            WHITE,
        );
        let icon_x = layout.left + if layout.wide { 6.0 } else { 7.0 };
        gui.draw_region(
            &hud::effect_icon_texture(&effect.id),
            [
                icon_x * scale,
                (y + 7.0) * scale,
                18.0 * scale,
                18.0 * scale,
            ],
            [0.0, 0.0, 18.0, 18.0],
            WHITE,
        );
        if layout.wide {
            let text_x = (layout.left + 10.0 + 18.0) * scale;
            gui.draw_text(
                &hud::effect_display_name(effect),
                text_x,
                (y + 6.0) * scale,
                scale,
                EFFECT_NAME_COLOR,
            );
            gui.draw_text(
                &hud::format_duration(effect.duration),
                text_x,
                (y + 6.0 + 10.0) * scale,
                scale,
                EFFECT_DURATION_COLOR,
            );
        }
    }

    // Mode étroit : tooltip si la souris est dans la colonne (x ∈ [i, i+33]) ;
    // Vanilla retient la dernière ligne dont l'intervalle contient `mouseY`.
    if !layout.wide {
        let mx = mouse.0 / scale;
        let my = mouse.1 / scale;
        if mx >= layout.left && mx <= layout.left + 33.0 {
            let mut hovered = None;
            for (i, effect) in visible.iter().enumerate() {
                let top = layout.top + i as f32 * layout.step;
                if my >= top && my <= top + layout.step {
                    hovered = Some(*effect);
                }
            }
            if let Some(effect) = hovered {
                let lines = vec![
                    hud::effect_display_name(effect),
                    hud::format_duration(effect.duration),
                ];
                draw_tooltip(gui, scale, mouse, &lines);
            }
        }
    }
}


/// Layout avec la variante **double coffre** (`ChestMenu` 6 rangées). Le livre
/// de recettes ouvert décale le panneau (`AbstractRecipeBookScreen`).
/// Boutons de `BeaconScreen.init` en coordonnées GUI (relatives au panneau) :
/// `(SlotRef, [x, y, w, h])`. Taille 22×22 ; l'icône 18×18 est posée à +2,+2.
pub fn beacon_button_rects() -> Vec<(SlotRef, [f32; 4])> {
    use crate::world::block_entity::beacon::BEACON_EFFECTS;
    let mut out = Vec::new();
    // Trois rangées primaires à `y = 22 + i*25`, centrées sur `x = 76`.
    for (i, row) in BEACON_EFFECTS.iter().take(3).enumerate() {
        let count = row.len();
        let k = count as f32 * 22.0 + (count as f32 - 1.0) * 2.0;
        for col in 0..count {
            let x = 76.0 + col as f32 * 24.0 - k / 2.0;
            out.push((
                SlotRef::BeaconEffect(i, col),
                [x, 22.0 + i as f32 * 25.0, 22.0, 22.0],
            ));
        }
    }
    // Ligne secondaire : `Regeneration` (tier 3), puis le bouton d'amplification.
    let count = BEACON_EFFECTS[3].len() + 1;
    let k = count as f32 * 22.0 + (count as f32 - 1.0) * 2.0;
    for col in 0..BEACON_EFFECTS[3].len() {
        let x = 167.0 + col as f32 * 24.0 - k / 2.0;
        out.push((SlotRef::BeaconEffect(3, col), [x, 47.0, 22.0, 22.0]));
    }
    out.push((
        SlotRef::BeaconUpgrade,
        [167.0 + (count as f32 - 1.0) * 24.0 - k / 2.0, 47.0, 22.0, 22.0],
    ));
    // `BeaconConfirmButton` (164,107) et `BeaconCancelButton` (190,107).
    out.push((SlotRef::BeaconConfirm, [164.0, 107.0, 22.0, 22.0]));
    out.push((SlotRef::BeaconCancel, [190.0, 107.0, 22.0, 22.0]));
    out
}

pub fn container_layout_ex(
    kind: ContainerKind,
    double_chest: bool,
    sw: f32,
    sh: f32,
    scale: f32,
) -> ContainerLayout {
    container_layout_with_horse(kind, double_chest, true, sw, sh, scale)
}

/// Variante qui connaît l'état `hasChest` du cheval (`HorseInventoryMenu` ne
/// crée les 15 slots de coffre que dans ce cas). Pour les autres menus,
/// `horse_chested` est sans effet.
pub fn container_layout_with_horse(
    kind: ContainerKind,
    double_chest: bool,
    horse_chested: bool,
    sw: f32,
    sh: f32,
    scale: f32,
) -> ContainerLayout {
    container_layout_with_horse_columns(
        kind,
        double_chest,
        horse_chested,
        crate::world::vehicle::HORSE_CHEST_COLUMNS,
        sw,
        sh,
        scale,
    )
}

/// Variante avec le nombre de colonnes du coffre (`Llama.Strength` ou 5).
pub fn container_layout_with_horse_columns(
    kind: ContainerKind,
    double_chest: bool,
    horse_chested: bool,
    horse_columns: usize,
    sw: f32,
    sh: f32,
    scale: f32,
) -> ContainerLayout {
    let book_open = RecipeBookType::for_container(kind).is_some_and(recipe_book::is_open);
    container_layout_booked_horse(
        kind,
        double_chest,
        horse_chested,
        horse_columns,
        sw,
        sh,
        scale,
        book_open,
    )
}

/// Variante pure de [`container_layout_ex`] avec l'état du livre explicite
/// (tests) : `leftPos = (width − guiWidth)/2 + (livre ouvert ? 77 : 0)`.
pub fn container_layout_booked(
    kind: ContainerKind,
    double_chest: bool,
    sw: f32,
    sh: f32,
    scale: f32,
    book_open: bool,
) -> ContainerLayout {
    container_layout_booked_horse(
        kind,
        double_chest,
        true,
        crate::world::vehicle::HORSE_CHEST_COLUMNS,
        sw,
        sh,
        scale,
        book_open,
    )
}

fn container_layout_booked_horse(
    kind: ContainerKind,
    double_chest: bool,
    horse_chested: bool,
    horse_columns: usize,
    sw: f32,
    sh: f32,
    scale: f32,
    book_open: bool,
) -> ContainerLayout {
    let gui_w = kind.gui_width();
    let gui_h = kind.gui_height_double(double_chest);
    let left = (sw / scale - gui_w) / 2.0 + recipe_book::container_shift(sw, scale, book_open);
    let top = (sh / scale - gui_h) / 2.0;
    let slot = |x: f32, y: f32| {
        [
            (left + x) * scale,
            (top + y) * scale,
            16.0 * scale,
            16.0 * scale,
        ]
    };
    // Inventaire joueur : mêmes positions pour tous les menus à partir de
    // `inventory_top` (`addStandardInventorySlots` : sac 3×9, hotbar à +58).
    let player_slots = |slots: &mut Vec<GuiSlot>, inventory_top: f32| {
        for l in 0..3 {
            for j in 0..9 {
                slots.push(GuiSlot {
                    slot: SlotRef::Player(9 + j + l * 9),
                    rect: slot(8.0 + j as f32 * 18.0, inventory_top + l as f32 * 18.0),
                });
            }
        }
        for i in 0..9 {
            slots.push(GuiSlot {
                slot: SlotRef::Player(i),
                rect: slot(8.0 + i as f32 * 18.0, inventory_top + 58.0),
            });
        }
    };

    let mut slots: Vec<GuiSlot> = Vec::new();
    match kind {
        ContainerKind::PlayerInventory => {
            // Résultat (154,28) puis grille 2×2 (98+j*18, 18+i*18)
            slots.push(GuiSlot {
                slot: SlotRef::Result,
                rect: slot(154.0, 28.0),
            });
            for i in 0..2 {
                for j in 0..2 {
                    slots.push(GuiSlot {
                        slot: SlotRef::Craft(j + i * 2),
                        rect: slot(98.0 + j as f32 * 18.0, 18.0 + i as f32 * 18.0),
                    });
                }
            }
            // Armure (39-k) à (8, 8+k*18) puis off-hand (40) à (77,62)
            for k in 0..4 {
                slots.push(GuiSlot {
                    slot: SlotRef::Player(39 - k),
                    rect: slot(8.0, 8.0 + k as f32 * 18.0),
                });
            }
            slots.push(GuiSlot {
                slot: SlotRef::Player(40),
                rect: slot(77.0, 62.0),
            });
            // Sac principal (9..36) : slot j + (l+1)*9 à (8+j*18, 84+l*18)
            for l in 0..3 {
                for j in 0..9 {
                    slots.push(GuiSlot {
                        slot: SlotRef::Player(9 + j + l * 9),
                        rect: slot(8.0 + j as f32 * 18.0, 84.0 + l as f32 * 18.0),
                    });
                }
            }
            // Hotbar (0..9) à (8+i*18, 142)
            for i in 0..9 {
                slots.push(GuiSlot {
                    slot: SlotRef::Player(i),
                    rect: slot(8.0 + i as f32 * 18.0, 142.0),
                });
            }
        }
        ContainerKind::Crafting => {
            // Résultat (124,35) puis grille 3×3 (30+j*18, 17+i*18)
            slots.push(GuiSlot {
                slot: SlotRef::Result,
                rect: slot(124.0, 35.0),
            });
            for i in 0..3 {
                for j in 0..3 {
                    slots.push(GuiSlot {
                        slot: SlotRef::Craft(j + i * 3),
                        rect: slot(30.0 + j as f32 * 18.0, 17.0 + i as f32 * 18.0),
                    });
                }
            }
            // Sac principal + hotbar
            player_slots(&mut slots, 84.0);
        }
        ContainerKind::Furnace | ContainerKind::Smoker | ContainerKind::BlastFurnace => {
            // `AbstractFurnaceMenu` (fourneau, fumoir, haut-fourneau) : entrée
            // (56,17), carburant (56,53), résultat (116,35).
            slots.push(GuiSlot {
                slot: SlotRef::Furnace(crate::container::SLOT_INPUT),
                rect: slot(56.0, 17.0),
            });
            slots.push(GuiSlot {
                slot: SlotRef::Furnace(crate::container::SLOT_FUEL),
                rect: slot(56.0, 53.0),
            });
            slots.push(GuiSlot {
                slot: SlotRef::Furnace(crate::container::SLOT_RESULT),
                rect: slot(116.0, 35.0),
            });
            player_slots(&mut slots, 84.0);
        }
        ContainerKind::Horse => {
            // `HorseInventoryMenu` : selle (8,18), armure (8,36), coffre
            // 3×5 à (80 + col*18, 18 + row*18) **si `hasChest`** ; inventaire
            // joueur à `102 + i*18 − 18` (84), hotbar à 142.
            slots.push(GuiSlot {
                slot: SlotRef::HorseSaddle,
                rect: slot(8.0, 18.0),
            });
            slots.push(GuiSlot {
                slot: SlotRef::HorseArmor,
                rect: slot(8.0, 36.0),
            });
            if horse_chested {
                let columns = horse_columns.max(1);
                for row in 0..crate::world::vehicle::HORSE_CHEST_ROWS {
                    for col in 0..columns {
                        slots.push(GuiSlot {
                            slot: SlotRef::HorseStorage(col + row * columns),
                            rect: slot(80.0 + col as f32 * 18.0, 18.0 + row as f32 * 18.0),
                        });
                    }
                }
            }
            player_slots(&mut slots, 84.0);
        }
        ContainerKind::Chest => {
            // `ChestMenu.addChestGrid` : rangées×9 à (8+k*18, 18+j*18) ;
            // inventaire joueur à `18 + rangées*18 + 13` (85 ou 139).
            let rows = if double_chest { 6 } else { 3 };
            for j in 0..rows {
                for k in 0..9 {
                    slots.push(GuiSlot {
                        slot: SlotRef::Chest(k + j * 9),
                        rect: slot(8.0 + k as f32 * 18.0, 18.0 + j as f32 * 18.0),
                    });
                }
            }
            player_slots(&mut slots, 18.0 + rows as f32 * 18.0 + 13.0);
        }
        ContainerKind::ShulkerBox => {
            // `ShulkerBoxMenu` : 3×9 à (8+k*18, 18+j*18) ; inventaire joueur à
            // (8+k*18, 84+i*18) et hotbar à 142 (1 px plus haut qu'un coffre,
            // `ShulkerBoxScreen` fait `++imageHeight` → 167).
            for j in 0..3 {
                for k in 0..9 {
                    slots.push(GuiSlot {
                        slot: SlotRef::Chest(k + j * 9),
                        rect: slot(8.0 + k as f32 * 18.0, 18.0 + j as f32 * 18.0),
                    });
                }
            }
            player_slots(&mut slots, 84.0);
        }
        ContainerKind::Hopper => {
            // `HopperMenu` : 5 slots à (44+x*18, 20), inventaire joueur à 51.
            for x in 0..crate::world::block_entity::HOPPER_SLOTS {
                slots.push(GuiSlot {
                    slot: SlotRef::Hopper(x),
                    rect: slot(44.0 + x as f32 * 18.0, 20.0),
                });
            }
            player_slots(&mut slots, 51.0);
        }
        ContainerKind::Dispenser => {
            // `DispenserMenu` : grille machine 3×3 à (62+j*18, 17+i*18) puis
            // inventaire joueur à 84 (hotbar à 142), `DispenserScreen`.
            for i in 0..3 {
                for j in 0..3 {
                    slots.push(GuiSlot {
                        slot: SlotRef::Dispenser(j + i * 3),
                        rect: slot(62.0 + j as f32 * 18.0, 17.0 + i as f32 * 18.0),
                    });
                }
            }
            player_slots(&mut slots, 84.0);
        }
        ContainerKind::Enchanting => {
            // `EnchantmentMenu` : item (15,47), lapis (35,47) ; offres à
            // (60, 14 + 19·i), 108×19 ; inventaire joueur à 84.
            slots.push(GuiSlot {
                slot: SlotRef::EnchantItem,
                rect: slot(15.0, 47.0),
            });
            slots.push(GuiSlot {
                slot: SlotRef::EnchantLapis,
                rect: slot(35.0, 47.0),
            });
            for i in 0..crate::container::enchanting::OFFER_COUNT {
                slots.push(GuiSlot {
                    slot: SlotRef::EnchantOffer(i),
                    rect: slot(60.0, 14.0 + i as f32 * 19.0),
                });
                // Le rectangle du bouton Vanilla est plus large que haut :
                // on corrige la largeur/hauteur après le calcul 16×16.
                if let Some(last) = slots.last_mut() {
                    last.rect[2] = 108.0 * scale;
                    last.rect[3] = 19.0 * scale;
                }
            }
            player_slots(&mut slots, 84.0);
        }
        ContainerKind::Brewing => {
            // `BrewingStandMenu` : fioles (56,51), (79,58), (102,51) ;
            // ingrédient (79,17) ; carburant (17,17) ; inventaire à 84.
            for (i, x, y) in [
                (0usize, 56.0f32, 51.0f32),
                (1, 79.0, 58.0),
                (2, 102.0, 51.0),
            ] {
                slots.push(GuiSlot {
                    slot: SlotRef::Brew(i),
                    rect: slot(x, y),
                });
            }
            slots.push(GuiSlot {
                slot: SlotRef::Brew(3),
                rect: slot(79.0, 17.0),
            });
            slots.push(GuiSlot {
                slot: SlotRef::Brew(4),
                rect: slot(17.0, 17.0),
            });
            player_slots(&mut slots, 84.0);
        }
        ContainerKind::Stonecutter => {
            // `StonecutterMenu` : entrée (20,33), résultat (143,33) ; liste de
            // recettes 4×3 à (52,15) ; inventaire à 84.
            slots.push(GuiSlot {
                slot: SlotRef::StonecutterInput,
                rect: slot(20.0, 33.0),
            });
            slots.push(GuiSlot {
                slot: SlotRef::StonecutterResult,
                rect: slot(143.0, 33.0),
            });
            for i in 0..12 {
                let col = i % 4;
                let row = i / 4;
                slots.push(GuiSlot {
                    slot: SlotRef::StonecutterRecipe(i),
                    rect: slot(52.0 + col as f32 * 18.0, 15.0 + row as f32 * 18.0),
                });
            }
            player_slots(&mut slots, 84.0);
        }
        ContainerKind::Smithing => {
            // `SmithingMenu` : modèle (8,48), base (26,48), addition (44,48),
            // résultat (98,48) ; inventaire à 84.
            for (i, x) in [(0usize, 8.0f32), (1, 26.0), (2, 44.0), (3, 98.0)] {
                slots.push(GuiSlot {
                    slot: SlotRef::Smithing(i),
                    rect: slot(x, 48.0),
                });
            }
            player_slots(&mut slots, 84.0);
        }
        ContainerKind::Anvil => {
            // `AnvilMenu` : gauche (27,47), droite (76,47), résultat (134,47) ;
            // inventaire à 84.
            slots.push(GuiSlot {
                slot: SlotRef::AnvilLeft,
                rect: slot(27.0, 47.0),
            });
            slots.push(GuiSlot {
                slot: SlotRef::AnvilRight,
                rect: slot(76.0, 47.0),
            });
            slots.push(GuiSlot {
                slot: SlotRef::AnvilResult,
                rect: slot(134.0, 47.0),
            });
            player_slots(&mut slots, 84.0);
        }
        ContainerKind::Grindstone => {
            // `GrindstoneMenu` : item (49,19), second item (49,40),
            // résultat (129,34) ; inventaire à 84.
            slots.push(GuiSlot {
                slot: SlotRef::Grindstone(0),
                rect: slot(49.0, 19.0),
            });
            slots.push(GuiSlot {
                slot: SlotRef::Grindstone(1),
                rect: slot(49.0, 40.0),
            });
            slots.push(GuiSlot {
                slot: SlotRef::Grindstone(2),
                rect: slot(129.0, 34.0),
            });
            player_slots(&mut slots, 84.0);
        }
        ContainerKind::Loom => {
            // `LoomMenu` : bannière (13,26), teinture (33,26), motif (23,45),
            // résultat (143,58) ; grille de motifs 4×4 à (60,13), pas 14 px.
            slots.push(GuiSlot {
                slot: SlotRef::Loom(0),
                rect: slot(13.0, 26.0),
            });
            slots.push(GuiSlot {
                slot: SlotRef::Loom(1),
                rect: slot(33.0, 26.0),
            });
            slots.push(GuiSlot {
                slot: SlotRef::Loom(2),
                rect: slot(23.0, 45.0),
            });
            slots.push(GuiSlot {
                slot: SlotRef::Loom(3),
                rect: slot(143.0, 58.0),
            });
            for i in 0..16 {
                let col = i % 4;
                let row = i / 4;
                slots.push(GuiSlot {
                    slot: SlotRef::LoomPattern(i),
                    rect: [
                        (left + 60.0 + col as f32 * 14.0) * scale,
                        (top + 13.0 + row as f32 * 14.0) * scale,
                        14.0 * scale,
                        14.0 * scale,
                    ],
                });
            }
            player_slots(&mut slots, 84.0);
        }
        ContainerKind::CartographyTable => {
            // `CartographyTableMenu` : carte (15,15), addition (15,52),
            // résultat (145,39) ; inventaire à 84.
            slots.push(GuiSlot {
                slot: SlotRef::Cartography(0),
                rect: slot(15.0, 15.0),
            });
            slots.push(GuiSlot {
                slot: SlotRef::Cartography(1),
                rect: slot(15.0, 52.0),
            });
            slots.push(GuiSlot {
                slot: SlotRef::Cartography(2),
                rect: slot(145.0, 39.0),
            });
            player_slots(&mut slots, 84.0);
        }
        ContainerKind::Villager => {
            // `MerchantMenu` : paiement 1 (136,37), paiement 2 (162,37),            // résultat (220,37) ; inventaire joueur à x=108, y=84/142.
            slots.push(GuiSlot {
                slot: SlotRef::VillagerInput(0),
                rect: slot(136.0, 37.0),
            });            slots.push(GuiSlot {
                slot: SlotRef::VillagerInput(1),
                rect: slot(162.0, 37.0),
            });
            slots.push(GuiSlot {
                slot: SlotRef::VillagerResult,
                rect: slot(220.0, 37.0),
            });
            for l in 0..3 {
                for j in 0..9 {
                    slots.push(GuiSlot {
                        slot: SlotRef::Player(9 + j + l * 9),
                        rect: slot(108.0 + j as f32 * 18.0, 84.0 + l as f32 * 18.0),
                    });
                }
            }
            for i in 0..9 {
                slots.push(GuiSlot {
                    slot: SlotRef::Player(i),
                    rect: slot(108.0 + i as f32 * 18.0, 142.0),
                });
            }
            // Lignes d'offres (boutons de l'écran, pas des slots du menu).
            for i in 0..crate::container::VISIBLE_TRADES {
                slots.push(GuiSlot {
                    slot: SlotRef::VillagerOffer(i),
                    rect: [
                        (left + 5.0) * scale,
                        (top + 18.0 + i as f32 * 20.0) * scale,
                        88.0 * scale,
                        20.0 * scale,
                    ],
                });
            }
        }
        ContainerKind::Beacon => {
            // `BeaconMenu` : paiement (136,110) ; inventaire joueur à (36,137)
            // et hotbar (36,195). `BeaconScreen` ajoute les boutons d'effets.
            slots.push(GuiSlot {
                slot: SlotRef::BeaconPayment,
                rect: slot(136.0, 110.0),
            });
            for l in 0..3 {
                for j in 0..9 {
                    slots.push(GuiSlot {
                        slot: SlotRef::Player(9 + j + l * 9),
                        rect: slot(36.0 + j as f32 * 18.0, 137.0 + l as f32 * 18.0),
                    });
                }
            }
            for i in 0..9 {
                slots.push(GuiSlot {
                    slot: SlotRef::Player(i),
                    rect: slot(36.0 + i as f32 * 18.0, 195.0),
                });
            }
            for (slot_ref, rect) in beacon_button_rects() {
                slots.push(GuiSlot {
                    slot: slot_ref,
                    rect: [
                        (left + rect[0]) * scale,
                        (top + rect[1]) * scale,
                        rect[2] * scale,
                        rect[3] * scale,
                    ],
                });
            }
        }
    }

    let furnace_sprites = if kind.is_furnace() {
        Some(FurnaceSprites {
            flame: [
                (left + 56.0) * scale,
                (top + 36.0) * scale,
                14.0 * scale,
                14.0 * scale,
            ],
            arrow: [
                (left + 79.0) * scale,
                (top + 34.0) * scale,
                24.0 * scale,
                16.0 * scale,
            ],
        })
    } else {
        None
    };

    let merchant_sprites = if kind == ContainerKind::Villager {
        Some(MerchantSprites {
            rows: (0..crate::container::VISIBLE_TRADES)
                .map(|i| {
                    [
                        (left + 5.0) * scale,
                        (top + 18.0 + i as f32 * 20.0) * scale,
                        88.0 * scale,
                        20.0 * scale,
                    ]
                })
                .collect(),
            scrollbar_track: [
                (left + 94.0) * scale,
                (top + 18.0) * scale,
                6.0 * scale,
                139.0 * scale,
            ],
            xp_bar: [
                (left + 136.0) * scale,
                (top + 16.0) * scale,
                102.0 * scale,
                5.0 * scale,
            ],
            title_y: (top + 6.0) * scale,
        })
    } else {
        None
    };

    // Fond : le coffre découpe `generic_54.png` en deux blits
    // (`ContainerScreen.renderBg`) : rangées (`rows*18+17` px depuis v=0),
    // puis partie inventaire (96 px depuis v=126).
    let background = match kind {
        ContainerKind::Chest => {
            let rows = if double_chest { 6 } else { 3 };
            let grid_h = rows as f32 * 18.0 + 17.0;
            vec![
                BackgroundPart {
                    offset: [0.0, 0.0],
                    size: [gui_w, grid_h],
                    src: [0.0, 0.0, gui_w, grid_h],
                },
                BackgroundPart {
                    offset: [0.0, grid_h],
                    size: [gui_w, 96.0],
                    src: [0.0, 126.0, gui_w, 96.0],
                },
            ]
        }
        ContainerKind::Hopper => vec![BackgroundPart {
            offset: [0.0, 0.0],
            size: [gui_w, gui_h],
            src: [0.0, 0.0, gui_w, gui_h],
        }],
        ContainerKind::Horse => {
            let mut parts = vec![BackgroundPart {
                offset: [0.0, 0.0],
                size: [gui_w, gui_h],
                src: [0.0, 0.0, gui_w, gui_h],
            }];
            if horse_chested {
                parts.push(horse_chest_extension_columns(horse_columns.max(1)));
            }
            parts
        }
        _ => vec![BackgroundPart {
            offset: [0.0, 0.0],
            size: [gui_w, gui_h],
            src: [0.0, 0.0, gui_w, gui_h],
        }],
    };

    ContainerLayout {
        panel: [left * scale, top * scale, gui_w * scale, gui_h * scale],
        background,
        slots,
        title: kind.title_double(double_chest),
        title_pos: [(left + kind.title_x()) * scale, (top + kind.title_y()) * scale],
        inventory_label: crate::ui::lang_or("container.inventory", "Inventory"),
        inventory_label_pos: [
            (left + kind.inventory_label_x()) * scale,
            (top + kind.inventory_label_y_double(double_chest)) * scale,
        ],
        texture: kind.texture(),
        furnace_sprites,
        merchant_sprites,
    }
}

/// Rectangle cliquable (16×16) d'un slot : `Slot` Vanilla, la zone d'icône
/// elle-même (le pas de 18 px laisse 2 px entre deux slots).
pub fn slot_hit_rect(icon: [f32; 4]) -> [f32; 4] {
    // `AbstractContainerScreen.isHovering(slot.x, slot.y, 16, 16)` : 1 GUI px de
    // marge autour de l'icône 16×16 (soit 18×18).
    let s = icon[2] / 16.0;
    [icon[0] - s, icon[1] - s, icon[2] + 2.0 * s, icon[3] + 2.0 * s]
}

/// Surlignage du slot survolé (`AbstractContainerScreen.renderSlotHighlight` :
/// `fill(x, y, x+16, y+16, 0x80FFFFFF)`).
pub const SLOT_HIGHLIGHT: [f32; 4] = [1.0, 1.0, 1.0, 128.0 / 255.0];

/// Condition Vanilla du surlignage : le slot survolé **contient un item** et le
/// curseur est vide (`hoveredSlot.hasItem() && menu.getCarried().isEmpty()`).
pub fn should_highlight_slot(has_item: bool, carrying: bool) -> bool {
    has_item && !carrying
}

/// Origine (pixels) du texte de titre. Les fourneaux (`AbstractFurnaceScreen` :
/// fourneau, fumoir, haut-fourneau), le distributeur (`DispenserScreen`) et
/// l'alambic centrent leur titre sur la largeur mesurée
/// (`(imageWidth − font.width(title)) / 2`) ; les autres écrans gardent
/// `titleLabelX` (97 inventaire, 29 établi, 8 coffre/hopper, 44 forge,
/// 60 enclume).
pub fn title_pos(layout: &ContainerLayout, kind: ContainerKind, title_width: f32) -> [f32; 2] {
    let x = match kind {
        // `DispenserScreen.init` : `titleLabelX = (imageWidth - font.width(title)) / 2`.
        ContainerKind::Furnace
        | ContainerKind::Smoker
        | ContainerKind::BlastFurnace
        | ContainerKind::Brewing
        | ContainerKind::Dispenser => {
            layout.panel[0] + (layout.panel[2] - title_width) / 2.0
        }
        // « Trades » centré dans la colonne gauche de 99 px.
        ContainerKind::Villager => {
            layout.panel[0] + layout.panel[2] / 276.0 * 53.0 - title_width / 2.0
        }
        _ => layout.title_pos[0],
    };
    [x, layout.title_pos[1]]
}

/// `Slot.isActive()` des slots de cheval (`HorseInventoryMenu`) : selle si
/// `isSaddleable()`, armure si `canWearArmor()`, stockage seulement si
/// `hasChest` (`hasChest` décide aussi de l'existence des slots). Vrai partout
/// ailleurs.
pub fn slot_active(c: &Container, slot: SlotRef) -> bool {
    match slot {
        SlotRef::HorseSaddle => c.horse.as_ref().is_some_and(|h| h.saddleable),
        SlotRef::HorseArmor => c.horse.as_ref().is_some_and(|h| h.can_wear_armor),
        SlotRef::HorseStorage(_) => c.horse.as_ref().is_some_and(|h| h.has_chest),
        _ => true,
    }
}

/// Titre affiché par `renderLabels`. La plupart des menus utilisent le titre
/// du layout (`container.*`), mais :
///   · le tonneau garde `container.barrel` (`BarrelBlockEntity`) ;
///   · un cheval utilise `AbstractHorse.getDisplayName()` (nom de l'entité) ;
///   · `ChestBoat` / `MinecartChest` / `MinecartHopper` passent leur
///     `getDisplayName()` à `Player.openMenu(ContainerEntity)` : « Boat with
///     Chest », « Minecart with Chest », « Minecart with Hopper » — **pas**
///     `container.chest` (réservé aux coffres de bloc, `ContainerScreen`).
pub fn container_title(c: &Container, layout: &ContainerLayout) -> String {
    if let Some(shulker) = &c.shulker {
        // `ShulkerBoxBlockEntity.getName` : `CustomName` sinon
        // `container.shulkerBox`.
        shulker.custom_name.clone().unwrap_or_else(|| {
            crate::ui::lang_or("container.shulkerBox", "Shulker Box")
        })
    } else if c.ender.is_some() {
        // `EnderChestBlock.CONTAINER_TITLE` : `container.enderchest`.
        crate::ui::lang_or("container.enderchest", "Ender Chest")
    } else if let Some(name) = &c.custom_title {
        // `BaseContainerBlockEntity.getName` : `CustomName` sinon nom par
        // défaut du menu (coffre, tonneau, fourneau, entonnoir, distributeur,
        // goutteur, alambic, balise).
        name.clone()
    } else if c.barrel.is_some() {
        crate::ui::lang_or("container.barrel", "Barrel")
    } else if c.kind == ContainerKind::Enchanting {
        // `EnchantmentTableBlock.getMenuProvider` : `Nameable.getDisplayName`
        // du block entity (`CustomName` sinon `container.enchant`).
        c.enchanting_title.clone().unwrap_or_else(|| {
            crate::ui::lang_or("container.enchant", "Enchant")
        })
    } else if c.kind == ContainerKind::Dispenser
        && c.dispenser.as_ref().is_some_and(|d| d.dropper)
    {
        // `DropperBlockEntity.getDefaultName` : `container.dropper`.
        crate::ui::lang_or("container.dropper", "Dropper")
    } else if c.boat_entity.is_some() {
        crate::ui::lang_or("entity.minecraft.chest_boat", "Boat with Chest")
    } else if c.minecart_entity.is_some() {
        if c.kind == ContainerKind::Hopper {
            crate::ui::lang_or("entity.minecraft.hopper_minecart", "Minecart with Hopper")
        } else {
            crate::ui::lang_or("entity.minecraft.chest_minecart", "Minecart with Chest")
        }
    } else if c.kind == ContainerKind::Horse {
        c.horse
            .as_ref()
            .map(|h| h.name.clone())
            .unwrap_or_else(|| layout.title.clone())
    } else {
        layout.title.clone()
    }
}

// ─────────────────────── Écran de saisie du panneau ──────────────────────────

/// Géométrie de l'écran de saisie d'un panneau (4 lignes cliquables + bouton
/// « Done »), en pixels. L'écran Vanilla (`AbstractSignEditScreen`) rend le
/// modèle 3D du panneau ; le moteur dessine un panneau simple au gabarit des
/// fenêtres de conteneur (176×166 centré).
pub struct SignEditorLayout {
    pub panel: [f32; 4],
    /// Rectangles (ligne) des 4 lignes de texte, cliquables pour changer de
    /// ligne éditée (équivalent souris des flèches ↑/↓).
    pub lines: [[f32; 4]; crate::world::block_entity::SIGN_LINES],
    /// Bouton « Done » (`gui.done`, `onDone`).
    pub done: [f32; 4],
}

/// Calcule la géométrie de l'écran de saisie pour `sw × sh` pixels et `scale`.
pub fn sign_editor_layout(sw: f32, sh: f32, scale: f32) -> SignEditorLayout {
    let w = 176.0;
    let h = 166.0;
    let left = (sw / scale - w) / 2.0;
    let top = (sh / scale - h) / 2.0;
    let mut lines = [[0.0f32; 4]; crate::world::block_entity::SIGN_LINES];
    for (i, rect) in lines.iter_mut().enumerate() {
        *rect = [
            (left + 8.0) * scale,
            (top + 26.0 + i as f32 * 20.0) * scale,
            (w - 16.0) * scale,
            20.0 * scale,
        ];
    }
    let done = [
        (left + 8.0) * scale,
        (top + 132.0) * scale,
        (w - 16.0) * scale,
        20.0 * scale,
    ];
    SignEditorLayout {
        panel: [left * scale, top * scale, w * scale, h * scale],
        lines,
        done,
    }
}

/// Dessine l'écran de saisie du panneau : panneau sombre, titre `sign.edit`,
/// 4 lignes centrées (ligne active surlignée + curseur `_`), bouton Done.
/// Le texte édité vit dans `Container::sign` (`BlockEntity::Sign`).
pub fn draw_sign_editor(gui: &mut GuiRenderer, scale: f32, c: &Container, mouse: (f32, f32)) {
    let (sw, sh) = gui.screen;
    let layout = sign_editor_layout(sw, sh, scale);

    gui.draw_rect(layout.panel, [0.0, 0.0, 0.0, 0.85]);
    gui.draw_rect(
        [
            layout.panel[0],
            layout.panel[1],
            layout.panel[2],
            2.0 * scale,
        ],
        [1.0, 1.0, 1.0, 0.35],
    );
    let title = crate::ui::lang_or("sign.edit", "Edit Sign");
    let tw = gui.text_width(&title, scale);
    gui.draw_text(
        &title,
        layout.panel[0] + (layout.panel[2] - tw) / 2.0,
        layout.panel[1] + 8.0 * scale,
        scale,
        WHITE,
    );

    let sign = c.sign.as_ref();
    for i in 0..crate::world::block_entity::SIGN_LINES {
        let rect = layout.lines[i];
        let active = i == c.sign_line;
        if active {
            gui.draw_rect(rect, [1.0, 1.0, 1.0, 0.12]);
        }
        let line = if c.sign_front {
            sign.map(|s| s.front[i].clone()).unwrap_or_default()
        } else {
            sign.map(|s| s.back[i].clone()).unwrap_or_default()
        };
        // Curseur `_` clignotant : simplifié en suffixe statique (documenté).
        let text = if active { format!("{line}_") } else { line };
        let tw = gui.text_width(&text, scale);
        gui.draw_text(
            &text,
            rect[0] + (rect[2] - tw) / 2.0,
            rect[1] + 6.0 * scale,
            scale,
            if active { WHITE } else { LABEL_COLOR },
        );
    }

    let hovered = crate::ui::hit(layout.done, mouse.0, mouse.1);
    gui.draw_rect(
        layout.done,
        if hovered {
            [0.45, 0.45, 0.45, 1.0]
        } else {
            [0.3, 0.3, 0.3, 1.0]
        },
    );
    let done = crate::ui::lang_or("gui.done", "Done");
    let tw = gui.text_width(&done, scale);
    gui.draw_text(
        &done,
        layout.done[0] + (layout.done[2] - tw) / 2.0,
        layout.done[1] + 6.0 * scale,
        scale,
        WHITE,
    );
}

/// Sous-rectangles (destination, source) de la **flamme** du fourneau pour
/// `litProgress` 0..=13 : la partie allumée est ancrée en bas, la source vient
/// de `furnace.png` (176, 12−k, 14, k+1) — `AbstractFurnaceScreen.renderBg`.
pub fn flame_rects(full: [f32; 4], lit_progress: i32, scale: f32) -> ([f32; 4], [f32; 4]) {
    let k = lit_progress.clamp(0, 13) as f32;
    let h = (k + 1.0) * scale;
    (
        [full[0], full[1] + full[3] - h, full[2], h],
        [176.0, 12.0 - k, 14.0, k + 1.0],
    )
}

/// Sous-rectangles (destination, source) de la **flèche de cuisson** pour
/// `burnProgress` 0..=24 : elle se remplit de gauche à droite, source
/// `furnace.png` (176, 14, p+1, 16).
pub fn arrow_rects(full: [f32; 4], burn_progress: i32, scale: f32) -> ([f32; 4], [f32; 4]) {
    let p = burn_progress.clamp(0, 24) as f32;
    (
        [full[0], full[1], (p + 1.0) * scale, full[3]],
        [176.0, 14.0, p + 1.0, 16.0],
    )
}

// ─────────────────────────── Livre de recettes 1.20.1 ────────────────────────

/// Bouton « livre » + géométrie du panneau ouvert d'une fenêtre de conteneur.
pub struct ContainerBookUi {
    /// Bouton 20×18 à la position propre de l'écran (`InventoryScreen` 104,
    /// `CraftingScreen` 5, `AbstractFurnaceScreen` 20 ; `height/2 − 22|49`).
    pub button: [f32; 4],
    pub open: bool,
    /// Géométrie complète (`RecipeBookComponent`/`RecipeBookPage`).
    pub geometry: recipe_book::BookGeometry,
}

/// Géométrie du livre d'une fenêtre ; `None` pour le coffre et le hopper
/// (`RecipeBookType.for_container`).
pub fn container_book_ui(
    kind: ContainerKind,
    panel_left: f32,
    sw: f32,
    sh: f32,
    scale: f32,
) -> Option<ContainerBookUi> {
    let book_type = RecipeBookType::for_container(kind)?;
    let open = recipe_book::is_open(book_type);
    Some(ContainerBookUi {
        button: recipe_book::book_button_rect(kind, panel_left, sh, scale)?,
        open,
        geometry: recipe_book::geometry(sw, sh, scale, open),
    })
}

/// Icône d'une pile du livre (16×16) : même résolution que les slots, avec la
/// frame 16 de la boussole animée (le livre n'anime pas les textures).
fn book_icon(gui: &GuiRenderer, stack: ItemStack) -> (Option<String>, [f32; 4]) {
    let (tex, tint) = resolved_stack_icon(gui, stack);
    match tex {
        Some(t) if t == "minecraft_textures_item_compass" => {
            (Some("minecraft_textures_item_compass_16".to_string()), tint)
        }
        other => (other, tint),
    }
}

/// Dessine l'icône d'une pile du livre (opacité `alpha`, 1.0 pour l'opaque).
fn draw_book_icon(gui: &mut GuiRenderer, rect: [f32; 4], stack: ItemStack, alpha: f32) {
    let (tex, tint) = book_icon(gui, stack);
    if let Some(tex) = tex {
        gui.draw_region(
            &tex,
            rect,
            [0.0, 0.0, 16.0, 16.0],
            [tint[0], tint[1], tint[2], tint[3] * alpha],
        );
    }
}

/// Lignes de tooltip d'un bouton du livre (`RecipeButton.getTooltip`) : nom du
/// résultat (+ compteur) puis « Right Click for More » s'il y a des variantes.
fn book_entry_tooltip(entry: &recipe_book::BookEntry) -> Vec<tooltip::TooltipLine> {
    let mut lines = tooltip::item_lines(entry.result, None);
    if entry.has_alternatives() {
        lines.push(tooltip::TooltipLine::plain(crate::ui::lang_or(
            "gui.recipebook.moreRecipes",
            "Right Click for More",
        )));
    }
    lines
}

/// Dessine le livre ouvert (panneau, onglets, recherche, filtre, grille,
/// pagination) et retourne le tooltip à afficher (`None` sinon).
pub fn draw_recipe_book(
    gui: &mut GuiRenderer,
    scale: f32,
    view: &BookView,
    geom: &BookGeometry,
    mouse: (f32, f32),
) -> Option<Vec<tooltip::TooltipLine>> {
    // Panneau (source (1,1) : bordure d'un pixel de la texture).
    gui.draw_region(
        recipe_book::RECIPE_BOOK_TEXTURE,
        geom.panel,
        [
            1.0,
            1.0,
            recipe_book::IMAGE_WIDTH,
            recipe_book::IMAGE_HEIGHT,
        ],
        WHITE,
    );

    // Onglets (`RecipeBookTabButton` : 35×27 à −30 du panneau, pas 27 ;
    // sélectionné : sprite décalé de +35 en u et de −2 px en x).
    for (i, tab) in view.tabs.iter().enumerate() {
        let Some(base) = geom.tabs.get(i).copied() else {
            break;
        };
        let selected = *tab == view.selected_tab;
        let src = if selected {
            [188.0, 2.0, 35.0, 27.0]
        } else {
            [153.0, 2.0, 35.0, 27.0]
        };
        let dx = if selected { -2.0 * scale } else { 0.0 };
        let rect = [base[0] + dx, base[1], base[2], base[3]];
        gui.draw_region(recipe_book::RECIPE_BOOK_TEXTURE, rect, src, WHITE);
        // Icônes : une au centre (9,5), deux à (3,5) et (14,5).
        let icons = tab.icons();
        let item_stack = |name: &str| -> Option<ItemStack> {
            let item = crate::minecraft_data::item_id_by_name(name)?;
            crate::minecraft_data::stack_for_item(item)
        };
        let put = |gui: &mut GuiRenderer, stack: ItemStack, ox: f32| {
            let x = rect[0] + (ox + if selected { -2.0 } else { 0.0 }) * scale;
            let y = rect[1] + 5.0 * scale;
            draw_book_icon(gui, [x, y, 16.0 * scale, 16.0 * scale], stack, 1.0);
        };
        match icons {
            [one] => {
                if let Some(stack) = item_stack(one) {
                    put(gui, stack, 9.0);
                }
            }
            [a, b, ..] => {
                if let Some(stack) = item_stack(a) {
                    put(gui, stack, 3.0);
                }
                if let Some(stack) = item_stack(b) {
                    put(gui, stack, 14.0);
                }
            }
            _ => {}
        }
    }

    // Champ de recherche : EditBox Vanilla (bordure blanche si focalisé, hint
    // italique gris `gui.recipebook.search_hint`).
    let hint = crate::ui::lang_or("gui.recipebook.search_hint", "Search...");
    crate::ui::screens::select_world::draw_edit_box(
        gui,
        scale,
        geom.search,
        &view.search,
        &hint,
        view.search_focused,
    );

    // Filtre « fabricable » (`setBookButtonTexture` : (152,41) +28 en u si
    // actif, +18 en v si survolé).
    let filter_hovered = crate::ui::hit(geom.filter, mouse.0, mouse.1);
    let fu = if view.filter_craftable { 180.0 } else { 152.0 };
    let fv = if filter_hovered { 59.0 } else { 41.0 };
    gui.draw_region(
        recipe_book::RECIPE_BOOK_TEXTURE,
        geom.filter,
        [fu, fv, 26.0, 16.0],
        WHITE,
    );
    let mut tooltip: Option<Vec<tooltip::TooltipLine>> = None;
    if filter_hovered {
        let key = if view.filter_craftable {
            view.book_type.filter_key()
        } else {
            "gui.recipebook.toggleRecipes.all"
        };
        tooltip = Some(vec![tooltip::TooltipLine::plain(crate::ui::lang_or(
            key,
            "Showing All",
        ))]);
    }

    // Grille 4×5 (`RecipeBookPage.init` : (11 + 25·col, 31 + 25·row), 25×25).
    // Sprites : motif « grille » = fabricable, « carré vide » = non fabricable ;
    // ligne survolée +26, colonne « plusieurs recettes » +26 en u.
    for (i, entry) in view.page_entries().iter().enumerate() {
        let Some(rect) = geom.grid.get(i).copied() else {
            break;
        };
        let hovered = crate::ui::hit(rect, mouse.0, mouse.1);
        let craftable = entry.is_craftable(&view.pool);
        let sx = if entry.has_alternatives() {
            178.0
        } else {
            152.0
        };
        let sy = match (craftable, hovered) {
            (true, false) => 78.0,
            (true, true) => 104.0,
            (false, false) => 130.0,
            (false, true) => 156.0,
        };
        gui.draw_region(
            recipe_book::RECIPE_BOOK_TEXTURE,
            rect,
            [sx, sy, 25.0, 25.0],
            WHITE,
        );
        let icon = [
            rect[0] + 4.0 * scale,
            rect[1] + 4.0 * scale,
            16.0 * scale,
            16.0 * scale,
        ];
        draw_book_icon(gui, icon, entry.result, 1.0);
        if hovered {
            tooltip = Some(book_entry_tooltip(entry));
        }
    }

    // Pagination (`RecipeBookPage` : texte `page/total` à (73, 141), flèches
    // (38|93, 137) 12×17 ; source (1|14, 208) +18 en v si survolée).
    if view.pages > 1 {
        let text = format!("{}/{}", view.page + 1, view.pages);
        let tw = gui.text_width(&text, scale);
        gui.draw_text(
            &text,
            geom.page_text[0] - tw / 2.0,
            geom.page_text[1],
            scale,
            WHITE,
        );
        if view.page > 0 {
            let hovered = crate::ui::hit(geom.prev, mouse.0, mouse.1);
            gui.draw_region(
                recipe_book::RECIPE_BOOK_TEXTURE,
                geom.prev,
                [14.0, if hovered { 226.0 } else { 208.0 }, 13.0, 18.0],
                WHITE,
            );
        }
        if view.page + 1 < view.pages {
            let hovered = crate::ui::hit(geom.next, mouse.0, mouse.1);
            gui.draw_region(
                recipe_book::RECIPE_BOOK_TEXTURE,
                geom.next,
                [1.0, if hovered { 226.0 } else { 208.0 }, 13.0, 18.0],
                WHITE,
            );
        }
    }
    tooltip
}

/// Action résolue d'un clic dans le livre (appliquée par l'App sur l'état).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BookClick {
    /// Clic hors du livre : laisser passer (slots / hors fenêtre).
    None,
    /// Clic consommé sans effet (panneau vide, recherche perdue de focus…).
    Consume,
    /// Bouton « livre » du conteneur (`AbstractRecipeBookScreen`).
    ToggleBook,
    ToggleFilter,
    SelectTab(recipe_book::BookTab),
    /// Page absolue (0-based) après clic sur une flèche.
    SetPage(usize),
    /// Focus du champ de recherche (clic dans/ hors du champ).
    FocusSearch(bool),
    /// Poser la recette : `(recette, craft répété)` — `false` = fantôme.
    Place(crate::minecraft_data::RecipeRef, bool),
}

/// Résout un clic dans la fenêtre du livre (`RecipeBookComponent.mouseClicked`
/// + `RecipeBookPage.mouseClicked`) : flèches, filtres, onglets, recherche,
/// boutons de recettes (`shift` = craft répété).
pub fn book_click(
    view: &BookView,
    ui: &ContainerBookUi,
    mouse: (f32, f32),
    shift: bool,
) -> BookClick {
    let inside = |r: [f32; 4]| crate::ui::hit(r, mouse.0, mouse.1);
    // Flèches de pagination (avant la grille, elles ne se recouvrent pas).
    if view.pages > 1 {
        if view.page > 0 && inside(ui.geometry.prev) {
            return BookClick::SetPage(view.page - 1);
        }
        if view.page + 1 < view.pages && inside(ui.geometry.next) {
            return BookClick::SetPage(view.page + 1);
        }
    }
    // Champ de recherche.
    if inside(ui.geometry.search) {
        return BookClick::FocusSearch(true);
    }
    // Filtre « fabricable ».
    if inside(ui.geometry.filter) {
        return BookClick::ToggleFilter;
    }
    // Onglets.
    for (i, tab) in view.tabs.iter().enumerate() {
        if ui.geometry.tabs.get(i).is_some_and(|r| inside(*r)) {
            return BookClick::SelectTab(*tab);
        }
    }
    // Boutons de recettes (page courante).
    for (i, entry) in view.page_entries().iter().enumerate() {
        if !ui.geometry.grid.get(i).is_some_and(|r| inside(*r)) {
            continue;
        }
        let Some(recipe) = entry.preferred_recipe(&view.pool) else {
            return BookClick::Consume;
        };
        return BookClick::Place(recipe, shift);
    }
    // Fond du livre (ou onglet sélectionné) : consommé, la recherche perd le
    // focus (`searchBox.setFocused(false)`).
    if inside(ui.geometry.panel)
        || ui
            .geometry
            .tabs
            .iter()
            .any(|r| crate::ui::hit(*r, mouse.0, mouse.1))
    {
        return BookClick::FocusSearch(false);
    }
    BookClick::None
}

/// Dessine la recette **fantôme** (`GhostRecipe`) au-dessus des slots : fond
/// rouge translucide (0x30FF0000) + icône semi-transparente + voile blanc
/// (0x30FFFFFF), résultat compris quand la grille réelle n'en produit pas.
pub fn draw_ghost_recipe(gui: &mut GuiRenderer, layout: &ContainerLayout, c: &Container) {
    if c.ghost.is_empty() {
        return;
    }
    let slot_rect = |slot: SlotRef| {
        layout
            .slots
            .iter()
            .find(|gs| gs.slot == slot)
            .map(|gs| gs.rect)
    };
    for (slot, stack) in &c.ghost.cells {
        let Some(rect) = slot_rect(*slot) else {
            continue;
        };
        gui.draw_rect(rect, [1.0, 0.0, 0.0, 0.19]);
        draw_book_icon(gui, rect, *stack, 0.62);
        gui.draw_rect(rect, [1.0, 1.0, 1.0, 0.19]);
    }
    if c.result.is_none() && !c.ghost.result.is_empty() {
        let result_slot = if c.kind.is_furnace() {
            SlotRef::Furnace(crate::container::SLOT_RESULT)
        } else {
            SlotRef::Result
        };
        if let Some(rect) = slot_rect(result_slot) {
            gui.draw_rect(rect, [1.0, 0.0, 0.0, 0.19]);
            draw_book_icon(gui, rect, c.ghost.result, 0.62);
            gui.draw_rect(rect, [1.0, 1.0, 1.0, 0.19]);
        }
    }
}

/// Couleur du nom SGA (`EnchantmentScreen.renderBg`, `0x685E4A`).
const ENCHANT_NAME_COLOR: [f32; 4] = [
    0x68 as f32 / 255.0,
    0x5E as f32 / 255.0,
    0x4A as f32 / 255.0,
    1.0,
];
/// Coût en niveaux d'une offre disponible (`0x80FF20`).
const ENCHANT_COST_COLOR: [f32; 4] = [
    0x80 as f32 / 255.0,
    0xFF as f32 / 255.0,
    0x20 as f32 / 255.0,
    1.0,
];
/// Coût en niveaux d'une offre indisponible (`(0x685E4A & 0xFEFEFE) >> 1`).
const ENCHANT_COST_DIM: [f32; 4] = [
    0x34 as f32 / 255.0,
    0x2F as f32 / 255.0,
    0x25 as f32 / 255.0,
    1.0,
];

/// Remplace l'argument d'une clé de traduction (`%s` ou `%1$s`).
fn translation_arg(template: &str, value: &str) -> String {
    template
        .replacen("%1$s", value, 1)
        .replacen("%s", value, 1)
}

/// Libellés du tooltip de l'offre `slot` (`EnchantmentScreen.render`).
///
/// `container.enchant.clue` avec `Enchantment.getFullname`, puis :
/// ligne vide, exigence de niveau (rouge) **ou** coût lapis + niveaux.
/// En créatif (`instabuild`), seule la ligne d'indice est affichée.
/// Aucune ligne si l'offre n'existe pas / n'a pas d'indice (`-1`).
fn enchanting_tooltip_lines(c: &Container, slot: usize) -> Vec<tooltip::TooltipLine> {
    let Some(offer) = c.enchanting.offer(slot) else {
        return Vec::new();
    };
    if offer.power <= 0 {
        return Vec::new();
    }
    let Some(clue) = c.enchanting.clue(slot) else {
        return Vec::new();
    };
    let fullname = tooltip::enchantment_line(&clue.id, clue.level).text;
    let template = crate::ui::lang_or("container.enchant.clue", "%s . . . ?");
    let mut lines = vec![tooltip::TooltipLine::new(
        translation_arg(&template, &fullname),
        WHITE,
    )];
    if c.enchanting.creative {
        return lines;
    }
    lines.push(tooltip::TooltipLine::new("", WHITE));
    if c.enchanting.levels < offer.power {
        let template =
            crate::ui::lang_or("container.enchant.level.requirement", "Level Requirement: %s");
        lines.push(tooltip::TooltipLine::new(
            translation_arg(&template, &offer.power.to_string()),
            tooltip::color::RED,
        ));
    } else {
        // `i1 = slot + 1` : lapis consommé et niveaux dépensés (Vanilla).
        let need = slot as i32 + 1;
        // Lapis : `container.enchant.lapis.one|many`, gris si assez, rouge sinon.
        let (key, fallback) = if need == 1 {
            ("container.enchant.lapis.one", "1 Lapis Lazuli")
        } else {
            ("container.enchant.lapis.many", "%s Lapis Lazuli")
        };
        let template = crate::ui::lang_or(key, fallback);
        let text = if need == 1 {
            template
        } else {
            translation_arg(&template, &need.to_string())
        };
        let enough = c.enchanting.lapis.count as i32 >= need;
        lines.push(tooltip::TooltipLine::new(
            text,
            if enough {
                tooltip::color::GRAY
            } else {
                tooltip::color::RED
            },
        ));
        // Niveaux dépensés : toujours `slot + 1`, en gris.
        let (key, fallback) = if need == 1 {
            ("container.enchant.level.one", "1 Enchantment Level")
        } else {
            ("container.enchant.level.many", "%s Enchantment Levels")
        };
        let template = crate::ui::lang_or(key, fallback);
        let text = if need == 1 {
            template
        } else {
            translation_arg(&template, &need.to_string())
        };
        lines.push(tooltip::TooltipLine::new(text, tooltip::color::GRAY));
    }
    lines
}

/// Rectangle de survol Vanilla (`isHovering(60, 14 + 19*i, 108, 17)`).
fn hovering_enchant_offer(rect: [f32; 4], mouse: (f32, f32), scale: f32) -> bool {
    mouse.0 >= rect[0]
        && mouse.0 < rect[0] + rect[2]
        && mouse.1 >= rect[1]
        && mouse.1 < rect[1] + 17.0 * scale
}

/// Boutons de la table d'enchantement (`EnchantmentScreen.renderBg`) :
/// noms aléatoires en alphabet galactique (`EnchantmentNames`) + coût, et
/// infobulle d'indice au survol.
fn draw_enchanting_offers(
    gui: &mut GuiRenderer,
    scale: f32,
    c: &Container,
    layout: &ContainerLayout,
    mouse: (f32, f32),
) {
    let costs: [i32; crate::container::enchanting::OFFER_COUNT] =
        std::array::from_fn(|i| c.enchanting.offer(i).map_or(0, |offer| offer.power));
    let names = crate::container::enchanting::enchantment_names_for_costs(
        c.enchanting.seed,
        &costs,
    );
    let mut hovered = None;
    for i in 0..crate::container::enchanting::OFFER_COUNT {
        let Some(gs) = layout
            .slots
            .iter()
            .find(|gs| gs.slot == SlotRef::EnchantOffer(i))
        else {
            continue;
        };
        let rect = gs.rect;
        let enabled = c.enchanting.can_apply(i);
        gui.draw_rect(
            rect,
            if enabled {
                [0.32, 0.32, 0.32, 0.85]
            } else {
                [0.18, 0.18, 0.18, 0.65]
            },
        );
        if c.enchanting.offer(i).is_none() {
            continue;
        }
        let cost = costs[i].to_string();
        // `getRandomName(font, 86 - font.width(cost))` puis `drawWordWrap` à
        // `x + 20, y + 2`, sans ombre portée.
        let max_width = 86.0 - gui.text_width(&cost, 1.0);
        let name = names[i].as_deref().unwrap_or("");
        let text = gui.sga_head_by_width(name, max_width);
        gui.draw_text_sga(
            &text,
            rect[0] + 20.0 * scale,
            rect[1] + 2.0 * scale,
            scale,
            ENCHANT_NAME_COLOR,
        );
        let cw = gui.text_width(&cost, scale);
        gui.draw_text(
            &cost,
            rect[0] + 106.0 * scale - cw,
            rect[1] + 9.0 * scale,
            scale,
            if enabled {
                ENCHANT_COST_COLOR
            } else {
                ENCHANT_COST_DIM
            },
        );
        if hovering_enchant_offer(rect, mouse, scale) {
            hovered = Some(i);
        }
    }
    if let Some(i) = hovered {
        let lines = enchanting_tooltip_lines(c, i);
        if !lines.is_empty() {
            tooltip::draw(gui, scale, mouse, &lines);
        }
    }
}

/// Surimpression de la meule (`GrindstoneScreen.renderBg`) : « flèche »
/// 28×21 à (92,31), dessinée quand une entrée est présente sans résultat.
fn draw_grindstone_overlay(gui: &mut GuiRenderer, scale: f32, c: &Container, layout: &ContainerLayout) {
    let has_input = !c.grindstone.input.is_empty() || !c.grindstone.additional.is_empty();
    if !has_input || !c.grindstone.result.is_empty() {
        return;
    }
    gui.draw_region(
        layout.texture,
        [
            layout.panel[0] + 92.0 * scale,
            layout.panel[1] + 31.0 * scale,
            28.0 * scale,
            21.0 * scale,
        ],
        [176.0, 0.0, 28.0, 21.0],
        WHITE,
    );
}

/// Écran du métier à tisser (`LoomScreen.renderBg`) : icônes de slots vides,
/// curseur, aperçu de bannière, état « motifs au maximum » et grille 4×4.
fn draw_loom_screen(
    gui: &mut GuiRenderer,
    scale: f32,
    c: &Container,
    layout: &ContainerLayout,
    mouse: (f32, f32),
) {
    // Icônes des trois entrées vides (`LoomScreen` : sources (176/192/208, 0)).
    for (slot, src_x) in [(0usize, 176.0f32), (1, 192.0), (2, 208.0)] {
        let Some(gs) = layout.slots.iter().find(|gs| gs.slot == SlotRef::Loom(slot)) else {
            continue;
        };
        if c.station_slot_stack(SlotRef::Loom(slot)).is_empty() {
            gui.draw_region(
                layout.texture,
                gs.rect,
                [src_x, 0.0, 16.0, 16.0],
                WHITE,
            );
        }
    }

    // Curseur de défilement (`k = (int)(41 * scrollOffs)`).
    let k = (41.0 * c.loom.scroll_offs) as f32;
    gui.draw_region(
        layout.texture,
        [
            layout.panel[0] + 119.0 * scale,
            layout.panel[1] + (13.0 + k) * scale,
            12.0 * scale,
            15.0 * scale,
        ],
        [
            232.0 + if c.loom.display_patterns() { 0.0 } else { 12.0 },
            0.0,
            12.0,
            15.0,
        ],
        WHITE,
    );

    // Aperçu de la bannière résultat (`BannerRenderer.renderPatterns` à
    // (139,52)) : rendu 2D des textures de motif faute de modèle 3D GUI.
    if !c.loom.result.is_empty() && !c.loom.has_max_patterns() {
        let rect = [
            layout.panel[0] + 139.0 * scale,
            layout.panel[1] + 52.0 * scale,
            16.0 * scale,
            24.0 * scale,
        ];
        let base = crate::render::block_entity::BANNER_BASE_TEXTURE;
        if gui.has_region(base) {
            gui.draw_region(base, rect, [0.0, 0.0, 64.0, 64.0], WHITE);
        }
        for layer in c.loom.result_layers() {
            if let Some(def) = crate::container::loom::pattern_def(layer.pattern) {
                let tint = crate::container::loom::dye_rgb(layer.color);
                gui.draw_region(def.texture, rect, [0.0, 0.0, 64.0, 64.0], tint);
            }
        }
    } else if c.loom.has_max_patterns() {
        // `(slot3.x − 2, slot3.y − 2, 17, 16)`, source (176, 17).
        gui.draw_region(
            layout.texture,
            [
                layout.panel[0] + 141.0 * scale,
                layout.panel[1] + 56.0 * scale,
                17.0 * scale,
                16.0 * scale,
            ],
            [176.0, 17.0, 17.0, 16.0],
            WHITE,
        );
    }

    if !c.loom.display_patterns() {
        return;
    }
    let (mx, my) = mouse;
    'outer: for row in 0..4 {
        for col in 0..4 {
            let Some(pattern) = c.loom.visible_pattern(row, col) else {
                break 'outer;
            };
            let index = (row + c.loom.start_row) * 4 + col;
            let x = layout.panel[0] + (60.0 + col as f32 * 14.0) * scale;
            let y = layout.panel[1] + (13.0 + row as f32 * 14.0) * scale;
            let hovered = mx >= x && my >= y && mx < x + 14.0 * scale && my < y + 14.0 * scale;
            let src_v = if index as i32 == c.loom.selected {
                180.0
            } else if hovered {
                194.0
            } else {
                166.0
            };
            gui.draw_region(
                layout.texture,
                [x, y, 14.0 * scale, 14.0 * scale],
                [0.0, src_v, 14.0, 14.0],
                WHITE,
            );
            if let Some(def) = crate::container::loom::pattern_def(pattern) {
                gui.draw_region(
                    def.texture,
                    [x, y, 14.0 * scale, 14.0 * scale],
                    [0.0, 0.0, 64.0, 64.0],
                    WHITE,
                );
            }
        }
    }
}

/// Écran de la table de cartographie (`CartographyTableScreen.renderBg`) :
/// avertissement de verrou/échelle, cadres d'aperçu et fond de carte.
fn draw_cartography_screen(
    gui: &mut GuiRenderer,
    scale: f32,
    c: &Container,
    layout: &ContainerLayout,
) {
    let extra = crate::container::cartography::additional_name(c.cartography.additional);
    let paper = extra == Some("paper");
    let map = extra == Some("map");
    let glass = extra == Some("glass_pane");
    let data = c.cartography.map_data;
    let input_map = crate::container::cartography::is_filled_map(c.cartography.map);
    let warning = input_map
        && data.is_some_and(|d| {
            (d.locked && (paper || glass))
                || (paper && d.scale >= crate::container::cartography::MAX_SCALE)
        });

    let blit = |gui: &mut GuiRenderer, x: f32, y: f32, src: [f32; 4], w: f32, h: f32| {
        gui.draw_region(
            layout.texture,
            [
                layout.panel[0] + x * scale,
                layout.panel[1] + y * scale,
                w * scale,
                h * scale,
            ],
            src,
            WHITE,
        );
    };
    let map_bg = |gui: &mut GuiRenderer, x: f32, y: f32, size: f32| {
        let key = "minecraft_textures_map_map_background";
        if gui.has_region(key) {
            gui.draw_region(
                key,
                [
                    layout.panel[0] + x * scale,
                    layout.panel[1] + y * scale,
                    size * scale,
                    size * scale,
                ],
                [0.0, 0.0, 64.0, 64.0],
                WHITE,
            );
        }
    };

    if warning {
        blit(gui, 35.0, 31.0, [226.0, 132.0, 28.0, 21.0], 28.0, 21.0);
    }

    if paper && !warning {
        blit(gui, 67.0, 13.0, [176.0, 66.0, 66.0, 66.0], 66.0, 66.0);
        if data.is_some() {
            map_bg(gui, 85.0, 31.0, 30.0);
        }
    } else if map {
        blit(gui, 83.0, 13.0, [176.0, 132.0, 50.0, 66.0], 50.0, 66.0);
        if data.is_some() {
            map_bg(gui, 86.0, 16.0, 28.0);
        }
        blit(gui, 67.0, 29.0, [176.0, 132.0, 50.0, 66.0], 50.0, 66.0);
        if data.is_some() {
            map_bg(gui, 70.0, 32.0, 28.0);
        }
    } else if glass {
        blit(gui, 67.0, 13.0, [176.0, 0.0, 66.0, 66.0], 66.0, 66.0);
        if data.is_some() {
            map_bg(gui, 71.0, 17.0, 42.0);
        }
        blit(gui, 66.0, 12.0, [0.0, 166.0, 66.0, 66.0], 66.0, 66.0);
    } else {
        blit(gui, 67.0, 13.0, [176.0, 0.0, 66.0, 66.0], 66.0, 66.0);
        if data.is_some() {
            map_bg(gui, 71.0, 17.0, 58.0);
        }
    }
}

/// Dessine une fenêtre de conteneur (fond Vanilla + sprites + items + curseur +
/// tooltip). L'écran de saisie du panneau (`Container::sign`, `kind = Hopper`)
/// et le titre du tonneau (`Container::barrel`, `kind = Chest`) sont traités
/// ici.
/// Un « slot » de la mise en page qui n'est pas un vrai slot du menu (bouton
/// de motif, offre de marchand, boutons de balise) : jamais surligné ni dessiné
/// comme une pile.
fn is_widget_slot(slot: SlotRef) -> bool {
    matches!(
        slot,
        SlotRef::LoomPattern(_)
            | SlotRef::BeaconEffect(..)
            | SlotRef::BeaconUpgrade
            | SlotRef::BeaconConfirm
            | SlotRef::BeaconCancel
    )
}

/// `BeaconScreen` : libellés `block.minecraft.beacon.primary`/`secondary`,
/// icônes de paiement (netherite, émeraude, diamant, or, fer), boutons
/// d'effets 22×22 (fond `beacon.png` v=219, icône `mob_effect` 18×18) et
/// boutons Done/Cancel.
fn draw_beacon_screen(
    gui: &mut GuiRenderer,
    scale: f32,
    c: &Container,
    layout: &ContainerLayout,
    mouse: (f32, f32),
) {
    use crate::world::block_entity::beacon::{self, BEACON_EFFECTS};
    let Some(menu) = c.beacon.as_ref() else {
        return;
    };
    let left = layout.panel[0] / scale;
    let top = layout.panel[1] / scale;
    // `BeaconScreen.renderLabels` : « Primary Power » (62,10) et
    // « Secondary Power » (169,10), centrés, couleur 14737632.
    for (key, x) in [
        ("block.minecraft.beacon.primary", 62.0f32),
        ("block.minecraft.beacon.secondary", 169.0f32),
    ] {
        let text = crate::ui::lang_or(key, if x < 100.0 { "Primary Power" } else { "Secondary Power" });
        let w = gui.text_width(&text, scale);
        gui.draw_text_no_shadow(
            &text,
            (left + x) * scale - w / 2.0,
            (top + 10.0) * scale,
            scale,
            [0.878, 0.878, 0.878, 1.0],
        );
    }

    // `renderBg` : icônes d'items posées sur le fond (x, y GUI).
    for (name, x) in [
        ("netherite_ingot", 20.0f32),
        ("emerald", 41.0),
        ("diamond", 63.0),
        ("gold_ingot", 86.0),
        ("iron_ingot", 108.0),
    ] {
        if let Some(id) = crate::minecraft_data::item_id_u16(name) {
            draw_stack(
                gui,
                scale,
                [(left + x) * scale, (top + 109.0) * scale, 16.0 * scale, 16.0 * scale],
                ItemStack::new_item(id, 1),
            );
        }
    }

    // Boutons (fond `beacon.png`), puis icône 18×18.
    for (slot_ref, rect) in beacon_button_rects() {
        let gs = layout.slots.iter().find(|gs| gs.slot == slot_ref);
        let Some(gs) = gs else { continue };
        let x = left + rect[0];
        let y = top + rect[1];
        let hovered = crate::ui::hit(gs.rect, mouse.0, mouse.1);
        let (active, selected, visible) = match slot_ref {
            SlotRef::BeaconEffect(row, col) => {
                let effect = BEACON_EFFECTS[row][col];
                let selected = if row < 3 {
                    menu.primary == Some(effect)
                } else {
                    menu.secondary == Some(effect)
                };
                (menu.effect_active(row), selected, true)
            }
            SlotRef::BeaconUpgrade => (
                menu.effect_active(3),
                menu.primary.is_some() && menu.primary == menu.secondary,
                menu.upgrade_visible(),
            ),
            SlotRef::BeaconConfirm => (menu.can_confirm(), false, true),
            SlotRef::BeaconCancel => (true, false, true),
            _ => continue,
        };
        if !visible {
            continue;
        }
        let src_x = if !active {
            44.0
        } else if selected {
            22.0
        } else if hovered {
            66.0
        } else {
            0.0
        };
        gui.draw_region(
            layout.texture,
            [x * scale, y * scale, 22.0 * scale, 22.0 * scale],
            [src_x, 219.0, 22.0, 22.0],
            WHITE,
        );
        let icon = match slot_ref {
            SlotRef::BeaconEffect(row, col) => {
                beacon::effect_key(BEACON_EFFECTS[row][col]).map(hud::effect_icon_texture)
            }
            SlotRef::BeaconUpgrade => menu
                .primary
                .and_then(beacon::effect_key)
                .map(hud::effect_icon_texture),
            SlotRef::BeaconConfirm => None,
            SlotRef::BeaconCancel => None,
            _ => None,
        };
        let (icon_x, icon_y) = match slot_ref {
            SlotRef::BeaconConfirm => (90.0, 220.0),
            SlotRef::BeaconCancel => (112.0, 220.0),
            _ => (0.0, 0.0),
        };
        let dst = [
            (x + 2.0) * scale,
            (y + 2.0) * scale,
            18.0 * scale,
            18.0 * scale,
        ];
        if let Some(icon) = icon {
            if gui.has_region(&icon) {
                gui.draw_region(&icon, dst, [0.0, 0.0, 18.0, 18.0], WHITE);
            }
        } else if matches!(slot_ref, SlotRef::BeaconConfirm | SlotRef::BeaconCancel) {
            gui.draw_region(layout.texture, dst, [icon_x, icon_y, 18.0, 18.0], WHITE);
        }
    }
}

pub fn draw_container(
    gui: &mut GuiRenderer,
    scale: f32,
    c: &Container,
    inv: &Inventory,
    mouse: (f32, f32),
) {
    reset_player_preview_split();
    // Éditeur de livre (`BookEditScreen`, état dans `ui/screens/book.rs`) :
    // dessin dédié (fond livre, texte, curseur, boutons).
    if crate::ui::screens::book::editor_open() {
        crate::ui::screens::book::draw(gui, scale, mouse);
        return;
    }
    // Bureau de lecture : écran `LecternScreen`/`BookViewScreen` dédié (état
    // dans `ui/screens/lectern.rs`, livre/page dans le registre des block
    // entities).
    if crate::ui::screens::lectern::is_open() {
        crate::ui::screens::lectern::draw(gui, scale, mouse);
        return;
    }
    // Écran du bloc de structure (état dans `ui/screens/structure.rs`, pas
    // dans `Container` pour ne pas toucher `container/**`) : dessin dédié.
    if crate::ui::screens::structure::editor_open() {
        crate::ui::screens::structure::draw(gui, scale, mouse);
        return;
    }
    // Écrans d'édition des blocs de commande et jigsaw (états dédiés dans
    // `ui/screens/{command_block,jigsaw}.rs`).
    if crate::ui::screens::command_block::editor_open() {
        crate::ui::screens::command_block::draw(gui, scale, mouse);
        return;
    }
    if crate::ui::screens::jigsaw::editor_open() {
        crate::ui::screens::jigsaw::draw(gui, scale, mouse);
        return;
    }
    // Éditeur de panneau : dessin dédié (pas de fond de conteneur Vanilla).
    if c.sign_editor() {
        draw_sign_editor(gui, scale, c, mouse);
        return;
    }
    let (sw, sh) = gui.screen;
    let layout = container_layout_with_horse_columns(
        c.kind,
        c.chest_double(),
        c.horse.as_ref().is_some_and(|h| h.has_chest),
        c.horse
            .as_ref()
            .map(|h| h.columns)
            .unwrap_or(crate::world::vehicle::HORSE_CHEST_COLUMNS),
        sw,
        sh,
        scale,
    );
    for part in &layout.background {
        let dst = [
            layout.panel[0] + part.offset[0] * scale,
            layout.panel[1] + part.offset[1] * scale,
            part.size[0] * scale,
            part.size[1] * scale,
        ];
        gui.draw_region(layout.texture, dst, part.src, WHITE);
    }
    // `HorseInventoryScreen.renderBg` : silhouettes de selle (si saddleable)
    // et d'armure (si `canWearArmor`), au-dessus du fond et sous les piles.
    if c.kind == ContainerKind::Horse {
        for part in horse_slot_icons(c) {
            let dst = [
                layout.panel[0] + part.offset[0] * scale,
                layout.panel[1] + part.offset[1] * scale,
                part.size[0] * scale,
                part.size[1] * scale,
            ];
            gui.draw_region(layout.texture, dst, part.src, WHITE);
        }
    }

    // Frontière de l'aperçu joueur (`InventoryScreen.renderBg` → `renderLabels`) :
    // le fond du panneau est **sous** le modèle ; titres, libellés, slots,
    // icônes et tooltips dessinés ensuite passent **au-dessus**. Le renderer
    // coupe le buffer GUI ici et insère l'aperçu 3D entre les deux couches.
    if c.kind == ContainerKind::PlayerInventory && c.creative.is_none() {
        record_player_preview_split(gui.vertices.len());
    }

    // Tonneau, montures et cheval ont leur propre titre (cf. `container_title`).
    if c.kind == ContainerKind::Beacon {
        // `BeaconScreen.renderLabels` remplace le titre par les deux libellés
        // d'effets (dessinés par `draw_beacon_screen`).
    } else if c.kind == ContainerKind::Villager {
        draw_merchant_labels(gui, scale, c, &layout);
    } else {
        let title = container_title(c, &layout);
        let title_xy = title_pos(&layout, c.kind, gui.text_width(&title, scale));
        gui.draw_text_no_shadow(&title, title_xy[0], title_xy[1], scale, LABEL_COLOR);
    }
    // `InventoryScreen.renderLabels` ne dessine que le titre (pas
    // `playerInventoryTitle`) ; les autres menus gardent le libellé. La balise
    // n'affiche ni titre ni libellé (labels d'effets à la place).
    if !(c.kind == ContainerKind::PlayerInventory && c.creative.is_none())
        && c.kind != ContainerKind::Beacon
    {
        gui.draw_text_no_shadow(
            &layout.inventory_label,
            layout.inventory_label_pos[0],
            layout.inventory_label_pos[1],
            scale,
            LABEL_COLOR,
        );
    }

    // Fourneau : flamme (si allumé) puis flèche de cuisson.
    if let Some(sprites) = &layout.furnace_sprites {
        if c.furnace.lit_time > 0 {
            let (dst, src) = flame_rects(sprites.flame, c.furnace.lit_progress(), scale);
            gui.draw_region(layout.texture, dst, src, WHITE);
        }
        let (dst, src) = arrow_rects(sprites.arrow, c.furnace.burn_progress(), scale);
        gui.draw_region(layout.texture, dst, src, WHITE);
    }

    // Villageois : liste des offres, barre d'XP et curseur de défilement.
    if c.kind == ContainerKind::Villager {
        draw_merchant_list(gui, scale, c, &layout, mouse);
    }

    // Balise : boutons d'effets, icônes de paiement, libellés et boutons
    // Done/Cancel (`BeaconScreen`).
    if c.kind == ContainerKind::Beacon {
        draw_beacon_screen(gui, scale, c, &layout, mouse);
    }

    // Éléments propres aux trois écrans portés dans ce lot.
    match c.kind {
        ContainerKind::Grindstone => draw_grindstone_overlay(gui, scale, c, &layout),
        ContainerKind::Loom => draw_loom_screen(gui, scale, c, &layout, mouse),
        ContainerKind::CartographyTable => draw_cartography_screen(gui, scale, c, &layout),
        _ => {}
    }

    // Station : offres d'enchantement (texte Vanilla), sélection du tailleur et
    // coût de l'enclume (`container.repair.cost`). Aucun nouveau style.
    if c.kind == ContainerKind::Enchanting {
        draw_enchanting_offers(gui, scale, c, &layout, mouse);
    } else if c.kind == ContainerKind::Stonecutter {
        let selected = c.stonecutter.selected;
        if let Some(gs) = layout
            .slots
            .iter()
            .find(|gs| gs.slot == SlotRef::StonecutterRecipe(selected))
        {
            gui.draw_rect(gs.rect, [1.0, 1.0, 1.0, 0.30]);
        }
    } else if c.kind == ContainerKind::Anvil {
        if let Some(result) = c.anvil.result() {
            let template = crate::ui::lang_or("container.repair.cost", "Enchantment Cost: %1$s");
            let text = template
                .replace("%1$s", &result.xp_cost.to_string())
                .replace("%s", &result.xp_cost.to_string());
            let w = gui.text_width(&text, scale);
            let x = layout.panel[0] + layout.panel[2] - w - 8.0 * scale;
            let y = layout.panel[1] + 6.0 * scale;
            let color = if result.xp_cost > crate::container::anvil::MAX_SURVIVAL_COST
                && !c.anvil.creative
            {
                [1.0, 0.35, 0.35, 1.0]
            } else {
                LABEL_COLOR
            };
            gui.draw_text(&text, x, y, scale, color);
        }
    }

    // Icônes des slots d'armure vides (`Slot.getNoItemIcon` → textures
    // `item/empty_armor_slot_*` / `empty_armor_slot_shield`), dessinées sous
    // les piles comme dans `AbstractContainerScreen.renderBg`.
    if c.kind == ContainerKind::PlayerInventory && !c.sign_editor() {
        let empty_slots = [
            (
                SlotRef::Player(39),
                "minecraft_textures_item_empty_armor_slot_helmet",
            ),
            (
                SlotRef::Player(38),
                "minecraft_textures_item_empty_armor_slot_chestplate",
            ),
            (
                SlotRef::Player(37),
                "minecraft_textures_item_empty_armor_slot_leggings",
            ),
            (
                SlotRef::Player(36),
                "minecraft_textures_item_empty_armor_slot_boots",
            ),
            (
                SlotRef::Player(40),
                "minecraft_textures_item_empty_armor_slot_shield",
            ),
        ];
        for (slot, tex) in empty_slots {
            if !c.slot_stack(slot, inv).is_empty() || !gui.has_region(tex) {
                continue;
            }
            if let Some(gs) = layout.slots.iter().find(|gs| gs.slot == slot) {
                gui.draw_region(tex, gs.rect, [0.0, 0.0, 16.0, 16.0], WHITE);
            }
        }
    }

    // Surlignage du slot survolé (`renderSlotHighlight` : 16×16, 0x80FFFFFF,
    // sous l'item, seulement si le slot a un item et que rien n'est porté).
    // `AbstractContainerScreen.renderSlotHighlight` : tout slot actif survolé,
    // même vide et même avec une pile portée.
    if let Some(gs) = layout.slots.iter().find(|gs| {
        !is_widget_slot(gs.slot)
            && !matches!(gs.slot, SlotRef::VillagerOffer(_))
            && slot_active(c, gs.slot)
            && crate::ui::hit(slot_hit_rect(gs.rect), mouse.0, mouse.1)
    }) {
        gui.draw_rect(gs.rect, SLOT_HIGHLIGHT);
    }

    for gs in &layout.slots {
        if is_widget_slot(gs.slot)
            || matches!(gs.slot, SlotRef::VillagerOffer(_))
            || !slot_active(c, gs.slot)
        {
            continue;
        }
        draw_stack_meta(
            gui,
            scale,
            gs.rect,
            c.slot_stack(gs.slot, inv),
            c.slot_meta(gs.slot, inv).as_ref(),
        );
    }

    // Recette fantôme (sous le curseur, comme `renderGhostRecipe`).
    draw_ghost_recipe(gui, &layout, c);

    // Item tenu par le curseur de la souris.
    if !c.cursor.is_empty() {
        let s = 16.0 * scale;
        let rect = [mouse.0 - s / 2.0, mouse.1 - s / 2.0, s, s];
        draw_stack_meta(gui, scale, rect, c.cursor, c.cursor_meta.as_ref());
    }

    // Bouton « livre » puis panneau ouvert (le panneau passe au-dessus du
    // bouton quand l'écran est étroit, comme `AbstractRecipeBookScreen.render`).
    let book_ui = container_book_ui(c.kind, layout.panel[0], sw, sh, scale);
    let mut book_tooltip: Option<Vec<tooltip::TooltipLine>> = None;
    let mut book_covers_mouse = false;
    if let Some(ui) = &book_ui {
        let hovered = crate::ui::hit(ui.button, mouse.0, mouse.1);
        let v = if hovered {
            recipe_book::BOOK_BUTTON_HOVER_V
        } else {
            0.0
        };
        gui.draw_region(
            recipe_book::RECIPE_BUTTON_TEXTURE,
            ui.button,
            [
                0.0,
                v,
                recipe_book::BOOK_BUTTON_SIZE,
                recipe_book::BOOK_BUTTON_HEIGHT,
            ],
            WHITE,
        );
        if ui.open {
            if let Some(view) = recipe_book::view(c.kind, inv, &c.grid, c.dim()) {
                book_tooltip = draw_recipe_book(gui, scale, &view, &ui.geometry, mouse);
            }
            book_covers_mouse = crate::ui::hit(ui.geometry.panel, mouse.0, mouse.1)
                || ui
                    .geometry
                    .tabs
                    .iter()
                    .any(|r| crate::ui::hit(*r, mouse.0, mouse.1))
                || hovered;
        }
    }

    // Tooltip du livre, puis du fantôme, puis du slot survolé (au-dessus de
    // tout, comme `renderTooltip`).
    if let Some(lines) = book_tooltip {
        tooltip::draw(gui, scale, mouse, &lines);
        return;
    }
    if book_covers_mouse {
        return;
    }
    // Tooltip du slot survolé : `AbstractContainerScreen.renderTooltip` ne
    // l'affiche que si le curseur est vide (`menu.getCarried().isEmpty()`).
    if !c.cursor.is_empty() {
        return;
    }
    if c.kind == ContainerKind::Villager {
        if let Some(lines) = merchant_tooltip(c, &layout, mouse) {
            tooltip::draw(gui, scale, mouse, &lines);
            return;
        }
    }
    if let Some(gs) = layout.slots.iter().find(|gs| {
        !is_widget_slot(gs.slot)
            && !matches!(gs.slot, SlotRef::VillagerOffer(_))
            && crate::ui::hit(slot_hit_rect(gs.rect), mouse.0, mouse.1)
    }) {
        let stack = c.slot_stack(gs.slot, inv);
        if !stack.is_empty() {
            let mut meta = c.slot_meta(gs.slot, inv);
            if meta.is_none() && gs.slot == SlotRef::VillagerResult {
                meta = c
                    .merchant
                    .as_ref()
                    .and_then(|m| m.selected_offer())
                    .and_then(merchant_offer_meta);
            }
            let lines = tooltip_lines_meta(stack, meta.as_ref());
            crate::ui::tooltip::draw(gui, scale, mouse, &lines);
        } else if let Some(ghost) = c.ghost.stack_at(gs.slot) {
            crate::ui::tooltip::draw(gui, scale, mouse, &tooltip::item_lines(ghost, None));
        }
    }
}

/// Dessine une pile dans un rectangle (icône + compteur + durabilité).
pub fn draw_stack(gui: &mut GuiRenderer, scale: f32, rect: [f32; 4], stack: ItemStack) {
    draw_stack_meta(gui, scale, rect, stack, None);
}

/// Variante de [`draw_stack`] avec les métadonnées NBT de la pile (icônes
/// dynamiques : horloge, boussole magnétisée, arbalète chargée).
pub fn draw_stack_meta(
    gui: &mut GuiRenderer,
    scale: f32,
    rect: [f32; 4],
    stack: ItemStack,
    meta: Option<&crate::minecraft_data::ItemMeta>,
) {
    if stack.is_empty() {
        return;
    }
    let (tex, tint) = resolved_stack_icon_meta(gui, stack, meta);
    if let Some(tex) = tex {
        gui.draw_region(&tex, rect, [0.0, 0.0, 16.0, 16.0], tint);
    }
    if stack.count > 1 {
        draw_stack_count(gui, scale, rect, stack.count);
    }
    // Barre de durabilité (`Gui.renderItemDecorations` : fond 13×2 à (2,13),
    // remplissage `getBarWidth` × 1 px coloré `getBarColor`).
    if stack.is_damaged() {
        crate::ui::hud::draw_durability_bar(gui, scale, rect, stack);
    }
}

/// (texture d'atlas, teinte) de l'icône d'une pile — première candidate de la
/// résolution d'atlas d'items (`render::item_atlas`).
///
/// Bloc : icône du registre de rendu (`block_icon`). Item pur (lingot, charbon,
/// nourriture…) : texture d'item Vanilla `textures/item/<nom>.png` ; à défaut
/// (données absentes) repli sur le bloc visuel documenté
/// (`app::gameplay::item_render_block`). Le **rendu** passe par
/// [`resolved_stack_icon`], qui vérifie la présence réelle dans l'atlas.
pub fn stack_icon(stack: ItemStack) -> (Option<String>, [f32; 4]) {
    match crate::render::item_atlas::stack_icon_candidates(stack).first() {
        Some((name, tint)) => (Some(name.clone()), *tint),
        None => (None, WHITE),
    }
}

/// Icône d'une pile **résolue dans l'atlas GUI** : la première candidate
/// réellement chargée (texture d'item, icône de bloc, puis repli neutre).
pub fn resolved_stack_icon(gui: &GuiRenderer, stack: ItemStack) -> (Option<String>, [f32; 4]) {
    resolved_stack_icon_meta(gui, stack, None)
}

/// Variante de [`resolved_stack_icon`] avec les métadonnées NBT de la pile
/// (propriétés `ItemProperties` : boussole magnétisée, arbalète chargée…).
pub fn resolved_stack_icon_meta(
    gui: &GuiRenderer,
    stack: ItemStack,
    meta: Option<&crate::minecraft_data::ItemMeta>,
) -> (Option<String>, [f32; 4]) {
    // Rendu GUI : les items multi-couches (`item/generated` layer0..4) passent
    // par la clé synthétique `item_layers:<id>` pour que chaque couche garde sa
    // teinte `ItemColors` (œufs de spawn, cuir, potions).
    let candidates = crate::render::item_atlas::stack_icon_candidates_layered_meta(
        stack,
        meta,
        &crate::render::item_tint::ItemTintContext::new(),
    );
    match crate::render::item_atlas::first_present(&candidates, |n| gui.has_region(n)) {
        Some((name, tint)) => (Some(name), tint),
        None => (None, WHITE),
    }
}

/// Nom affiché d'une pile : traduction de l'item pur (`item.minecraft.<nom>`,
/// registre complet) ou `display_name` du bloc.
pub fn stack_display_name(stack: ItemStack) -> String {
    if stack.item {
        if crate::minecraft_data::item_info(stack.id).is_some() {
            return crate::minecraft_data::item_display_name(stack.id);
        }
        // Registre d'items absent : repli sur la clé `item.minecraft.*` brute.
        if let Some(name) = crate::minecraft_data::item_name_by_id(stack.id as u32) {
            let key = format!("item.minecraft.{name}");
            let translated = crate::minecraft_data::lang(&key);
            if !translated.is_empty() {
                return translated.to_string();
            }
            return pretty_name(name);
        }
        return "Unknown".to_string();
    }
    crate::minecraft_data::display_name(stack.id).to_string()
}

/// Variante [`stack_display_name`] avec les métadonnées NBT : une boussole
/// magnétisée affiche `item.minecraft.lodestone_compass` (« Lodestone
/// Compass »), comme `CompassItem.getDescriptionId`.
pub fn stack_display_name_meta(
    stack: ItemStack,
    meta: Option<&crate::minecraft_data::ItemMeta>,
) -> String {
    if stack.item
        && crate::minecraft_data::item_name_by_id(stack.id as u32) == Some("compass")
        && meta.is_some_and(|m| m.is_lodestone_compass())
    {
        let translated = crate::minecraft_data::lang("item.minecraft.lodestone_compass");
        if !translated.is_empty() {
            return translated.to_string();
        }
        return "Lodestone Compass".to_string();
    }
    stack_display_name(stack)
}

/// « iron_ingot » → « Iron Ingot » (repli sans `language.json`).
fn pretty_name(name: &str) -> String {
    name.split('_')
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

/// Lignes du tooltip d'un slot : nom de l'item (`ItemStack.getTooltipLines` ne
/// répète pas la quantité — le compteur est déjà dessiné sur l'icône).
///
/// Version **texte simple** utilisée par les tooltips génériques du livre de
/// recettes (une seule ligne blanche) ; pour un vrai tooltip d'item coloré,
/// voir [`tooltip_lines_meta`].
pub fn tooltip_lines(stack: ItemStack) -> Vec<String> {
    if stack.is_empty() {
        Vec::new()
    } else {
        vec![stack_display_name(stack)]
    }
}

/// Lignes du tooltip d'item avec les métadonnées NBT : nom coloré par la
/// rareté, enchantements, incassable et durabilité (`ItemStack.getTooltipLines`,
/// cf. [`crate::ui::tooltip::item_lines`]).
pub fn tooltip_lines_meta(
    stack: ItemStack,
    meta: Option<&crate::minecraft_data::ItemMeta>,
) -> Vec<crate::ui::tooltip::TooltipLine> {
    crate::ui::tooltip::item_lines(stack, meta)
}

/// Tooltip générique blanc (fond + bordure 1.20.1, position `+12/−12` bornée).
pub fn draw_tooltip(gui: &mut GuiRenderer, scale: f32, mouse: (f32, f32), lines: &[String]) {
    crate::ui::tooltip::draw_plain(gui, scale, mouse, lines);
}

/// Dessine la quantité d'un stack en bas à droite de son icône
/// (`Gui.renderItemDecorations` : compteur avec ombre portée, `draw_text` la
/// dessine systématiquement).
pub fn draw_stack_count(gui: &mut GuiRenderer, scale: f32, rect: [f32; 4], count: u8) {
    let text = format!("{}", count);
    let tw = gui.text_width(&text, scale);
    // `GuiGraphics.renderItemDecorations` : `x+19−2−width`, `y+6+3`.
    gui.draw_text(
        &text,
        rect[0] + 17.0 * scale - tw,
        rect[1] + 9.0 * scale,
        scale,
        WHITE,
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::chunk::BLOCK_STONE;

    /// Fenêtre 320×240, échelle 1 : panneau à (72, 37), titre à `left+titleLabelX`
    /// et libellé « Inventory » à (left+8, top+72) — valeurs Vanilla.
    #[test]
    fn layout_titles_and_labels_320x240() {
        let inv = container_layout(ContainerKind::PlayerInventory, 320.0, 240.0, 1.0);
        assert_eq!(inv.panel, [72.0, 37.0, 176.0, 166.0]);
        assert_eq!(inv.title, "Crafting");
        assert_eq!(inv.title_pos, [72.0 + 97.0, 37.0 + 6.0]);
        assert_eq!(inv.inventory_label, "Inventory");
        assert_eq!(inv.inventory_label_pos, [72.0 + 8.0, 37.0 + 72.0]);
        assert_eq!(inv.texture, "minecraft_textures_gui_container_inventory");

        let craft = container_layout(ContainerKind::Crafting, 320.0, 240.0, 1.0);
        assert_eq!(craft.title_pos, [72.0 + 29.0, 43.0]);
        assert_eq!(craft.inventory_label_pos, [80.0, 109.0]);

        for (kind, title, texture) in [
            (
                ContainerKind::Furnace,
                "Furnace",
                "minecraft_textures_gui_container_furnace",
            ),
            (
                ContainerKind::Smoker,
                "Smoker",
                "minecraft_textures_gui_container_smoker",
            ),
            (
                ContainerKind::BlastFurnace,
                "Blast Furnace",
                "minecraft_textures_gui_container_blast_furnace",
            ),
        ] {
            let l = container_layout(kind, 320.0, 240.0, 1.0);
            assert_eq!(l.title, title);
            assert_eq!(l.title_pos, [72.0 + 64.0, 43.0]);
            assert_eq!(l.inventory_label_pos, [80.0, 109.0]);
            assert_eq!(l.texture, texture);
            assert!(
                std::path::Path::new(&format!(
                    "assets/minecraft/textures/gui/container/{}.png",
                    match kind {
                        ContainerKind::Furnace => "furnace",
                        ContainerKind::Smoker => "smoker",
                        _ => "blast_furnace",
                    }
                ))
                .is_file(),
                "texture GUI absente pour {kind:?}"
            );
        }
        assert_eq!(LABEL_COLOR, [0.25098, 0.25098, 0.25098, 1.0], "0x404040");
    }

    /// Layout fourneau : slots entrée/carburant/résultat + inventaire joueur,
    /// flamme (56,36) 14×14 et flèche (79,34) 24×16.
    #[test]
    fn furnace_layout_slots_and_sprites() {
        // Les trois variantes de fourneau partagent grille, slots et sprites
        // de flamme/flèche (mêmes coordonnées dans `smoker.png` et
        // `blast_furnace.png`, `AbstractFurnaceScreen.renderBg`).
        for kind in [
            ContainerKind::Furnace,
            ContainerKind::Smoker,
            ContainerKind::BlastFurnace,
        ] {
            let l = container_layout(kind, 320.0, 240.0, 1.0);
            let find =
                |slot: SlotRef| l.slots.iter().find(|gs| gs.slot == slot).map(|gs| gs.rect);
            assert_eq!(
                find(SlotRef::Furnace(0)),
                Some([72.0 + 56.0, 37.0 + 17.0, 16.0, 16.0])
            );
            assert_eq!(
                find(SlotRef::Furnace(1)),
                Some([72.0 + 56.0, 37.0 + 53.0, 16.0, 16.0])
            );
            assert_eq!(
                find(SlotRef::Furnace(2)),
                Some([72.0 + 116.0, 37.0 + 35.0, 16.0, 16.0])
            );
            assert_eq!(
                find(SlotRef::Player(9)),
                Some([72.0 + 8.0, 37.0 + 84.0, 16.0, 16.0])
            );
            assert_eq!(
                find(SlotRef::Player(0)),
                Some([72.0 + 8.0, 37.0 + 142.0, 16.0, 16.0])
            );
            assert_eq!(l.slots.len(), 3 + 27 + 9);

            let sprites = l.furnace_sprites.expect("sprites fourneau");
            assert_eq!(sprites.flame, [72.0 + 56.0, 37.0 + 36.0, 14.0, 14.0]);
            assert_eq!(sprites.arrow, [72.0 + 79.0, 37.0 + 34.0, 24.0, 16.0]);
        }
        // Pas de sprite sur les autres fenêtres.
        assert!(container_layout(ContainerKind::Crafting, 320.0, 240.0, 1.0)
            .furnace_sprites
            .is_none());
    }

    /// Layout coffre **simple** (`ChestMenu` 3 rangées + `ContainerScreen`) :
    /// panneau 176×168, slots (8+k*18, 18+j*18), inventaire joueur à 85,
    /// hotbar à 143, libellé à (8, 74), fond en deux blits.
    #[test]
    fn chest_single_layout_matches_vanilla() {
        let l = container_layout(ContainerKind::Chest, 320.0, 240.0, 1.0);
        assert_eq!(l.panel, [72.0, 36.0, 176.0, 168.0]);
        assert_eq!(l.title, "Chest");
        assert_eq!(l.title_pos, [80.0, 42.0]);
        assert_eq!(l.inventory_label_pos, [80.0, 36.0 + 74.0]);
        assert_eq!(l.texture, "minecraft_textures_gui_container_generic_54");
        assert_eq!(l.slots.len(), 27 + 36);
        let find = |slot: SlotRef| l.slots.iter().find(|gs| gs.slot == slot).map(|gs| gs.rect);
        assert_eq!(find(SlotRef::Chest(0)), Some([80.0, 54.0, 16.0, 16.0]));
        assert_eq!(
            find(SlotRef::Chest(8)),
            Some([72.0 + 8.0 + 8.0 * 18.0, 54.0, 16.0, 16.0])
        );
        assert_eq!(
            find(SlotRef::Chest(26)),
            Some([
                72.0 + 8.0 + 8.0 * 18.0,
                36.0 + 18.0 + 2.0 * 18.0,
                16.0,
                16.0
            ])
        );
        assert_eq!(
            find(SlotRef::Player(9)),
            Some([80.0, 36.0 + 85.0, 16.0, 16.0])
        );
        assert_eq!(
            find(SlotRef::Player(0)),
            Some([80.0, 36.0 + 143.0, 16.0, 16.0])
        );
        assert_eq!(
            find(SlotRef::Player(40)),
            None,
            "pas d'off-hand dans un coffre"
        );
        // `renderBg` : rangées (rows*18+17) puis partie inventaire (96 px, v=126).
        assert_eq!(l.background.len(), 2);
        assert_eq!(l.background[0].size, [176.0, 71.0]);
        assert_eq!(l.background[0].src, [0.0, 0.0, 176.0, 71.0]);
        assert_eq!(l.background[1].offset, [0.0, 71.0]);
        assert_eq!(l.background[1].size, [176.0, 96.0]);
        assert_eq!(l.background[1].src, [0.0, 126.0, 176.0, 96.0]);
    }

    /// Layout **double coffre** (`ChestMenu` 6 rangées) : panneau 176×222,
    /// 54 slots, inventaire joueur à 139, hotbar à 197, libellé à (8, 128).
    #[test]
    fn chest_double_layout_matches_vanilla() {
        let l = container_layout_ex(ContainerKind::Chest, true, 320.0, 240.0, 1.0);
        assert_eq!(l.panel, [72.0, 9.0, 176.0, 222.0]);
        assert_eq!(l.title, "Large Chest");
        assert_eq!(l.title_pos, [80.0, 15.0]);
        assert_eq!(l.inventory_label_pos, [80.0, 9.0 + 128.0]);
        assert_eq!(l.slots.len(), 54 + 36);
        let find = |slot: SlotRef| l.slots.iter().find(|gs| gs.slot == slot).map(|gs| gs.rect);
        assert_eq!(
            find(SlotRef::Chest(53)),
            Some([72.0 + 8.0 + 8.0 * 18.0, 9.0 + 18.0 + 5.0 * 18.0, 16.0, 16.0])
        );
        assert_eq!(
            find(SlotRef::Player(9)),
            Some([80.0, 9.0 + 139.0, 16.0, 16.0])
        );
        assert_eq!(
            find(SlotRef::Player(0)),
            Some([80.0, 9.0 + 197.0, 16.0, 16.0])
        );
        assert_eq!(l.background[0].size, [176.0, 125.0]);
        assert_eq!(l.background[1].offset, [0.0, 125.0]);
    }

    /// Layout hopper (`HopperMenu` + `HopperScreen`) : panneau 176×133, 5 slots
    /// à (44+x*18, 20), inventaire joueur à 51, hotbar à 109, libellé à (8, 39).
    #[test]
    fn hopper_layout_matches_vanilla() {
        let l = container_layout(ContainerKind::Hopper, 320.0, 240.0, 1.0);
        assert_eq!(l.panel, [72.0, 53.5, 176.0, 133.0]);
        assert_eq!(l.title, "Item Hopper");
        assert_eq!(l.title_pos, [80.0, 59.5]);
        assert_eq!(l.inventory_label_pos, [80.0, 53.5 + 39.0]);
        assert_eq!(l.texture, "minecraft_textures_gui_container_hopper");
        assert_eq!(l.slots.len(), 5 + 36);
        let find = |slot: SlotRef| l.slots.iter().find(|gs| gs.slot == slot).map(|gs| gs.rect);
        assert_eq!(
            find(SlotRef::Hopper(0)),
            Some([72.0 + 44.0, 53.5 + 20.0, 16.0, 16.0])
        );
        assert_eq!(
            find(SlotRef::Hopper(4)),
            Some([72.0 + 44.0 + 4.0 * 18.0, 73.5, 16.0, 16.0])
        );
        assert_eq!(
            find(SlotRef::Player(9)),
            Some([80.0, 53.5 + 51.0, 16.0, 16.0])
        );
        assert_eq!(
            find(SlotRef::Player(0)),
            Some([80.0, 53.5 + 109.0, 16.0, 16.0])
        );
        assert_eq!(l.background.len(), 1);
        assert_eq!(l.background[0].src, [0.0, 0.0, 176.0, 133.0]);
    }

    /// `HorseInventoryScreen` : panneau 176×166, selle (8,18), armure (8,36),
    /// coffre 3×5 à (80+col*18, 18+row*18) si `hasChest`, inventaire joueur
    /// à 84 puis hotbar à 142 (`HorseInventoryMenu`).
    #[test]
    fn horse_layout_matches_vanilla() {
        let l = container_layout_with_horse(
            ContainerKind::Horse,
            false,
            true,
            320.0,
            240.0,
            1.0,
        );
        assert_eq!(l.panel, [72.0, 37.0, 176.0, 166.0]);
        assert_eq!(l.texture, "minecraft_textures_gui_container_horse");
        assert_eq!(l.background.len(), 2);
        assert_eq!(l.background[0].src, [0.0, 0.0, 176.0, 166.0]);
        assert_eq!(l.background[1].offset, [79.0, 17.0]);
        assert_eq!(l.background[1].size, [90.0, 54.0]);
        assert_eq!(l.background[1].src, [0.0, 166.0, 90.0, 54.0]);
        assert_eq!(l.slots.len(), 2 + 15 + 36);
        let find = |slot: SlotRef| l.slots.iter().find(|gs| gs.slot == slot).map(|gs| gs.rect);
        assert_eq!(find(SlotRef::HorseSaddle), Some([80.0, 55.0, 16.0, 16.0]));
        assert_eq!(find(SlotRef::HorseArmor), Some([80.0, 73.0, 16.0, 16.0]));
        assert_eq!(
            find(SlotRef::HorseStorage(0)),
            Some([72.0 + 80.0, 55.0, 16.0, 16.0])
        );
        assert_eq!(
            find(SlotRef::HorseStorage(14)),
            Some([72.0 + 80.0 + 4.0 * 18.0, 37.0 + 18.0 + 2.0 * 18.0, 16.0, 16.0])
        );
        assert_eq!(
            find(SlotRef::Player(9)),
            Some([80.0, 37.0 + 84.0, 16.0, 16.0])
        );
        assert_eq!(
            find(SlotRef::Player(0)),
            Some([80.0, 37.0 + 142.0, 16.0, 16.0])
        );
    }

    /// Sans `hasChest`, `HorseInventoryMenu` ne crée pas les 15 slots de
    /// stockage ; l'extension 3×5 n'est pas dessinée et le reste ne bouge pas.
    #[test]
    fn horse_layout_without_chest_hides_storage() {
        let l = container_layout_with_horse(
            ContainerKind::Horse,
            false,
            false,
            320.0,
            240.0,
            1.0,
        );
        assert_eq!(l.background.len(), 1);
        assert_eq!(l.background[0].src, [0.0, 0.0, 176.0, 166.0]);
        assert!(
            l.slots
                .iter()
                .all(|gs| !matches!(gs.slot, SlotRef::HorseStorage(_))),
            "aucun slot de coffre sans hasChest"
        );
        assert_eq!(l.slots.len(), 2 + 36);
        let find = |slot: SlotRef| l.slots.iter().find(|gs| gs.slot == slot).map(|gs| gs.rect);
        assert_eq!(find(SlotRef::HorseSaddle), Some([80.0, 55.0, 16.0, 16.0]));
        assert_eq!(find(SlotRef::Player(9)), Some([80.0, 121.0, 16.0, 16.0]));
    }

    /// Silhouettes de selle/armure : présentes seulement si le cheval est
    /// sellable / porte une armure (`HorseInventoryScreen.renderBg`).
    #[test]
    fn horse_slot_icons_follow_flags() {
        let mut horse = crate::container::HorseState::default();
        let c = Container::new_horse(horse.clone());
        let icons = horse_slot_icons(&c);
        assert_eq!(icons.len(), 2, "selle + armure par défaut");
        assert_eq!(icons[0].offset, [7.0, 17.0]);
        assert_eq!(icons[0].src, [18.0, 220.0, 18.0, 18.0]);
        assert_eq!(icons[1].offset, [7.0, 35.0]);
        assert_eq!(icons[1].src, [0.0, 220.0, 18.0, 18.0]);

        horse.saddleable = false;
        horse.can_wear_armor = false;
        let c = Container::new_horse(horse);
        assert!(horse_slot_icons(&c).is_empty());
    }

    /// Titres : `container.chest` pour un coffre de bloc, nom d'entité pour un
    /// bateau-coffre / wagonnet (`Player.openMenu(ContainerEntity)`), nom du
    /// cheval pour `HorseInventoryScreen`.
    #[test]
    fn container_titles_match_vanilla_sources() {
        let layout = container_layout(ContainerKind::Chest, 320.0, 240.0, 1.0);
        let mut c = Container::new(ContainerKind::Chest);
        assert_eq!(container_title(&c, &layout), "Chest");

        c.boat_entity = Some(3);
        assert_eq!(container_title(&c, &layout), "Boat with Chest");

        c.boat_entity = None;
        c.minecart_entity = Some(2);
        assert_eq!(container_title(&c, &layout), "Minecart with Chest");

        let hopper = container_layout(ContainerKind::Hopper, 320.0, 240.0, 1.0);
        let mut c = Container::new(ContainerKind::Hopper);
        c.minecart_entity = Some(1);
        assert_eq!(container_title(&c, &hopper), "Minecart with Hopper");

        let horse_layout = container_layout(ContainerKind::Horse, 320.0, 240.0, 1.0);
        let mut horse = crate::container::HorseState::default();
        horse.name = "Binky".to_string();
        let c = Container::new_horse(horse);
        assert_eq!(container_title(&c, &horse_layout), "Binky");
    }

    /// Bateau-coffre et wagonnet de stockage : `ChestMenu.threeRows` (27 slots,
    /// panneau 176×168, `generic_54.png`) ; wagonnet-entonnoir : `HopperMenu`
    /// (5 slots, 176×133, `hopper.png`). Le wagonnet-fourneau n'a pas d'écran.
    #[test]
    fn storage_vehicle_layouts_use_chest_and_hopper_screens() {
        let boat = container_layout(ContainerKind::Chest, 320.0, 240.0, 1.0);
        assert_eq!(boat.panel, [72.0, 36.0, 176.0, 168.0]);
        assert_eq!(boat.texture, "minecraft_textures_gui_container_generic_54");
        assert_eq!(boat.slots.len(), 27 + 36);

        let hopper_cart = container_layout(ContainerKind::Hopper, 320.0, 240.0, 1.0);
        assert_eq!(hopper_cart.panel, [72.0, 53.5, 176.0, 133.0]);
        assert_eq!(hopper_cart.texture, "minecraft_textures_gui_container_hopper");
        assert_eq!(hopper_cart.slots.len(), 5 + 36);
    }

    /// `DispenserScreen` / `DispenserMenu` : panneau 176×166, grille machine
    /// 3×3 à (62+j·18, 17+i·18), inventaire joueur à 84/142, titre centré sur
    /// la largeur mesurée, `container.dispenser`/`container.dropper`.
    #[test]
    fn dispenser_layout_and_titles_match_vanilla() {
        let l = container_layout(ContainerKind::Dispenser, 320.0, 240.0, 1.0);
        assert_eq!(l.panel, [72.0, 37.0, 176.0, 166.0]);
        assert_eq!(l.texture, "minecraft_textures_gui_container_dispenser");
        assert_eq!(l.title, "Dispenser");
        assert_eq!(l.inventory_label_pos, [72.0 + 8.0, 37.0 + 72.0]);
        assert_eq!(l.background.len(), 1);
        assert_eq!(l.background[0].src, [0.0, 0.0, 176.0, 166.0]);
        let find = |slot: SlotRef| l.slots.iter().find(|gs| gs.slot == slot).map(|gs| gs.rect);
        assert_eq!(
            find(SlotRef::Dispenser(0)),
            Some([72.0 + 62.0, 37.0 + 17.0, 16.0, 16.0])
        );
        assert_eq!(
            find(SlotRef::Dispenser(1)),
            Some([72.0 + 80.0, 37.0 + 17.0, 16.0, 16.0])
        );
        assert_eq!(
            find(SlotRef::Dispenser(3)),
            Some([72.0 + 62.0, 37.0 + 35.0, 16.0, 16.0])
        );
        assert_eq!(
            find(SlotRef::Dispenser(8)),
            Some([72.0 + 98.0, 37.0 + 53.0, 16.0, 16.0])
        );
        assert_eq!(
            find(SlotRef::Player(9)),
            Some([72.0 + 8.0, 37.0 + 84.0, 16.0, 16.0])
        );
        assert_eq!(
            find(SlotRef::Player(0)),
            Some([72.0 + 8.0, 37.0 + 142.0, 16.0, 16.0])
        );
        assert_eq!(l.slots.len(), 9 + 27 + 9);

        // `DispenserScreen.init` : titre centré sur `imageWidth − font.width`.
        assert_eq!(title_pos(&l, ContainerKind::Dispenser, 48.0), [136.0, 43.0]);
        assert_eq!(title_pos(&l, ContainerKind::Dispenser, 60.0), [130.0, 43.0]);

        let dispenser = Container::new_dispenser(
            (0, 64, 0),
            crate::world::block_entity::DispenserState::new(false),
        );
        assert_eq!(container_title(&dispenser, &l), "Dispenser");
        let dropper = Container::new_dispenser(
            (0, 64, 0),
            crate::world::block_entity::DispenserState::new(true),
        );
        assert_eq!(container_title(&dropper, &l), "Dropper");
        assert_eq!(ContainerKind::Dispenser.grid_dim(), 0);
        assert_eq!(ContainerKind::Dispenser.gui_height(), 166.0);
        assert_eq!(ContainerKind::Dispenser.inventory_label_y(), 72.0);
    }

    /// Les fonds de coffre et de hopper sont présents dans `assets/` (chargés
    /// automatiquement dans l'atlas GUI au démarrage).
    #[test]
    fn container_gui_textures_exist() {
        assert!(
            std::path::Path::new("assets/minecraft/textures/gui/container/generic_54.png").exists(),
            "generic_54.png manquant (fond des coffres)"
        );
        assert!(
            std::path::Path::new("assets/minecraft/textures/gui/container/hopper.png").exists(),
            "hopper.png manquant (fond du hopper)"
        );
        assert!(
            std::path::Path::new("assets/minecraft/textures/gui/container/dispenser.png").exists(),
            "dispenser.png manquant (fond distributeur/goutteur)"
        );
        assert!(
            std::path::Path::new("assets/minecraft/textures/gui/container/horse.png").exists(),
            "horse.png manquant (fond du cheval)"
        );
    }

    /// Textures du livre de recettes : panneau (`recipe_book.png`) et bouton
    /// (`recipe_button.png`), chargés dans l'atlas GUI au démarrage.
    #[test]
    fn recipe_book_textures_exist() {
        assert!(
            std::path::Path::new("assets/minecraft/textures/gui/recipe_book.png").exists(),
            "recipe_book.png manquant (panneau/onglets/grille du livre)"
        );
        assert!(
            std::path::Path::new("assets/minecraft/textures/gui/recipe_button.png").exists(),
            "recipe_button.png manquant (bouton du livre)"
        );
        assert_eq!(
            recipe_book::RECIPE_BOOK_TEXTURE,
            "minecraft_textures_gui_recipe_book"
        );
        assert_eq!(
            recipe_book::RECIPE_BUTTON_TEXTURE,
            "minecraft_textures_gui_recipe_button"
        );
    }

    /// Sous-rectangles de la flamme et de la flèche (`renderBg`).
    #[test]
    fn furnace_sprite_rects_match_vanilla() {
        let full_flame = [100.0, 100.0, 14.0, 14.0];
        // Plein : k = 13 → toute la flamme, source (176, -1)… clampé.
        let (dst, src) = flame_rects(full_flame, 13, 1.0);
        assert_eq!(dst, [100.0, 100.0, 14.0, 14.0]);
        assert_eq!(src, [176.0, -1.0, 14.0, 14.0]);
        // Éteint mais allumé : k = 0 → 1 pixel en bas.
        let (dst, src) = flame_rects(full_flame, 0, 1.0);
        assert_eq!(dst, [100.0, 113.0, 14.0, 1.0]);
        assert_eq!(src, [176.0, 12.0, 14.0, 1.0]);
        // k = 6 : moitié basse.
        let (dst, src) = flame_rects(full_flame, 6, 1.0);
        assert_eq!(dst, [100.0, 107.0, 14.0, 7.0]);
        assert_eq!(src, [176.0, 6.0, 14.0, 7.0]);

        let full_arrow = [200.0, 200.0, 24.0, 16.0];
        let (dst, src) = arrow_rects(full_arrow, 24, 1.0);
        assert_eq!(dst, [200.0, 200.0, 25.0, 16.0]);
        assert_eq!(src, [176.0, 14.0, 25.0, 16.0]);
        let (dst, src) = arrow_rects(full_arrow, 0, 1.0);
        assert_eq!(dst, [200.0, 200.0, 1.0, 16.0]);
        assert_eq!(src, [176.0, 14.0, 1.0, 16.0]);
        let (dst, _) = arrow_rects(full_arrow, 12, 2.0);
        assert_eq!(dst, [200.0, 200.0, 26.0, 16.0]);
    }

    /// Tooltips : nom du bloc / d'item pur (`item.minecraft.*`) — pas de ligne
    /// « xN » (Vanilla ne répète pas la quantité dans le tooltip).
    #[test]
    fn tooltip_names_and_counts() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        assert_eq!(
            tooltip_lines(ItemStack::new(BLOCK_STONE, 1)),
            vec!["Stone".to_string()]
        );
        assert_eq!(
            tooltip_lines(ItemStack::new(BLOCK_STONE, 64)),
            vec!["Stone".to_string()]
        );
        let ingot = crate::minecraft_data::item_id_by_name("iron_ingot").unwrap() as u16;
        assert_eq!(
            tooltip_lines(ItemStack::new_item(ingot, 3)),
            vec!["Iron Ingot".to_string()]
        );
        let charcoal = crate::minecraft_data::item_id_by_name("charcoal").unwrap() as u16;
        assert_eq!(
            stack_display_name(ItemStack::new_item(charcoal, 1)),
            "Charcoal"
        );
        assert!(tooltip_lines(ItemStack::EMPTY).is_empty());
    }

    /// Icône : bloc → registre de rendu ; item pur → texture `textures/item/*.png`.
    #[test]
    fn stack_icon_uses_item_textures() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let ingot = crate::minecraft_data::item_id_by_name("iron_ingot").unwrap() as u16;
        let (tex, tint) = stack_icon(ItemStack::new_item(ingot, 1));
        assert_eq!(tex.as_deref(), Some("minecraft_textures_item_iron_ingot"));
        assert_eq!(tint, WHITE);
        // Un bloc passe par le registre de rendu (construit au démarrage du
        // renderer : vide en test unitaire) — jamais par une texture d'item.
        let (tex, _) = stack_icon(ItemStack::new(BLOCK_STONE, 1));
        assert_ne!(tex.as_deref(), Some("minecraft_textures_item_stone"));
        if crate::registry::is_ready() {
            assert!(stack_icon(ItemStack::new(BLOCK_STONE, 1)).0.is_some());
        }
    }

    /// `isHovering(slot.x, slot.y, 16, 16)` : marge de 1 GUI px → 18×18.
    #[test]
    fn slot_hit_rect_is_18px() {
        assert_eq!(
            slot_hit_rect([100.0, 50.0, 16.0, 16.0]),
            [99.0, 49.0, 18.0, 18.0]
        );
        assert_eq!(
            slot_hit_rect([100.0, 50.0, 32.0, 32.0]),
            [98.0, 48.0, 36.0, 36.0]
        );
        // Pas de 18 px : les hit-rects 18×18 se touchent sans se chevaucher
        // (`hit` est demi-ouvert).
        let a = slot_hit_rect([100.0, 50.0, 16.0, 16.0]);
        let b = slot_hit_rect([118.0, 50.0, 16.0, 16.0]);
        assert!(a[0] + a[2] <= b[0], "adjacents");
    }

    /// Surlignage Vanilla : `hoveredSlot.hasItem() && carried.isEmpty()`.
    #[test]
    fn slot_highlight_condition_matches_vanilla() {
        assert_eq!(SLOT_HIGHLIGHT, [1.0, 1.0, 1.0, 128.0 / 255.0], "0x80FFFFFF");
        assert!(should_highlight_slot(true, false));
        assert!(!should_highlight_slot(true, true), "rien pendant le port");
        assert!(!should_highlight_slot(false, false), "slot vide");
        assert!(!should_highlight_slot(false, true));
    }

    /// Le titre du fourneau est centré sur la largeur **mesurée** (pas de 64
    /// codé en dur) ; les autres écrans gardent leur `titleLabelX`.
    #[test]
    fn furnace_title_is_centered_on_text_width() {
        for kind in [
            ContainerKind::Furnace,
            ContainerKind::Smoker,
            ContainerKind::BlastFurnace,
        ] {
            let l = container_layout(kind, 320.0, 240.0, 1.0);
            assert_eq!(title_pos(&l, kind, 48.0), [136.0, 43.0]);
            // Titre traduit plus large : recentré (72 + (176 − 70)/2 = 125).
            assert_eq!(title_pos(&l, kind, 70.0), [125.0, 43.0]);
        }
        // Inventaire / établi : titre fixe Vanilla (97 / 29).
        let inv = container_layout(ContainerKind::PlayerInventory, 320.0, 240.0, 1.0);
        assert_eq!(
            title_pos(&inv, ContainerKind::PlayerInventory, 100.0),
            [169.0, 43.0]
        );
        let craft = container_layout(ContainerKind::Crafting, 320.0, 240.0, 1.0);
        assert_eq!(
            title_pos(&craft, ContainerKind::Crafting, 100.0),
            [101.0, 43.0]
        );
    }

    /// Layout `MerchantScreen` : panneau 276×166, paiements (136/162,37),
    /// résultat (220,37), inventaire x=108 y=84/142, liste 7×20 px, XP (136,16).
    #[test]
    fn villager_merchant_layout_matches_vanilla() {
        let l = container_layout(ContainerKind::Villager, 320.0, 240.0, 1.0);
        assert_eq!(l.panel, [22.0, 37.0, 276.0, 166.0]);
        assert_eq!(l.title, "Trades");
        assert_eq!(l.texture, "minecraft_textures_gui_container_villager2");
        assert_eq!(l.inventory_label_pos, [22.0 + 107.0, 37.0 + 72.0]);
        let find = |slot: SlotRef| l.slots.iter().find(|gs| gs.slot == slot).map(|gs| gs.rect);
        assert_eq!(
            find(SlotRef::VillagerInput(0)),
            Some([22.0 + 136.0, 37.0 + 37.0, 16.0, 16.0])
        );
        assert_eq!(
            find(SlotRef::VillagerInput(1)),
            Some([22.0 + 162.0, 37.0 + 37.0, 16.0, 16.0])
        );
        assert_eq!(
            find(SlotRef::VillagerResult),
            Some([22.0 + 220.0, 37.0 + 37.0, 16.0, 16.0])
        );
        assert_eq!(
            find(SlotRef::Player(9)),
            Some([22.0 + 108.0, 37.0 + 84.0, 16.0, 16.0])
        );
        assert_eq!(
            find(SlotRef::Player(0)),
            Some([22.0 + 108.0, 37.0 + 142.0, 16.0, 16.0])
        );
        assert_eq!(l.slots.len(), 3 + 36 + 7);

        let sprites = l.merchant_sprites.as_ref().expect("géométrie marchand");
        assert_eq!(sprites.rows.len(), 7);
        assert_eq!(sprites.rows[0], [22.0 + 5.0, 37.0 + 18.0, 88.0, 20.0]);
        assert_eq!(
            sprites.rows[6],
            [22.0 + 5.0, 37.0 + 18.0 + 120.0, 88.0, 20.0]
        );
        assert_eq!(
            sprites.scrollbar_track,
            [22.0 + 94.0, 37.0 + 18.0, 6.0, 139.0]
        );
        assert_eq!(sprites.xp_bar, [22.0 + 136.0, 37.0 + 16.0, 102.0, 5.0]);
        // « Trades » centré dans la colonne gauche.
        assert_eq!(
            title_pos(&l, ContainerKind::Villager, 30.0),
            [22.0 + 53.0 - 15.0, 43.0]
        );
        assert!(l.furnace_sprites.is_none());
    }

    // ─────────────────────────── Livre de recettes ───────────────────────────

    /// Le conteneur glisse de +77 GUI quand le livre est ouvert sur un écran
    /// large (`updateScreenPosition`), pas sur un écran étroit ; le bouton
    /// livre suit `leftPos + 104` et n'existe pas pour coffre/hopper.
    #[test]
    fn container_shifts_when_recipe_book_open() {
        let base =
            container_layout_booked(ContainerKind::Crafting, false, 1280.0, 720.0, 3.0, false);
        let open =
            container_layout_booked(ContainerKind::Crafting, false, 1280.0, 720.0, 3.0, true);
        assert!((base.panel[0] - (1280.0 / 3.0 - 176.0) / 2.0 * 3.0).abs() < 0.01);
        assert!(
            (open.panel[0] - base.panel[0] - 77.0 * 3.0).abs() < 0.01,
            "+77 GUI"
        );
        assert_eq!(open.panel[1], base.panel[1]);
        // Écran étroit (< 379 GUI) : le livre se centre, le conteneur ne bouge pas.
        let narrow_base =
            container_layout_booked(ContainerKind::Crafting, false, 320.0, 240.0, 1.0, false);
        let narrow_open =
            container_layout_booked(ContainerKind::Crafting, false, 320.0, 240.0, 1.0, true);
        assert_eq!(narrow_base.panel[0], narrow_open.panel[0]);
        // Le bouton est à la position de `CraftingScreen` : `leftPos + 5`,
        // `hauteur/2 − 49`, 20×18.
        let ui = container_book_ui(ContainerKind::Crafting, open.panel[0], 1280.0, 720.0, 3.0)
            .expect("livre établi");
        assert_eq!(
            ui.button,
            [
                open.panel[0] + 5.0 * 3.0,
                720.0 / 2.0 - 49.0 * 3.0,
                20.0 * 3.0,
                18.0 * 3.0
            ]
        );
        assert_eq!(ui.geometry.panel[2], 147.0 * 3.0);
        assert!(container_book_ui(ContainerKind::Chest, 0.0, 1280.0, 720.0, 3.0).is_none());
        assert!(container_book_ui(ContainerKind::Hopper, 0.0, 1280.0, 720.0, 3.0).is_none());
        for kind in [
            ContainerKind::Furnace,
            ContainerKind::Smoker,
            ContainerKind::BlastFurnace,
        ] {
            assert!(container_book_ui(kind, 0.0, 1280.0, 720.0, 3.0).is_some());
        }
        assert!(
            container_book_ui(ContainerKind::PlayerInventory, 0.0, 1280.0, 720.0, 3.0).is_some()
        );
    }

    /// Bouton « livre » propre à chaque écran Vanilla 1.20.1 :
    /// inventaire `(104, −22)`, établi `(5, −49)`, fourneau `(20, −49)`,
    /// taille 20×18 ; coffre et hopper n'ont pas de livre.
    #[test]
    fn book_button_position_per_container() {
        for (kind, x, y) in [
            (ContainerKind::PlayerInventory, 104.0, -22.0),
            (ContainerKind::Crafting, 5.0, -49.0),
            (ContainerKind::Furnace, 20.0, -49.0),
            (ContainerKind::Smoker, 20.0, -49.0),
            (ContainerKind::BlastFurnace, 20.0, -49.0),
        ] {
            let l = container_layout(kind, 320.0, 240.0, 1.0);
            let ui = container_book_ui(kind, l.panel[0], 320.0, 240.0, 1.0).expect("livre présent");
            assert_eq!(
                ui.button,
                [72.0 + x, 240.0 / 2.0 + y, 20.0, 18.0],
                "{kind:?}"
            );
        }
        for kind in [ContainerKind::Chest, ContainerKind::Hopper] {
            assert!(
                container_book_ui(kind, 72.0, 320.0, 240.0, 1.0).is_none(),
                "{kind:?} sans livre"
            );
        }
    }

    /// Résolution d'un clic dans le livre : flèches, filtre, onglets,
    /// recherche, bouton de recette (fantôme / shift-craft), fond → perte de
    /// focus, et clic hors du livre → laissé passer.
    #[test]
    fn book_click_resolution() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let scale = 3.0;
        let (sw, sh) = (1280.0, 720.0);
        let geom = recipe_book::geometry(sw, sh, scale, true);
        let ui = ContainerBookUi {
            button: recipe_book::book_button_rect(ContainerKind::Crafting, 200.0, sh, scale)
                .unwrap(),
            open: true,
            geometry: geom.clone(),
        };
        let center = |r: [f32; 4]| (r[0] + r[2] / 2.0, r[1] + r[3] / 2.0);
        let empty_pool = recipe_book::ItemPool::new();
        let view = BookView {
            book_type: RecipeBookType::Crafting,
            entries: (0..21)
                .map(|_| recipe_book::BookEntry {
                    result: ItemStack::new(BLOCK_STONE, 1),
                    recipes: vec![crate::minecraft_data::RecipeRef::Shaped(0)],
                    category: recipe_book::BookCategory::CraftingBuilding,
                })
                .collect(),
            pages: 3,
            page: 1,
            tabs: vec![
                recipe_book::BookTab::CraftingSearch,
                recipe_book::BookTab::CraftingBuilding,
            ],
            selected_tab: recipe_book::BookTab::CraftingSearch,
            selected_tab_index: Some(0),
            search: String::new(),
            search_focused: false,
            filter_craftable: false,
            pool: empty_pool,
        };
        // Flèches (page 1 sur 3).
        assert_eq!(
            book_click(&view, &ui, center(geom.prev), false),
            BookClick::SetPage(0)
        );
        assert_eq!(
            book_click(&view, &ui, center(geom.next), false),
            BookClick::SetPage(2)
        );
        // Champ de recherche, filtre.
        assert_eq!(
            book_click(&view, &ui, center(geom.search), false),
            BookClick::FocusSearch(true)
        );
        assert_eq!(
            book_click(&view, &ui, center(geom.filter), false),
            BookClick::ToggleFilter
        );
        // Onglets (deuxième = Building).
        assert_eq!(
            book_click(&view, &ui, center(geom.tabs[1]), false),
            BookClick::SelectTab(recipe_book::BookTab::CraftingBuilding)
        );
        // Fond du livre : focus perdu, clic consommé.
        let panel_empty = [geom.panel[0] + 10.0 * scale, geom.panel[1] + 100.0 * scale];
        assert_eq!(
            book_click(&view, &ui, (panel_empty[0], panel_empty[1]), false),
            BookClick::FocusSearch(false)
        );
        // Hors du livre : laissé passer.
        assert_eq!(book_click(&view, &ui, (2.0, 2.0), false), BookClick::None);
        // Bouton de recette : fantôme, et shift = craft répété.
        assert_eq!(
            book_click(&view, &ui, center(geom.grid[0]), false),
            BookClick::Place(crate::minecraft_data::RecipeRef::Shaped(0), false)
        );
        assert_eq!(
            book_click(&view, &ui, center(geom.grid[0]), true),
            BookClick::Place(crate::minecraft_data::RecipeRef::Shaped(0), true)
        );
        // Une case vide de la grille (21e entrée absente) retombe sur le fond
        // du panneau : clic consommé, focus perdu.
        assert_eq!(
            book_click(&view, &ui, center(geom.grid[19]), false),
            BookClick::FocusSearch(false)
        );
    }

    /// Recette fantôme : les cases de la grille et le résultat reçoivent les
    /// piles alignées par `RecipeGridAligner` (aucune consommation).
    #[test]
    fn ghost_slots_align_with_container_layout() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        crate::container::recipe_book::reset_session();
        let inv = Inventory::new();
        let recipe = crate::minecraft_data::book_recipes()
            .into_iter()
            .find(|r| r.source() == Some("crafting_table.json"))
            .expect("table de craft");
        let mut c = Container::new(ContainerKind::Crafting);
        assert!(c.set_ghost(recipe, &inv));
        assert_eq!(
            c.ghost.result.id,
            crate::minecraft_data::id_by_name("crafting_table").unwrap()
        );
        // 2×2 en haut-gauche d'une grille 3×3 : cases 0, 1, 3, 4.
        for idx in [0usize, 1, 3, 4] {
            assert!(
                c.ghost.stack_at(SlotRef::Craft(idx)).is_some(),
                "case {idx}"
            );
        }
        assert!(c.ghost.stack_at(SlotRef::Craft(2)).is_none());
        // Le clic sur une case de craft efface le fantôme (`slotClicked`).
        let mut inv = Inventory::new();
        c.click(SlotRef::Craft(0), false, &mut inv);
        assert!(c.ghost.is_empty(), "clic grille → fantôme effacé");
        crate::container::recipe_book::reset_session();
    }

    // ───────────────────── Tonneaux et panneaux (lot 1) ─────────────────────

    /// Géométrie de l'écran de saisie : panneau centré, 4 lignes empilées
    /// cliquables, bouton Done en bas — aucun slot.
    #[test]
    fn sign_editor_layout_has_four_lines_and_done() {
        let l = sign_editor_layout(1280.0, 720.0, 3.0);
        assert!(l.panel[2] > 0.0 && l.panel[3] > 0.0);
        assert_eq!(l.lines.len(), crate::world::block_entity::SIGN_LINES);
        for w in l.lines.windows(2) {
            assert!(w[1][1] > w[0][1], "lignes empilées de haut en bas");
            assert_eq!(w[0][2], w[1][2], "même largeur");
        }
        assert!(l.done[1] > l.lines[3][1], "Done sous la dernière ligne");
        // Le panneau est centré dans l'écran (à l'échelle près).
        let cx = l.panel[0] + l.panel[2] / 2.0;
        assert!((cx - 1280.0 / 2.0).abs() < 0.01, "centré horizontalement");
    }

    /// Tonneau : le layout du menu (`kind = Chest`) expose **27 slots** de
    /// conteneur (3 rangées), comme `ChestMenu.threeRows` ; le titre affiché
    /// est remplacé par `container.barrel` dans `draw_container`.
    #[test]
    fn barrel_layout_uses_three_rows_like_chest() {
        let c = Container::new_barrel(
            (0, 64, 0),
            crate::world::block_entity::BarrelState::single(),
        );
        assert_eq!(c.kind, ContainerKind::Chest);
        assert!(
            !c.chest_double(),
            "un tonneau n'est jamais un double coffre"
        );
        let l = container_layout_ex(c.kind, c.chest_double(), 1280.0, 720.0, 3.0);
        let slots = l
            .slots
            .iter()
            .filter(|s| matches!(s.slot, SlotRef::Chest(_)))
            .count();
        assert_eq!(slots, 27, "3 rangées de 9");
    }

    fn slot_rect(l: &ContainerLayout, slot: SlotRef) -> [f32; 4] {
        l.slots
            .iter()
            .find(|gs| gs.slot == slot)
            .map(|gs| gs.rect)
            .unwrap_or_else(|| panic!("slot {slot:?} absent"))
    }

    /// Positions Vanilla des cinq stations (écran 320×240, échelle 1 :
    /// `left = 72`, `top = 37`).
    #[test]
    fn station_layouts_match_vanilla_slot_positions() {
        let enc = container_layout(ContainerKind::Enchanting, 320.0, 240.0, 1.0);
        assert_eq!(
            slot_rect(&enc, SlotRef::EnchantItem),
            [87.0, 84.0, 16.0, 16.0]
        );
        assert_eq!(
            slot_rect(&enc, SlotRef::EnchantLapis),
            [107.0, 84.0, 16.0, 16.0]
        );
        assert_eq!(
            slot_rect(&enc, SlotRef::EnchantOffer(0)),
            [132.0, 51.0, 108.0, 19.0]
        );
        assert_eq!(
            slot_rect(&enc, SlotRef::EnchantOffer(2)),
            [132.0, 89.0, 108.0, 19.0]
        );
        assert_eq!(
            slot_rect(&enc, SlotRef::Player(9)),
            [80.0, 121.0, 16.0, 16.0]
        );

        let brew = container_layout(ContainerKind::Brewing, 320.0, 240.0, 1.0);
        assert_eq!(
            slot_rect(&brew, SlotRef::Brew(0)),
            [128.0, 88.0, 16.0, 16.0]
        );
        assert_eq!(
            slot_rect(&brew, SlotRef::Brew(1)),
            [151.0, 95.0, 16.0, 16.0]
        );
        assert_eq!(
            slot_rect(&brew, SlotRef::Brew(2)),
            [174.0, 88.0, 16.0, 16.0]
        );
        assert_eq!(
            slot_rect(&brew, SlotRef::Brew(3)),
            [151.0, 54.0, 16.0, 16.0]
        );
        assert_eq!(slot_rect(&brew, SlotRef::Brew(4)), [89.0, 54.0, 16.0, 16.0]);

        let stone = container_layout(ContainerKind::Stonecutter, 320.0, 240.0, 1.0);
        assert_eq!(
            slot_rect(&stone, SlotRef::StonecutterInput),
            [92.0, 70.0, 16.0, 16.0]
        );
        assert_eq!(
            slot_rect(&stone, SlotRef::StonecutterResult),
            [215.0, 70.0, 16.0, 16.0]
        );

        let smith = container_layout(ContainerKind::Smithing, 320.0, 240.0, 1.0);
        assert_eq!(
            slot_rect(&smith, SlotRef::Smithing(0)),
            [80.0, 85.0, 16.0, 16.0]
        );
        assert_eq!(
            slot_rect(&smith, SlotRef::Smithing(1)),
            [98.0, 85.0, 16.0, 16.0]
        );
        assert_eq!(
            slot_rect(&smith, SlotRef::Smithing(2)),
            [116.0, 85.0, 16.0, 16.0]
        );
        assert_eq!(
            slot_rect(&smith, SlotRef::Smithing(3)),
            [170.0, 85.0, 16.0, 16.0]
        );

        let anvil = container_layout(ContainerKind::Anvil, 320.0, 240.0, 1.0);
        assert_eq!(
            slot_rect(&anvil, SlotRef::AnvilLeft),
            [99.0, 84.0, 16.0, 16.0]
        );
        assert_eq!(
            slot_rect(&anvil, SlotRef::AnvilRight),
            [148.0, 84.0, 16.0, 16.0]
        );
        assert_eq!(
            slot_rect(&anvil, SlotRef::AnvilResult),
            [206.0, 84.0, 16.0, 16.0]
        );

        let grind = container_layout(ContainerKind::Grindstone, 320.0, 240.0, 1.0);
        assert_eq!(
            slot_rect(&grind, SlotRef::Grindstone(0)),
            [121.0, 56.0, 16.0, 16.0]
        );
        assert_eq!(
            slot_rect(&grind, SlotRef::Grindstone(1)),
            [121.0, 77.0, 16.0, 16.0]
        );
        assert_eq!(
            slot_rect(&grind, SlotRef::Grindstone(2)),
            [201.0, 71.0, 16.0, 16.0]
        );

        let loom = container_layout(ContainerKind::Loom, 320.0, 240.0, 1.0);
        assert_eq!(slot_rect(&loom, SlotRef::Loom(0)), [85.0, 63.0, 16.0, 16.0]);
        assert_eq!(slot_rect(&loom, SlotRef::Loom(1)), [105.0, 63.0, 16.0, 16.0]);
        assert_eq!(slot_rect(&loom, SlotRef::Loom(2)), [95.0, 82.0, 16.0, 16.0]);
        assert_eq!(slot_rect(&loom, SlotRef::Loom(3)), [215.0, 95.0, 16.0, 16.0]);
        assert_eq!(
            slot_rect(&loom, SlotRef::LoomPattern(0)),
            [132.0, 50.0, 14.0, 14.0]
        );
        assert_eq!(
            slot_rect(&loom, SlotRef::LoomPattern(15)),
            [174.0, 92.0, 14.0, 14.0]
        );

        let carto = container_layout(ContainerKind::CartographyTable, 320.0, 240.0, 1.0);
        assert_eq!(
            slot_rect(&carto, SlotRef::Cartography(0)),
            [87.0, 52.0, 16.0, 16.0]
        );
        assert_eq!(
            slot_rect(&carto, SlotRef::Cartography(1)),
            [87.0, 89.0, 16.0, 16.0]
        );
        assert_eq!(
            slot_rect(&carto, SlotRef::Cartography(2)),
            [217.0, 76.0, 16.0, 16.0]
        );
    }

    /// L'aperçu du joueur couvre le trou noir de `inventory.png`
    /// `(left+26, top+8, 49×70)` (Vanilla `InventoryScreen.renderBg`),
    /// uniquement pour l'inventaire.
    #[test]
    fn apercu_joueur_dans_inventaire() {
        let inv = Container::new(ContainerKind::PlayerInventory);
        let rect = player_preview_rect(&inv, 320.0, 240.0, 1.0).expect("cadre présent");
        // left = (320 − 176)/2 = 72, top = (240 − 166)/2 = 37.
        assert_eq!(rect, [72.0 + 26.0, 37.0 + 8.0, 49.0, 70.0]);
        assert_eq!(
            player_preview_rect(&inv, 640.0, 480.0, 2.0).unwrap(),
            [
                (72.0 + 26.0) * 2.0,
                (37.0 + 8.0) * 2.0,
                49.0 * 2.0,
                70.0 * 2.0
            ]
        );
        let chest = Container::new(ContainerKind::Chest);
        assert_eq!(player_preview_rect(&chest, 320.0, 240.0, 1.0), None);
        let crafting = Container::new(ContainerKind::Crafting);
        assert_eq!(player_preview_rect(&crafting, 320.0, 240.0, 1.0), None);

        // Inventaire créatif : pas d'aperçu (Vanilla ne redéfinit pas `renderBg`).
        let creative = Container::new_creative();
        assert_eq!(player_preview_rect(&creative, 320.0, 240.0, 1.0), None);
    }

    /// La frontière fond/avant est enregistrée par `draw_container` puis
    /// consommée une seule fois par le renderer (ordre : fond → aperçu → slots).
    #[test]
    fn player_preview_split_marker_is_consumed_once() {
        reset_player_preview_split();
        assert_eq!(take_player_preview_split(), None);
        record_player_preview_split(42);
        assert_eq!(take_player_preview_split(), Some(42));
        assert_eq!(take_player_preview_split(), None);
        record_player_preview_split(0);
        reset_player_preview_split();
        assert_eq!(take_player_preview_split(), None);
    }

    /// `EffectRenderingInventoryScreen.renderEffects` : position
    /// `leftPos+imageWidth+2`, largeur minimale 32, mode large dès 120, pas de
    /// 33 puis `132/(n−1)`.
    #[test]
    fn panneau_effets_geometrie_vanilla() {
        // 320×240, inventaire 176 : left = 72+176+2 = 250, j = 70 → étroit.
        let l = effects_panel_layout(72.0, 37.0, 176.0, 320.0, 1.0, 1).unwrap();
        assert_eq!(l.left, 250.0);
        assert_eq!(l.top, 37.0);
        assert_eq!(l.step, 33.0);
        assert!(!l.wide, "70 < 120 : mode étroit");

        // 5 effets : toujours 33. 6 effets : 132/5 = 26.4.
        assert_eq!(
            effects_panel_layout(72.0, 37.0, 176.0, 320.0, 1.0, 5)
                .unwrap()
                .step,
            33.0
        );
        assert!((effects_panel_layout(72.0, 37.0, 176.0, 320.0, 1.0, 6).unwrap().step - 26.4).abs() < 1e-6);
        assert!((effects_panel_layout(72.0, 37.0, 176.0, 320.0, 1.0, 9).unwrap().step - 16.5).abs() < 1e-6);

        // Écran 480 : left = 152+176+2 = 330, j = 150 → large.
        let wide = effects_panel_layout(152.0, 37.0, 176.0, 480.0, 1.0, 3).unwrap();
        assert_eq!(wide.left, 330.0);
        assert!(wide.wide);

        // Moins de 32 px à droite (`canSeeEffects`) : rien.
        assert_eq!(effects_panel_layout(72.0, 37.0, 176.0, 281.0, 1.0, 1), None);
        assert_eq!(effects_panel_layout(72.0, 37.0, 176.0, 282.0, 1.0, 1).unwrap().left, 250.0);
        // Aucun effet : rien à dessiner.
        assert_eq!(effects_panel_layout(72.0, 37.0, 176.0, 480.0, 1.0, 0), None);

        // Échelle 2 : mêmes coordonnées GUI (panneau en pixels physiques).
        let s2 = effects_panel_layout(144.0, 74.0, 176.0, 640.0, 2.0, 2).unwrap();
        assert_eq!(s2.left, 250.0);
        assert_eq!(s2.top, 37.0);
    }

    /// `BeaconScreen` : fond 230×219, paiement (136,110), inventaire à
    /// (36,137)/(36,195), neuf boutons 22×22 aux positions Vanilla.
    #[test]
    fn beacon_layout_matches_vanilla_screen() {
        assert_eq!(ContainerKind::Beacon.gui_width(), 230.0);
        assert_eq!(ContainerKind::Beacon.gui_height(), 219.0);
        assert_eq!(
            ContainerKind::Beacon.texture(),
            "minecraft_textures_gui_container_beacon"
        );
        assert_eq!(ContainerKind::Beacon.title(), "Beacon");

        let l = container_layout(ContainerKind::Beacon, 320.0, 260.0, 1.0);
        let find = |slot: SlotRef| {
            l.slots
                .iter()
                .find(|gs| gs.slot == slot)
                .map(|gs| gs.rect)
                .unwrap_or_else(|| panic!("{slot:?} absent"))
        };
        assert_eq!(l.panel[2], 230.0);
        assert_eq!(l.panel[3], 219.0);
        let payment = find(SlotRef::BeaconPayment);
        assert_eq!(
            payment,
            [l.panel[0] + 136.0, l.panel[1] + 110.0, 16.0, 16.0]
        );
        let inv = find(SlotRef::Player(9));
        assert_eq!(inv[0], l.panel[0] + 36.0);
        assert_eq!(inv[1], l.panel[1] + 137.0);
        let hotbar = find(SlotRef::Player(0));
        assert_eq!(hotbar[1], l.panel[1] + 195.0);

        // Boutons : 5 primaires, 1 regen, 1 upgrade, Done, Cancel.
        assert_eq!(l.slots.iter().filter(|gs| is_widget_slot(gs.slot)).count(), 9);
        let speed = find(SlotRef::BeaconEffect(0, 0));
        assert_eq!(
            speed,
            [l.panel[0] + 53.0, l.panel[1] + 22.0, 22.0, 22.0]
        );
        let regen = find(SlotRef::BeaconEffect(3, 0));
        assert_eq!(
            regen,
            [l.panel[0] + 144.0, l.panel[1] + 47.0, 22.0, 22.0]
        );
        let upgrade = find(SlotRef::BeaconUpgrade);
        assert_eq!(upgrade[0], l.panel[0] + 168.0);
        let confirm = find(SlotRef::BeaconConfirm);
        assert_eq!(
            confirm,
            [l.panel[0] + 164.0, l.panel[1] + 107.0, 22.0, 22.0]
        );
        let cancel = find(SlotRef::BeaconCancel);
        assert_eq!(cancel[0], l.panel[0] + 190.0);
    }

    /// `EnchantmentScreen` : l'infobulle du bouton contient
    /// `container.enchant.clue` + `Enchantment.getFullname`, puis les lignes de
    /// coût (lapis/niveaux) ; rien si `enchantClue == -1`.
    #[test]
    fn enchanting_tooltip_follows_vanilla_lines() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let mut c = Container::new_enchanting((0, 64, 0));
        // Aucun indice (`-1`) : aucune infobulle.
        assert!(enchanting_tooltip_lines(&c, 0).is_empty());

        c.set_enchanting_context(15, 30, false);
        c.enchanting.set_seed(42);
        c.enchanting.set_item(ItemStack::new_item(
            crate::minecraft_data::item_id_by_name("diamond_sword").unwrap() as u16,
            1,
        ));
        c.enchanting.set_lapis(ItemStack::new_item(
            crate::minecraft_data::item_id_by_name("lapis_lazuli").unwrap() as u16,
            3,
        ));
        // Offre 2 (coût 30, lapis 3, niveaux 3) : indice `sweeping 3`.
        let lines = enchanting_tooltip_lines(&c, 2);
        assert_eq!(lines.len(), 4, "{lines:?}");
        assert_eq!(lines[0].text, "Sweeping Edge III . . . ?");
        assert_eq!(lines[1].text, "");
        assert_eq!(lines[2].text, "3 Lapis Lazuli");
        assert_eq!(lines[2].color, tooltip::color::GRAY);
        assert_eq!(lines[3].text, "3 Enchantment Levels");
        assert_eq!(lines[3].color, tooltip::color::GRAY);

        // Niveau insuffisant : ligne d'exigence rouge, pas de coût lapis/niveau.
        c.enchanting.set_levels(29);
        let lines = enchanting_tooltip_lines(&c, 2);
        assert_eq!(lines.len(), 3, "{lines:?}");
        assert_eq!(lines[2].text, "Level Requirement: 30");
        assert_eq!(lines[2].color, tooltip::color::RED);

        // Lapis insuffisant : ligne lapis rouge, niveaux toujours gris.
        c.enchanting.set_levels(30);
        c.enchanting.set_lapis(ItemStack::new_item(
            crate::minecraft_data::item_id_by_name("lapis_lazuli").unwrap() as u16,
            2,
        ));
        let lines = enchanting_tooltip_lines(&c, 2);
        assert_eq!(lines[2].color, tooltip::color::RED);
        assert_eq!(lines[3].color, tooltip::color::GRAY);

        // Créatif (`instabuild`) : uniquement la ligne d'indice.
        c.enchanting.set_creative(true);
        assert_eq!(enchanting_tooltip_lines(&c, 2).len(), 1);

        // Survol : rectangle 108×17 (pas 19) comme `isHovering(...)`.
        let layout = container_layout(ContainerKind::Enchanting, 320.0, 240.0, 1.0);
        let rect = layout
            .slots
            .iter()
            .find(|gs| gs.slot == SlotRef::EnchantOffer(0))
            .unwrap()
            .rect;
        assert!(hovering_enchant_offer(
            rect,
            (rect[0] + 2.0, rect[1] + 2.0),
            1.0
        ));
        assert!(!hovering_enchant_offer(
            rect,
            (rect[0] + 2.0, rect[1] + 18.0),
            1.0
        ));
        assert!(!hovering_enchant_offer(
            rect,
            (rect[0] - 1.0, rect[1] + 2.0),
            1.0
        ));
    }

    /// Tooltip marchand : affiche les enchantements du livre vendu et le nom
    /// de la carte au trésor (avant résolution de la cible).
    #[test]
    fn merchant_tooltip_affiche_enchantements_et_carte() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let book = crate::minecraft_data::TradeOffer::new(
            ItemStack::new_item(
                crate::minecraft_data::item_id_u16("emerald").unwrap(),
                1,
            ),
            Some(ItemStack::new_item(
                crate::minecraft_data::item_id_u16("book").unwrap(),
                1,
            )),
            ItemStack::new_item(
                crate::minecraft_data::item_id_u16("enchanted_book").unwrap(),
                1,
            ),
            12,
            5,
            0.2,
        )
        .with_enchanted_book("mending", 1);
        let mut map = crate::minecraft_data::TradeOffer::new(
            ItemStack::new_item(
                crate::minecraft_data::item_id_u16("emerald").unwrap(),
                13,
            ),
            Some(ItemStack::new_item(
                crate::minecraft_data::item_id_u16("compass").unwrap(),
                1,
            )),
            ItemStack::new_item(
                crate::minecraft_data::item_id_u16("filled_map").unwrap(),
                1,
            ),
            12,
            5,
            0.2,
        );
        map.sell_tag = crate::minecraft_data::TradeSellTag::TreasureMap {
            kind: crate::minecraft_data::TreasureMapKind::OceanExplorer,
            map_id: None,
            target_x: None,
            target_z: None,
        };
        let mut state = crate::entity::villager::VillagerState::new(
            crate::minecraft_data::Profession::Librarian,
            7,
        );
        state.offers = vec![book, map, map, map, map, map, map, map];
        state.uses = vec![0; state.offers.len()];
        state.offer_raw = vec![None; state.offers.len()];
        let c = Container::new_villager(state);
        let layout = container_layout(ContainerKind::Villager, 320.0, 240.0, 1.0);
        let rows = &layout.merchant_sprites.as_ref().unwrap().rows;
        let center = |r: [f32; 4]| (r[0] + r[2] / 2.0, r[1] + r[3] / 2.0);
        let lines = merchant_tooltip(&c, &layout, center(rows[0])).expect("tooltip livre");
        assert!(
            lines.iter().any(|l| l.text.contains("Mending")),
            "enchantement affiché : {:?}",
            lines.iter().map(|l| &l.text).collect::<Vec<_>>()
        );
        let lines = merchant_tooltip(&c, &layout, center(rows[1])).expect("tooltip carte");
        assert!(
            lines.iter().any(|l| l.text.contains("Ocean Explorer Map")),
            "nom de carte affiché : {:?}",
            lines.iter().map(|l| &l.text).collect::<Vec<_>>()
        );
    }

    /// Lama de force 3 : le fond de coffre est large de `3 × 18` et 9 slots
    /// sont cliquables (3 rangées × 3 colonnes).
    #[test]
    fn horse_columns_lama_reduit_la_grille() {
        let l = container_layout_with_horse_columns(
            ContainerKind::Horse,
            false,
            true,
            3,
            320.0,
            240.0,
            1.0,
        );
        let storage: Vec<_> = l
            .slots
            .iter()
            .filter(|s| matches!(s.slot, SlotRef::HorseStorage(_)))
            .collect();
        assert_eq!(storage.len(), 9);
        assert_eq!(storage[8].slot, SlotRef::HorseStorage(8));
        let ext = l
            .background
            .iter()
            .find(|p| p.offset == [79.0, 17.0])
            .expect("extension de coffre");
        assert_eq!(ext.size, [54.0, 54.0]);
    }

}
