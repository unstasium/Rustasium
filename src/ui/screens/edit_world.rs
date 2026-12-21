// ui/screens/edit_world.rs — EditWorldScreen (porté de
// `client/gui/screens/worldselection/EditWorldScreen.java`, 1.20.1).
//
// Géométrie Vanilla (unités GUI ; `width`/`height` = gw/gh, `scale` = pixels/GUI) :
//   titre        : (width/2, 15) centré, blanc
//   label du nom : (width/2 − 100, 24), couleur 10526880 (0xA0A0A0)
//   champ du nom : (width/2 − 100, 38, 200, 20)  (EditBox, focus initial)
//   boutons      : (width/2 − 100, height/4 + 5 + 24·i, 200, 20) :
//                  i = 0 Reset Icon, 1 Open Folder, 2 Make Backup,
//                      3 Open Backups Folder, 4 Optimize World
//   Save         : (width/2 − 100, height/4 + 144 + 5, 98, 20)
//   Cancel       : (width/2 + 2,   height/4 + 144 + 5, 98, 20)
//
// Écarts documentés (le reste suit le Java) :
//   · **Reset Icon** : actif si `saves/<monde>/icon.png` est un fichier régulier
//     (`LevelStorageAccess.getIconFile` + `Files.isRegularFile`) ; le clic
//     supprime silencieusement le fichier (`FileUtils.deleteQuietly`) puis
//     grise le bouton jusqu'à la réouverture de l'écran (le Java 1.20.1 ne
//     recrée pas d'icône : aucune méthode `recreateFolderIcon` dans cette
//     version ; seule la vignette de la liste est rechargée au prochain
//     démarrage). Les mondes Java importés restent en **lecture seule**
//     (politique du projet) : le bouton est grisé et aucune suppression n'est
//     effectuée sur leur dossier ;
//   · **Optimize World** toujours grisé : pas de DataFixerUpper dans le moteur
//     (aucune montée de version de chunks à appliquer ; le Java ouvre alors
//     `BackupConfirmScreen` → `OptimizeWorldScreen.create`) ;
//   · **Delete** absent : le Java 1.20.1 ne le propose pas dans EditWorldScreen
//     (la suppression est un bouton de SelectWorldScreen) ;
//   · **Make Backup** produit une archive zip dans `./backups` comme
//     `EditWorldScreen.makeBackupAndShowToast`, le retour est affiché en haut à
//     droite de l'écran (équivalent du `SystemToast`).
//
// Le champ nom est un `EditBox` : le tampon appartient à `App` (cf.
// `EditWorldState`) — la saisie clavier de `GameState::SelectWorld` écrit dans
// `App::world_search`, réutilisé ici comme champ (contrainte : `keyboard.rs`
// est hors périmètre).

use crate::render::gui::GuiRenderer;
use crate::ui::screens::select_world::draw_edit_box;
use crate::ui::{draw_button_labeled, draw_dirt_background, hit, lang_or, WHITE};

/// Layout de `EditWorldScreen` (coordonnées Vanilla exactes).
pub struct EditWorldLayout {
    /// Ordonnée du titre (15).
    pub title_y: f32,
    /// Position du label « World Name » (`width/2 − 100`, 24).
    pub name_label: [f32; 2],
    /// Champ du nom (`width/2 − 100`, 38, 200, 20).
    pub name: [f32; 4],
    pub reset_icon: [f32; 4],
    pub open_folder: [f32; 4],
    pub backup: [f32; 4],
    pub backup_folder: [f32; 4],
    pub optimize: [f32; 4],
    pub save: [f32; 4],
    pub cancel: [f32; 4],
}

/// Calcule le layout d'`EditWorldScreen`.
pub fn edit_world_layout(gw: f32, gh: f32, scale: f32) -> EditWorldLayout {
    let r = |x: f32, y: f32, w: f32, h: f32| [x * scale, y * scale, w * scale, h * scale];
    let y0 = (gh / 4.0).floor();
    let cx = gw / 2.0;
    EditWorldLayout {
        title_y: 15.0 * scale,
        name_label: [(cx - 100.0) * scale, 24.0 * scale],
        name: r(cx - 100.0, 38.0, 200.0, 20.0),
        reset_icon: r(cx - 100.0, y0 + 5.0, 200.0, 20.0),
        open_folder: r(cx - 100.0, y0 + 29.0, 200.0, 20.0),
        backup: r(cx - 100.0, y0 + 53.0, 200.0, 20.0),
        backup_folder: r(cx - 100.0, y0 + 77.0, 200.0, 20.0),
        optimize: r(cx - 100.0, y0 + 101.0, 200.0, 20.0),
        save: r(cx - 100.0, y0 + 149.0, 98.0, 20.0),
        cancel: r(cx + 2.0, y0 + 149.0, 98.0, 20.0),
    }
}

/// État de l'écran EditWorld (modal au-dessus de SelectWorld).
pub struct EditWorldState {
    /// Index du monde édité dans `App::world_saves`.
    pub orig: usize,
    /// Filtre de recherche de SelectWorld, restauré à la fermeture (le champ nom
    /// réutilise `App::world_search`).
    pub prev_search: String,
    /// Message de retour de la sauvegarde (« Backed up: … ») + expiration.
    pub status: Option<(String, std::time::Instant)>,
    /// `resetIcon` actif : `icon.png` présent à l'ouverture (et monde natif
    /// modifiable) ; passé à `false` après le clic, comme le bouton Java.
    pub reset_icon_active: bool,
}

/// Durée d'affichage du message de sauvegarde (secondes), équivalent du toast.
pub const STATUS_SECONDS: f32 = 5.0;

/// Chemin de l'icône d'un monde (`LevelStorageAccess.getIconFile` →
/// `LevelResource.ICON_FILE` = `icon.png` à la racine du dossier du monde).
pub fn icon_path(save: &crate::saves::WorldSave) -> std::path::PathBuf {
    if save.path.as_os_str().is_empty() {
        crate::saves::world_path(&save.dir).join("icon.png")
    } else {
        save.path.join("icon.png")
    }
}

/// `Files.isRegularFile(icon.png)` : le bouton Reset Icon est-il actif ?
/// Les mondes Java importés sont en lecture seule dans ce projet → grisé.
pub fn icon_present(save: &crate::saves::WorldSave) -> bool {
    !save.is_java() && icon_path(save).is_file()
}

/// `EditWorldScreen` resetIcon : `FileUtils.deleteQuietly(getIconFile())`
/// (uniquement si le fichier est un fichier régulier présent). Renvoie `true`
/// si un fichier a été supprimé. Refusé pour les mondes Java (lecture seule).
pub fn reset_icon(save: &crate::saves::WorldSave) -> bool {
    if save.is_java() {
        eprintln!("[WORLD] monde Java en lecture seule : Reset Icon refusé");
        return false;
    }
    let path = icon_path(save);
    if path.is_file() {
        let _ = std::fs::remove_file(&path);
        true
    } else {
        false
    }
}

impl EditWorldState {
    /// Message de sauvegarde encore valide (`None` après expiration).
    pub fn visible_status(&self) -> Option<&str> {
        match &self.status {
            Some((msg, at)) if at.elapsed().as_secs_f32() < STATUS_SECONDS => Some(msg.as_str()),
            _ => None,
        }
    }
}

/// Libellé traduit (repli si `language.json` est absent).
fn tr(key: &str, fallback: &str) -> String {
    lang_or(key, fallback)
}

/// Dessine `EditWorldScreen`.
///
/// `name` = valeur courante du champ (tampon `App::world_search`),
/// `save_active` = le bouton Save est actif (nom non vide, comme le responder
/// du Java), `status` = message de sauvegarde éventuel (toast),
/// `reset_icon_active` = le bouton Reset Icon est actif (`icon.png` présent,
/// grisé après le clic comme le Java).
#[allow(clippy::too_many_arguments)]
pub fn draw_edit_world(
    gui: &mut GuiRenderer,
    scale: f32,
    l: &EditWorldLayout,
    name: &str,
    save_active: bool,
    status: Option<&str>,
    reset_icon_active: bool,
    mouse: (f32, f32),
) {
    let (sw, _sh) = gui.screen;
    // `Screen.renderBackground` → dirt tuilé teinté 0.25 (comme ConfirmScreen).
    draw_dirt_background(gui, scale, 0.0);

    // Titre : `drawCenteredString(font, title, width/2, 15, 0xFFFFFF)`.
    let title = tr("selectWorld.edit.title", "Edit World");
    let tw = gui.text_width(&title, scale);
    gui.draw_text(&title, (sw - tw) / 2.0, l.title_y, scale, WHITE);

    // Label du nom : `drawString(font, NAME_LABEL, width/2 − 100, 24, 10526880)`.
    gui.draw_text(
        &tr("selectWorld.enterName", "World Name"),
        l.name_label[0],
        l.name_label[1],
        scale,
        [160.0 / 255.0, 160.0 / 255.0, 160.0 / 255.0, 1.0],
    );
    // Champ : focus initial (Vanilla `setInitialFocus(this.nameEdit)`), pas de
    // placeholder (l'EditBox Java n'en affiche pas).
    draw_edit_box(gui, scale, l.name, name, "", true);

    // Boutons (l'ordre du Java ; Optimize reste grisé : pas de DataFixerUpper).
    let reset = tr("selectWorld.edit.resetIcon", "Reset Icon");
    draw_button_labeled(
        gui,
        l.reset_icon,
        &reset,
        hit(l.reset_icon, mouse.0, mouse.1),
        !reset_icon_active,
        scale,
    );
    let open = tr("selectWorld.edit.openFolder", "Open World Folder");
    draw_button_labeled(
        gui,
        l.open_folder,
        &open,
        hit(l.open_folder, mouse.0, mouse.1),
        false,
        scale,
    );
    let backup = tr("selectWorld.edit.backup", "Make Backup");
    draw_button_labeled(
        gui,
        l.backup,
        &backup,
        hit(l.backup, mouse.0, mouse.1),
        false,
        scale,
    );
    let backups = tr("selectWorld.edit.backupFolder", "Open Backups Folder");
    draw_button_labeled(
        gui,
        l.backup_folder,
        &backups,
        hit(l.backup_folder, mouse.0, mouse.1),
        false,
        scale,
    );
    let optimize = tr("selectWorld.edit.optimize", "Optimize World");
    draw_button_labeled(
        gui,
        l.optimize,
        &optimize,
        hit(l.optimize, mouse.0, mouse.1),
        true,
        scale,
    );

    // Save (désactivé si le nom est vide) + Cancel.
    let save = tr("selectWorld.edit.save", "Save");
    draw_button_labeled(
        gui,
        l.save,
        &save,
        hit(l.save, mouse.0, mouse.1),
        !save_active,
        scale,
    );
    let cancel = tr("gui.cancel", "Cancel");
    draw_button_labeled(
        gui,
        l.cancel,
        &cancel,
        hit(l.cancel, mouse.0, mouse.1),
        false,
        scale,
    );

    // Message de sauvegarde (équivalent du toast, en haut à droite).
    if let Some(status) = status {
        let w = gui.text_width(status, scale);
        gui.draw_text(status, sw - w - 4.0 * scale, 4.0 * scale, scale, WHITE);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Positions exactes du Java pour 320×240 (scale 1) et mise à l'échelle.
    #[test]
    fn layout_matches_vanilla() {
        let l = edit_world_layout(320.0, 240.0, 1.0);
        // height/4 = 60 ; title y = 15 ; label (60, 24) ; champ (60, 38, 200, 20).
        assert_eq!(l.title_y, 15.0);
        assert_eq!(l.name_label, [60.0, 24.0]);
        assert_eq!(l.name, [60.0, 38.0, 200.0, 20.0]);
        // Boutons : y = 60 + 5 + 24·i.
        assert_eq!(l.reset_icon, [60.0, 65.0, 200.0, 20.0]);
        assert_eq!(l.open_folder, [60.0, 89.0, 200.0, 20.0]);
        assert_eq!(l.backup, [60.0, 113.0, 200.0, 20.0]);
        assert_eq!(l.backup_folder, [60.0, 137.0, 200.0, 20.0]);
        assert_eq!(l.optimize, [60.0, 161.0, 200.0, 20.0]);
        // Save / Cancel : y = 60 + 144 + 5 = 209, 98 px, x = 60 / 162.
        assert_eq!(l.save, [60.0, 209.0, 98.0, 20.0]);
        assert_eq!(l.cancel, [162.0, 209.0, 98.0, 20.0]);

        // Scale 2 : tout est multiplié.
        let s = edit_world_layout(320.0, 240.0, 2.0);
        assert_eq!(s.title_y, 30.0);
        assert_eq!(s.name, [120.0, 76.0, 400.0, 40.0]);
        assert_eq!(s.save, [120.0, 418.0, 196.0, 40.0]);
        assert_eq!(s.cancel, [324.0, 418.0, 196.0, 40.0]);
    }

    /// Le message de sauvegarde expire (équivalent du toast).
    #[test]
    fn status_expires() {
        let st = EditWorldState {
            orig: 0,
            prev_search: String::new(),
            status: Some(("Backed up: W".to_string(), std::time::Instant::now())),
            reset_icon_active: false,
        };
        assert_eq!(st.visible_status(), Some("Backed up: W"));
        let old = EditWorldState {
            orig: 0,
            prev_search: String::new(),
            status: Some((
                "old".to_string(),
                std::time::Instant::now() - std::time::Duration::from_secs(30),
            )),
            reset_icon_active: false,
        };
        assert_eq!(old.visible_status(), None);
    }

    /// Reset Icon : actif si `icon.png` est un fichier régulier, supprimé au
    /// clic (une seule fois), et jamais touché pour un monde Java.
    #[test]
    fn reset_icon_removes_regular_icon_file() {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let dir = format!("__test_edit_icon_{}_{nanos}", std::process::id());
        let path = crate::saves::world_path(&dir);
        std::fs::create_dir_all(&path).unwrap();
        let save = crate::saves::WorldSave {
            name: "IconWorld".into(),
            dir: dir.clone(),
            path: path.clone(),
            ..crate::saves::WorldSave::default()
        };
        // Sans fichier : bouton grisé, reset sans effet.
        assert!(!icon_present(&save));
        assert!(!reset_icon(&save));
        // Fichier régulier : actif puis supprimé.
        let icon = path.join("icon.png");
        std::fs::write(&icon, b"png").unwrap();
        assert!(icon_present(&save));
        assert!(reset_icon(&save));
        assert!(!icon.exists());
        assert!(!icon_present(&save));
        assert!(!reset_icon(&save), "plus rien à supprimer");
        // Dossier nommé icon.png : `is_file()` faux, non supprimé.
        let icon_dir = path.join("icon.png");
        std::fs::create_dir_all(&icon_dir).unwrap();
        assert!(!icon_present(&save));
        assert!(!reset_icon(&save));
        assert!(icon_dir.is_dir());
        // Monde Java : lecture seule.
        let icon_file = path.join("icon.png");
        let _ = std::fs::remove_dir_all(&icon_file);
        std::fs::write(icon_file, b"png").unwrap();
        let java = crate::saves::WorldSave {
            format: crate::saves::WorldFormat::Java,
            ..save.clone()
        };
        assert!(!icon_present(&java));
        assert!(!reset_icon(&java));
        assert!(path.join("icon.png").is_file());
        let _ = std::fs::remove_dir_all(&path);
    }
}
