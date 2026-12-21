// ui/screens/packs.rs — Écran Vanilla `PackSelectionScreen` 1.20.1 (Resource
// Packs et Data Packs), avec les deux listes `Available` / `Selected`, les
// flèches de déplacement de `resource_packs.png`, le glisser-déposer de
// fichiers, les confirmations (`pack.incompatible.confirm.title`,
// `pack.dropConfirm`) et l'avertissement `pack.incompatible`.
//
// Géométrie Vanilla (unités GUI ; ×scale = pixels) :
//   · titre : (width/2, 8) ; sous-titre `pack.dropInfo` : (width/2, 20) ;
//   · listes `PackListWidget` : 200 px de large, y0 = 32, y1 = height − 55 + 4
//     (= height − 51), entrées de 36 px, en-tête de 13 px ;
//     gauche x = width/2 − 4 − 200, droite x = width/2 + 4 ;
//     `getRowLeft()` = x + 2, texte à +34 (icône 32×32 à x) ;
//     barre de défilement à `width − 6` (override de `PackListWidget`) ;
//   · pied : `pack.openFolder` (width/2 − 154, height − 48, 150×20) et
//     `gui.done` (width/2 + 4, height − 48, 150×20).
//
// Comportement (extrait de `PackScreen` / `PackListWidget.ResourcePackEntry`) :
//   · clic sur la zone gauche (32×32) d'une entrée Available → Selected ;
//   · clic gauche (<16 px) d'une entrée Selected → Available ;
//   · clic dans la moitié haute/basse de la zone 16…32 d'une entrée Selected
//     → déplacement d'un cran (ordre = priorité, haut = plus prioritaire) ;
//   · pack incompatible : clic → `pack.incompatible.confirm.title` ; une fois
//     confirmé, il rejoint Selected et affiche « Incompatible » + la ligne
//     `pack.incompatible.new/old` ;
//   · dépôt de fichiers : confirmation `pack.dropConfirm`, copie dans
//     `resourcepacks/` (ressources) ou dans le dossier temporaire des packs de
//     données, puis re-scan ;
//   · `Escape` ferme d'abord la confirmation, sinon revient à `packs_return`.
//
// L'état de sélection est process-local (comme `statistics`) : `App` ne porte
// que `packs_return` et les listes historiques. Le choix Data Packs est écrit
// dans `worlds.data_packs` via [`selected_data_pack_ids`] ; les Resource Packs
// restent sélectionnés pour la session (aucun chargeur de textures runtime
// n'existe dans ce moteur : la sélection est visuelle, sans invention).

use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};

use crate::confirm;
use crate::minecraft_data::{
    discover_datapacks_in_dir, discover_resource_packs, PackMeta, ResourcePack,
};
use crate::render::gui::GuiRenderer;
use crate::ui::{
    draw_button_labeled, draw_dirt_background, draw_list_area, hit, lang_or, WHITE,
};

/// Largeur d'une liste (`PackScreen` field_32395).
pub const PACK_LIST_WIDTH: i32 = 200;
/// Hauteur d'une ligne (`PackListWidget` : 36).
pub const PACK_ROW_HEIGHT: i32 = 36;
/// Hauteur de l'en-tête (`setRenderHeader(true, 9·1.5 = 13)`).
pub const PACK_HEADER_HEIGHT: i32 = 13;
/// Écart entre la zone des listes et le pied (`height − 55 + 4`).
pub const PACK_LIST_BOTTOM: i32 = 51;
/// Nombre maximal de lignes de description.
pub const PACK_DESCRIPTION_LINES: usize = 2;
/// Largeur maximale du texte d'une entrée (`ResourcePackEntry` : 157).
pub const PACK_TEXT_WIDTH: f32 = 157.0;

/// Texture des flèches de sélection (`textures/gui/resource_packs.png`).
pub const PACK_ARROWS_TEXTURE: &str = "minecraft_textures_gui_resource_packs";
/// Icône de repli (`textures/misc/unknown_pack.png`).
pub const UNKNOWN_PACK_TEXTURE: &str = "minecraft_textures_misc_unknown_pack";

/// Type d'écran : packs de ressources (Options) ou packs de données (création).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PackKind {
    Resource,
    Data,
}

/// Compatibilité d'un pack avec le format 15 de 1.20.1 (`PackCompatibility`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PackCompat {
    Compatible,
    Newer,
    Older,
}

impl PackCompat {
    pub fn is_compatible(self) -> bool {
        self == Self::Compatible
    }

    /// Clé de la ligne d'avertissement (`pack.incompatible.new/old`).
    pub fn warning_key(self) -> Option<&'static str> {
        match self {
            Self::Compatible => None,
            Self::Newer => Some("pack.incompatible.new"),
            Self::Older => Some("pack.incompatible.old"),
        }
    }

    /// Message long de la confirmation `pack.incompatible.confirm.new/old`
    /// (`PackSelectionScreen` : le `ConfirmScreen` n'utilise pas la ligne
    /// courte de l'entrée).
    pub fn confirm_key(self) -> Option<&'static str> {
        match self {
            Self::Compatible => None,
            Self::Newer => Some("pack.incompatible.confirm.new"),
            Self::Older => Some("pack.incompatible.confirm.old"),
        }
    }

    fn from_meta(meta: &PackMeta) -> Self {
        if meta.supports_pack_format(crate::minecraft_data::PACK_FORMAT_1_20_1) {
            Self::Compatible
        } else {
            let (min, _) = meta.effective_range();
            if min > crate::minecraft_data::PACK_FORMAT_1_20_1 {
                Self::Newer
            } else {
                Self::Older
            }
        }
    }
}

/// Une entrée de pack. `id` est stable ("vanilla", "programmer_art",
/// "bundle", "file:<nom>", "local:<nom>") ; `local_path` pointe la source
/// découverte (dossier ou `.zip`).
#[derive(Debug, Clone, PartialEq)]
pub struct PackItem {
    pub id: String,
    pub name: String,
    pub description: String,
    pub compat: PackCompat,
    /// Pack obligatoire (Default) : ni retrait ni déplacement.
    pub fixed: bool,
    pub local_path: Option<PathBuf>,
}

impl PackItem {
    /// Nom affiché : « Incompatible » remplace le nom si nécessaire
    /// (`ResourcePackEntry.render`).
    pub fn display_name(&self) -> String {
        if self.compat.is_compatible() {
            self.name.clone()
        } else {
            lang_or("pack.incompatible", "Incompatible")
        }
    }

    /// Description affichée : la ligne de compatibilité remplace la description.
    pub fn display_description(&self) -> String {
        match self.compat.warning_key() {
            Some(key) => lang_or(
                key,
                if self.compat == PackCompat::Newer {
                    "(Made for a newer version of Minecraft)"
                } else {
                    "(Made for an older version of Minecraft)"
                },
            ),
            None => self.description.clone(),
        }
    }
}

/// Action d'une entrée dans la confirmation courante.
#[derive(Debug, Clone, PartialEq)]
enum DialogAction {
    Select(String),
    Drop(Vec<PathBuf>),
}

/// `ConfirmScreen` interne (pack incompatible ou fichiers déposés).
#[derive(Debug, Clone, PartialEq)]
struct PackDialog {
    title: String,
    message: String,
    action: DialogAction,
}

/// État complet de l'écran. Les opérations sont pures hors scan/copie disque,
/// ce qui permet de tester l'ordre, l'activation et les clics sans fenêtre.
#[derive(Debug, Clone, PartialEq)]
pub struct PackSelection {
    pub kind: PackKind,
    pub title: String,
    pub subtitle: String,
    pub available: Vec<PackItem>,
    pub selected: Vec<PackItem>,
    /// Défilement de chaque liste (Available, Selected), en pixels GUI.
    pub scroll: [f64; 2],
    dialog: Option<PackDialog>,
    /// Lignes effectivement dessinées (calculées au rendu, utilisées au clic).
    dialog_lines: Vec<String>,
    /// Dernière erreur de copie (consommée par l'App → `PopupScreen`).
    error: Option<String>,
}

impl PackSelection {
    fn new(kind: PackKind, available: Vec<PackItem>, selected: Vec<PackItem>) -> Self {
        let title = match kind {
            PackKind::Resource => lang_or("resourcePack.title", "Select Resource Packs"),
            PackKind::Data => lang_or("dataPack.title", "Select Data Packs"),
        };
        Self {
            kind,
            title,
            subtitle: lang_or(
                "pack.dropInfo",
                "Drag and drop files into this window to add packs",
            ),
            available,
            selected,
            scroll: [0.0, 0.0],
            dialog: None,
            dialog_lines: Vec::new(),
            error: None,
        }
    }

    /// Déplace un pack Available → Selected, à la fin de la liste (juste avant
    /// le pack obligatoire Default). Retourne vrai si l'entrée existait.
    pub fn enable(&mut self, id: &str) -> bool {
        let Some(pos) = self.available.iter().position(|p| p.id == id) else {
            return false;
        };
        let item = self.available.remove(pos);
        // Default reste toujours en dernière position (liste triée par priorité,
        // le pack obligatoire ne peut pas être dépassé).
        let insert = self.selected.iter().position(|p| p.fixed).unwrap_or(self.selected.len());
        self.selected.insert(insert, item);
        true
    }

    /// Déplace un pack Selected → Available. Un pack `fixed` est refusé.
    pub fn disable(&mut self, id: &str) -> bool {
        let Some(pos) = self.selected.iter().position(|p| p.id == id) else {
            return false;
        };
        if self.selected[pos].fixed {
            return false;
        }
        let item = self.selected.remove(pos);
        self.available.push(item);
        self.sort_available();
        true
    }

    /// Déplace un pack sélectionné d'un cran vers le haut (−1) ou le bas (+1),
    /// sans franchir un pack obligatoire. Retourne vrai si déplacé.
    pub fn move_by(&mut self, id: &str, delta: i32) -> bool {
        let Some(pos) = self.selected.iter().position(|p| p.id == id) else {
            return false;
        };
        if self.selected[pos].fixed || delta == 0 {
            return false;
        }
        let target = pos as i32 + delta;
        if target < 0 || target as usize >= self.selected.len() {
            return false;
        }
        let target = target as usize;
        if self.selected[target].fixed {
            return false;
        }
        self.selected.swap(pos, target);
        true
    }

    /// Liste `Enabled` à persister (ordre Java : basse priorité → haute
    /// priorité, donc l'inverse de l'affichage).
    pub fn selected_data_pack_ids(&self) -> Vec<String> {
        self.selected
            .iter()
            .rev()
            .map(|item| {
                if let Some(name) = item.id.strip_prefix("file:") {
                    format!("file/{name}")
                } else {
                    item.id.clone()
                }
            })
            .collect()
    }

    /// Le clic (x, y) est-il sur un widget interactif de l'écran ?
    pub fn click_target(&self, mx: f32, my: f32, scale: f32, gw: f32, gh: f32) -> bool {
        let l = pack_selection_layout(gw, gh, scale);
        if self.dialog.is_some() {
            return self.dialog_buttons(gw, gh, scale).map_or(false, |(yes, no)| {
                hit(yes, mx, my) || hit(no, mx, my)
            });
        }
        if hit(l.open_folder, mx, my) || hit(l.done, mx, my) {
            return true;
        }
        self.entry_at(mx, my, scale, gw, gh).is_some()
    }

    fn sort_available(&mut self) {
        self.available
            .sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    }

    fn dialog_buttons(
        &self,
        gw: f32,
        gh: f32,
        scale: f32,
    ) -> Option<([f32; 4], [f32; 4])> {
        self.dialog.as_ref()?;
        let lines = self.dialog_lines.len().max(1);
        let l = confirm::confirm_layout_lines(gw, gh, scale, lines);
        Some((l.yes, l.no))
    }

    /// Index et offsets GUI (x dans l'entrée, y dans l'entrée) sous la souris.
    fn entry_at(
        &self,
        mx: f32,
        my: f32,
        scale: f32,
        gw: f32,
        gh: f32,
    ) -> Option<(bool, usize, f32, f32)> {
        let gx = mx / scale;
        let gy = my / scale;
        let l = pack_selection_layout(gw, gh, scale);
        let y0 = 32.0;
        let y1 = gh - PACK_LIST_BOTTOM as f32;
        if gy < y0 || gy > y1 {
            return None;
        }
        // Available / Selected (colonnes de 200 px).
        let (selected_side, left, entries, scroll) = if gx >= l.left[0] / scale
            && gx <= (l.left[0] + l.left[2]) / scale
        {
            let scroll = self.scroll[0].clamp(0.0, max_scroll(self.available.len(), gh));
            (false, l.left[0] / scale, &self.available, scroll)
        } else if gx >= l.right[0] / scale && gx <= (l.right[0] + l.right[2]) / scale {
            let scroll = self.scroll[1].clamp(0.0, max_scroll(self.selected.len(), gh));
            (true, l.right[0] / scale, &self.selected, scroll)
        } else {
            return None;
        };
        let rel_y = gy - y0 - 4.0 - PACK_HEADER_HEIGHT as f32 + scroll as f32;
        if rel_y < 0.0 {
            return None;
        }
        let idx = (rel_y / PACK_ROW_HEIGHT as f32).floor() as usize;
        if idx >= entries.len() {
            return None;
        }
        let row_top = y0 + 4.0 + PACK_HEADER_HEIGHT as f32 - scroll as f32
            + idx as f32 * PACK_ROW_HEIGHT as f32;
        Some((selected_side, idx, gx - left - 2.0, gy - row_top))
    }

    /// Traite un clic. Retourne `true` si l'écran doit se fermer (`Done`).
    pub fn click(&mut self, mx: f32, my: f32, scale: f32, gw: f32, gh: f32) -> PackClick {
        if self.dialog.is_some() {
            let Some((yes, no)) = self.dialog_buttons(gw, gh, scale) else {
                return PackClick::None;
            };
            if hit(yes, mx, my) {
                self.confirm_dialog();
                return PackClick::Changed;
            }
            if hit(no, mx, my) {
                self.dialog = None;
                self.dialog_lines.clear();
                return PackClick::Changed;
            }
            return PackClick::None;
        }

        let l = pack_selection_layout(gw, gh, scale);
        if hit(l.done, mx, my) {
            return PackClick::Done;
        }
        if hit(l.open_folder, mx, my) {
            return PackClick::OpenFolder;
        }

        let Some((selected_side, idx, rel_x, rel_y)) =
            self.entry_at(mx, my, scale, gw, gh)
        else {
            return PackClick::None;
        };

        if !selected_side {
            // Available : clic dans l'icône (32 px) → tenter l'activation.
            if rel_x <= 32.0 {
                let item = self.available[idx].clone();
                if item.compat.is_compatible() {
                    self.enable(&item.id);
                } else {
                    self.open_incompatible_dialog(item);
                }
                return PackClick::Changed;
            }
            return PackClick::None;
        }

        // Selected : gauche = retirer ; moitié haute/basse de 16…32 = ordre.
        let id = self.selected[idx].id.clone();
        if self.selected[idx].fixed {
            return PackClick::None;
        }
        if rel_x <= 16.0 {
            self.disable(&id);
            return PackClick::Changed;
        }
        if rel_x <= 32.0 {
            if rel_y < 16.0 {
                self.move_by(&id, -1);
            } else {
                self.move_by(&id, 1);
            }
            return PackClick::Changed;
        }
        PackClick::None
    }

    fn open_incompatible_dialog(&mut self, item: PackItem) {
        let title = lang_or(
            "pack.incompatible.confirm.title",
            "Are you sure you want to load this pack?",
        );
        // `ConfirmScreen` de `PackSelectionScreen` : message long
        // `pack.incompatible.confirm.new/old`, différent de la ligne de
        // l'entrée (`pack.incompatible.new/old`).
        let message = match item.compat.confirm_key() {
            Some(key) => lang_or(
                key,
                if item.compat == PackCompat::Newer {
                    "This pack was made for a newer version of Minecraft and may not work correctly."
                } else {
                    "This pack was made for an older version of Minecraft and may no longer work correctly."
                },
            ),
            None => item.display_description(),
        };
        self.dialog = Some(PackDialog {
            title,
            message,
            action: DialogAction::Select(item.id),
        });
        self.dialog_lines.clear();
    }

    fn confirm_dialog(&mut self) {
        let Some(dialog) = self.dialog.take() else {
            return;
        };
        self.dialog_lines.clear();
        match dialog.action {
            DialogAction::Select(id) => {
                self.enable(&id);
            }
            DialogAction::Drop(paths) => {
                let destination = current_folder(self.kind);
                if let Err(error) = copy_drop_paths(&paths, &destination) {
                    self.error = Some(error);
                } else {
                    self.refresh_after_drop();
                }
            }
        }
    }

    /// Re-scanne le dossier après un dépôt, en conservant la sélection.
    fn refresh_after_drop(&mut self) {
        match self.kind {
            PackKind::Resource => {
                let selected: Vec<String> =
                    self.selected.iter().map(|item| item.id.clone()).collect();
                *self = load_resource(Some(&selected));
            }
            PackKind::Data => {
                let enabled = self.selected_data_pack_ids();
                *self = load_data(&enabled);
            }
        }
    }

    /// Ajoute un fichier/dossier déposé à la confirmation `pack.dropConfirm`.
    /// Les événements winit arrivent fichier par fichier : on les accumule dans
    /// la même confirmation, comme `Screen.filesDragged(List<Path>)`.
    pub fn queue_drop(&mut self, path: PathBuf) {
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| path.display().to_string());
        if let Some(dialog) = self.dialog.as_mut() {
            if let DialogAction::Drop(paths) = &mut dialog.action {
                paths.push(path);
                if !dialog.message.is_empty() {
                    dialog.message.push_str(", ");
                }
                dialog.message.push_str(&name);
                self.dialog_lines.clear();
            }
            return;
        }
        let title = lang_or(
            "pack.dropConfirm",
            "Do you want to add the following packs to Minecraft?",
        );
        self.dialog = Some(PackDialog {
            title,
            message: name,
            action: DialogAction::Drop(vec![path]),
        });
        self.dialog_lines.clear();
    }

    /// Consomme l'erreur de copie (affichée par l'App dans `PopupScreen`).
    pub fn take_error(&mut self) -> Option<String> {
        self.error.take()
    }

    /// Échap : ferme la confirmation si elle est ouverte. Retourne vrai si
    /// l'événement est consommé.
    pub fn dismiss_dialog(&mut self) -> bool {
        if self.dialog.is_some() {
            self.dialog = None;
            self.dialog_lines.clear();
            true
        } else {
            false
        }
    }

    /// Molette : fait défiler la liste sous la souris (`itemHeight / 2` par cran).
    pub fn scroll_wheel(
        &mut self,
        mx: f32,
        my: f32,
        wheel: f32,
        scale: f32,
        gw: f32,
        gh: f32,
    ) {
        if self.dialog.is_some() {
            return;
        }
        let l = pack_selection_layout(gw, gh, scale);
        let gx = mx / scale;
        let gy = my / scale;
        let side = if gx >= l.left[0] / scale && gx <= (l.left[0] + l.left[2]) / scale {
            0
        } else if gx >= l.right[0] / scale && gx <= (l.right[0] + l.right[2]) / scale {
            1
        } else {
            return;
        };
        if gy < 32.0 || gy > gh - PACK_LIST_BOTTOM as f32 {
            return;
        }
        let rows = if side == 0 {
            self.available.len()
        } else {
            self.selected.len()
        };
        let max = max_scroll(rows, gh);
        self.scroll[side] =
            (self.scroll[side] - wheel as f64 * (PACK_ROW_HEIGHT as f64 / 2.0)).clamp(0.0, max);
    }
}

/// Résultat d'un clic pour l'App (fermeture / ouverture de dossier).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PackClick {
    None,
    Changed,
    Done,
    OpenFolder,
}

/// Layout de `PackSelectionScreen` : deux listes de 200 px + pied (Open Pack
/// Folder / Done). Champs en pixels = GUI × scale.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PackSelectionLayout {
    pub title_y: f32,
    pub subtitle_y: f32,
    pub left: [f32; 4],
    pub right: [f32; 4],
    pub open_folder: [f32; 4],
    pub done: [f32; 4],
}

pub fn pack_selection_layout(gw: f32, gh: f32, scale: f32) -> PackSelectionLayout {
    let r = |x: f32, y: f32, w: f32, h: f32| [x * scale, y * scale, w * scale, h * scale];
    PackSelectionLayout {
        title_y: 8.0 * scale,
        subtitle_y: 20.0 * scale,
        left: r(
            gw / 2.0 - 4.0 - PACK_LIST_WIDTH as f32,
            32.0,
            PACK_LIST_WIDTH as f32,
            gh - PACK_LIST_BOTTOM as f32 - 32.0,
        ),
        right: r(
            gw / 2.0 + 4.0,
            32.0,
            PACK_LIST_WIDTH as f32,
            gh - PACK_LIST_BOTTOM as f32 - 32.0,
        ),
        open_folder: r(gw / 2.0 - 154.0, gh - 48.0, 150.0, 20.0),
        done: r(gw / 2.0 + 4.0, gh - 48.0, 150.0, 20.0),
    }
}

/// Nombre de lignes visibles/défilables d'une liste.
pub fn max_scroll(rows: usize, gh: f32) -> f64 {
    let inner = (gh - PACK_LIST_BOTTOM as f32 - 32.0 - 4.0).max(0.0);
    (rows as f64 * PACK_ROW_HEIGHT as f64 - inner as f64).max(0.0)
}

/// Dossier cible des packs pour l'écran courant.
pub fn current_folder(kind: PackKind) -> PathBuf {
    match kind {
        PackKind::Resource => PathBuf::from("./resourcepacks"),
        PackKind::Data => data_pack_staging_dir(),
    }
}

/// Dossier temporaire des packs de données (équivalent du `tempDataPackDir` de
/// `CreateWorldScreen` : les packs déposés y sont scannés avant la création).
pub fn data_pack_staging_dir() -> PathBuf {
    std::env::temp_dir().join("mcrs-datapacks")
}

// ─────────────────────────────– État global ─────────────────────────────────

static STATE: Mutex<Option<PackSelection>> = Mutex::new(None);

fn state() -> MutexGuard<'static, Option<PackSelection>> {
    STATE.lock().unwrap_or_else(|e| e.into_inner())
}

/// Ouvre l'écran Resource Packs. La sélection de la session est conservée ; les
/// packs ajoutés/retirés du disque sont re-scannés.
pub fn open_resource_packs() {
    let mut guard = state();
    let previous: Option<Vec<String>> = guard.as_ref().and_then(|st| {
        (st.kind == PackKind::Resource)
            .then(|| st.selected.iter().map(|item| item.id.clone()).collect())
    });
    *guard = Some(load_resource(previous.as_deref()));
}

/// Ouvre l'écran Data Packs depuis la configuration du monde en création.
/// `enabled` = ordre `DataPackConfig.Enabled` persisté dans `WorldSave`.
pub fn open_data_packs(enabled: &[String]) {
    *state() = Some(load_data(enabled));
}

/// État courant (tests / dessin).
pub fn with_state<R>(f: impl FnOnce(&PackSelection) -> R) -> Option<R> {
    state().as_ref().map(f)
}

/// État courant mutable (tests).
pub fn with_state_mut<R>(f: impl FnOnce(&mut PackSelection) -> R) -> Option<R> {
    state().as_mut().map(f)
}

/// Ferme l'écran. La sélection Resource Packs reste en mémoire pour la session
/// (Vanilla la conserve dans `options.txt`) ; les Data Packs sont relus depuis
/// `worlds.data_packs` à chaque ouverture.
pub fn close() {
    let mut guard = state();
    if guard
        .as_ref()
        .is_some_and(|st| st.kind == PackKind::Data)
    {
        *guard = None;
    }
}

/// IDs Data Packs sélectionnés (ordre `DataPackConfig.Enabled`).
pub fn selected_data_pack_ids() -> Option<Vec<String>> {
    state().as_ref().map(PackSelection::selected_data_pack_ids)
}

/// Dossier à ouvrir par « Open Pack Folder » pour l'écran courant. Le dossier
/// est créé s'il n'existe pas (Vanilla ouvre le dossier du pack repository).
pub fn folder_for_active_screen() -> Option<PathBuf> {
    let kind = state().as_ref()?.kind;
    let dir = current_folder(kind);
    let _ = std::fs::create_dir_all(&dir);
    Some(dir)
}

/// Copie les packs de données locaux sélectionnés vers `<world_dir>/datapacks`.
/// Les packs `vanilla` / `bundle` sont internes et ignorés. Best-effort : les
/// erreurs sont renvoyées pour être journalisées par l'appelant.
pub fn copy_selected_data_packs_to(world_dir: &Path, enabled: &[String]) -> Vec<String> {
    let mut errors = Vec::new();
    let source_dir = data_pack_staging_dir();
    let dest_dir = world_dir.join("datapacks");
    for id in enabled {
        let Some(name) = id.strip_prefix("file/") else {
            continue;
        };
        let source = find_pack_source(&source_dir, name);
        let Some(source) = source else {
            errors.push(format!("{name} : pack introuvable"));
            continue;
        };
        if let Err(error) = copy_drop_paths(std::slice::from_ref(&source), &dest_dir) {
            errors.push(error);
        }
    }
    errors
}

/// Traite un clic sur l'écran. `true` reste sans effet pour l'App.
pub fn click(mx: f32, my: f32, scale: f32, gw: f32, gh: f32) -> PackClick {
    let mut guard = state();
    match guard.as_mut() {
        Some(st) => st.click(mx, my, scale, gw, gh),
        None => PackClick::None,
    }
}

/// Alias explicite utilisé par `app/click_worlds.rs`.
pub fn click_pack_selection(mx: f32, my: f32, scale: f32, gw: f32, gh: f32) -> PackClick {
    click(mx, my, scale, gw, gh)
}

/// Alias explicite utilisé par `app/gui.rs` (`ui_click_target`).
pub fn pack_click_target(mx: f32, my: f32, scale: f32, gw: f32, gh: f32) -> bool {
    click_target(mx, my, scale, gw, gh)
}

/// Le clic tombe-t-il sur un widget interactif (son `ui.button.click`) ?
pub fn click_target(mx: f32, my: f32, scale: f32, gw: f32, gh: f32) -> bool {
    state()
        .as_ref()
        .is_some_and(|st| st.click_target(mx, my, scale, gw, gh))
}

/// Type de l'écran de packs actuellement ouvert.
pub fn active_kind() -> Option<PackKind> {
    state().as_ref().map(|st| st.kind)
}

/// Dépose un fichier : ouvre la confirmation Vanilla `pack.dropConfirm`.
pub fn queue_drop(path: PathBuf) {
    if let Some(st) = state().as_mut() {
        st.queue_drop(path);
    }
}

/// Molette de l'écran (si ouvert).
pub fn scroll_wheel(mx: f32, my: f32, wheel: f32, scale: f32, gw: f32, gh: f32) {
    if let Some(st) = state().as_mut() {
        st.scroll_wheel(mx, my, wheel, scale, gw, gh);
    }
}

/// Alias explicite utilisé par `app/frame.rs`.
pub fn scroll_pack_selection(
    mx: f32,
    my: f32,
    wheel: f32,
    scale: f32,
    gw: f32,
    gh: f32,
) {
    scroll_wheel(mx, my, wheel, scale, gw, gh);
}

/// Échap : confirmation fermée = événement consommé.
pub fn dismiss_dialog() -> bool {
    state().as_mut().is_some_and(PackSelection::dismiss_dialog)
}

/// Alias explicite utilisé par `app/keyboard.rs`.
pub fn dismiss_pack_dialog() -> bool {
    dismiss_dialog()
}

/// Erreur de copie éventuelle (consommée).
pub fn take_error() -> Option<String> {
    state().as_mut().and_then(PackSelection::take_error)
}

/// Alias explicite utilisé par `app/click_worlds.rs`.
pub fn take_pack_error() -> Option<String> {
    take_error()
}

/// Alias explicite utilisé par l'App.
pub fn close_pack_selection() {
    close();
}

// ─────────────────────────── Construction des listes ────────────────────────

fn builtin_resource(id: &str, fixed: bool) -> Option<PackItem> {
    let (name_key, desc_key, fallback_name, fallback_desc) = match id {
        "vanilla" => (
            "resourcePack.vanilla.name",
            "resourcePack.vanilla.description",
            "Default",
            "The default look and feel of Minecraft",
        ),
        "programmer_art" => (
            "resourcePack.programmer_art.name",
            "resourcePack.programmer_art.description",
            "Programmer Art",
            "The original look and feel of Minecraft",
        ),
        _ => return None,
    };
    Some(PackItem {
        id: id.to_string(),
        name: lang_or(name_key, fallback_name),
        description: lang_or(desc_key, fallback_desc),
        compat: PackCompat::Compatible,
        fixed,
        local_path: None,
    })
}

fn builtin_data(id: &str, fixed: bool) -> Option<PackItem> {
    let (name_key, desc_key, fallback_name, fallback_desc) = match id {
        "vanilla" => (
            "dataPack.vanilla.name",
            "dataPack.vanilla.description",
            "Default",
            "The default data for Minecraft",
        ),
        "bundle" => (
            "dataPack.bundle.name",
            "dataPack.bundle.description",
            "Bundles",
            "Enables experimental Bundle item",
        ),
        _ => return None,
    };
    Some(PackItem {
        id: id.to_string(),
        name: lang_or(name_key, fallback_name),
        description: lang_or(desc_key, fallback_desc),
        compat: PackCompat::Compatible,
        fixed,
        local_path: None,
    })
}

fn local_resource(pack: &ResourcePack) -> PackItem {
    PackItem {
        id: format!("local:{}", pack.name),
        name: pack.name.clone(),
        description: pack.meta.description.clone(),
        compat: PackCompat::from_meta(&pack.meta),
        fixed: false,
        local_path: Some(pack.root.clone()),
    }
}

fn local_data(pack: &crate::minecraft_data::Datapack) -> PackItem {
    PackItem {
        id: format!("file:{}", pack.name),
        name: pack.name.clone(),
        description: pack.meta.description.clone(),
        compat: PackCompat::from_meta(&pack.meta),
        fixed: false,
        local_path: Some(pack.root.clone()),
    }
}

fn scan_resources() -> Vec<PackItem> {
    let scan = discover_resource_packs();
    for issue in &scan.errors {
        eprintln!("[PACKS] ressource ignorée : {issue}");
    }
    let mut items: Vec<PackItem> = scan.packs.iter().map(local_resource).collect();
    items.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    items
}

fn scan_staged_data() -> Vec<PackItem> {
    let dir = data_pack_staging_dir();
    let scan = discover_datapacks_in_dir(&dir);
    for issue in &scan.errors {
        eprintln!("[PACKS] data pack ignoré : {issue}");
    }
    let mut items: Vec<PackItem> = scan.packs.iter().map(local_data).collect();
    items.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    items
}

fn load_resource(previous_selected: Option<&[String]>) -> PackSelection {
    let locals = scan_resources();
    let previous = previous_selected.unwrap_or_default();
    let mut selected = Vec::new();
    let mut used = vec![false; locals.len()];

    // Conserve l'ordre précédent (packs utilisateur, Default ensuite).
    for id in previous {
        if id == "vanilla" {
            continue;
        }
        if let Some(item) = builtin_resource(id, false) {
            selected.push(item);
            continue;
        }
        if let Some(pos) = locals.iter().position(|item| item.id == *id) {
            selected.push(locals[pos].clone());
            used[pos] = true;
        }
    }
    // Default est obligatoire et toujours en dernier (priorité la plus basse).
    if let Some(item) = builtin_resource("vanilla", true) {
        selected.push(item);
    }

    let mut available = Vec::new();
    if !selected.iter().any(|item| item.id == "programmer_art") {
        if let Some(item) = builtin_resource("programmer_art", false) {
            available.push(item);
        }
    }
    available.extend(
        locals
            .into_iter()
            .enumerate()
            .filter(|(i, _)| !used[*i])
            .map(|(_, item)| item),
    );
    let mut sel = PackSelection::new(PackKind::Resource, available, selected);
    sel.sort_available();
    sel
}

fn normalize_data_id(id: &str) -> String {
    match id {
        "Default" | "vanilla" => "vanilla".to_string(),
        "Bundle" | "bundle" => "bundle".to_string(),
        other => {
            let raw = other.strip_prefix("file/").unwrap_or(other);
            format!("file:{raw}")
        }
    }
}

fn load_data(enabled: &[String]) -> PackSelection {
    let locals = scan_staged_data();
    let enabled: Vec<String> = enabled.iter().map(|id| normalize_data_id(id)).collect();
    let mut selected = Vec::new();
    let mut used = vec![false; locals.len()];
    // `Enabled` est basse → haute priorité ; l'affichage est l'inverse.
    for id in enabled.iter().rev() {
        if id == "vanilla" {
            continue;
        }
        if let Some(item) = builtin_data(id, false) {
            if !selected.iter().any(|p: &PackItem| p.id == *id) {
                selected.push(item);
            }
            continue;
        }
        if let Some(pos) = locals.iter().position(|item| item.id == *id) {
            if !used[pos] {
                selected.push(locals[pos].clone());
                used[pos] = true;
            }
        }
    }
    if let Some(item) = builtin_data("vanilla", true) {
        selected.push(item);
    }

    let mut available = Vec::new();
    if !selected.iter().any(|item| item.id == "bundle") {
        if let Some(item) = builtin_data("bundle", false) {
            available.push(item);
        }
    }
    available.extend(
        locals
            .into_iter()
            .enumerate()
            .filter(|(i, _)| !used[*i])
            .map(|(_, item)| item),
    );
    let mut sel = PackSelection::new(PackKind::Data, available, selected);
    sel.sort_available();
    sel
}

fn find_pack_source(dir: &Path, name: &str) -> Option<PathBuf> {
    let folder = dir.join(name);
    if folder.is_dir() {
        return Some(folder);
    }
    let zip = dir.join(format!("{name}.zip"));
    zip.is_file().then_some(zip)
}

// ─────────────────────────────── Copie / drop ───────────────────────────────

fn copy_drop_paths(paths: &[PathBuf], dest_dir: &Path) -> Result<(), String> {
    std::fs::create_dir_all(dest_dir)
        .map_err(|e| format!("{} : {e}", dest_dir.display()))?;
    for source in paths {
        let Some(name) = source.file_name() else {
            return Err(format!("chemin invalide : {}", source.display()));
        };
        let dest = dest_dir.join(name);
        if dest.exists() {
            return Err(format!("{} existe déjà", dest.display()));
        }
        if source.is_dir() {
            copy_dir(source, &dest)?;
        } else if source.is_file() {
            std::fs::copy(source, &dest)
                .map_err(|e| format!("{} → {} : {e}", source.display(), dest.display()))?;
        } else {
            return Err(format!("entrée invalide : {}", source.display()));
        }
    }
    Ok(())
}

fn copy_dir(source: &Path, dest: &Path) -> Result<(), String> {
    std::fs::create_dir_all(dest).map_err(|e| format!("{} : {e}", dest.display()))?;
    let entries = std::fs::read_dir(source)
        .map_err(|e| format!("{} : {e}", source.display()))?;
    for entry in entries {
        let entry = entry.map_err(|e| format!("{} : {e}", source.display()))?;
        let file_type = entry
            .file_type()
            .map_err(|e| format!("{} : {e}", entry.path().display()))?;
        // Les liens symboliques ne sont jamais suivis (même règle que les scans).
        if file_type.is_symlink() {
            continue;
        }
        let target = dest.join(entry.file_name());
        if file_type.is_dir() {
            copy_dir(&entry.path(), &target)?;
        } else if file_type.is_file() {
            std::fs::copy(entry.path(), &target)
                .map_err(|e| format!("{} : {e}", entry.path().display()))?;
        }
    }
    Ok(())
}

// ───────────────────────────────── Rendu ────────────────────────────────────

/// Dessine l'écran de packs courant. Sans état (tests, ouverture directe), ne
/// dessine que le fond et le pied pour éviter tout panic.
pub fn draw_pack_selection(gui: &mut GuiRenderer, scale: f32, mouse: (f32, f32)) {
    let (sw, sh) = gui.screen;
    let gw = sw / scale;
    let gh = sh / scale;
    let l = pack_selection_layout(gw, gh, scale);

    draw_dirt_background(gui, scale, 0.0);

    let mut guard = state();
    let Some(st) = guard.as_mut() else {
        draw_pack_footer(gui, scale, &l, mouse);
        return;
    };

    // `setScrollAmount` : une liste qui rétrécit ne garde pas un scroll hors bornes.
    st.scroll[0] = st.scroll[0].clamp(0.0, max_scroll(st.available.len(), gh));
    st.scroll[1] = st.scroll[1].clamp(0.0, max_scroll(st.selected.len(), gh));

    let tw = gui.text_width(&st.title, scale);
    gui.draw_text(&st.title, (sw - tw) / 2.0, l.title_y, scale, WHITE);
    let stw = gui.text_width(&st.subtitle, scale);
    gui.draw_text(&st.subtitle, (sw - stw) / 2.0, l.subtitle_y, scale, WHITE);

    // Les deux listes (`PackListWidget`).
    draw_pack_list(
        gui,
        scale,
        &l,
        false,
        &st.available,
        st.scroll[0],
        mouse,
    );
    draw_pack_list(gui, scale, &l, true, &st.selected, st.scroll[1], mouse);

    draw_pack_footer(gui, scale, &l, mouse);

    // Confirmation par-dessus l'écran (ConfirmScreen plein écran).
    let Some(dialog) = st.dialog.clone() else {
        return;
    };
    let lines = confirm::wrap_message(gui, &dialog.message, gw - confirm::MESSAGE_MARGIN, scale);
    st.dialog_lines = lines.clone();
    let line_count = lines.len().max(1);
    let cl = confirm::confirm_layout_lines(gw, gh, scale, line_count);
    let yes = lang_or("gui.yes", "Yes");
    let no = lang_or("gui.no", "No");
    confirm::draw_confirm(
        gui,
        scale,
        &cl,
        &dialog.title,
        &lines,
        &yes,
        &no,
        mouse,
    );
}

fn draw_pack_footer(
    gui: &mut GuiRenderer,
    scale: f32,
    l: &PackSelectionLayout,
    mouse: (f32, f32),
) {
    draw_button_labeled(
        gui,
        l.open_folder,
        &lang_or("pack.openFolder", "Open Pack Folder"),
        hit(l.open_folder, mouse.0, mouse.1),
        false,
        scale,
    );
    draw_button_labeled(
        gui,
        l.done,
        &lang_or("gui.done", "Done"),
        hit(l.done, mouse.0, mouse.1),
        false,
        scale,
    );
}

/// Intersection de deux rects (px), équivalent du scissor de `EntryListWidget`.
fn clip_rect(rect: [f32; 4], clip: [f32; 4]) -> Option<[f32; 4]> {
    let x0 = rect[0].max(clip[0]);
    let y0 = rect[1].max(clip[1]);
    let x1 = (rect[0] + rect[2]).min(clip[0] + clip[2]);
    let y1 = (rect[1] + rect[3]).min(clip[1] + clip[3]);
    (x1 > x0 && y1 > y0).then_some([x0, y0, x1 - x0, y1 - y0])
}

fn draw_pack_list(
    gui: &mut GuiRenderer,
    scale: f32,
    l: &PackSelectionLayout,
    selected_side: bool,
    entries: &[PackItem],
    scroll: f64,
    mouse: (f32, f32),
) {
    let rect = if selected_side { l.right } else { l.left };
    let header = if selected_side {
        lang_or("pack.selected.title", "Selected")
    } else {
        lang_or("pack.available.title", "Available")
    };
    // `EntryListWidget` : dirt teintée 0.125 (même fond que les autres listes
    // Vanilla), pas un voile noir.
    draw_list_area(gui, scale, rect);

    // En-tête centré (`PackListWidget.renderHeader` : y = min(y0 + 3, y0 + 4 − scroll)).
    let hw = gui.text_width(&header, scale);
    let hx = rect[0] + (rect[2] - hw) / 2.0;
    let hy = rect[1] + 3.0 * scale;
    gui.draw_text(&header, hx, hy, scale, WHITE);
    // `Style.UNDERLINE`.
    gui.draw_rect([hx, hy + 9.0 * scale, hw, scale], WHITE);

    let gh = (rect[1] + rect[3]) / scale + PACK_LIST_BOTTOM as f32;
    let rows = entries.len();
    let scroll = scroll.clamp(0.0, max_scroll(rows, gh));
    let row_left = rect[0] / scale + 2.0;
    let list_top = rect[1] / scale;
    let list_bottom = (rect[1] + rect[3]) / scale;

    for (i, item) in entries.iter().enumerate() {
        let row_top = list_top + 4.0 + PACK_HEADER_HEIGHT as f32 - scroll as f32
            + i as f32 * PACK_ROW_HEIGHT as f32;
        let row_bottom = row_top + PACK_ROW_HEIGHT as f32;
        if row_bottom <= list_top || row_top >= list_bottom {
            continue;
        }
        let icon = [row_left * scale, row_top * scale, 32.0 * scale, 32.0 * scale];
        let row_rect = [
            row_left * scale,
            row_top * scale,
            PACK_LIST_WIDTH as f32 * scale,
            PACK_ROW_HEIGHT as f32 * scale,
        ];
        let hovered = hit(row_rect, mouse.0, mouse.1);
        let rel_x = mouse.0 / scale - row_left;
        let rel_y = mouse.1 / scale - row_top;

        let list_rect = [rect[0], rect[1], rect[2], rect[3]];
        // Fond rouge translucide des packs incompatibles (`0xFF770000`).
        if !item.compat.is_compatible() {
            if let Some(bg) = clip_rect(
                [
                    (row_left - 1.0) * scale,
                    (row_top - 1.0) * scale,
                    (PACK_LIST_WIDTH as f32 - 1.0) * scale,
                    34.0 * scale,
                ],
                list_rect,
            ) {
                gui.draw_rect(bg, [0x77 as f32 / 255.0, 0.0, 0.0, 1.0]);
            }
        }

        // Le moteur n'a pas de scissor par quad : l'icône (32×32) n'est dessinée
        // que si la ligne est entièrement visible, comme les textes ci-dessous.
        let row_fully_visible = row_top >= list_top && row_bottom <= list_bottom;
        if row_fully_visible {
            gui.draw_region(
                UNKNOWN_PACK_TEXTURE,
                icon,
                [0.0, 0.0, 128.0, 128.0],
                WHITE,
            );
        }

        // Voile + flèches (`ResourcePackEntry.render`) : uniquement au survol
        // (le mode tactile n'existe pas dans ce moteur).
        if row_fully_visible && hovered && !item.fixed {
            gui.draw_rect(
                icon,
                [
                    0x90 as f32 / 255.0,
                    0x90 as f32 / 255.0,
                    0x90 as f32 / 255.0,
                    0xA0 as f32 / 255.0,
                ],
            );
            if !selected_side {
                let src_y = if rel_x <= 32.0 { 32.0 } else { 0.0 };
                draw_arrow(gui, scale, row_left, row_top, 0.0, src_y);
            } else {
                // Retirer (gauche) puis monter/descendre (16…32).
                if rel_x <= 16.0 {
                    draw_arrow(gui, scale, row_left, row_top, 32.0, 32.0);
                } else if rel_x <= 32.0 {
                    if rel_y < 16.0 {
                        draw_arrow(gui, scale, row_left, row_top, 96.0, 32.0);
                    } else {
                        draw_arrow(gui, scale, row_left, row_top, 64.0, 32.0);
                    }
                } else {
                    draw_arrow(gui, scale, row_left, row_top, 32.0, 0.0);
                }
            }
        }

        // Nom (`pack.incompatible` si nécessaire) + description sur 2 lignes.
        let text_x = row_left + 34.0;
        let text_y = row_top + 1.0;
        if text_y >= list_top && text_y + 9.0 <= list_bottom {
            gui.draw_text(
                &trim_to_width(gui, &item.display_name(), PACK_TEXT_WIDTH, scale),
                text_x * scale,
                text_y * scale,
                scale,
                WHITE,
            );
        }
        let desc = item.display_description();
        let lines = wrap_two_lines(gui, &desc, PACK_TEXT_WIDTH, scale);
        for (line_idx, line) in lines.iter().enumerate() {
            if line_idx >= PACK_DESCRIPTION_LINES {
                break;
            }
            let line_y = row_top + 12.0 + line_idx as f32 * 9.0;
            if line_y < list_top || line_y + 9.0 > list_bottom {
                continue;
            }
            gui.draw_text(
                line,
                text_x * scale,
                line_y * scale,
                scale,
                [0x80 as f32 / 255.0, 0x80 as f32 / 255.0, 0x80 as f32 / 255.0, 1.0],
            );
        }
    }

    // Barre de défilement à `width − 6` (`PackListWidget.getScrollbarPositionX`).
    let max = max_scroll(rows, gh);
    if max > 0.0 {
        let inner = list_bottom - list_top;
        let max_pos = rows as f32 * PACK_ROW_HEIGHT as f32;
        let thumb = (inner * inner / max_pos).clamp(32.0, (inner - 8.0).max(32.0));
        let k = (scroll as f32 * (inner - thumb) / max as f32 + list_top).max(list_top);
        let sx = (rect[0] / scale + PACK_LIST_WIDTH as f32 - 6.0) * scale;
        // `PackListWidget.getScrollbarPositionX()` = right − 6 (la liste, pas l'écran).
        gui.draw_rect(
            [sx, list_top * scale, 6.0 * scale, inner * scale],
            [0.0, 0.0, 0.0, 1.0],
        );
        gui.draw_rect(
            [sx, k * scale, 6.0 * scale, thumb * scale],
            [128.0 / 255.0, 128.0 / 255.0, 128.0 / 255.0, 1.0],
        );
        gui.draw_rect(
            [sx, k * scale, 5.0 * scale, (thumb - 1.0).max(1.0) * scale],
            [192.0 / 255.0, 192.0 / 255.0, 192.0 / 255.0, 1.0],
        );
    }
}

fn draw_arrow(gui: &mut GuiRenderer, scale: f32, x: f32, y: f32, u: f32, v: f32) {
    gui.draw_region(
        PACK_ARROWS_TEXTURE,
        [x * scale, y * scale, 32.0 * scale, 32.0 * scale],
        [u, v, 32.0, 32.0],
        WHITE,
    );
}

fn trim_to_width(gui: &GuiRenderer, text: &str, max_gui_w: f32, scale: f32) -> String {
    if gui.text_width(text, scale) <= max_gui_w * scale {
        return text.to_string();
    }
    let ellipsis = "...";
    let mut out = String::new();
    for ch in text.chars() {
        let candidate = format!("{out}{ch}");
        if gui.text_width(&format!("{candidate}{ellipsis}"), scale) > max_gui_w * scale {
            break;
        }
        out.push(ch);
    }
    out.push_str(ellipsis);
    out
}

fn wrap_two_lines(gui: &GuiRenderer, text: &str, max_gui_w: f32, scale: f32) -> Vec<String> {
    let mut lines = Vec::new();
    let mut current = String::new();
    for word in text.split_whitespace() {
        let candidate = if current.is_empty() {
            word.to_string()
        } else {
            format!("{current} {word}")
        };
        if gui.text_width(&candidate, scale) <= max_gui_w * scale {
            current = candidate;
        } else {
            if !current.is_empty() {
                lines.push(std::mem::take(&mut current));
                if lines.len() == PACK_DESCRIPTION_LINES {
                    break;
                }
            }
            current = word.to_string();
        }
    }
    if !current.is_empty() && lines.len() < PACK_DESCRIPTION_LINES {
        lines.push(current);
    }
    for line in &mut lines {
        *line = trim_to_width(gui, line, max_gui_w, scale);
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(id: &str, name: &str, compat: PackCompat, fixed: bool) -> PackItem {
        PackItem {
            id: id.to_string(),
            name: name.to_string(),
            description: format!("{name} description"),
            compat,
            fixed,
            local_path: None,
        }
    }

    fn sample() -> PackSelection {
        PackSelection::new(
            PackKind::Data,
            vec![
                item("bundle", "Bundles", PackCompat::Compatible, false),
                item("file:Old", "Old", PackCompat::Older, false),
            ],
            vec![
                item("file:A", "A", PackCompat::Compatible, false),
                item("vanilla", "Default", PackCompat::Compatible, true),
            ],
        )
    }

    #[test]
    fn layout_vanilla_320x240() {
        let l = pack_selection_layout(320.0, 240.0, 1.0);
        // `PackListWidget(200, height, 32, height − 55 + 4, 36)`.
        assert_eq!(l.title_y, 8.0);
        assert_eq!(l.subtitle_y, 20.0);
        assert_eq!(l.left, [320.0 / 2.0 - 204.0, 32.0, 200.0, 240.0 - 51.0 - 32.0]);
        assert_eq!(l.right, [320.0 / 2.0 + 4.0, 32.0, 200.0, 157.0]);
        assert_eq!(l.open_folder, [6.0, 192.0, 150.0, 20.0]);
        assert_eq!(l.done, [164.0, 192.0, 150.0, 20.0]);
        // 157 px internes − 4 = 153 ; une liste de 5 lignes déborde de 27 px.
        assert_eq!(max_scroll(5, 240.0), 27.0);
        assert_eq!(max_scroll(4, 240.0), 0.0);
    }

    #[test]
    fn enable_respecte_default_en_derniere_position() {
        let mut s = sample();
        assert!(s.enable("bundle"));
        // Bundles s'insère avant Default (pack fixe).
        let ids: Vec<_> = s.selected.iter().map(|p| p.id.as_str()).collect();
        assert_eq!(ids, ["file:A", "bundle", "vanilla"]);
        assert!(!s.enable("bundle"), "un pack déjà sélectionné n'est pas disponible");
    }

    #[test]
    fn disable_et_ordre_des_packs() {
        let mut s = sample();
        assert!(!s.disable("vanilla"), "Default est obligatoire");
        assert!(s.disable("file:A"));
        assert!(s.available.iter().any(|p| p.id == "file:A"));
        assert!(s.selected.iter().all(|p| p.id != "file:A"));

        assert!(s.enable("bundle"));
        assert!(s.enable("file:Old"));
        // Ordre initial : bundle, Old, Default ; montée de Old.
        assert_eq!(
            s.selected.iter().map(|p| p.id.as_str()).collect::<Vec<_>>(),
            ["bundle", "file:Old", "vanilla"]
        );
        assert!(s.move_by("file:Old", -1));
        assert_eq!(
            s.selected.iter().map(|p| p.id.as_str()).collect::<Vec<_>>(),
            ["file:Old", "bundle", "vanilla"]
        );
        assert!(!s.move_by("file:Old", -1), "ne peut pas dépasser le début");
        assert!(!s.move_by("bundle", 1), "ne peut pas dépasser Default");
    }

    #[test]
    fn ids_data_packs_inversent_l_affichage() {
        let mut s = sample();
        assert_eq!(s.selected_data_pack_ids(), vec!["vanilla", "file/A"]);
        assert!(s.enable("file:Old"));
        // Affichage : A (haut) puis Old ; Enabled = basse → haute priorité.
        assert_eq!(
            s.selected_data_pack_ids(),
            vec!["vanilla", "file/Old", "file/A"]
        );
    }

    #[test]
    fn clic_available_selected_et_fleches() {
        let mut s = sample();
        let scale = 1.0;
        // Largeur suffisante pour les deux listes (408 px + marges).
        let (gw, gh) = (640.0, 480.0);
        let l = pack_selection_layout(gw, gh, scale);
        let left = l.left[0] + 7.0;
        let right = l.right[0] + 7.0;
        // Available[0] = Bundles, icône ligne 0 (y = 49), clic x dans l'icône.
        assert_eq!(s.click(left, 60.0, scale, gw, gh), PackClick::Changed);
        assert!(s.selected.iter().any(|p| p.id == "bundle"));
        // Selected[0] = A : clic gauche → Available.
        assert_eq!(s.click(right, 60.0, scale, gw, gh), PackClick::Changed);
        assert!(s.available.iter().any(|p| p.id == "file:A"));
        // Clic hors zone : aucun effet.
        assert_eq!(s.click(630.0, 60.0, scale, gw, gh), PackClick::None);
    }

    #[test]
    fn clic_incompatible_ouvre_confirmation_puis_active() {
        let mut s = sample();
        let scale = 1.0;
        let (gw, gh) = (640.0, 480.0);
        let left = pack_selection_layout(gw, gh, scale).left[0] + 7.0;
        // Available[1] = Old (2e ligne, y = 85).
        assert_eq!(s.click(left, 90.0, scale, gw, gh), PackClick::Changed);
        assert!(s.dialog.is_some(), "confirmation d'incompatibilité");
        assert!(!s.selected.iter().any(|p| p.id == "file:Old"));
        // « Yes » : boutons dépendent du nombre de lignes dessinées ; simule le
        // rendu en fixant une ligne.
        s.dialog_lines = vec!["ligne".to_string()];
        let cl = confirm::confirm_layout_lines(gw, gh, scale, 1);
        assert_eq!(s.click(cl.yes[0] + 1.0, cl.yes[1] + 1.0, scale, gw, gh), PackClick::Changed);
        assert!(s.selected.iter().any(|p| p.id == "file:Old"));
        assert!(s.dialog.is_none());
    }

    /// Le `ConfirmScreen` d'incompatibilité utilise le message long
    /// `pack.incompatible.confirm.new/old`, pas la ligne courte de l'entrée.
    #[test]
    fn confirmation_incompatible_utilise_le_message_long() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let mut s = sample();
        let scale = 1.0;
        let (gw, gh) = (640.0, 480.0);
        let left = pack_selection_layout(gw, gh, scale).left[0] + 7.0;
        assert_eq!(s.click(left, 90.0, scale, gw, gh), PackClick::Changed);
        let dialog = s.dialog.as_ref().expect("dialogue d'incompatibilité");
        assert_eq!(
            dialog.message,
            lang_or(
                "pack.incompatible.confirm.old",
                "This pack was made for an older version of Minecraft and may no longer work correctly.",
            ),
            "message = clé dédiée à la confirmation"
        );
        assert_ne!(
            dialog.message,
            item("file:Old", "Old", PackCompat::Older, false).display_description(),
            "pas la ligne courte de l'entrée"
        );
        assert_eq!(PackCompat::Newer.confirm_key(), Some("pack.incompatible.confirm.new"));
        assert_eq!(PackCompat::Compatible.confirm_key(), None);
    }

    #[test]
    fn echo_dialogue_est_consomme() {
        let mut s = sample();
        s.queue_drop(PathBuf::from("/tmp/pack.zip"));
        assert!(s.dismiss_dialog());
        assert!(!s.dismiss_dialog());
    }

    #[test]
    fn affichage_incompatible_remplace_nom_et_description() {
        let it = item("file:Old", "Old", PackCompat::Older, false);
        assert_eq!(it.display_name(), "Incompatible");
        assert!(it.display_description().contains("older") || it.display_description().contains("ancienne"));
    }

    #[test]
    fn copie_d_un_dossier_de_pack_et_refus_ecrasement() {
        let root = std::env::temp_dir().join(format!(
            "mcrs-pack-copy-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        let source = root.join("MyPack");
        std::fs::create_dir_all(source.join("assets/minecraft")).unwrap();
        std::fs::write(
            source.join("pack.mcmeta"),
            r#"{"pack":{"pack_format":15,"description":"Test"}}"#,
        )
        .unwrap();
        std::fs::write(source.join("assets/minecraft/test.txt"), "ok").unwrap();
        let dest = root.join("dest");

        copy_drop_paths(std::slice::from_ref(&source), &dest).unwrap();
        assert!(dest.join("MyPack/pack.mcmeta").is_file());
        assert!(dest.join("MyPack/assets/minecraft/test.txt").is_file());
        // Deuxième dépôt du même nom : erreur explicite, pas d'écrasement.
        let error = copy_drop_paths(std::slice::from_ref(&source), &dest).unwrap_err();
        assert!(error.contains("existe déjà"), "{error}");

        let _ = std::fs::remove_dir_all(&root);
    }
}
