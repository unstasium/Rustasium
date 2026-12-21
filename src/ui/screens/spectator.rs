// ui/screens/spectator.rs — menu spectateur (`SpectatorMenu` + `SpectatorGui`).
//
// Porté de `net.minecraft.client.gui.spectator.SpectatorMenu`,
// `.../categories/{TeleportToPlayerMenuCategory,TeleportToTeamMenuCategory,
// SpectatorPage}`, `.../PlayerMenuItem` et du rendu
// `net.minecraft.client.gui.components.spectator.SpectatorGui` (1.20.1).
//
// Vanilla l'ouvre avec le clic molette (`MouseHandler` l.111 →
// `onMouseMiddleClick`), le fait défiler avec la molette (`onMouseScrolled`) et
// le pilote avec les touches 1..9 (`Minecraft.handleKeybinds` l.1841 →
// `onHotbarSelected`). `SpectatorGui`/`SpectatorMenu` n'ont **aucun**
// `keyPressed` : pas de flèches, d'Entrée/Espace ni d'Échap. Le menu ne se
// ferme que par « Close » (ou par fondu après 5 s) ; Échap ouvre le menu pause
// comme dans Vanilla.
//
// Géométrie exacte (unités GUI, avant `scale`) :
//   * barre : `widgets.png` (0, 0, 182, 22) à `(guiW/2 − 91, guiH − 22·alpha)` ;
//   * sélection : (0, 22, 24, 22) à `(guiW/2 − 92 + slot·20, barreY − 1)` ;
//   * 9 slots : icône 16×16 à `(guiW/2 − 90 + slot·20 + 2, barreY + 3)` ;
//   * contenu : page 0 → 7 éléments (slots 0..6) ; pages suivantes → 6
//     éléments (slots 1..6), slot 0 = page précédente, slot 7 = page suivante,
//     slot 8 = fermer. (`getItem` : `index = slot + page*6`.)
//   * nom de l'élément sélectionné à `guiH − 35`, centré.

use crate::render::gui::GuiRenderer;
use crate::ui::lang_or;
use std::time::Instant;

/// `SpectatorMenu.MAX_PER_PAGE` (constante Java, non utilisée par `getItem`).
pub const MAX_PER_PAGE: usize = 8;
/// Nombre de slots rendus par `SpectatorGui.renderPage` (boucle `0..9`).
pub const SLOT_COUNT: usize = 9;
/// Éléments de catégorie affichés par page (`getItem` : `slot + page * 6`).
pub const ITEMS_PER_PAGE: i32 = 6;

/// `SpectatorGui.WIDGETS_LOCATION` / `SPECTATOR_LOCATION`.
pub const WIDGETS: &str = "minecraft_textures_gui_widgets";
pub const SPECTATOR_WIDGETS: &str = "minecraft_textures_gui_spectator_widgets";
/// Skin par défaut (`DefaultPlayerSkin` / `render::models::PLAYER_TEXTURE`).
pub const DEFAULT_SKIN: &str = "minecraft_textures_entity_player_wide_steve";

/// Dimensions de la barre (hotbar spectateur).
pub const BAR_W: f32 = 182.0;
pub const BAR_H: f32 = 22.0;
/// Pas horizontal d'un slot (`i * 20`).
pub const SLOT_STEP: f32 = 20.0;
/// Taille d'une icône (`renderIcon` : 16×16).
pub const ICON_SIZE: f32 = 16.0;
/// Case de sélection (`blit(..., 24, 22)`).
pub const SELECTION_W: f32 = 24.0;
pub const SELECTION_H: f32 = 22.0;
/// Visage : source 8×8 du skin, dessiné 12×12 à (2, 2) dans l'icône.
pub const FACE_U: f32 = 8.0;
pub const FACE_V: f32 = 8.0;
pub const FACE_SIZE: f32 = 12.0;

/// `FADE_OUT_DELAY` / `FADE_OUT_TIME` de `SpectatorGui`.
pub const FADE_OUT_DELAY_MS: f32 = 5000.0;
pub const FADE_OUT_TIME_MS: f32 = 2000.0;

/// Traduction d'une clé `spectatorMenu.*` avec repli `en_us` exact.
fn tr(key: &str, fallback: &str) -> String {
    lang_or(key, fallback)
}

/// Un joueur listé (`PlayerInfo` + `GameProfile` côté Java). Le port n'a pas de
/// clients distants : le roster local contient le joueur courant.
#[derive(Clone, Debug, PartialEq)]
pub struct PlayerEntry {
    pub name: String,
    /// Région d'atlas du skin (le Java utilise `getInsecureSkinLocation`).
    pub skin: String,
    /// Position des pieds connue (côté serveur, pour le téléport).
    pub position: Option<[f32; 3]>,
}

impl PlayerEntry {
    pub fn new(name: impl Into<String>, skin: impl Into<String>, position: Option<[f32; 3]>) -> Self {
        Self {
            name: name.into(),
            skin: skin.into(),
            position,
        }
    }

    /// Entrée par défaut (skin Steve, sans position connue).
    pub fn named(name: impl Into<String>) -> Self {
        Self::new(name, DEFAULT_SKIN, None)
    }
}

/// Une équipe du scoreboard (`TeleportToTeamMenuCategory.TeamSelectionItem`).
#[derive(Clone, Debug, PartialEq)]
pub struct TeamEntry {
    pub id: String,
    pub display_name: String,
    /// `ChatFormatting.getColor()` (None = pas de couleur / `RESET`).
    pub color: Option<[f32; 3]>,
    pub players: Vec<PlayerEntry>,
}

impl TeamEntry {
    /// Nom affiché : `PlayerTeam.getDisplayName()`.
    pub fn name(&self) -> &str {
        if self.display_name.is_empty() {
            &self.id
        } else {
            &self.display_name
        }
    }

    /// Skin de l'icône : profil tiré au hasard parmi les membres côté Java ;
    /// ici le premier membre (aucun aléatoire nécessaire).
    pub fn skin(&self) -> &str {
        self.players
            .first()
            .map(|p| p.skin.as_str())
            .unwrap_or(DEFAULT_SKIN)
    }
}

/// Catégorie courante (`SpectatorMenuCategory`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Category {
    Root,
    Players,
    Teams,
}

impl Category {
    fn prompt_key(self) -> (&'static str, &'static str) {
        match self {
            Category::Root => (
                "spectatorMenu.root.prompt",
                "Press a key to select a command, and again to use it.",
            ),
            Category::Players => (
                "spectatorMenu.teleport.prompt",
                "Select a player to teleport to",
            ),
            Category::Teams => (
                "spectatorMenu.team_teleport.prompt",
                "Select a team to teleport to",
            ),
        }
    }
}

/// Une entrée du menu (`SpectatorMenuItem`).
#[derive(Clone, Debug, PartialEq)]
pub enum Item {
    /// `SpectatorMenu.EMPTY_SLOT`.
    Empty,
    /// `CloseSpectatorItem` (slot 8).
    Close,
    /// `ScrollMenuItem` (slots 0 et 7).
    Scroll { direction: i32, enabled: bool },
    /// `TeleportToPlayerMenuCategory` (racine).
    CategoryPlayers { enabled: bool },
    /// `TeleportToTeamMenuCategory` (racine).
    CategoryTeams { enabled: bool },
    /// `PlayerMenuItem`.
    Player(PlayerEntry),
    /// `TeamSelectionItem`.
    Team(TeamEntry),
}

impl Item {
    /// `SpectatorMenuItem.isEnabled`.
    pub fn is_enabled(&self) -> bool {
        match self {
            Item::Empty => false,
            Item::Close => true,
            Item::Scroll { enabled, .. } => *enabled,
            Item::CategoryPlayers { enabled } | Item::CategoryTeams { enabled } => *enabled,
            Item::Player(_) | Item::Team(_) => true,
        }
    }

    /// `SpectatorMenuItem.getName` (`None` = `EMPTY_SLOT`, pas de nom).
    pub fn name(&self) -> Option<String> {
        match self {
            Item::Empty => None,
            Item::Close => Some(tr("spectatorMenu.close", "Close Menu")),
            Item::Scroll { direction, .. } if *direction < 0 => {
                Some(tr("spectatorMenu.previous_page", "Previous Page"))
            }
            Item::Scroll { .. } => Some(tr("spectatorMenu.next_page", "Next Page")),
            Item::CategoryPlayers { .. } => {
                Some(tr("spectatorMenu.teleport", "Teleport to Player"))
            }
            Item::CategoryTeams { .. } => Some(tr(
                "spectatorMenu.team_teleport",
                "Teleport to Team Member",
            )),
            Item::Player(p) => Some(p.name.clone()),
            Item::Team(t) => Some(t.name().to_string()),
        }
    }
}

/// Action produite par un second clic sur un slot sélectionné.
#[derive(Clone, Debug, PartialEq)]
pub enum MenuAction {
    None,
    /// `CloseSpectatorItem` → `menu.exit()`.
    Close,
    /// Entrée de catégorie : la catégorie a changé (`selectCategory`).
    Category,
    /// `PlayerMenuItem.selectItem` → `ServerboundTeleportToEntityPacket`.
    Teleport(PlayerEntry),
}

/// État du menu spectateur (`SpectatorMenu`).
#[derive(Debug)]
pub struct SpectatorMenu {
    open: bool,
    page: i32,
    selected_slot: i32,
    category: Category,
    /// Tous les joueurs listés (racine).
    players: Vec<PlayerEntry>,
    /// Joueurs de la catégorie courante (racine ou équipe).
    active_players: Vec<PlayerEntry>,
    teams: Vec<TeamEntry>,
    last_selection: Instant,
}

impl Default for SpectatorMenu {
    fn default() -> Self {
        Self {
            open: false,
            page: 0,
            selected_slot: -1,
            category: Category::Root,
            players: Vec::new(),
            active_players: Vec::new(),
            teams: Vec::new(),
            last_selection: Instant::now(),
        }
    }
}

impl SpectatorMenu {
    /// Ouvre le menu sur la catégorie racine (`new SpectatorMenu`).
    pub fn open(&mut self, players: Vec<PlayerEntry>, teams: Vec<TeamEntry>) {
        self.open = true;
        self.page = 0;
        self.selected_slot = -1;
        self.category = Category::Root;
        self.players = players.clone();
        self.active_players = players;
        self.teams = teams;
        self.touch();
    }

    /// `SpectatorGui.onSpectatorMenuClosed`.
    pub fn close(&mut self) {
        self.open = false;
        self.selected_slot = -1;
    }

    /// Le menu est-il affiché ?
    pub fn is_open(&self) -> bool {
        self.open
    }

    pub fn page(&self) -> i32 {
        self.page
    }

    pub fn selected_slot(&self) -> i32 {
        self.selected_slot
    }

    pub fn category(&self) -> Category {
        self.category
    }

    pub fn players(&self) -> &[PlayerEntry] {
        &self.players
    }

    pub fn teams(&self) -> &[TeamEntry] {
        &self.teams
    }

    /// `SpectatorMenuCategory.getPrompt` de la catégorie courante.
    pub fn prompt(&self) -> String {
        let (key, fallback) = self.category.prompt_key();
        tr(key, fallback)
    }

    /// Crée le menu avec un roster (helper des tests / ouverture).
    pub fn with_players(players: Vec<PlayerEntry>, teams: Vec<TeamEntry>) -> Self {
        let mut menu = Self::default();
        menu.open(players, teams);
        menu
    }

    fn touch(&mut self) {
        self.last_selection = Instant::now();
    }

    /// `SpectatorGui.getHotbarAlpha` pour un temps écoulé depuis la dernière
    /// sélection : `clamp((5000 − elapsed) / 2000, 0, 1)`.
    pub fn fade_alpha(elapsed_ms: f32) -> f32 {
        ((FADE_OUT_DELAY_MS - elapsed_ms) / FADE_OUT_TIME_MS).clamp(0.0, 1.0)
    }

    /// Alpha courant ; 0 hors ouverture.
    pub fn alpha(&self) -> f32 {
        if !self.open {
            return 0.0;
        }
        Self::fade_alpha(self.last_selection.elapsed().as_secs_f32() * 1000.0)
    }

    /// `SpectatorGui.renderHotbar` : ferme le menu quand le fondu est terminé.
    pub fn update_fade(&mut self) {
        if self.open && self.alpha() <= 0.0 {
            self.close();
        }
    }

    /// Éléments de la catégorie courante, dans l'ordre du Java.
    fn category_items(&self) -> Vec<Item> {
        match self.category {
            Category::Root => vec![
                Item::CategoryPlayers {
                    enabled: !self.players.is_empty(),
                },
                Item::CategoryTeams {
                    enabled: !self.teams.is_empty(),
                },
            ],
            Category::Players => self
                .active_players
                .iter()
                .cloned()
                .map(Item::Player)
                .collect(),
            Category::Teams => self.teams.iter().cloned().map(Item::Team).collect(),
        }
    }

    /// `SpectatorMenu.getItem(slot)` — source de toute la pagination.
    pub fn item(&self, slot: i32) -> Item {
        let i = slot + self.page * ITEMS_PER_PAGE;
        let items = self.category_items();
        if self.page > 0 && slot == 0 {
            Item::Scroll {
                direction: -1,
                enabled: true,
            }
        } else if slot == 7 {
            Item::Scroll {
                direction: 1,
                enabled: i < items.len() as i32,
            }
        } else if slot == 8 {
            Item::Close
        } else if i >= 0 && i < items.len() as i32 {
            items
                .get(i as usize)
                .cloned()
                .unwrap_or(Item::Empty)
        } else {
            Item::Empty
        }
    }

    /// `SpectatorMenu.getItems` : les 9 slots de la page courante.
    pub fn items(&self) -> Vec<Item> {
        (0..SLOT_COUNT as i32).map(|slot| self.item(slot)).collect()
    }

    /// `SpectatorMenu.getSelectedItem` (slot −1 → `EMPTY_SLOT`).
    pub fn selected_item(&self) -> Item {
        self.item(self.selected_slot)
    }

    /// `SpectatorMenu.selectSlot` : premier clic = sélection, second clic sur
    /// un slot **actif** = exécution.
    pub fn select_slot(&mut self, slot: i32) -> MenuAction {
        if !(0..SLOT_COUNT as i32).contains(&slot) {
            return MenuAction::None;
        }
        let item = self.item(slot);
        if item == Item::Empty {
            return MenuAction::None;
        }
        if self.selected_slot == slot && item.is_enabled() {
            self.touch();
            self.activate(item)
        } else {
            self.selected_slot = slot;
            self.touch();
            MenuAction::None
        }
    }

    /// `SpectatorMenu.selectItem` pour un élément déjà sélectionné.
    fn activate(&mut self, item: Item) -> MenuAction {
        match item {
            Item::Empty => MenuAction::None,
            Item::Close => {
                self.close();
                MenuAction::Close
            }
            Item::Scroll { direction, .. } => {
                // `ScrollMenuItem.selectItem` : `page += direction`.
                self.page += direction;
                MenuAction::None
            }
            Item::CategoryPlayers { .. } => {
                self.select_category(Category::Players, self.players.clone());
                MenuAction::Category
            }
            Item::CategoryTeams { .. } => {
                self.select_category(Category::Teams, Vec::new());
                MenuAction::Category
            }
            Item::Player(p) => {
                self.close();
                MenuAction::Teleport(p)
            }
            Item::Team(t) => {
                self.select_category(Category::Players, t.players.clone());
                MenuAction::Category
            }
        }
    }

    /// `SpectatorMenu.selectCategory` : catégorie, sélection et page remises à
    /// zéro.
    pub fn select_category(&mut self, category: Category, players: Vec<PlayerEntry>) {
        self.category = category;
        self.active_players = players;
        self.selected_slot = -1;
        self.page = 0;
        self.touch();
    }

    /// `SpectatorGui.onMouseScrolled` : avance/recule en sautant les slots
    /// vides ou désactivés. `delta` positif = vers la droite.
    pub fn scroll_selection(&mut self, delta: i32) {
        if delta == 0 {
            return;
        }
        let mut i = self.selected_slot + delta;
        while (0..=8).contains(&i) {
            let item = self.item(i);
            if item != Item::Empty && item.is_enabled() {
                break;
            }
            i += delta;
        }
        if (0..=8).contains(&i) {
            self.select_slot(i);
        }
    }

    /// `SpectatorGui.onMouseMiddleClick` sur un menu déjà ouvert : rejoue le
    /// slot sélectionné.
    pub fn activate_selected(&mut self) -> MenuAction {
        // `onMouseMiddleClick` remet `lastSelectionTime` à maintenant même
        // quand aucun slot n'est sélectionné.
        self.touch();
        if self.selected_slot >= 0 {
            let slot = self.selected_slot;
            self.select_slot(slot)
        } else {
            MenuAction::None
        }
    }

    /// Nom du slot actif ou prompt de catégorie (tooltip `renderTooltip`).
    pub fn tooltip(&self) -> String {
        match self.selected_item() {
            Item::Empty => self.prompt(),
            item => item.name().unwrap_or_default(),
        }
    }
}

// ─────────────────────────────── Géométrie ───────────────────────────────

/// Origine `(x, y)` de la barre 182×22 (`guiWidth/2 − 91`, `guiHeight − 22·α`).
pub fn bar_origin(gui_w: f32, gui_h: f32, alpha: f32) -> (f32, f32) {
    (gui_w / 2.0 - 91.0, gui_h - BAR_H * alpha)
}

/// Rectangle de la case sélectionnée (0,22,24,22).
pub fn selection_rect(gui_w: f32, gui_h: f32, alpha: f32, slot: i32) -> [f32; 4] {
    let (bx, by) = bar_origin(gui_w, gui_h, alpha);
    [
        bx - 1.0 + slot as f32 * SLOT_STEP,
        by - 1.0,
        SELECTION_W,
        SELECTION_H,
    ]
}

/// Origine de l'icône 16×16 d'un slot (`guiWidth/2 − 90 + i·20 + 2`, `y + 3`).
pub fn icon_origin(gui_w: f32, gui_h: f32, alpha: f32, slot: i32) -> (f32, f32) {
    let (_, by) = bar_origin(gui_w, gui_h, alpha);
    (
        gui_w / 2.0 - 90.0 + slot as f32 * SLOT_STEP + 2.0,
        by + 3.0,
    )
}

// ─────────────────────────────── Rendu ───────────────────────────────

impl SpectatorMenu {
    /// `SpectatorGui.renderHotbar` + `renderPage` + `renderTooltip`.
    pub fn draw(&self, gui: &mut GuiRenderer, scale: f32, gui_w: f32, gui_h: f32) {
        let alpha = self.alpha();
        if alpha <= 0.0 {
            return;
        }
        let (bx, by) = bar_origin(gui_w, gui_h, alpha);

        // Fond de la hotbar (`blit(WIDGETS, x − 91, y, 0, 0, 182, 22)`).
        gui.draw_region(
            WIDGETS,
            [bx * scale, by * scale, BAR_W * scale, BAR_H * scale],
            [0.0, 0.0, BAR_W, BAR_H],
            [1.0, 1.0, 1.0, alpha],
        );

        // Sélection (`blit(WIDGETS, x − 92 + slot·20, y − 1, 0, 22, 24, 22)`).
        if self.selected_slot >= 0 {
            let r = selection_rect(gui_w, gui_h, alpha, self.selected_slot);
            gui.draw_region(
                WIDGETS,
                [r[0] * scale, r[1] * scale, r[2] * scale, r[3] * scale],
                [0.0, 22.0, 24.0, 22.0],
                [1.0, 1.0, 1.0, alpha],
            );
        }

        let alpha_byte = (alpha * 255.0) as i32;
        for slot in 0..SLOT_COUNT as i32 {
            self.draw_slot(gui, scale, gui_w, gui_h, alpha, alpha_byte, slot);
        }

        // `renderTooltip` : nom de l'élément (ou prompt) à `guiHeight − 35`.
        if alpha_byte > 3 {
            let text = self.tooltip();
            let w = gui.text_width(&text, scale) / scale;
            let x = (gui_w - w) / 2.0;
            let y = gui_h - 35.0;
            gui.draw_text(
                &text,
                x * scale,
                y * scale,
                scale,
                [1.0, 1.0, 1.0, alpha],
            );
        }
    }

    fn draw_slot(
        &self,
        gui: &mut GuiRenderer,
        scale: f32,
        gui_w: f32,
        gui_h: f32,
        alpha: f32,
        alpha_byte: i32,
        slot: i32,
    ) {
        let item = self.item(slot);
        if item == Item::Empty {
            return;
        }
        let (x, y) = icon_origin(gui_w, gui_h, alpha, slot);
        // `renderSlot` : `f = isEnabled() ? 1.0 : 0.25`.
        let f = if item.is_enabled() { 1.0 } else { 0.25 };
        let (px, py) = (x * scale, y * scale);
        let s = scale;

        match &item {
            Item::Player(p) => {
                // `PlayerMenuItem.renderIcon` : setColor(1,1,1,alpha) puis visage.
                draw_face(gui, &p.skin, px, py, s, [1.0, 1.0, 1.0, alpha]);
            }
            Item::Team(t) => {
                // `TeamSelectionItem.renderIcon` : fond `fill(1,1,15,15)` teinté
                // par la couleur d'équipe, puis visage teinté `f`.
                if let Some(c) = t.color {
                    gui.draw_rect(
                        [px + s, py + s, 14.0 * s, 14.0 * s],
                        [c[0] * f, c[1] * f, c[2] * f, alpha],
                    );
                }
                draw_face(gui, t.skin(), px, py, s, [f, f, f, alpha]);
            }
            Item::CategoryPlayers { .. } => {
                // `blit(SPECTATOR_WIDGETS, 0, 0, 0, 0, 16, 16, 256, 256)`.
                gui.draw_region(
                    SPECTATOR_WIDGETS,
                    [px, py, ICON_SIZE * s, ICON_SIZE * s],
                    [0.0, 0.0, 16.0, 16.0],
                    [f, f, f, alpha],
                );
            }
            Item::CategoryTeams { .. } => {
                // `blit(SPECTATOR_WIDGETS, 0, 0, 16, 0, 16, 16, 256, 256)`.
                gui.draw_region(
                    SPECTATOR_WIDGETS,
                    [px, py, ICON_SIZE * s, ICON_SIZE * s],
                    [16.0, 0.0, 16.0, 16.0],
                    [f, f, f, alpha],
                );
            }
            Item::Close => {
                // `blit(SPECTATOR_WIDGETS, 0, 0, 128, 0, 16, 16, 256, 256)`.
                gui.draw_region(
                    SPECTATOR_WIDGETS,
                    [px, py, ICON_SIZE * s, ICON_SIZE * s],
                    [128.0, 0.0, 16.0, 16.0],
                    [f, f, f, alpha],
                );
            }
            Item::Scroll { direction, .. } => {
                // Gauche (144,0) / droite (160,0).
                let u = if *direction < 0 { 144.0 } else { 160.0 };
                gui.draw_region(
                    SPECTATOR_WIDGETS,
                    [px, py, ICON_SIZE * s, ICON_SIZE * s],
                    [u, 0.0, 16.0, 16.0],
                    [f, f, f, alpha],
                );
            }
            Item::Empty => {}
        }

        // Touche de hotbar (`renderSlot` : `x + 19 − 2 − width`, `y + 6 + 3`).
        if alpha_byte > 3 && item.is_enabled() {
            let label = (slot + 1).to_string();
            let w = gui.text_width(&label, scale) / scale;
            let lx = x + 19.0 - 2.0 - w;
            let ly = y + 6.0 + 3.0;
            gui.draw_text(
                &label,
                lx * scale,
                ly * scale,
                scale,
                [1.0, 1.0, 1.0, alpha],
            );
        }
    }
}

/// `PlayerFaceRenderer.draw` : tête 8×8 du skin (source), dessinée 12×12 à
/// (2, 2) dans l'icône 16×16, puis couche chapeau (40, 8) par-dessus.
fn draw_face(gui: &mut GuiRenderer, skin: &str, px: f32, py: f32, scale: f32, color: [f32; 4]) {
    let dst = [
        px + 2.0 * scale,
        py + 2.0 * scale,
        FACE_SIZE * scale,
        FACE_SIZE * scale,
    ];
    gui.draw_region(skin, dst, [FACE_U, FACE_V, 8.0, 8.0], color);
    gui.draw_region(skin, dst, [40.0, FACE_V, 8.0, 8.0], color);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn players(n: usize) -> Vec<PlayerEntry> {
        (0..n)
            .map(|i| PlayerEntry::named(format!("P{i}")))
            .collect()
    }

    #[test]
    fn racine_exacte_du_java() {
        let menu = SpectatorMenu::with_players(players(3), Vec::new());
        assert_eq!(menu.category(), Category::Root);
        // Racine : 2 catégories aux slots 0 et 1 (page 0 : le slot 0 n'est pas
        // encore la flèche « précédent »), fermeture au slot 8.
        assert!(matches!(
            menu.item(0),
            Item::CategoryPlayers { enabled: true }
        ));
        assert!(matches!(
            menu.item(1),
            Item::CategoryTeams { enabled: false }
        ));
        assert_eq!(menu.item(2), Item::Empty);
        assert_eq!(
            menu.item(7),
            Item::Scroll {
                direction: 1,
                enabled: false
            }
        );
        assert_eq!(menu.item(8), Item::Close);
        // Aucun joueur : la catégorie « joueurs » est désactivée.
        let empty = SpectatorMenu::with_players(Vec::new(), Vec::new());
        assert!(matches!(
            empty.item(0),
            Item::CategoryPlayers { enabled: false }
        ));
    }

    #[test]
    fn pagination_six_entrees_et_fleches() {
        let mut menu = SpectatorMenu::with_players(players(14), Vec::new());
        // Aller dans la catégorie joueurs (deux clics sur le slot 0).
        menu.select_slot(0);
        menu.select_slot(0);
        assert_eq!(menu.category(), Category::Players);
        assert_eq!(menu.selected_slot(), -1);
        assert_eq!(menu.page(), 0);

        // Page 0 : 7 joueurs (P0..P6), pas de flèche gauche.
        for i in 0..=6 {
            assert_eq!(menu.item(i), Item::Player(PlayerEntry::named(format!("P{}", i))));
        }
        assert_eq!(
            menu.item(7),
            Item::Scroll {
                direction: 1,
                enabled: true
            }
        );
        assert_eq!(menu.item(8), Item::Close);

        // Second clic sur « page suivante ».
        menu.select_slot(7);
        menu.select_slot(7);
        assert_eq!(menu.page(), 1);
        assert_eq!(
            menu.item(0),
            Item::Scroll {
                direction: -1,
                enabled: true
            }
        );
        assert_eq!(menu.item(1), Item::Player(PlayerEntry::named("P7")));
        assert_eq!(menu.item(6), Item::Player(PlayerEntry::named("P12")));
        // i = 7 + 1·6 = 13 < 14 → flèche droite encore active sur cette page.
        assert!(menu.item(7).is_enabled());

        // Page 2 : P13 puis vides (P12 était en fin de page 1) ; flèche droite
        // désactivée.
        menu.select_slot(7);
        menu.select_slot(7);
        assert_eq!(menu.page(), 2);
        assert_eq!(menu.item(1), Item::Player(PlayerEntry::named("P13")));
        assert_eq!(menu.item(2), Item::Empty);
        assert!(!menu.item(7).is_enabled());

        // Retour page 1 via la flèche gauche.
        menu.select_slot(0);
        menu.select_slot(0);
        assert_eq!(menu.page(), 1);
    }

    #[test]
    fn selection_deux_clics_et_teleport() {
        let mut menu = SpectatorMenu::with_players(players(2), Vec::new());
        menu.select_slot(0);
        menu.select_slot(0); // catégorie joueurs
        assert_eq!(menu.category(), Category::Players);

        // Premier clic : sélection seulement (P0 occupe le slot 0 en page 0).
        assert_eq!(menu.select_slot(0), MenuAction::None);
        assert_eq!(menu.selected_slot(), 0);
        // Second clic : téléport + fermeture.
        match menu.select_slot(0) {
            MenuAction::Teleport(p) => assert_eq!(p.name, "P0"),
            other => panic!("attendu Teleport, obtenu {other:?}"),
        }
        assert!(!menu.is_open());
        assert_eq!(menu.selected_slot(), -1);
    }

    #[test]
    fn slots_vides_et_desactives_non_selectionnables() {
        let mut menu = SpectatorMenu::with_players(Vec::new(), Vec::new());
        // Slot 1 (équipes) désactivé : le premier clic le sélectionne quand
        // même (`selectSlot` ne teste que `EMPTY_SLOT`), mais un second clic
        // ne l'exécute pas.
        assert_eq!(menu.select_slot(1), MenuAction::None);
        assert_eq!(menu.selected_slot(), 1);
        assert_eq!(menu.select_slot(1), MenuAction::None);
        assert!(menu.is_open());
        // Slot vide : aucun changement (`EMPTY_SLOT`).
        assert_eq!(menu.select_slot(5), MenuAction::None);
        assert_eq!(menu.selected_slot(), 1);
        // Fermeture : toujours active.
        menu.select_slot(8);
        assert_eq!(menu.select_slot(8), MenuAction::Close);
        assert!(!menu.is_open());
    }

    #[test]
    fn fermeture_et_reouverture_remettent_page_et_selection() {
        let mut menu = SpectatorMenu::with_players(players(14), Vec::new());
        menu.select_slot(0);
        menu.select_slot(0);
        menu.select_slot(7);
        menu.select_slot(7);
        assert_eq!(menu.page(), 1);
        menu.close();
        menu.open(players(2), Vec::new());
        assert_eq!(menu.page(), 0);
        assert_eq!(menu.selected_slot(), -1);
        assert_eq!(menu.category(), Category::Root);
    }

    #[test]
    fn geometrie_vanilla_1_20_1() {
        // 320×240 GUI px, alpha 1 : barre à x = 160−91 = 69, y = 240−22 = 218.
        assert_eq!(bar_origin(320.0, 240.0, 1.0), (69.0, 218.0));
        // Icône slot 0 : x = 160−90+2 = 72, y = 221.
        assert_eq!(icon_origin(320.0, 240.0, 1.0, 0), (72.0, 221.0));
        assert_eq!(icon_origin(320.0, 240.0, 1.0, 8), (232.0, 221.0));
        // Sélection slot 4 : x = 69−1+80 = 148, y = 217, 24×22.
        assert_eq!(selection_rect(320.0, 240.0, 1.0, 4), [148.0, 217.0, 24.0, 22.0]);
        // Fondu : la barre remonte avec alpha (y = 240 − 22·0.5 = 229).
        assert_eq!(bar_origin(320.0, 240.0, 0.5), (69.0, 229.0));
    }

    /// `getHotbarAlpha` = `clamp((5000 − elapsed) / 2000, 0, 1)` : pleine
    /// opacité jusqu'à 3 s, fondu de 3 s à 5 s, fermeture à 5 s.
    #[test]
    fn fondu_3s_puis_2s_jusqua_5s() {
        assert_eq!(SpectatorMenu::fade_alpha(0.0), 1.0);
        assert_eq!(SpectatorMenu::fade_alpha(2500.0), 1.0);
        assert_eq!(SpectatorMenu::fade_alpha(3000.0), 1.0);
        assert!((SpectatorMenu::fade_alpha(4000.0) - 0.5).abs() < 1e-6);
        assert_eq!(SpectatorMenu::fade_alpha(5000.0), 0.0);
        assert_eq!(SpectatorMenu::fade_alpha(9000.0), 0.0);
    }

    #[test]
    fn navigation_molette_saute_les_slots_inactifs() {
        let mut menu = SpectatorMenu::with_players(players(3), Vec::new());
        // Menu racine, rien de sélectionné : +1 tombe sur le slot 0 (catégorie
        // joueurs, la première entrée active).
        menu.scroll_selection(1);
        assert_eq!(menu.selected_slot(), 0);
        // +1 saute le slot 1 (équipes désactivé), les slots vides 2..6 et la
        // flèche droite désactivée (7) pour finir sur « fermer » (8).
        menu.scroll_selection(1);
        assert_eq!(menu.selected_slot(), 8);
        // −1 revient au slot 0.
        menu.scroll_selection(-1);
        assert_eq!(menu.selected_slot(), 0);
    }

    #[test]
    fn equipe_ouvre_ses_joueurs() {
        let team = TeamEntry {
            id: "red".into(),
            display_name: "Red Team".into(),
            color: Some([1.0, 0.0, 0.0]),
            players: vec![PlayerEntry::named("P0"), PlayerEntry::named("P1")],
        };
        let mut menu = SpectatorMenu::with_players(players(1), vec![team]);
        assert!(menu.item(1).is_enabled());
        menu.select_slot(1);
        menu.select_slot(1);
        assert_eq!(menu.category(), Category::Teams);
        assert_eq!(menu.item(0), Item::Team(menu.teams()[0].clone()));
        // Clic sur l'équipe → catégorie joueurs limitée à ses membres.
        menu.select_slot(0);
        menu.select_slot(0);
        assert_eq!(menu.category(), Category::Players);
        assert_eq!(menu.item(0), Item::Player(PlayerEntry::named("P0")));
        assert_eq!(menu.item(1), Item::Player(PlayerEntry::named("P1")));
        assert_eq!(menu.item(2), Item::Empty);
    }

    #[test]
    fn tooltip_prompt_et_noms() {
        let mut menu = SpectatorMenu::with_players(players(1), Vec::new());
        assert_eq!(menu.tooltip(), menu.prompt());
        menu.select_slot(0);
        assert_eq!(menu.tooltip(), menu.item(0).name().unwrap());
        menu.select_slot(0); // catégorie joueurs
        assert_eq!(menu.tooltip(), menu.prompt());
        menu.select_slot(0);
        assert_eq!(menu.tooltip(), "P0");
        menu.select_slot(8);
        assert_eq!(menu.tooltip(), menu.item(8).name().unwrap());
    }

    #[test]
    fn menu_ferme_par_defaut_et_alpha_nul() {
        let menu = SpectatorMenu::default();
        assert!(!menu.is_open());
        assert_eq!(menu.alpha(), 0.0);
        // `getItems` reste défini sans ouverture : racine vide (catégories
        // désactivées), flèche droite désactivée, fermeture.
        let items = menu.items();
        assert_eq!(items.len(), SLOT_COUNT);
        assert_eq!(items[0], Item::CategoryPlayers { enabled: false });
        assert_eq!(items[1], Item::CategoryTeams { enabled: false });
        assert_eq!(items[7], Item::Scroll { direction: 1, enabled: false });
        assert_eq!(items[8], Item::Close);
    }
}
