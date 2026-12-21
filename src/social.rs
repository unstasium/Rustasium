// social.rs - Écran « Social Interactions » (portage de `SocialInteractionsScreen.java`
// 1.20.1 + `SocialInteractionsPlayerList` / `PlayerEntry` / `PlayerSocialManager`).
//
// Référence : `mcp_reborn/src/main/java/net/minecraft/client/gui/screens/social/`.
// Géométrie Vanilla (unités GUI ; `scale` = pixels par unité GUI) :
//   windowHeight() = max(52, height − 128 − 16)
//   listEnd()      = 80 + windowHeight() − 8
//   marginX()      = (width − 238) / 2 (division entière)
//
// Panneau (`renderBackground`) :
//   x = marginX() + 3, y = 64, 236 × (windowHeight() + 16),
//   `blitNineSliced(social_interactions.png, …, 8, 236, 34, 1, 1)`
//   (bordure 8, sprite source (1,1,236,34)).
//   Loupe : `blit(social_interactions.png, x + 10, 76, 243, 1, 12, 12)`.
//
// Liste (`SocialInteractionsPlayerList`, `ContainerObjectSelectionList`) :
//   super(width, height, 88, listEnd, 36) → x0 = 0, x1 = width, y0 = 88,
//   y1 = listEnd, itemHeight = 36. `getRowWidth()` reste **220** (valeur par
//   défaut d'`AbstractSelectionList` ; `ContainerObjectSelectionList` ne la
//   redéfinit pas), donc `getRowLeft()` = x0 + width/2 − 110 + 2 et
//   `getRowRight()` = rowLeft + 220. Le fond/séparateurs de liste sont
//   désactivés (`setRenderBackground(false)`, `setRenderTopAndBottom(false)`).
//   Scissor : (x0, y0 + 4, x1, y1) → lignes visibles à partir de y = 92.
//   `getRowTop(i)` = y0 + 4 − (int)scroll + i × 36.
//   `getScrollbarPosition()` = width / 2 + 124 (6 px), `getMaxScroll()` =
//   max(0, n × 36 − (y1 − y0 − 4)).
//
// Onglets (`init()`, boutons Vanilla 20 px) : i = rowWidth / 3 = 73, j = rowLeft,
//   k = rowRight :
//     All     : (j,                 45, i, 20)
//     Hidden  : ((j + k − i) / 2 + 1, 45, i, 20)
//     Blocked : (k − i + 1,         45, i, 20)
//   Le libellé de la page active est souligné (`TAB_*_SELECTED`).
//
// Champ de recherche (`EditBox`, bordé) : (marginX() + 29, 75, 198, 13),
//   maxLength 16, texte blanc, hint `gui.socialInteractions.search_hint`
//   italique gris quand vide et non focalisé.
//
// `PlayerEntry.render` : fond BG_FILL 0xFF4A4A4A (0xFF303030 si retiré /
//   masqué / bloqué), tête 24×24 à left + 4, top + (32 − 24) / 2 = top + 4
//   (PlayerFaceRenderer : base (8,8) puis chapeau (40,8)), nom à left + 32.
//   Sans statut : y = top + (32 − 9) / 2 = top + 11 ; avec statut : nom à
//   top + (32 − 18) / 2 = top + 7 et statut à top + 19. Boutons 20×20 :
//   masquer/afficher à left + width − 48, signaler à left + width − 24,
//   y = top + (32 − 20) / 2 = top + 6.
//
// Liste vide (`render`) : EMPTY_SEARCH si recherche non vide, sinon
//   EMPTY_HIDDEN / EMPTY_BLOCKED selon la page, centré à (width / 2,
//   (72 + listEnd) / 2). La page All vide n'affiche rien (Vanilla).
//
// Bouton « Manage with Microsoft account » (`blocking_hint`) visible sur la
//   page Blocked : largeur = font.width + 40, x = (width − l) / 2 + 3,
//   y = 64 + windowHeight().
//
// Non porté : backend multijoueur / `PlayerInfo` / skins distants, chat log
// signé, `PlayerSocialManager` en ligne (`UserApiService.isBlockedPlayer`),
// `ChatReportScreen` et `ConfirmLinkScreen` (le bouton de blocage est donc
// désactivé hors multijoueur, comme demandé). Aucune action réseau n'est
// simulée : `hide/show` ne touche que le filtre local de l'écran.

use std::collections::HashSet;

use crate::menu::{draw_button_labeled, draw_dirt_background, draw_ingame_gradient, hit};
use crate::minecraft_data::lang;
use crate::render::gui::{GuiRenderer, WHITE};

/// Texture du panneau et des icônes masquer/afficher (`social_interactions.png`).
pub const SOCIAL_TEXTURE: &str = "minecraft_textures_gui_social_interactions";
/// Texture du bouton « signaler » (`report_button.png`).
pub const REPORT_TEXTURE: &str = "minecraft_textures_gui_report_button";
/// Texture des boutons d'onglet (`widgets.png`).
pub const WIDGETS_TEXTURE: &str = "minecraft_textures_gui_widgets";

/// 0xFF4A4A4A (`PlayerEntry.BG_FILL`) : fond d'une ligne normale.
const BG_FILL: [f32; 4] = [74.0 / 255.0, 74.0 / 255.0, 74.0 / 255.0, 1.0];
/// 0xFF303030 (`PlayerEntry.BG_FILL_REMOVED`) : ligne retirée / hors-ligne.
const BG_FILL_REMOVED: [f32; 4] = [48.0 / 255.0, 48.0 / 255.0, 48.0 / 255.0, 1.0];
/// 0xFFAAAAAA (ChatFormatting.GRAY) : hints et messages « liste vide ».
const GRAY: [f32; 4] = [0.667, 0.667, 0.667, 1.0];
/// 0x8CFFFFFF (`PlayerEntry.PLAYER_STATUS_COLOR`).
const STATUS_COLOR: [f32; 4] = [1.0, 1.0, 1.0, 140.0 / 255.0];
/// 0xBE000000 (`PlayerEntry.SKIN_SHADE`) : voile de la tête hors-ligne.
const SKIN_SHADE: [f32; 4] = [0.0, 0.0, 0.0, 190.0 / 255.0];
/// 0xFFD0D0D0 : curseur de l'`EditBox` (`-3092272`).
const CURSOR: [f32; 4] = [208.0 / 255.0, 208.0 / 255.0, 208.0 / 255.0, 1.0];
/// 0xFFA0A0A0 : bordure non focalisée de l'`EditBox` (`-6250336`).
const BORDER_IDLE: [f32; 4] = [160.0 / 255.0, 160.0 / 255.0, 160.0 / 255.0, 1.0];

/// `SocialInteractionsScreen.BG_BORDER_SIZE`.
pub const BG_BORDER_SIZE: i32 = 8;
/// `SocialInteractionsScreen.BG_WIDTH`.
pub const BG_WIDTH: i32 = 236;
/// `SocialInteractionsScreen.MARGIN_Y`.
pub const MARGIN_Y: i32 = 64;
/// `SocialInteractionsScreen.SEARCH_START`.
pub const SEARCH_START: i32 = 72;
/// `SocialInteractionsScreen.LIST_START`.
pub const LIST_START: i32 = 88;
/// `SocialInteractionsScreen.IMAGE_WIDTH`.
pub const IMAGE_WIDTH: i32 = 238;
/// `SocialInteractionsPlayerList` itemHeight.
pub const ITEM_HEIGHT: i32 = 36;
/// Hauteur réellement rendue d'une ligne : `itemHeight − 4` (`renderList`).
pub const ROW_RENDER_HEIGHT: i32 = 32;
/// `SocialInteractionsScreen.SEARCH_HEIGHT`.
pub const SEARCH_HEIGHT: i32 = 13;
/// `SocialInteractionsScreen.BUTTON_HEIGHT`.
pub const BUTTON_HEIGHT: i32 = 20;
/// `getRowWidth()` par défaut d'`AbstractSelectionList` (non redéfini).
pub const ROW_WIDTH: i32 = 220;
/// y des onglets (`bounds(…, 45, i, 20)`).
pub const TAB_Y: i32 = 45;
/// Longueur maximale du champ de recherche (`setMaxLength(16)`).
pub const SEARCH_MAX_LEN: usize = 16;

pub const TAB_ALL: usize = 0;
pub const TAB_HIDDEN: usize = 1;
pub const TAB_BLOCKED: usize = 2;

/// Traduction en_us avec repli si `language.json` n'est pas chargé.
fn tr(key: &str, fallback: &'static str) -> &'static str {
    let s = lang(key);
    if s.is_empty() {
        fallback
    } else {
        s
    }
}

/// `SocialInteractionsScreen.windowHeight()`.
pub fn window_height(gh: f32) -> i32 {
    (gh as i32 - 128 - 16).max(52)
}

/// `SocialInteractionsScreen.listEnd()`.
pub fn list_end(gh: f32) -> i32 {
    80 + window_height(gh) - 8
}

/// `SocialInteractionsScreen.marginX()`.
pub fn margin_x(gw: f32) -> i32 {
    (gw as i32 - IMAGE_WIDTH) / 2
}

/// Titre de l'écran (`gui.socialInteractions.title`) — narration uniquement.
pub fn screen_title() -> &'static str {
    tr("gui.socialInteractions.title", "Social Interactions")
}

/// Libellé d'un onglet (0 = All, 1 = Hidden, 2 = Blocked).
pub fn tab_label(tab: usize) -> &'static str {
    match tab {
        1 => tr("gui.socialInteractions.tab_hidden", "Hidden"),
        2 => tr("gui.socialInteractions.tab_blocked", "Blocked"),
        _ => tr("gui.socialInteractions.tab_all", "All"),
    }
}

/// Hint du champ de recherche (`gui.socialInteractions.search_hint`).
pub fn search_hint() -> &'static str {
    tr("gui.socialInteractions.search_hint", "Search...")
}

/// Message « aucun joueur trouvé » (`gui.socialInteractions.search_empty`).
pub fn empty_search() -> &'static str {
    tr(
        "gui.socialInteractions.search_empty",
        "Couldn't find any players with that name",
    )
}

/// Message de la page Hidden vide (`gui.socialInteractions.empty_hidden`).
pub fn empty_hidden() -> &'static str {
    tr(
        "gui.socialInteractions.empty_hidden",
        "No players hidden in chat",
    )
}

/// Message de la page Blocked vide (`gui.socialInteractions.empty_blocked`).
pub fn empty_blocked() -> &'static str {
    tr(
        "gui.socialInteractions.empty_blocked",
        "No blocked players in chat",
    )
}

/// `multiplayer.socialInteractions.not_available` (action bar hors multijoueur).
pub fn not_available() -> &'static str {
    tr(
        "multiplayer.socialInteractions.not_available",
        "Social Interactions are only available in Multiplayer worlds",
    )
}

/// `gui.socialInteractions.blocking_hint` (« Manage with Microsoft account »).
pub fn blocking_hint() -> &'static str {
    tr(
        "gui.socialInteractions.blocking_hint",
        "Manage with Microsoft account",
    )
}

/// Statut d'une ligne (`PlayerEntry.getStatusComponent`).
pub fn status_label(hidden: bool, blocked: bool, offline: bool) -> Option<&'static str> {
    match (blocked, hidden, offline) {
        (true, _, true) => Some(tr(
            "gui.socialInteractions.status_blocked_offline",
            "Blocked - Offline",
        )),
        (_, true, true) => Some(tr(
            "gui.socialInteractions.status_hidden_offline",
            "Hidden - Offline",
        )),
        (true, _, false) => Some(tr("gui.socialInteractions.status_blocked", "Blocked")),
        (_, true, false) => Some(tr("gui.socialInteractions.status_hidden", "Hidden")),
        (_, _, true) => Some(tr("gui.socialInteractions.status_offline", "Offline")),
        _ => None,
    }
}

/// `AbstractSelectionList.getMaxScroll()` pour la liste sociale.
pub fn max_scroll(n_players: usize, gh: f32) -> f64 {
    let inner = (list_end(gh) - LIST_START) - 4;
    ((n_players as i32) * ITEM_HEIGHT - inner).max(0) as f64
}

/// Joueur affiché par l'écran. Les identités Vanilla (`UUID`, `PlayerInfo`,
/// skin distant) n'existent pas dans ce moteur : le nom sert de clé stable
/// (tri, `PlayerSocialManager` local).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SocialPlayer {
    pub name: String,
    /// `PlayerInfo != null` (faux = entrée « Offline » issue du chat log).
    pub online: bool,
    /// Le joueur local (`Minecraft.player.getUUID()`), trié en premier.
    pub is_self: bool,
    /// `PlayerSocialManager.isBlocked` (toujours faux sans backend réseau).
    pub blocked: bool,
    /// `PlayerEntry.playerReportable` (chat vérifiable).
    pub reportable: bool,
    /// `PlayerEntry.hasRecentMessages`.
    pub recent_messages: bool,
}

impl SocialPlayer {
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            online: true,
            is_self: false,
            blocked: false,
            reportable: false,
            recent_messages: false,
        }
    }

    pub fn self_player(name: impl Into<String>) -> Self {
        Self {
            is_self: true,
            ..Self::new(name)
        }
    }

    pub fn offline(name: impl Into<String>) -> Self {
        Self {
            online: false,
            ..Self::new(name)
        }
    }
}

/// `PlayerSocialManager` local : seuls les couples cacher/afficher sont portés
/// (les blocages viennent d'`UserApiService` et n'existent pas hors-ligne).
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct PlayerSocialManager {
    hidden: HashSet<String>,
}

impl PlayerSocialManager {
    pub fn hide_player(&mut self, name: &str) {
        self.hidden.insert(name.to_string());
    }

    pub fn show_player(&mut self, name: &str) {
        self.hidden.remove(name);
    }

    pub fn is_hidden(&self, name: &str) -> bool {
        self.hidden.contains(name)
    }

    pub fn hidden_players(&self) -> &HashSet<String> {
        &self.hidden
    }

    pub fn should_hide_message_from(&self, name: &str) -> bool {
        self.is_hidden(name)
    }
}

/// Classe d'un nom pour `sortPlayerEntries` (premier caractère `_`, lettre ou
/// chiffre → 0, sinon 1).
fn name_rank(name: &str) -> u8 {
    match name.chars().next() {
        Some(c) if c == '_' || c.is_ascii_alphabetic() || c.is_ascii_digit() => 0,
        _ => 1,
    }
}

/// `SocialInteractionsPlayerList.sortPlayerEntries` (sans les notions de
/// version 2 / brouillon de signalement, absentes du moteur) :
/// soi-même d'abord, puis noms « normaux », puis ordre alphabétique insensible
/// à la casse.
pub fn sort_indices(players: &[SocialPlayer], indices: &mut [usize]) {
    indices.sort_by(|&a, &b| {
        let pa = &players[a];
        let pb = &players[b];
        (!pa.is_self, name_rank(&pa.name), pa.name.to_lowercase())
            .cmp(&(!pb.is_self, name_rank(&pb.name), pb.name.to_lowercase()))
    });
}

/// Indices des joueurs visibles pour un onglet et un filtre de recherche.
/// `filter` doit déjà être en minuscules (`checkSearchStringUpdate`).
pub fn visible_players(
    players: &[SocialPlayer],
    tab: usize,
    filter: &str,
    manager: &PlayerSocialManager,
) -> Vec<usize> {
    let mut out: Vec<usize> = players
        .iter()
        .enumerate()
        .filter(|(_, p)| match tab {
            TAB_HIDDEN => manager.is_hidden(&p.name),
            TAB_BLOCKED => p.online && p.blocked,
            _ => p.online,
        })
        .filter(|(_, p)| filter.is_empty() || p.name.to_lowercase().contains(filter))
        .map(|(i, _)| i)
        .collect();
    sort_indices(players, &mut out);
    out
}

/// Message « liste vide » de `render()` (None pour une page All vide).
pub fn empty_message(tab: usize, filter: &str) -> Option<&'static str> {
    if !filter.is_empty() {
        Some(empty_search())
    } else if tab == TAB_HIDDEN {
        Some(empty_hidden())
    } else if tab == TAB_BLOCKED {
        Some(empty_blocked())
    } else {
        None
    }
}

/// Layout de `SocialInteractionsScreen` (rects en pixels = GUI × `scale`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SocialInteractionsLayout {
    /// Panneau `social_interactions.png` : (marginX()+3, 64, 236, windowHeight+16).
    pub panel: [f32; 4],
    /// Les 3 onglets (All, Hidden, Blocked), boutons Vanilla 20 px.
    pub tabs: [[f32; 4]; 3],
    /// `EditBox` de recherche (198×13).
    pub search: [f32; 4],
    /// Loupe du panneau (12×12).
    pub search_icon: [f32; 4],
    /// Zone de liste [x0, y0, width, listEnd − 88].
    pub list: [f32; 4],
    /// x du contenu des lignes : `getRowLeft()`.
    pub row_left: f32,
    /// Largeur des lignes : `getRowWidth()` = 220.
    pub row_width: f32,
    /// y (px) du message « liste vide » : (72 + listEnd) / 2.
    pub empty_y: f32,
    /// x de la scrollbar : `getScrollbarPosition()` = width / 2 + 124.
    pub scrollbar_x: f32,
    /// x (GUI) = marginX() + 3, pour le panneau et le bouton de blocage.
    pub panel_x: f32,
    pub panel_y: f32,
    /// Bas du panneau (GUI) : 64 + windowHeight() + 16.
    pub panel_bottom: f32,
}

/// Reproduit `SocialInteractionsScreen.init()` et la construction de
/// `SocialInteractionsPlayerList` (y0 = 88, y1 = listEnd, pas 36).
pub fn social_interactions_layout(gw: f32, gh: f32, scale: f32) -> SocialInteractionsLayout {
    let w = gw as i32;
    let r = |x: i32, y: i32, w: i32, h: i32| {
        [
            x as f32 * scale,
            y as f32 * scale,
            w as f32 * scale,
            h as f32 * scale,
        ]
    };

    let wh = window_height(gh);
    let le = list_end(gh);
    let row_left = w / 2 - ROW_WIDTH / 2 + 2;
    let row_right = row_left + ROW_WIDTH;
    let tab_w = ROW_WIDTH / 3;
    let tabs = [
        r(row_left, TAB_Y, tab_w, BUTTON_HEIGHT),
        r((row_left + row_right - tab_w) / 2 + 1, TAB_Y, tab_w, BUTTON_HEIGHT),
        r(row_right - tab_w + 1, TAB_Y, tab_w, BUTTON_HEIGHT),
    ];
    let panel_x = margin_x(gw) + 3;

    SocialInteractionsLayout {
        panel: r(panel_x, MARGIN_Y, BG_WIDTH, wh + 16),
        tabs,
        search: r(margin_x(gw) + 29, 75, 198, SEARCH_HEIGHT),
        search_icon: r(margin_x(gw) + 3 + 10, 76, 12, 12),
        list: r(0, LIST_START, w, le - LIST_START),
        row_left: row_left as f32 * scale,
        row_width: ROW_WIDTH as f32 * scale,
        empty_y: ((SEARCH_START + le) / 2) as f32 * scale,
        scrollbar_x: (w / 2 + 124) as f32 * scale,
        panel_x: panel_x as f32,
        panel_y: MARGIN_Y as f32,
        panel_bottom: (MARGIN_Y + wh + 16) as f32,
    }
}

/// Rect du bouton « Manage with Microsoft account » (`init()` : l =
/// font.width(BLOCKING_HINT) + 40, i1 = 64 + windowHeight()).
pub fn blocking_hint_rect(gw: f32, gh: f32, scale: f32, label_width_gui: i32) -> [f32; 4] {
    let l = label_width_gui + 40;
    let x = (gw as i32 - l) / 2 + 3;
    let y = MARGIN_Y + window_height(gh);
    [
        x as f32 * scale,
        y as f32 * scale,
        l as f32 * scale,
        BUTTON_HEIGHT as f32 * scale,
    ]
}

/// Coupe un rect (px) contre la zone visible de la liste — équivalent du scissor
/// `enableScissor(x0, y0 + 4, x1, y1)` (pas de scissor par quad dans le moteur).
fn clip_rect(rect: [f32; 4], clip: [f32; 4]) -> Option<[f32; 4]> {
    let x0 = rect[0].max(clip[0]);
    let y0 = rect[1].max(clip[1]);
    let x1 = (rect[0] + rect[2]).min(clip[0] + clip[2]);
    let y1 = (rect[1] + rect[3]).min(clip[1] + clip[3]);
    (x1 > x0 && y1 > y0).then_some([x0, y0, x1 - x0, y1 - y0])
}

/// `#getRowTop(i)` en pixels : `y0 + 4 − (int)scroll + i × 36`.
pub fn row_top(scale: f32, index: usize, scroll: f64) -> f32 {
    (LIST_START + 4 - (scroll as i32)) as f32 * scale + index as f32 * ITEM_HEIGHT as f32 * scale
}

/// Rect d'une ligne telle que rendue par `PlayerEntry.render` (hauteur 32).
pub fn row_rect(l: &SocialInteractionsLayout, scale: f32, index: usize, scroll: f64) -> [f32; 4] {
    [
        l.row_left,
        row_top(scale, index, scroll),
        l.row_width,
        ROW_RENDER_HEIGHT as f32 * scale,
    ]
}

/// Rects des trois boutons d'une ligne (masquer, afficher, signaler).
pub fn row_buttons(
    l: &SocialInteractionsLayout,
    scale: f32,
    index: usize,
    scroll: f64,
) -> [[f32; 4]; 3] {
    let top = row_top(scale, index, scroll);
    let y = top + ((ROW_RENDER_HEIGHT - BUTTON_HEIGHT) / 2) as f32 * scale;
    let right = l.row_left + l.row_width;
    let button = |x: f32| [x, y, 20.0 * scale, 20.0 * scale];
    [
        button(right - 48.0 * scale),
        button(right - 48.0 * scale),
        button(right - 24.0 * scale),
    ]
}

/// Scrollbar (`AbstractSelectionList.render`) : piste noire + pouce gris.
fn draw_scrollbar(
    gui: &mut GuiRenderer,
    scale: f32,
    l: &SocialInteractionsLayout,
    n: usize,
    scroll: f64,
) {
    let y0 = (l.list[1] / scale) as i32;
    let list_h = (l.list[3] / scale) as i32;
    let max_pos = n as i32 * ITEM_HEIGHT;
    let max_scroll = (max_pos - (list_h - 4)).max(0);
    if max_scroll <= 0 {
        return;
    }
    let mut thumb = ((list_h * list_h) as f32 / max_pos as f32) as i32;
    thumb = thumb.clamp(32, list_h - 8);
    let mut k = (scroll as i32) * (list_h - thumb) / max_scroll + y0;
    if k < y0 {
        k = y0;
    }

    let sx = l.scrollbar_x;
    gui.draw_rect(
        [
            sx,
            y0 as f32 * scale,
            6.0 * scale,
            list_h as f32 * scale,
        ],
        [0.0, 0.0, 0.0, 1.0],
    );
    gui.draw_rect(
        [sx, k as f32 * scale, 6.0 * scale, thumb as f32 * scale],
        [0.501, 0.501, 0.501, 1.0],
    );
    gui.draw_rect(
        [
            sx,
            k as f32 * scale,
            5.0 * scale,
            (thumb - 1).max(1) as f32 * scale,
        ],
        [0.75, 0.75, 0.75, 1.0],
    );
}

/// État nécessaire au dessin et aux hits (Réf. `SocialInteractionsScreen`).
pub struct SocialScreenState<'a> {
    pub tab: usize,
    /// Valeur brute de l'`EditBox` (la comparaison est faite en minuscules).
    pub search: &'a str,
    pub search_focused: bool,
    pub scroll: f64,
    pub players: &'a [SocialPlayer],
    pub manager: &'a PlayerSocialManager,
    /// Multijoueur : sans backend, faux partout (boutons d'action grisés).
    pub multiplayer: bool,
    /// `gui.socialInteractions.server_label.*` déjà formaté (None hors-ligne).
    pub server_label: Option<&'a str>,
    /// `Screen.renderBackground` : niveau chargé → gradient transparent.
    pub in_game: bool,
}

impl SocialScreenState<'_> {
    fn filter(&self) -> String {
        self.search.to_lowercase()
    }
}

/// Résultat d'un clic sur l'écran.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SocialHit {
    Tab(usize),
    Search,
    /// Sélection d'une ligne (`index` dans `players`).
    Row(usize),
    Hide(usize),
    Show(usize),
    Report(usize),
    BlockingHint,
    Scrollbar,
}

/// Hit-test des widgets de l'écran (indices renvoyés dans `players`).
pub fn hit_test(
    l: &SocialInteractionsLayout,
    state: &SocialScreenState,
    scale: f32,
    mouse: (f32, f32),
) -> Option<SocialHit> {
    for (i, rect) in l.tabs.iter().enumerate() {
        if hit(*rect, mouse.0, mouse.1) {
            return Some(SocialHit::Tab(i));
        }
    }
    if hit(l.search, mouse.0, mouse.1) {
        return Some(SocialHit::Search);
    }
    // Le bouton « Manage with Microsoft account » dépend de la largeur de la
    // police : son hit exact est fait par l'appelant via `blocking_hint_rect`.

    let filter = state.filter();
    let visible = visible_players(state.players, state.tab, &filter, state.manager);
    let band = l.list;
    for (row, &idx) in visible.iter().enumerate() {
        let rect = row_rect(l, scale, row, state.scroll);
        let px = (mouse.0, mouse.1);
        if px.1 < band[1] || px.1 > band[1] + band[3] {
            continue;
        }
        let buttons = row_buttons(l, scale, row, state.scroll);
        let player = &state.players[idx];
        let hidden = state.manager.is_hidden(&player.name);
        if hit(buttons[0], px.0, px.1) {
            if state.multiplayer && !player.blocked && hidden {
                return Some(SocialHit::Show(idx));
            }
            if state.multiplayer && !player.is_self && !player.blocked && !hidden {
                return Some(SocialHit::Hide(idx));
            }
        }
        if hit(buttons[1], px.0, px.1)
            && state.multiplayer
            && !player.blocked
            && !player.is_self
            && hidden
        {
            return Some(SocialHit::Show(idx));
        }
        if hit(buttons[2], px.0, px.1)
            && state.multiplayer
            && !player.is_self
            && !player.blocked
            && player.reportable
            && player.recent_messages
        {
            return Some(SocialHit::Report(idx));
        }
        if hit(rect, px.0, px.1) {
            return Some(SocialHit::Row(idx));
        }
    }
    let scrollbar = [l.scrollbar_x, l.list[1], 6.0 * scale, l.list[3]];
    if hit(scrollbar, mouse.0, mouse.1) {
        return Some(SocialHit::Scrollbar);
    }
    None
}

/// Dessine l'`EditBox` de recherche (bordure 1 px, fond noir, texte/hint).
fn draw_search_box(
    gui: &mut GuiRenderer,
    scale: f32,
    rect: [f32; 4],
    text: &str,
    focused: bool,
) {
    let border = if focused { WHITE } else { BORDER_IDLE };
    let x = rect[0];
    let y = rect[1];
    let w = rect[2];
    let h = rect[3];
    // `fill(x−1, y−1, x+w+1, y+h+1, border)` puis intérieur noir.
    gui.draw_rect([x - scale, y - scale, w + 2.0 * scale, h + 2.0 * scale], border);
    gui.draw_rect(rect, [0.0, 0.0, 0.0, 1.0]);

    // Texte : x + 4, y + (height − 8) / 2 = y + 2.
    let tx = x + 4.0 * scale;
    let ty = y + ((SEARCH_HEIGHT - 8) / 2) as f32 * scale;
    if text.is_empty() {
        if !focused {
            gui.draw_text(search_hint(), tx, ty, scale, GRAY);
        }
    } else {
        gui.draw_text(text, tx, ty, scale, WHITE);
    }
    if focused {
        let blink = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis() / 500 % 2)
            .unwrap_or(0)
            == 0;
        if blink {
            let cursor_x = tx + gui.text_width(text, scale);
            gui.draw_rect(
                [cursor_x, y + scale, scale, (SEARCH_HEIGHT - 2) as f32 * scale],
                CURSOR,
            );
        }
    }
}

/// Dessine `SocialInteractionsScreen` complet.
pub fn draw_social_interactions(
    gui: &mut GuiRenderer,
    scale: f32,
    l: &SocialInteractionsLayout,
    state: &SocialScreenState,
    mouse: (f32, f32),
) {
    let (sw, _sh) = gui.screen;

    // `Screen.renderBackground` : niveau chargé → `fillGradient`
    // (`draw_ingame_gradient`), sinon dirt tuilé ; puis panneau nine-slice.
    if state.in_game {
        draw_ingame_gradient(gui);
    } else {
        draw_dirt_background(gui, scale, 0.0);
    }
    gui.draw_nine_sliced(
        SOCIAL_TEXTURE,
        l.panel,
        1.0,
        1.0,
        236.0,
        34.0,
        8.0,
        8.0,
        scale,
        WHITE,
    );
    // Loupe (blit 12×12 depuis (243,1)).
    gui.draw_region(
        SOCIAL_TEXTURE,
        l.search_icon,
        [243.0, 1.0, 12.0, 12.0],
        WHITE,
    );

    // `serverLabel` à (marginX() + 8, 35).
    if let Some(label) = state.server_label {
        gui.draw_text(
            label,
            (margin_x(sw / scale) + 8) as f32 * scale,
            35.0 * scale,
            scale,
            WHITE,
        );
    }

    let filter = state.filter();
    let visible = visible_players(state.players, state.tab, &filter, state.manager);

    if visible.is_empty() {
        if let Some(msg) = empty_message(state.tab, &filter) {
            let mw = gui.text_width(msg, scale);
            gui.draw_text(msg, (sw - mw) / 2.0, l.empty_y, scale, GRAY);
        }
    } else {
        // Fond, tête, nom, statut et boutons de chaque ligne visible.
        let band = l.list;
        for (row, &idx) in visible.iter().enumerate() {
            let rect = row_rect(l, scale, row, state.scroll);
            let Some(clip) = clip_rect(rect, band) else {
                continue;
            };
            let player = &state.players[idx];
            let hidden = state.manager.is_hidden(&player.name);
            let status = status_label(hidden, player.blocked, !player.online);
            let bg = if status.is_some() {
                BG_FILL_REMOVED
            } else {
                BG_FILL
            };
            gui.draw_rect(clip, bg);

            // Tête 24×24 (base + chapeau) à left + 4, top + 4.
            let head = [
                l.row_left + 4.0 * scale,
                rect[1] + 4.0 * scale,
                24.0 * scale,
                24.0 * scale,
            ];
            if let Some(h) = clip_rect(head, band) {
                gui.draw_region(
                    "minecraft_textures_entity_player_wide_steve",
                    h,
                    [8.0, 8.0, 8.0, 8.0],
                    WHITE,
                );
                gui.draw_region(
                    "minecraft_textures_entity_player_wide_steve",
                    h,
                    [40.0, 8.0, 8.0, 8.0],
                    WHITE,
                );
                if !player.online {
                    gui.draw_rect(h, SKIN_SHADE);
                }
            }

            let name_x = l.row_left + 32.0 * scale;
            let (name_y, status_y) = if status.is_some() {
                (rect[1] + 7.0 * scale, rect[1] + 19.0 * scale)
            } else {
                (rect[1] + 11.0 * scale, rect[1] + 19.0 * scale)
            };
            if name_y >= band[1] - 0.01 && name_y + 9.0 * scale <= band[1] + band[3] + 0.01 {
                gui.draw_text_no_shadow(&player.name, name_x, name_y, scale, WHITE);
            }
            if let Some(status) = status {
                if status_y >= band[1] - 0.01 && status_y + 9.0 * scale <= band[1] + band[3] + 0.01 {
                    gui.draw_text_no_shadow(status, name_x, status_y, scale, STATUS_COLOR);
                }
            }

            // Boutons 20×20 : masquer/afficher (social_interactions.png) et
            // signaler (report_button.png). `PlayerEntry` ne crée aucun enfant
            // pour soi-même ni pour un joueur bloqué (children vide) ; hors
            // multijoueur, les boutons restants sont grisés.
            let buttons = row_buttons(l, scale, row, state.scroll);
            let has_actions = !player.is_self && !player.blocked;
            if let (true, Some(hide)) = (has_actions, clip_rect(buttons[0], band)) {
                let enabled = state.multiplayer && !player.is_self && !player.blocked;
                let shown = hidden;
                let hovered = enabled && hit(buttons[0], mouse.0, mouse.1);
                let color = if enabled { WHITE } else { [0.35, 0.35, 0.35, 1.0] };
                let v = if hovered { 58.0 } else { 38.0 };
                if shown && enabled {
                    // `showButton` : sprite à (20, 38).
                    gui.draw_region(
                        SOCIAL_TEXTURE,
                        hide,
                        [20.0, v, 20.0, 20.0],
                        color,
                    );
                } else {
                    gui.draw_region(SOCIAL_TEXTURE, hide, [0.0, v, 20.0, 20.0], color);
                }
            }
            if let (true, Some(report)) = (has_actions, clip_rect(buttons[2], band)) {
                let enabled = state.multiplayer
                    && !player.is_self
                    && !player.blocked
                    && player.reportable
                    && player.recent_messages;
                let hovered = enabled && hit(buttons[2], mouse.0, mouse.1);
                let v = if !enabled {
                    40.0
                } else if hovered {
                    20.0
                } else {
                    0.0
                };
                gui.draw_region(REPORT_TEXTURE, report, [0.0, v, 20.0, 20.0], WHITE);
            }
        }
        draw_scrollbar(gui, scale, l, visible.len(), state.scroll);
    }

    // Champ de recherche (avant `super.render`, comme `searchBox.render`).
    draw_search_box(gui, scale, l.search, state.search, state.search_focused);

    // Onglets : `Button.builder(...).bounds(..., 20)` → style widgets.png,
    // libellé souligné pour la page active.
    for (k, rect) in l.tabs.iter().enumerate() {
        let hovered = hit(*rect, mouse.0, mouse.1);
        gui.draw_button_state(*rect, false, hovered, scale);
        let label = tab_label(k);
        let tw = gui.text_width(label, scale);
        let tx = rect[0] + (rect[2] - tw) / 2.0;
        let ty = rect[1] + (((BUTTON_HEIGHT as f32 - 9.0) / 2.0).floor() + 1.0) * scale;
        gui.draw_text(label, tx, ty, scale, WHITE);
        if k == state.tab {
            gui.draw_rect([tx, ty + 9.5 * scale, tw, scale], WHITE);
        }
    }

    // « Manage with Microsoft account » sur la page Blocked (bouton désactivé
    // hors multijoueur : aucune ouverture de navigateur n'est simulée).
    if state.tab == TAB_BLOCKED {
        let label = blocking_hint();
        let lw = (gui.text_width(label, scale) / scale) as i32;
        let rect = blocking_hint_rect(sw / scale, _sh / scale, scale, lw);
        // Le bouton n'est réellement visible/actif qu'en multijoueur (Vanilla).
        draw_button_labeled(
            gui,
            rect,
            label,
            state.multiplayer && hit(rect, mouse.0, mouse.1),
            !state.multiplayer,
            scale,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn manager(hidden: &[&str]) -> PlayerSocialManager {
        let mut m = PlayerSocialManager::default();
        for h in hidden {
            m.hide_player(h);
        }
        m
    }

    fn players() -> Vec<SocialPlayer> {
        vec![
            SocialPlayer::self_player("Player"),
            SocialPlayer::new("alice"),
            SocialPlayer::new("Bob"),
            SocialPlayer::offline("carol"),
            SocialPlayer {
                blocked: true,
                ..SocialPlayer::new("dave")
            },
        ]
    }

    #[test]
    fn layout_320x240_matches_vanilla() {
        // windowHeight = max(52, 240−128−16) = 96 ; listEnd = 80+96−8 = 168.
        assert_eq!(window_height(240.0), 96);
        assert_eq!(list_end(240.0), 168);
        assert_eq!(margin_x(320.0), 41);

        let l = social_interactions_layout(320.0, 240.0, 1.0);
        // Panneau : (41+3, 64, 236, 96+16).
        assert_eq!(l.panel, [44.0, 64.0, 236.0, 112.0]);
        assert_eq!(l.panel_x, 44.0);
        assert_eq!(l.panel_bottom, 176.0);
        // getRowWidth = 220 → rowLeft = 320/2 − 110 + 2 = 52, right = 272.
        // Onglets i = 73 : All (52,45), Hidden ((52+272−73)/2+1=126,45),
        // Blocked (272−73+1=200,45).
        assert_eq!(l.tabs[0], [52.0, 45.0, 73.0, 20.0]);
        assert_eq!(l.tabs[1], [126.0, 45.0, 73.0, 20.0]);
        assert_eq!(l.tabs[2], [200.0, 45.0, 73.0, 20.0]);
        // Recherche : (41+29, 75, 198, 13) ; loupe (44+10, 76, 12, 12).
        assert_eq!(l.search, [70.0, 75.0, 198.0, 13.0]);
        assert_eq!(l.search_icon, [54.0, 76.0, 12.0, 12.0]);
        // Liste (0,88,320,80) ; rowLeft 52, rowWidth 220.
        assert_eq!(l.list, [0.0, 88.0, 320.0, 80.0]);
        assert_eq!(l.row_left, 52.0);
        assert_eq!(l.row_width, 220.0);
        // Vide : (72+168)/2 = 120. Scrollbar : 160+124 = 284.
        assert_eq!(l.empty_y, 120.0);
        assert_eq!(l.scrollbar_x, 284.0);
        // Bouton de blocage : l = width + 40, x = (320−l)/2+3, y = 64+96 = 160.
        let bh = blocking_hint_rect(320.0, 240.0, 1.0, 100);
        assert_eq!(bh, [93.0, 160.0, 140.0, 20.0]);

        // Scale 2 : tout double (gw/gh restent en GUI).
        let s2 = social_interactions_layout(320.0, 240.0, 2.0);
        assert_eq!(s2.panel, [88.0, 128.0, 472.0, 224.0]);
        assert_eq!(s2.tabs[0], [104.0, 90.0, 146.0, 40.0]);
        assert_eq!(s2.search, [140.0, 150.0, 396.0, 26.0]);
        assert_eq!(s2.list, [0.0, 176.0, 640.0, 160.0]);
        assert_eq!(s2.empty_y, 240.0);
    }

    #[test]
    fn row_geometry_matches_player_entry() {
        let l = social_interactions_layout(320.0, 240.0, 1.0);
        // getRowTop(0) = 88 + 4 = 92 ; hauteur rendue 32 (itemHeight − 4).
        assert_eq!(row_rect(&l, 1.0, 0, 0.0), [52.0, 92.0, 220.0, 32.0]);
        // Tête à left+4, top+4 ; nom à top+11.
        // Boutons : x = left+width−48 = 224, y = top+6 = 98.
        let b = row_buttons(&l, 1.0, 0, 0.0);
        assert_eq!(b[0], [224.0, 98.0, 20.0, 20.0]);
        assert_eq!(b[1], [224.0, 98.0, 20.0, 20.0]);
        assert_eq!(b[2], [248.0, 98.0, 20.0, 20.0]);
        // Décalage de scroll tronqué : (int)3.9 = 3 → top 89.
        assert_eq!(row_top(1.0, 0, 3.9), 89.0);
        assert_eq!(row_top(1.0, 1, 0.0), 128.0);
    }

    #[test]
    fn tabs_filter_and_search() {
        let players = players();
        let m = manager(&["alice"]);
        // All : tous les joueurs en ligne (même masqués/bloqués), triés :
        // soi d'abord, puis noms alphabétiques insensibles à la casse.
        let all = visible_players(&players, TAB_ALL, "", &m);
        let names: Vec<&str> = all.iter().map(|&i| players[i].name.as_str()).collect();
        assert_eq!(names, ["Player", "alice", "Bob", "dave"]);
        // Hidden : seulement les masqués.
        let hidden = visible_players(&players, TAB_HIDDEN, "", &m);
        assert_eq!(hidden, vec![1]);
        // Blocked : joueurs en ligne bloqués.
        let blocked = visible_players(&players, TAB_BLOCKED, "", &m);
        assert_eq!(blocked, vec![4]);
        // Recherche insensible à la casse.
        let search = visible_players(&players, TAB_ALL, "bo", &m);
        assert_eq!(search, vec![2]);
        // Offline n'apparaît pas dans All (pas d'entrée PlayerInfo).
        assert!(!visible_players(&players, TAB_ALL, "carol", &m).contains(&3));
    }

    #[test]
    fn empty_messages_follow_page_and_search() {
        assert_eq!(empty_message(TAB_ALL, ""), None);
        assert_eq!(empty_message(TAB_HIDDEN, ""), Some(empty_hidden()));
        assert_eq!(empty_message(TAB_BLOCKED, ""), Some(empty_blocked()));
        assert_eq!(empty_message(TAB_ALL, "zz"), Some(empty_search()));
        assert_eq!(empty_message(TAB_HIDDEN, "zz"), Some(empty_search()));
    }

    #[test]
    fn status_labels_priority() {
        assert_eq!(status_label(false, false, false), None);
        assert_eq!(
            status_label(false, false, true),
            Some(tr("gui.socialInteractions.status_offline", "Offline"))
        );
        assert_eq!(
            status_label(true, false, false),
            Some(tr("gui.socialInteractions.status_hidden", "Hidden"))
        );
        assert_eq!(
            status_label(false, true, false),
            Some(tr("gui.socialInteractions.status_blocked", "Blocked"))
        );
        // Blocked a priorité sur Hidden, et `_offline` sur les deux.
        assert_eq!(
            status_label(true, true, false),
            Some(tr("gui.socialInteractions.status_blocked", "Blocked"))
        );
        assert_eq!(
            status_label(true, true, true),
            Some(tr(
                "gui.socialInteractions.status_blocked_offline",
                "Blocked - Offline"
            ))
        );
    }

    #[test]
    fn max_scroll_matches_vanilla() {
        // inner = (168−88) − 4 = 76 ; 2 lignes = 72 → 0 ; 3 lignes = 108 → 32.
        assert_eq!(max_scroll(0, 240.0), 0.0);
        assert_eq!(max_scroll(2, 240.0), 0.0);
        assert_eq!(max_scroll(3, 240.0), 32.0);
    }

    #[test]
    fn hit_test_tabs_search_and_rows() {
        let l = social_interactions_layout(320.0, 240.0, 1.0);
        let players = players();
        let m = manager(&[]);
        let state = SocialScreenState {
            tab: TAB_ALL,
            search: "",
            search_focused: false,
            scroll: 0.0,
            players: &players,
            manager: &m,
            multiplayer: false,
            server_label: None,
            in_game: true,
        };
        assert_eq!(hit_test(&l, &state, 1.0, (60.0, 50.0)), Some(SocialHit::Tab(0)));
        assert_eq!(hit_test(&l, &state, 1.0, (130.0, 50.0)), Some(SocialHit::Tab(1)));
        assert_eq!(hit_test(&l, &state, 1.0, (210.0, 50.0)), Some(SocialHit::Tab(2)));
        assert_eq!(hit_test(&l, &state, 1.0, (75.0, 80.0)), Some(SocialHit::Search));
        // Première ligne : Player à top 92 ; boutons grisés hors multi → Row.
        assert_eq!(hit_test(&l, &state, 1.0, (100.0, 100.0)), Some(SocialHit::Row(0)));
        // Hors liste → None.
        assert_eq!(hit_test(&l, &state, 1.0, (10.0, 200.0)), None);
    }

    #[test]
    fn hit_test_hide_show_report_multiplayer() {
        let l = social_interactions_layout(320.0, 240.0, 1.0);
        let mut players = vec![
            SocialPlayer::self_player("Player"),
            SocialPlayer {
                reportable: true,
                recent_messages: true,
                ..SocialPlayer::new("alice")
            },
        ];
        let mut m = PlayerSocialManager::default();
        let state = SocialScreenState {
            tab: TAB_ALL,
            search: "",
            search_focused: false,
            scroll: 0.0,
            players: &players,
            manager: &m,
            multiplayer: true,
            server_label: None,
            in_game: true,
        };
        // Ligne 0 = Player (self) : boutons inactifs.
        assert_eq!(hit_test(&l, &state, 1.0, (230.0, 100.0)), Some(SocialHit::Row(0)));
        // Ligne 1 = alice : masquer (x 224..244, y 134..154).
        assert_eq!(
            hit_test(&l, &state, 1.0, (230.0, 140.0)),
            Some(SocialHit::Hide(1))
        );
        assert_eq!(
            hit_test(&l, &state, 1.0, (254.0, 140.0)),
            Some(SocialHit::Report(1))
        );
        // Masquée : le même bouton devient « afficher ».
        drop(state);
        m.hide_player("alice");
        let state = SocialScreenState {
            tab: TAB_ALL,
            search: "",
            search_focused: false,
            scroll: 0.0,
            players: &players,
            manager: &m,
            multiplayer: true,
            server_label: None,
            in_game: true,
        };
        assert_eq!(
            hit_test(&l, &state, 1.0, (230.0, 140.0)),
            Some(SocialHit::Show(1))
        );
        drop(state);
        players[1].blocked = true;
        let state = SocialScreenState {
            tab: TAB_ALL,
            search: "",
            search_focused: false,
            scroll: 0.0,
            players: &players,
            manager: &m,
            multiplayer: true,
            server_label: None,
            in_game: true,
        };
        // Bloqué : plus d'action de masquage.
        assert_eq!(hit_test(&l, &state, 1.0, (230.0, 140.0)), Some(SocialHit::Row(1)));
    }

    #[test]
    fn manager_hide_show() {
        let mut m = PlayerSocialManager::default();
        assert!(!m.should_hide_message_from("alice"));
        m.hide_player("alice");
        assert!(m.is_hidden("alice"));
        assert!(m.should_hide_message_from("alice"));
        assert_eq!(m.hidden_players().len(), 1);
        m.show_player("alice");
        assert!(!m.is_hidden("alice"));
    }

    #[test]
    fn layout_clamps_window_height() {
        // height − 144 négatif → 52 ; listEnd = 80+52−8 = 124.
        assert_eq!(window_height(100.0), 52);
        assert_eq!(list_end(100.0), 124);
        let l = social_interactions_layout(320.0, 100.0, 1.0);
        assert_eq!(l.list, [0.0, 88.0, 320.0, 36.0]);
    }
}
