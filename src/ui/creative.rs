// ui/creative.rs - Rendu & géométrie de l'inventaire créatif (picker).
//
// Géométrie Vanilla `CreativeModeInventoryScreen` (1.20.1) : **14 onglets**
// (7 par rangée) :
//   · panneau 195×136 (`tab_items.png`, `tab_item_search.png` pour Search,
//     `tab_inventory.png` pour Survival Inventory) centré à l'écran ;
//   · onglets 26×32 (`tabs.png`) : **dessinés** rangée haute à `top − 28`,
//     rangée basse à `top + 132` (`imageHeight − 4`), mais **cliquables** à
//     `top − 32` / `top + 136` (`getTabY`), comme Vanilla — le rendu est décalé
//     de 4 px par rapport à `checkTabClicked` ; `getTabX` (`colonne·27`,
//     colonnes 5/6 alignées à droite), sprite `u = colonne·26`,
//     `v = 0/32` (haut) ou `64/96` (bas) selon la sélection, icône d'item
//     dessinée à `+5` et `+9` (rangée haute) / `+7` (rangée basse) ; tooltip
//     sur `checkTabHovering` (`tabX + 3, tabY + 3, 21×27`) ;
//   · grille 9×5 : icônes à `(left + 9 + 18·col, top + 18 + 18·row)` ;
//   · barre d'inventaire joueur (rangée du bas) à `(left + 9 + 18·i, top + 112)`
//     pour les onglets d'items ; onglet Survival Inventory : 3×9 à
//     `(left + 9 + 18·col, top + 54 + 18·row)`, armure/offhand autour de la zone
//     du modèle (emplacements de `tab_inventory.png` — la zone noire d'aperçu
//     reste celle de la texture, le modèle 3D n'est pas rendu dans la GUI) et
//     hotbar à `top + 112` ;
//   · barre de défilement : zone cliquable 14×112 (`insideScrollbar` :
//     `left + 175, top + 18` → `+14, +112`), curseur 12×15 de `tabs.png`
//     (u 232 si `canScroll()`, 244 sinon) à `(left + 175, top + 18)`, course
//     95 px (`i − k − 17`) ;
//   · champ de recherche `EditBox` 80×9 à `(left + 82, top + 6)`, non bordé
//     (`setBordered(false)`) : le fond gris vient de `tab_item_search.png`,
//     aucun cadre n'est dessiné et le texte commence à `x` (pas de marge +4) ;
//   · poubelle « Destroy Item » : slot `(left + 173, top + 112)` (16×16,
//     sprite 18×18 de `tab_inventory.png` à `(left + 172, top + 111)`),
//     présente uniquement sur l'onglet Survival Inventory.
//
// Les clics sont résolus par `app/containers.rs` (actions sur le `Container`),
// ce module ne fournit que la géométrie et le dessin.

use crate::container::creative::{CreativeTab, GRID_COLS, GRID_ROWS};
use crate::container::{Container, SlotRef};
use crate::inventory::{Inventory, ItemStack};
use crate::render::gui::GuiRenderer;
use crate::ui::container::{
    draw_stack, draw_stack_count, tooltip_lines_meta, LABEL_COLOR,
};
use crate::ui::tooltip::TooltipLine;
use crate::ui::{hit, WHITE};

/// Textures Vanilla (clés d'atlas, cf. `DynamicTextureAtlas`).
pub const TABS_TEXTURE: &str = "minecraft_textures_gui_container_creative_inventory_tabs";
pub const PANEL_ITEMS: &str = "minecraft_textures_gui_container_creative_inventory_tab_items";
pub const PANEL_SEARCH: &str =
    "minecraft_textures_gui_container_creative_inventory_tab_item_search";
pub const PANEL_INVENTORY: &str =
    "minecraft_textures_gui_container_creative_inventory_tab_inventory";

/// Dimensions du panneau (`CreativeModeInventoryScreen` : 195×136).
pub const PANEL_W: f32 = 195.0;
pub const PANEL_H: f32 = 136.0;
/// Onglet : 26×32, pas horizontal 27 (`getTabX`), 7 onglets par rangée.
pub const TAB_W: f32 = 26.0;
pub const TAB_H: f32 = 32.0;
pub const TAB_STEP: f32 = 27.0;
/// Nombre de colonnes Vanilla (`CreativeModeInventoryScreen.getTabX` : 7).
pub const TAB_COLUMNS: usize = 7;
/// Hauteur d'une rangée de sprites dans `tabs.png` (haut normal/selected, puis
/// bas normal/selected).
pub const TAB_SPRITE_ROW: f32 = 32.0;
/// Piste et curseur de la barre de défilement (`insideScrollbar` : 14×112).
const SCROLL_X: f32 = 175.0;
const SCROLL_Y: f32 = 18.0;
const SCROLL_TRACK_W: f32 = 14.0;
const SCROLL_TRACK_H: f32 = 112.0;
const SCROLL_THUMB_W: f32 = 12.0;
const SCROLL_THUMB_H: f32 = 15.0;
/// Course du curseur (`renderBg` : `i − k − 17` = 112 − 17 = 95 px).
pub const SCROLL_TRAVEL: f32 = 95.0;
/// Poubelle : slot Vanilla `(173, 112)` ; le sprite 18×18 de
/// `tab_inventory.png` est à `(172, 111)` (1 px de bordure autour du slot).
const DESTROY_SLOT_X: f32 = 173.0;
const DESTROY_SLOT_Y: f32 = 112.0;
const DESTROY_SPRITE_X: f32 = 172.0;
const DESTROY_SPRITE_Y: f32 = 111.0;
/// Recherche (`EditBox` : (82, 6) 80×9, bordure désactivée).
const SEARCH_X: f32 = 82.0;
const SEARCH_Y: f32 = 6.0;
const SEARCH_W: f32 = 80.0;
const SEARCH_H: f32 = 9.0;

/// Référence d'un slot cliquable du picker.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum CreativeSlotRef {
    /// Case de la grille visible (0..45).
    Grid(usize),
    /// Slot de l'inventaire joueur (index `Inventory.slots`).
    Player(usize),
    /// Poubelle : vide le curseur.
    Destroy,
}

/// Slot cliquable : référence + rectangle icône (16×16) en pixels.
pub struct CreativeSlot {
    pub slot: CreativeSlotRef,
    pub rect: [f32; 4],
}

/// Géométrie complète du picker pour un onglet donné.
pub struct CreativeLayout {
    pub panel: [f32; 4],
    pub texture: &'static str,
    pub title: String,
    pub title_pos: [f32; 2],
    /// Rectangles des 14 onglets **dessinés** (sprite 26×32).
    pub tabs: Vec<[f32; 4]>,
    /// Zones de clic des 14 onglets (`checkTabClicked`, `getTabY` : 4 px plus
    /// haut/bas que le sprite rendu).
    pub tab_hits: Vec<[f32; 4]>,
    /// Zones de tooltip des onglets (`checkTabHovering` : `+3, +3, 21×27`).
    pub tab_hover: Vec<[f32; 4]>,
    pub slots: Vec<CreativeSlot>,
    pub search: [f32; 4],
    /// Piste de la barre de défilement (`insideScrollbar` : 14×112) ; `None`
    /// sur l'onglet Survival Inventory (`noScrollBar()`).
    pub scrollbar: Option<[f32; 4]>,
    /// Poubelle « Destroy Item » : présente **uniquement** sur l'onglet
    /// Survival Inventory (`CreativeModeInventoryScreen.destroyItemSlot`).
    pub destroy: Option<[f32; 4]>,
}

/// X d'un onglet dans le panneau (`CreativeModeInventoryScreen.getTabX`) :
/// `27 * colonne`, ou `imageWidth - 27 * (7 - colonne) + 1` pour les onglets
/// `alignedRight()` (Hotbar/Search/OP/Inventory).
pub fn tab_x(tab: CreativeTab) -> f32 {
    let col = tab.column() as f32;
    if tab.aligned_right() {
        PANEL_W - TAB_STEP * (TAB_COLUMNS as f32 - col) + 1.0
    } else {
        TAB_STEP * col
    }
}

/// Y **cliquable** d'un onglet (`getTabY`) : `−32` pour la rangée haute,
/// `imageHeight` (136) pour la rangée basse. Le sprite est rendu 4 px plus bas
/// (`−28` / `imageHeight − 4`, `renderTabButton`), comme Vanilla.
pub fn tab_hit_y(tab: CreativeTab) -> f32 {
    if tab.top_row() {
        -32.0
    } else {
        PANEL_H
    }
}

/// Ligne de sprite `tabs.png` (`u = colonne * 26`) : `v = 0` haut normal,
/// `32` haut sélectionné, `64` bas normal, `96` bas sélectionné
/// (`renderTabButton` : `k += 64` pour la rangée basse, `+32` si sélectionné).
pub fn tab_sprite_v(tab: CreativeTab, selected: bool) -> f32 {
    let row = if tab.top_row() { 0.0 } else { 64.0 };
    row + if selected { 32.0 } else { 0.0 }
}

/// Construit la géométrie (`tab` = onglet courant). `search_active` reste
/// accepté pour les appelants historiques : le fond dépend désormais du
/// **type** d'onglet Vanilla (`Search` → `tab_item_search.png`), pas du texte.
pub fn creative_layout(
    tab: CreativeTab,
    _search_active: bool,
    gw: f32,
    gh: f32,
    scale: f32,
) -> CreativeLayout {
    let left = (gw - PANEL_W) / 2.0;
    let top = (gh - PANEL_H) / 2.0;
    let px = |x: f32, y: f32, w: f32, h: f32| {
        [(left + x) * scale, (top + y) * scale, w * scale, h * scale]
    };

    // Deux rangées de 7 onglets : sprite haut à `top − 28`, bas à `top + 132`
    // (`imageHeight - 4`) ; zones de clic/tooltip basées sur `getTabY`
    // (`−32` / `+136`) et `checkTabHovering` (`+3, +3, 21×27`), comme Vanilla.
    // Colonnes 5/6 alignées à droite (`alignedRight()` → `getTabX`).
    let mut tabs = Vec::with_capacity(CreativeTab::ALL.len());
    let mut tab_hits = Vec::with_capacity(CreativeTab::ALL.len());
    let mut tab_hover = Vec::with_capacity(CreativeTab::ALL.len());
    for t in CreativeTab::ALL {
        let render_y = if t.top_row() { -28.0 } else { PANEL_H - 4.0 };
        let hit_y = tab_hit_y(t);
        tabs.push(px(tab_x(t), render_y, TAB_W, TAB_H));
        tab_hits.push(px(tab_x(t), hit_y, TAB_W, TAB_H));
        tab_hover.push(px(tab_x(t) + 3.0, hit_y + 3.0, 21.0, 27.0));
    }

    let mut slots: Vec<CreativeSlot> = Vec::new();
    if tab == CreativeTab::Inventory {
        // Onglet « Survival Inventory » : emplacements de `tab_inventory.png`
        // — armure autour de la zone du modèle, sac 3×9, hotbar.
        let armor = [
            (39usize, 54.0, 6.0), // casque
            (38, 54.0, 33.0),     // plastron
            (37, 108.0, 6.0),     // jambières
            (36, 108.0, 33.0),    // bottes
            (40, 35.0, 20.0),     // main secondaire
        ];
        for (index, x, y) in armor {
            slots.push(CreativeSlot {
                slot: CreativeSlotRef::Player(index),
                rect: px(x, y, 16.0, 16.0),
            });
        }
        for row in 0..3 {
            for col in 0..9 {
                slots.push(CreativeSlot {
                    slot: CreativeSlotRef::Player(9 + col + row * 9),
                    rect: px(
                        9.0 + col as f32 * 18.0,
                        54.0 + row as f32 * 18.0,
                        16.0,
                        16.0,
                    ),
                });
            }
        }
    } else {
        // Grille d'items (45 cases visibles) puis barre d'inventaire joueur.
        for i in 0..GRID_COLS * GRID_ROWS {
            let col = (i % GRID_COLS) as f32;
            let row = (i / GRID_COLS) as f32;
            slots.push(CreativeSlot {
                slot: CreativeSlotRef::Grid(i),
                rect: px(9.0 + col * 18.0, 18.0 + row * 18.0, 16.0, 16.0),
            });
        }
    }
    // Hotbar (commune aux deux onglets) : `top + 112`.
    for i in 0..9 {
        slots.push(CreativeSlot {
            slot: CreativeSlotRef::Player(i),
            rect: px(9.0 + i as f32 * 18.0, 112.0, 16.0, 16.0),
        });
    }

    let texture = match tab {
        CreativeTab::Inventory => PANEL_INVENTORY,
        CreativeTab::AllItems => PANEL_SEARCH,
        _ => PANEL_ITEMS,
    };
    CreativeLayout {
        panel: px(0.0, 0.0, PANEL_W, PANEL_H),
        texture,
        title: tab.title(),
        title_pos: [(left + 8.0) * scale, (top + 6.0) * scale],
        tabs,
        tab_hits,
        tab_hover,
        slots,
        search: px(SEARCH_X, SEARCH_Y, SEARCH_W, SEARCH_H),
        scrollbar: (tab != CreativeTab::Inventory)
            .then(|| px(SCROLL_X, SCROLL_Y, SCROLL_TRACK_W, SCROLL_TRACK_H)),
        destroy: (tab == CreativeTab::Inventory).then(|| {
            // `Slot(CONTAINER, 0, 173, 112)` + marge de 1 px de la convention
            // de hitbox du projet (`isHovering(...,16,16)` → 18×18) = sprite.
            px(DESTROY_SLOT_X - 1.0, DESTROY_SLOT_Y - 1.0, 18.0, 18.0)
        }),
    }
}

/// Rectangle cliquable d'un slot : `isHovering(slot.x, slot.y, 16, 16)` avec la
/// marge de 1 px de la convention du projet (`ui::container::slot_hit_rect`),
/// soit 18×18 autour de l'icône 16×16.
fn slot_hit_rect(icon: [f32; 4]) -> [f32; 4] {
    let s = icon[2] / 16.0;
    [
        icon[0] - s,
        icon[1] - s,
        icon[2] + 2.0 * s,
        icon[3] + 2.0 * s,
    ]
}

/// Décalage vertical de l'icône d'un onglet (`renderTabButton` :
/// `i1 += 8 + (row == TOP ? 1 : -1)`, donc +9 en haut et +7 en bas).
pub fn tab_icon_offset(tab: CreativeTab) -> f32 {
    if tab.top_row() {
        9.0
    } else {
        7.0
    }
}

/// Onglet sous la souris (`checkTabClicked` / `getTabY`, zone 26×32).
pub fn hit_tab(layout: &CreativeLayout, mouse: (f32, f32)) -> Option<CreativeTab> {
    layout
        .tab_hits
        .iter()
        .enumerate()
        .find(|(_, r)| hit(**r, mouse.0, mouse.1))
        .map(|(i, _)| CreativeTab::ALL[i])
}

/// Onglet dont la zone de tooltip est sous la souris (`checkTabHovering`).
pub fn hover_tab(layout: &CreativeLayout, mouse: (f32, f32)) -> Option<CreativeTab> {
    layout
        .tab_hover
        .iter()
        .enumerate()
        .find(|(_, r)| hit(**r, mouse.0, mouse.1))
        .map(|(i, _)| CreativeTab::ALL[i])
}

/// Slot sous la souris (grille, inventaire joueur ou poubelle — cette dernière
/// n'existant que sur l'onglet Survival Inventory).
pub fn hit_slot(layout: &CreativeLayout, mouse: (f32, f32)) -> Option<CreativeSlotRef> {
    if layout.destroy.is_some_and(|r| hit(r, mouse.0, mouse.1)) {
        return Some(CreativeSlotRef::Destroy);
    }
    layout
        .slots
        .iter()
        .find(|s| hit(slot_hit_rect(s.rect), mouse.0, mouse.1))
        .map(|s| s.slot)
}

/// Le champ de recherche est-il sous la souris ?
pub fn hit_search(layout: &CreativeLayout, mouse: (f32, f32)) -> bool {
    hit(layout.search, mouse.0, mouse.1)
}

/// Course (pixels) du curseur sur une piste donnée : 95 px à l'échelle 1
/// (`renderBg` : `i − k − 17`, avec `i − k = 112` et le curseur haut de 15 px).
pub fn scroll_travel(track: [f32; 4]) -> f32 {
    (track[3] * SCROLL_TRAVEL / SCROLL_TRACK_H).max(1.0)
}

/// Position (0..1) du clic sur la piste de défilement, `None` hors piste.
pub fn scrollbar_fraction(layout: &CreativeLayout, mouse: (f32, f32)) -> Option<f32> {
    let track = layout.scrollbar?;
    // `insideScrollbar` : 14 px de large, 112 px de haut, à partir de (175, 18).
    if mouse.0 < track[0] || mouse.0 > track[0] + track[2] {
        return None;
    }
    if mouse.1 < track[1] || mouse.1 > track[1] + track[3] {
        return None;
    }
    Some(((mouse.1 - track[1]) / scroll_travel(track)).clamp(0.0, 1.0))
}

/// Champ de recherche du picker : `EditBox` **non bordé** de Vanilla
/// (`setBordered(false)`, `renderWidget`), donc aucun fond ni cadre : le fond
/// gris est déjà dans `tab_item_search.png`. Texte à `x` (pas de `+4`), sans
/// ombre, et curseur clignotant 1×11 à droite du texte quand focalisé.
fn draw_search_field(gui: &mut GuiRenderer, scale: f32, rect: [f32; 4], text: &str, focused: bool) {
    let (x, y) = (rect[0], rect[1]);
    if !text.is_empty() {
        gui.draw_text_no_shadow(text, x, y, scale, WHITE);
    }
    if focused {
        let blink = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis() / 300 % 2)
            .unwrap_or(0)
            == 0;
        if blink {
            let w = gui.text_width(text, scale);
            gui.draw_rect(
                [x + w, y - scale, scale, 11.0 * scale],
                [0.816, 0.816, 0.816, 1.0],
            );
        }
    }
}

/// Dessine la fenêtre créative et retourne le tooltip à afficher.
///
/// `c` doit porter un `CreativeState` (`Container::new_creative`) ; le curseur
/// est dessiné ici, la fenêtre n'est donc pas censée être dessinée par
/// `ui::container::draw_container`.
pub fn draw_creative(
    gui: &mut GuiRenderer,
    scale: f32,
    c: &mut Container,
    inv: &Inventory,
    mouse: (f32, f32),
) -> Option<Vec<TooltipLine>> {
    // Phase 1 (emprunt mutable de l'état du picker) : géométrie + piles de la
    // grille + infos de défilement. L'emprunt se termine avant de lire les
    // slots du joueur et le curseur (`c.slot_stack`, `c.cursor`).
    let (layout, grid, fraction, rows, search, focused, selected) = {
        let Some(state) = c.creative.as_mut() else {
            return None;
        };
        let (gw, gh) = (gui.screen.0 / scale, gui.screen.1 / scale);
        let search_active = !state.search.is_empty();
        let layout = creative_layout(state.tab, search_active, gw, gh, scale);
        let mut grid: Vec<(usize, ItemStack, Option<crate::minecraft_data::ItemMeta>)> =
            Vec::new();
        for i in 0..GRID_COLS * GRID_ROWS {
            if let Some((stack, meta)) = state.slot_display(i) {
                grid.push((i, stack, meta));
            }
        }
        (
            layout,
            grid,
            state.scroll_fraction(),
            state.row_count(),
            state.search.clone(),
            state.search_focused,
            state.tab,
        )
    };

    let mut tooltip: Option<Vec<TooltipLine>> = None;
    let carrying = !c.cursor.is_empty();

    // Onglets **non sélectionnés** d'abord (`renderBg`), puis le panneau, puis
    // l'onglet sélectionné par-dessus (`renderTabButton`).
    let mut draw_tab = |gui: &mut GuiRenderer, tab: CreativeTab| {
        let i = tab.index();
        let rect = layout.tabs[i];
        let is_selected = tab == selected;
        let src = [
            tab.column() as f32 * TAB_W,
            tab_sprite_v(tab, is_selected),
            TAB_W,
            TAB_H,
        ];
        gui.draw_region(TABS_TEXTURE, rect, src, WHITE);
        let stack = tab.icon_stack();
        if !stack.is_empty() {
            let (tex, tint) = crate::ui::container::resolved_stack_icon(gui, stack);
            if let Some(tex) = tex {
                let icon = [
                    rect[0] + 5.0 * scale,
                    rect[1] + tab_icon_offset(tab) * scale,
                    16.0 * scale,
                    16.0 * scale,
                ];
                gui.draw_region(&tex, icon, [0.0, 0.0, 16.0, 16.0], tint);
            }
        }
        if hover_tab(&layout, mouse) == Some(tab) {
            tooltip = Some(vec![TooltipLine::plain(tab.title())]);
        }
    };
    for tab in CreativeTab::ALL {
        if tab != selected {
            draw_tab(gui, tab);
        }
    }

    // Fond du panneau.
    gui.draw_region(
        layout.texture,
        layout.panel,
        [0.0, 0.0, PANEL_W, PANEL_H],
        WHITE,
    );

    // Titre (`renderLabels` : (8, 6), `drawString(..., false)` donc **sans
    // ombre**, couleur 0x404040) ; l'onglet Survival Inventory le masque
    // (`hideTitle()` l.1582).
    if selected != CreativeTab::Inventory {
        gui.draw_text_no_shadow(
            &layout.title,
            layout.title_pos[0],
            layout.title_pos[1],
            scale,
            LABEL_COLOR,
        );
    }

    // Champ de recherche (EditBox `itemGroup.search`) : **uniquement** sur
    // l'onglet Search (`renderBg` : `searchBox` visible seulement là), sans
    // bordure (`setBordered(false)`) — le fond gris vient de la texture du
    // panneau ; le texte et le curseur commencent à `x` (pas de marge +4) et
    // `drawString(..., false)` n'ajoute pas d'ombre.
    if selected.is_search() {
        draw_search_field(gui, scale, layout.search, &search, focused);
    }

    // Onglet sélectionné par-dessus le panneau.
    draw_tab(gui, selected);

    // Grille d'items (un seul exemplaire affiché, comme le picker Vanilla :
    // aucune quantité) + barre d'inventaire joueur. Tout slot survolé est
    // surligné (`Slot.isHighlightable()` toujours vrai, même vide et même avec
    // une pile portée) ; le tooltip, lui, n'apparaît que sans pile portée.
    for slot in &layout.slots {
        let hovered = hit(slot_hit_rect(slot.rect), mouse.0, mouse.1);
        match slot.slot {
            CreativeSlotRef::Grid(i) => {
                if hovered {
                    gui.draw_rect(slot.rect, crate::ui::container::SLOT_HIGHLIGHT);
                }
                let Some((_, stack, meta)) = grid.iter().find(|(index, _, _)| *index == i)
                else {
                    continue;
                };
                draw_stack(gui, scale, slot.rect, *stack);
                if hovered && !carrying {
                    tooltip = Some(tooltip_lines_meta(*stack, meta.as_ref()));
                }
            }
            CreativeSlotRef::Player(index) => {
                let stack = c.slot_stack(SlotRef::Player(index), inv);
                if hovered {
                    gui.draw_rect(slot.rect, crate::ui::container::SLOT_HIGHLIGHT);
                }
                draw_stack(gui, scale, slot.rect, stack);
                if hovered && !carrying && !stack.is_empty() {
                    tooltip = Some(tooltip_lines_meta(
                        stack,
                        c.slot_meta(SlotRef::Player(index), inv).as_ref(),
                    ));
                }
            }
            CreativeSlotRef::Destroy => {}
        }
    }

    // Poubelle (« Destroy Item ») : slot `(173, 112)` dont le sprite 18×18 de
    // `tab_inventory.png` est à `(172, 111)`, uniquement sur l'onglet Survival
    // Inventory (`destroyItemSlot`). Highlight du slot et tooltip
    // `inventory.binSlot` indépendants de la pile portée (Vanilla).
    if let Some(destroy) = layout.destroy {
        let hovered = hit(destroy, mouse.0, mouse.1);
        gui.draw_region(
            PANEL_INVENTORY,
            destroy,
            [DESTROY_SPRITE_X, DESTROY_SPRITE_Y, 18.0, 18.0],
            WHITE,
        );
        if hovered {
            gui.draw_rect(
                [
                    destroy[0] + scale,
                    destroy[1] + scale,
                    16.0 * scale,
                    16.0 * scale,
                ],
                crate::ui::container::SLOT_HIGHLIGHT,
            );
            tooltip = Some(vec![TooltipLine::plain(crate::ui::lang_or(
                "inventory.binSlot",
                "Destroy Item",
            ))]);
        }
    }

    // Barre de défilement : curseur 12×15 de `tabs.png`, course 95 px à
    // l'échelle 1 (`i − k − 17`). L'u dépend de `canScroll()` (items > 45) :
    // 232 actif, 244 grisé — jamais du survol.
    if let Some(track) = layout.scrollbar {
        let travel = scroll_travel(track);
        let can_scroll = rows > GRID_ROWS;
        let src_u = if can_scroll { 232.0 } else { 244.0 };
        gui.draw_region(
            TABS_TEXTURE,
            [
                track[0],
                track[1] + travel * fraction,
                SCROLL_THUMB_W * scale,
                SCROLL_THUMB_H * scale,
            ],
            [src_u, 0.0, SCROLL_THUMB_W, SCROLL_THUMB_H],
            WHITE,
        );
    }

    // Item tenu par le curseur de la souris (au-dessus des slots). Vanilla
    // n'affiche aucun tooltip pour la pile portée.
    if !c.cursor.is_empty() {
        let s = 16.0 * scale;
        let rect = [mouse.0 - s / 2.0, mouse.1 - s / 2.0, s, s];
        draw_stack(gui, scale, rect, c.cursor);
    }

    // Compteur de pile du curseur (au-dessus de l'icône).
    if !c.cursor.is_empty() && c.cursor.count > 1 {
        let s = 16.0 * scale;
        draw_stack_count(
            gui,
            scale,
            [mouse.0 - s / 2.0, mouse.1 - s / 2.0, s, s],
            c.cursor.count,
        );
    }

    tooltip
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layout_geometry_matches_panel() {
        let l = creative_layout(CreativeTab::BuildingBlocks, false, 320.0, 240.0, 1.0);
        assert_eq!(
            l.panel,
            [(320.0 - 195.0) / 2.0, (240.0 - 136.0) / 2.0, 195.0, 136.0]
        );
        assert_eq!(l.texture, PANEL_ITEMS);
        assert_eq!(l.title, "Building Blocks");
        assert_eq!(l.title_pos, [62.5 + 8.0, 52.0 + 6.0]);
        // 14 onglets Vanilla : 7 en haut (`top − 28`), 7 en bas (`top + 132`).
        assert_eq!(l.tabs.len(), 14);
        assert_eq!(l.tabs[0], [62.5, 52.0 - 28.0, 26.0, 32.0]);
        // Hotbar (col 5 alignée à droite) et Search (col 6) sur la rangée haute.
        assert_eq!(
            l.tabs[CreativeTab::Hotbar.index()],
            [62.5 + 142.0, 52.0 - 28.0, 26.0, 32.0]
        );
        assert_eq!(
            l.tabs[CreativeTab::AllItems.index()],
            [62.5 + 169.0, 52.0 - 28.0, 26.0, 32.0]
        );
        assert_eq!(l.tabs[6], [62.5, 52.0 + 132.0, 26.0, 32.0]);
        assert_eq!(
            l.tabs[CreativeTab::OpBlocks.index()],
            [62.5 + 142.0, 52.0 + 132.0, 26.0, 32.0]
        );
        assert_eq!(
            l.tabs[CreativeTab::Inventory.index()],
            [62.5 + 169.0, 52.0 + 132.0, 26.0, 32.0]
        );
        // Grille : 45 slots + hotbar.
        let grid: Vec<_> = l
            .slots
            .iter()
            .filter(|s| matches!(s.slot, CreativeSlotRef::Grid(_)))
            .collect();
        assert_eq!(grid.len(), 45);
        assert_eq!(grid[0].rect, [62.5 + 9.0, 52.0 + 18.0, 16.0, 16.0]);
        assert_eq!(
            grid[44].rect,
            [
                62.5 + 9.0 + 8.0 * 18.0,
                52.0 + 18.0 + 4.0 * 18.0,
                16.0,
                16.0
            ]
        );
        let hotbar: Vec<_> = l
            .slots
            .iter()
            .filter(|s| matches!(s.slot, CreativeSlotRef::Player(0)))
            .collect();
        assert_eq!(hotbar.len(), 1);
        assert_eq!(hotbar[0].rect, [62.5 + 9.0, 52.0 + 112.0, 16.0, 16.0]);
        assert!(
            l.destroy.is_none(),
            "poubelle seulement sur l'onglet inventaire"
        );
        // La rangée basse commence sous la hotbar du panneau (y+112, 16 px) :
        // aucun chevauchement avec les slots du picker.
        let bottom_tab = l.tabs[CreativeTab::ToolsAndUtilities.index()];
        assert!(bottom_tab[1] >= hotbar[0].rect[1] + hotbar[0].rect[3]);        assert!(l.scrollbar.is_some());
        let track = l.scrollbar.unwrap();
        // `insideScrollbar` : (175, 18) 14×112 (et non 12×110).
        assert_eq!(track, [62.5 + 175.0, 52.0 + 18.0, 14.0, 112.0]);
        assert_eq!(scroll_travel(track), 95.0);
        assert_eq!(l.search, [62.5 + 82.0, 52.0 + 6.0, 80.0, 9.0]);
        // Zones cliquables (`getTabY`) 4 px au-dessus/en dessous des sprites.
        assert_eq!(l.tab_hits[0], [62.5, 52.0 - 32.0, 26.0, 32.0]);
        assert_eq!(
            l.tab_hits[CreativeTab::ToolsAndUtilities.index()],
            [62.5, 52.0 + 136.0, 26.0, 32.0]
        );
        // `getTabX` = 27 × colonne : Combat est en colonne 1 de la rangée basse.
        assert_eq!(
            l.tab_hits[CreativeTab::Combat.index()],
            [62.5 + 27.0, 52.0 + 136.0, 26.0, 32.0]
        );
        // Tooltip (`checkTabHovering`) : +3, 21×27.
        assert_eq!(l.tab_hover[0], [62.5 + 3.0, 52.0 - 32.0 + 3.0, 21.0, 27.0]);
        // Icônes d'onglets : rangée haute +9, rangée basse +7 (`renderTabButton`).
        assert_eq!(tab_icon_offset(CreativeTab::BuildingBlocks), 9.0);
        assert_eq!(tab_icon_offset(CreativeTab::Inventory), 7.0);
        // Sprites : haut v=0/32, bas v=64/96 (le bug historique utilisait la
        // rangée du haut pour les onglets du bas).
        assert_eq!(tab_sprite_v(CreativeTab::BuildingBlocks, false), 0.0);
        assert_eq!(tab_sprite_v(CreativeTab::BuildingBlocks, true), 32.0);
        assert_eq!(tab_sprite_v(CreativeTab::Combat, false), 64.0);
        assert_eq!(tab_sprite_v(CreativeTab::Combat, true), 96.0);
        assert_eq!(tab_sprite_v(CreativeTab::Hotbar, false), 0.0);
        assert_eq!(tab_sprite_v(CreativeTab::OpBlocks, true), 96.0);
        // `getTabX` : colonnes non alignées 0..4, alignées 5/6.
        assert_eq!(tab_x(CreativeTab::BuildingBlocks), 0.0);
        assert_eq!(tab_x(CreativeTab::RedstoneBlocks), 108.0);
        assert_eq!(tab_x(CreativeTab::Hotbar), 142.0);
        assert_eq!(tab_x(CreativeTab::AllItems), 169.0);
        assert_eq!(tab_x(CreativeTab::OpBlocks), 142.0);
        assert_eq!(tab_x(CreativeTab::Inventory), 169.0);
    }

    #[test]
    fn search_background_and_inventory_tab() {
        let l = creative_layout(CreativeTab::AllItems, true, 320.0, 240.0, 1.0);
        assert_eq!(l.texture, PANEL_SEARCH);
        let l = creative_layout(CreativeTab::Inventory, false, 320.0, 240.0, 1.0);
        assert_eq!(l.texture, PANEL_INVENTORY);
        assert!(l.scrollbar.is_none(), "pas de grille d'items");
        assert_eq!(l.title, "Survival Inventory");
        assert_eq!(l.destroy, Some([62.5 + 172.0, 52.0 + 111.0, 18.0, 18.0]));
        // 5 emplacements armure/offhand + 27 + 9.
        assert_eq!(l.slots.len(), 5 + 27 + 9);
        let has = |index: usize| {
            l.slots
                .iter()
                .any(|s| s.slot == CreativeSlotRef::Player(index))
        };
        for index in [36, 37, 38, 39, 40, 0, 9, 35] {
            assert!(has(index), "slot joueur {index}");
        }
        // Hotbar commune.
        let hotbar = l
            .slots
            .iter()
            .find(|s| s.slot == CreativeSlotRef::Player(8))
            .unwrap();
        assert_eq!(
            hotbar.rect,
            [62.5 + 9.0 + 8.0 * 18.0, 52.0 + 112.0, 16.0, 16.0]
        );
    }

    #[test]
    fn hit_tests_cover_tabs_slots_search_destroy() {
        let l = creative_layout(CreativeTab::BuildingBlocks, false, 320.0, 240.0, 1.0);
        let center = |r: [f32; 4]| (r[0] + r[2] / 2.0, r[1] + r[3] / 2.0);
        assert_eq!(
            hit_tab(&l, center(l.tabs[0])),
            Some(CreativeTab::BuildingBlocks)
        );
        assert_eq!(
            hit_tab(&l, center(l.tabs[11])),
            Some(CreativeTab::Inventory)
        );
        assert_eq!(hit_tab(&l, (2.0, 2.0)), None);
        assert_eq!(
            hit_slot(&l, center(l.slots[0].rect)),
            Some(CreativeSlotRef::Grid(0))
        );
        assert_eq!(
            hit_slot(&l, center(l.slots[44].rect)),
            Some(CreativeSlotRef::Grid(44))
        );
        let hotbar0 = l
            .slots
            .iter()
            .find(|s| s.slot == CreativeSlotRef::Player(0))
            .unwrap();
        assert_eq!(
            hit_slot(&l, center(hotbar0.rect)),
            Some(CreativeSlotRef::Player(0))
        );
        let inventory = creative_layout(CreativeTab::Inventory, false, 320.0, 240.0, 1.0);
        assert_eq!(
            hit_slot(&l, center(inventory.destroy.unwrap())),
            None,
            "poubelle inactive hors onglet inventaire"
        );
        assert_eq!(
            hit_slot(&inventory, center(inventory.destroy.unwrap())),
            Some(CreativeSlotRef::Destroy)
        );
        // Poubelle : slot `(173,112)` + marge 1 px = sprite 18×18 à (172,111).
        assert_eq!(
            inventory.destroy,
            Some([62.5 + 172.0, 52.0 + 111.0, 18.0, 18.0])
        );
        assert_eq!(
            hit_slot(&inventory, (62.5 + 172.0, 52.0 + 111.0)),
            Some(CreativeSlotRef::Destroy),
            "coin du sprite"
        );
        assert_eq!(
            hit_slot(&inventory, (62.5 + 171.0, 52.0 + 111.0)),
            None,
            "1 px hors du sprite"
        );
        // Slot Vanilla : icône 16×16 + 1 px de marge (`isHovering(...,16,16)`),
        // soit une hitbox 18×18 ; au-delà de la marge, non.
        let slot0 = l.slots[0].rect;
        assert_eq!(
            hit_slot(&l, (slot0[0] - 1.0, slot0[1] + 8.0)),
            Some(CreativeSlotRef::Grid(0)),
            "1 px dans la marge"
        );
        assert_eq!(
            hit_slot(&l, (slot0[0] - 2.0, slot0[1] + 8.0)),
            None,
            "au-delà de la marge"
        );
        assert_eq!(
            hit_slot(&l, (slot0[0], slot0[1] + 8.0)),
            Some(CreativeSlotRef::Grid(0))
        );
        // Hors slot, mais dans la case voisine vide (pas de faux positif).
        assert_eq!(hit_slot(&l, (l.panel[0] + 2.0, l.panel[1] + 2.0)), None);
        assert!(hit_search(&l, center(l.search)));
        assert!(!hit_search(&l, (2.0, 2.0)));
        // Barre de défilement : 0 en haut, 1 en bas, hors piste sinon.
        let track = l.scrollbar.unwrap();
        let expected = (track[3] / 2.0) / 95.0;
        assert_eq!(scrollbar_fraction(&l, center(track)), Some(expected));
        assert_eq!(scrollbar_fraction(&l, (track[0], track[1])), Some(0.0));
        assert_eq!(
            scrollbar_fraction(&l, (track[0], track[1] + track[3])),
            Some(1.0)
        );
        // Largeur `insideScrollbar` : 14 px (175..189), pas 12.
        assert!(scrollbar_fraction(&l, (track[0] + 13.0, track[1] + 10.0)).is_some());
        assert_eq!(
            scrollbar_fraction(&l, (track[0] + 14.5, track[1] + 10.0)),
            None
        );
        assert_eq!(scrollbar_fraction(&l, (2.0, 2.0)), None);
    }

    /// `checkTabClicked` (`getTabY`) diffère de 4 px du sprite rendu : le bas du
    /// sprite d'un onglet haut n'est **pas** cliquable, et 4 px au-dessus le
    /// sont, comme Vanilla.
    #[test]
    fn tab_click_box_uses_get_tab_y() {
        let l = creative_layout(CreativeTab::BuildingBlocks, false, 320.0, 240.0, 1.0);
        let (left, top) = (l.panel[0], l.panel[1]);
        let tab0 = CreativeTab::BuildingBlocks;
        // Sprite rendu : top−28 .. top+4 ; clic : top−32 .. top.
        assert!(hit_tab(&l, (left + 13.0, top + 2.0)).is_none());
        assert_eq!(
            hit_tab(&l, (left + 13.0, top - 30.0)),
            Some(tab0),
            "zone de clic au-dessus du sprite"
        );
        // Rangée basse : sprite top+132 .. top+164 ; clic top+136 .. top+168.
        let combat = CreativeTab::Combat;
        let x = left + tab_x(combat) + 13.0;
        assert!(hit_tab(&l, (x, top + 134.0)).is_none());
        assert_eq!(
            hit_tab(&l, (x, top + 166.0)),
            Some(combat),
            "zone de clic sous le sprite"
        );
        // Tooltip : `checkTabHovering` = tabX+3, tabY+3, 21×27.
        assert_eq!(hover_tab(&l, (left + 3.0, top - 32.0 + 3.0)), Some(tab0));
        assert!(hover_tab(&l, (left + 1.0, top - 32.0 + 3.0)).is_none());
    }

    /// Les textures de l'inventaire créatif existent dans `assets/` (chargées
    /// dans l'atlas GUI au démarrage).
    #[test]
    fn creative_textures_exist() {
        for file in [
            "tabs.png",
            "tab_items.png",
            "tab_item_search.png",
            "tab_inventory.png",
        ] {
            let path = format!("assets/minecraft/textures/gui/container/creative_inventory/{file}");
            assert!(std::path::Path::new(&path).exists(), "{file} manquant");
        }
        assert_eq!(
            TABS_TEXTURE,
            "minecraft_textures_gui_container_creative_inventory_tabs"
        );
        assert_eq!(
            PANEL_ITEMS,
            "minecraft_textures_gui_container_creative_inventory_tab_items"
        );
    }
}
