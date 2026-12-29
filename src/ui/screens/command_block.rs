// ui/screens/command_block.rs — Écran d'édition des blocs de commande
// (`AbstractCommandBlockEditScreen` + `CommandBlockEditScreen`, Minecraft
// 1.20.1).
//
// Portage fidèle de la géométrie et des contrôles Vanilla :
//   · titre `advMode.setCommand` centré à `(width/2, 20)` (blanc, ombre) ;
//   · libellé `advMode.command` à `(width/2 − 150, 40)` gris `0xA0A0A0` ;
//   · `commandEdit` (`EditBox` 300×20 à `(width/2 − 150, 50)`, 32 500
//     caractères max, focus initial) ;
//   · sortie précédente : `previousEdit` (276×20 à `(width/2 − 150, 135)`,
//     non éditable, valeur `trackOutput ? lastOutput.getString() : "-"`) et
//     son libellé `advMode.previousOutput` à `(width/2 − 150, i + 4)` avec
//     `i = 75` puis, si le texte n'est pas vide, `i += 5*9 + 1 + 135 − 135`
//     (soit `y = 125` GUI) — masqués tous les deux quand la valeur est vide
//     (`if (!this.previousEdit.getValue().isEmpty())`) ;
//   · bouton `outputButton` 20×20 à `(width/2 + 130, 135)` :
//     `CycleButton.booleanBuilder("O", "X")` affichant seulement la valeur
//     (`trackOutput` : O = coché / X = décoché) ; le basculer met à jour la
//     sortie précédente (`updatePreviousOutput`) ;
//   · `doneButton` (150×20 à `(width/2 − 154, height/4 + 132)`, `gui.done`) et
//     `cancelButton` (150×20 à `(width/2 + 4, height/4 + 132)`, `gui.cancel`) ;
//   · boutons de mode 100×20 à `y = 165` :
//     – `modeButton` à `width/2 − 154` : `CycleButton<Mode>` sur
//       `CommandBlockEntity.Mode.values()` = `[SEQUENCE (Chain), AUTO
//       (Repeat), REDSTONE (Impulse)]` (libellés `advMode.mode.sequence`,
//       `advMode.mode.auto`, `advMode.mode.redstone`) ;
//     – `conditionalButton` à `width/2 − 50` : `Conditional` /
//       `Unconditional` (`advMode.mode.conditional` / `.unconditional`) ;
//     – `autoexecButton` à `width/2 + 54` : `Always Active` /
//       `Needs Redstone` (`advMode.mode.autoexec.bat` /
//       `advMode.mode.redstoneTriggered`) ;
//     tous `displayOnlyValue` : seul le libellé de la valeur est affiché ;
//   · Entrée / Entrée pavé numérique → `onDone` (`populateAndSendPacket` puis
//     fermeture), Échap → `onClose`/Cancel ;
//   · `Done` applique l'édition (`CommandBlockRegistry::apply_edit` +
//     `edit_world_state` côté `App`, équivalent `handleSetCommandBlock`) :
//     `setCommand` (reset `successCount`), `setTrackOutput` (efface
//     `LastOutput` si décoché), mode (change la variante du bloc),
//     `conditional`, `setAutomatic`.
//
// Écarts documentés :
//   · la liste de complétion `CommandSuggestions` (suggestions de commandes,
//     flèches haut/bas, Tab) n'est pas affichée : l'`EditBox` de commande reste
//     éditable (saisie en fin de texte + retour arrière ; pas de curseur
//     mobile/selection/suppression) ;
//   · l'ouverture de l'écran depuis `CommandBlock.use` (clic droit en
//     créatif/op) est câblée dans `app/gameplay.rs::use_block`
//     (`open_command_block_editor_with_world`) ; `MinecartCommandBlock.interact`
//     ouvre la variante `MinecartCommandBlockEditScreen` (`open_minecart_editor`,
//     `getPreviousY() = 150`, sans boutons de mode, application à
//     `WorldsUi::minecarts` à `Done`).

use std::cell::RefCell;

use crate::render::gui::GuiRenderer;
use crate::ui::WHITE;
use crate::world::command_block::{CommandBlockEdit, CommandBlockMode};
use crate::world::tick::Pos;

/// Longueur maximale de `commandEdit` (`EditBox.setMaxLength(32500)`).
pub const COMMAND_MAX_LENGTH: usize = 32500;
/// Longueur maximale de `previousEdit` (non éditable ici).
pub const PREVIOUS_MAX_LENGTH: usize = 32500;
/// Ordre de `CommandBlockEntity.Mode.values()` (cycle du bouton de mode).
pub const VANILLA_MODES: [CommandBlockMode; 3] = [
    CommandBlockMode::Chain,
    CommandBlockMode::Repeating,
    CommandBlockMode::Impulse,
];

/// État de l'écran d'édition ouvert.
#[derive(Debug, Clone)]
pub struct CommandBlockEditor {
    pub pos: Pos,
    /// `Some(index)` pour un wagonnet de bloc de commande
    /// (`MinecartCommandBlockEditScreen`) : pas de boutons mode/conditional/
    /// autoexec, `previousEdit` à y = 150, application à `WorldsUi::minecarts`.
    pub minecart: Option<usize>,
    pub command: String,
    pub track_output: bool,
    pub mode: CommandBlockMode,
    pub conditional: bool,
    pub autoexec: bool,
    /// Valeur affichée dans `previousEdit` (`""` → champ et libellé masqués).
    pub previous_output: String,
    /// Dernière sortie connue (`BaseCommandBlock.getLastOutput().getString()`).
    pub last_output: Option<String>,
}

impl CommandBlockEditor {
    fn new(pos: Pos, edit: CommandBlockEdit, last_output: Option<String>) -> Self {
        let mut editor = Self {
            pos,
            minecart: None,
            command: edit.command,
            track_output: edit.track_output,
            mode: edit.mode,
            conditional: edit.conditional,
            autoexec: edit.autoexec,
            previous_output: String::new(),
            last_output,
        };
        editor.update_previous_output();
        editor
    }

    /// `updatePreviousOutput(flag)` : `flag ? getLastOutput().getString() :
    /// "-"`. `getLastOutput()` vaut `EMPTY` sans sortie → chaîne vide.
    fn update_previous_output(&mut self) {
        self.previous_output = if self.track_output {
            self.last_output.clone().unwrap_or_default()
        } else {
            "-".to_string()
        };
    }

    /// Le champ sortie précédente est-il visible ?
    pub fn previous_visible(&self) -> bool {
        !self.previous_output.is_empty()
    }

    /// Saisie dans `commandEdit` (`EditBox.charTyped`, 32 500 caractères).
    pub fn push_char(&mut self, ch: char) -> bool {
        if ch.is_control() || self.command.chars().count() >= COMMAND_MAX_LENGTH {
            return false;
        }
        self.command.push(ch);
        true
    }

    /// Retour arrière dans `commandEdit`.
    pub fn backspace(&mut self) -> bool {
        self.command.pop().is_some()
    }

    /// Bascule `outputButton` puis met à jour la sortie précédente.
    pub fn toggle_output(&mut self) {
        self.track_output = !self.track_output;
        self.update_previous_output();
    }

    /// Cycle du bouton de mode (`CycleButton.onPress` : Shift → précédent).
    pub fn cycle_mode(&mut self, backward: bool) {
        let i = VANILLA_MODES
            .iter()
            .position(|m| *m == self.mode)
            .unwrap_or(0);
        let n = VANILLA_MODES.len();
        let next = if backward {
            (i + n - 1) % n
        } else {
            (i + 1) % n
        };
        self.mode = VANILLA_MODES[next];
    }

    /// Bascule `conditionalButton` (`Conditional` ↔ `Unconditional`).
    pub fn toggle_conditional(&mut self) {
        self.conditional = !self.conditional;
    }

    /// Bascule `autoexecButton` (`Always Active` ↔ `Needs Redstone`).
    pub fn toggle_autoexec(&mut self) {
        self.autoexec = !self.autoexec;
    }

    /// État transmis par `populateAndSendPacket`.
    pub fn edit(&self) -> CommandBlockEdit {
        CommandBlockEdit {
            command: self.command.clone(),
            track_output: self.track_output,
            mode: self.mode,
            conditional: self.conditional,
            autoexec: self.autoexec,
        }
    }
}

thread_local! {
    static EDITOR: RefCell<Option<CommandBlockEditor>> = const { RefCell::new(None) };
}

/// Ouvre l'écran pour le bloc de commande à `pos`.
pub fn open_editor(pos: Pos, edit: CommandBlockEdit, last_output: Option<String>) {
    EDITOR.with(|slot| *slot.borrow_mut() = Some(CommandBlockEditor::new(pos, edit, last_output)));
}

/// Ouvre l'écran pour le wagonnet de bloc de commande `index`
/// (`MinecartCommandBlock.interact` → `MinecartCommandBlockEditScreen`).
pub fn open_minecart_editor(index: usize, edit: CommandBlockEdit, last_output: Option<String>) {
    EDITOR.with(|slot| {
        let mut editor = CommandBlockEditor::new((0, 0, 0), edit, last_output);
        editor.minecart = Some(index);
        *slot.borrow_mut() = Some(editor);
    });
}

/// L'éditeur est-il ouvert ?
pub fn editor_open() -> bool {
    EDITOR.with(|slot| slot.borrow().is_some())
}

/// Récupère et ferme l'éditeur (`Done`/`Cancel`).
pub fn close_editor() -> Option<CommandBlockEditor> {
    EDITOR.with(|slot| slot.borrow_mut().take())
}

/// Lecture sans retirer l'éditeur.
pub fn with_editor<R>(f: impl FnOnce(&CommandBlockEditor) -> R) -> Option<R> {
    EDITOR.with(|slot| slot.borrow().as_ref().map(f))
}

/// Mutation de l'éditeur.
pub fn with_editor_mut<R>(f: impl FnOnce(&mut CommandBlockEditor) -> R) -> Option<R> {
    EDITOR.with(|slot| slot.borrow_mut().as_mut().map(f))
}

/// Action renvoyée par un clic / Entrée.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CommandBlockAction {
    /// Clic consommé sans action.
    Consumed,
    /// `onDone` : `populateAndSendPacket` puis fermeture.
    Done,
    /// `onClose` / `onCancel` : fermeture sans appliquer.
    Cancel,
}

/// Géométrie en pixels physiques (`width/height` en unités GUI × `scale`).
#[derive(Debug, Clone)]
pub struct CommandBlockLayout {
    pub title: [f32; 2],
    pub command_label: [f32; 2],
    pub command_field: [f32; 4],
    pub previous_label: [f32; 2],
    pub previous_field: [f32; 4],
    pub output_button: [f32; 4],
    pub done: [f32; 4],
    pub cancel: [f32; 4],
    pub mode_button: [f32; 4],
    pub conditional_button: [f32; 4],
    pub autoexec_button: [f32; 4],
}

/// `AbstractCommandBlockEditScreen.init/render` + `CommandBlockEditScreen.
/// init` : positions exactes en unités GUI, multipliées par `scale`.
pub fn layout(sw: f32, sh: f32, scale: f32, previous_visible: bool) -> CommandBlockLayout {
    layout_for(false, sw, sh, scale, previous_visible)
}

/// Variante `MinecartCommandBlockEditScreen` (`minecart = true` :
/// `getPreviousY()` = 150, pas de boutons de mode).
pub fn layout_for(
    minecart: bool,
    sw: f32,
    sh: f32,
    scale: f32,
    previous_visible: bool,
) -> CommandBlockLayout {
    let w = sw / scale;
    let h = sh / scale;
    let cx = w / 2.0;
    let r = |x: f32, y: f32, ww: f32, hh: f32| [x * scale, y * scale, ww * scale, hh * scale];
    let p = |x: f32, y: f32| [x * scale, y * scale];
    let previous_y = if minecart { 150.0 } else { 135.0 };
    // `int i = 75; if (!previousEdit.getValue().isEmpty()) i += 5*9 + 1 +
    //  getPreviousY() - 135;`
    let mut i = 75.0f32;
    if previous_visible {
        i += 5.0 * 9.0 + 1.0 + previous_y - 135.0;
    }
    CommandBlockLayout {
        title: p(cx, 20.0),
        command_label: p(cx - 150.0, 40.0),
        command_field: r(cx - 150.0, 50.0, 300.0, 20.0),
        previous_label: p(cx - 150.0, i + 4.0),
        previous_field: r(cx - 150.0, previous_y, 276.0, 20.0),
        output_button: r(cx + 150.0 - 20.0, previous_y, 20.0, 20.0),
        done: r(cx - 4.0 - 150.0, h / 4.0 + 120.0 + 12.0, 150.0, 20.0),
        cancel: r(cx + 4.0, h / 4.0 + 120.0 + 12.0, 150.0, 20.0),
        mode_button: r(cx - 50.0 - 100.0 - 4.0, 165.0, 100.0, 20.0),
        conditional_button: r(cx - 50.0, 165.0, 100.0, 20.0),
        autoexec_button: r(cx + 50.0 + 4.0, 165.0, 100.0, 20.0),
    }
}

/// Libellé du bouton de mode (`CommandBlockEntity.Mode` → `advMode.mode.*`).
pub fn mode_label(mode: CommandBlockMode) -> String {
    match mode {
        CommandBlockMode::Chain => crate::ui::lang_or("advMode.mode.sequence", "Chain"),
        CommandBlockMode::Repeating => crate::ui::lang_or("advMode.mode.auto", "Repeat"),
        CommandBlockMode::Impulse => crate::ui::lang_or("advMode.mode.redstone", "Impulse"),
    }
}

pub fn conditional_label(conditional: bool) -> String {
    if conditional {
        crate::ui::lang_or("advMode.mode.conditional", "Conditional")
    } else {
        crate::ui::lang_or("advMode.mode.unconditional", "Unconditional")
    }
}

pub fn autoexec_label(autoexec: bool) -> String {
    if autoexec {
        crate::ui::lang_or("advMode.mode.autoexec.bat", "Always Active")
    } else {
        crate::ui::lang_or("advMode.mode.redstoneTriggered", "Needs Redstone")
    }
}

/// Libellé `booleanBuilder("O", "X")` (`displayOnlyValue`).
pub fn output_label(track_output: bool) -> &'static str {
    if track_output {
        "O"
    } else {
        "X"
    }
}

/// Résout un clic (`click_mod` avec `shift` pour `CycleButton` : Shift →
/// valeur précédente). `right` est ignoré (les widgets réagissent au clic
/// gauche ; `AbstractWidget.mouseClicked` bouton 0).
pub fn click_mod(
    mx: f32,
    my: f32,
    sw: f32,
    sh: f32,
    scale: f32,
    shift: bool,
) -> CommandBlockAction {
    let hit = crate::ui::hit;
    with_editor_mut(|editor| {
        let layout = layout_for(
            editor.minecart.is_some(),
            sw,
            sh,
            scale,
            editor.previous_visible(),
        );
        if hit(layout.done, mx, my) {
            return CommandBlockAction::Done;
        }
        if hit(layout.cancel, mx, my) {
            return CommandBlockAction::Cancel;
        }
        if hit(layout.output_button, mx, my) {
            editor.toggle_output();
            return CommandBlockAction::Consumed;
        }
        if editor.minecart.is_none() {
            if hit(layout.mode_button, mx, my) {
                editor.cycle_mode(shift);
                return CommandBlockAction::Consumed;
            }
            if hit(layout.conditional_button, mx, my) {
                editor.toggle_conditional();
                return CommandBlockAction::Consumed;
            }
            if hit(layout.autoexec_button, mx, my) {
                editor.toggle_autoexec();
                return CommandBlockAction::Consumed;
            }
        }
        // Clic dans le champ de commande : il reste le champ focalisé
        // (`setInitialFocus(commandEdit)` ; seul champ éditable).
        CommandBlockAction::Consumed
    })
    .unwrap_or(CommandBlockAction::Consumed)
}

/// Clic sans modificateur.
pub fn click(mx: f32, my: f32, sw: f32, sh: f32, scale: f32) -> CommandBlockAction {
    click_mod(mx, my, sw, sh, scale, false)
}

/// Saisie clavier (`on_container_text`).
pub fn text(text: &str) -> bool {
    with_editor_mut(|editor| {
        let mut consumed = false;
        for ch in text.chars() {
            consumed |= editor.push_char(ch);
        }
        consumed
    })
    .unwrap_or(false)
}

/// Retour arrière (`Backspace`).
pub fn backspace() -> bool {
    with_editor_mut(CommandBlockEditor::backspace).unwrap_or(false)
}

/// Entrée / Entrée pavé numérique → `onDone` (`CommandBlockAction::Done`).
pub fn confirm() -> CommandBlockAction {
    if editor_open() {
        CommandBlockAction::Done
    } else {
        CommandBlockAction::Consumed
    }
}

fn label(gui: &mut GuiRenderer, scale: f32, pos: [f32; 2], text: &str) {
    // `drawString(..., 10526880)` = 0xA0A0A0, ombre activée.
    gui.draw_text(text, pos[0], pos[1], scale, [160.0 / 255.0, 160.0 / 255.0, 160.0 / 255.0, 1.0]);
}

/// Dessine l'écran (le fond dégradé est déjà tracé par `app/gui.rs`).
pub fn draw(gui: &mut GuiRenderer, scale: f32, mouse: (f32, f32)) {
    let (sw, sh) = gui.screen;
    let Some(snapshot) = with_editor(|editor| {
        (
            editor.command.clone(),
            editor.track_output,
            editor.mode,
            editor.conditional,
            editor.autoexec,
            editor.previous_output.clone(),
            editor.previous_visible(),
            editor.minecart,
        )
    }) else {
        return;
    };
    let (
        command,
        track_output,
        mode,
        conditional,
        autoexec,
        previous,
        previous_visible,
        minecart,
    ) = snapshot;
    let layout = layout_for(minecart.is_some(), sw, sh, scale, previous_visible);

    // Titre centré (`drawCenteredString(font, SET_COMMAND_LABEL, width/2, 20,
    // 16777215)`).
    let title = crate::ui::lang_or("advMode.setCommand", "Set Console Command for Block");
    let tw = gui.text_width(&title, scale);
    gui.draw_text(&title, layout.title[0] - tw / 2.0, layout.title[1], scale, WHITE);

    // Libellé + champ de commande.
    label(
        gui,
        scale,
        layout.command_label,
        &crate::ui::lang_or("advMode.command", "Console Command"),
    );
    crate::ui::screens::select_world::draw_edit_box(
        gui,
        scale,
        layout.command_field,
        &command,
        "",
        true,
    );

    // Sortie précédente : libellé + champ seulement si non vide.
    if previous_visible {
        label(
            gui,
            scale,
            layout.previous_label,
            &crate::ui::lang_or("advMode.previousOutput", "Previous Output"),
        );
        crate::ui::screens::select_world::draw_edit_box(
            gui,
            scale,
            layout.previous_field,
            &previous,
            "",
            false,
        );
    }

    // Boutons (`super.render` : Done, Cancel, output, mode, conditional,
    // autoexec — tous les `CycleButton` sont `displayOnlyValue`).
    let draw_btn = |gui: &mut GuiRenderer, rect: [f32; 4], text: &str| {
        crate::ui::draw_button_labeled(
            gui,
            rect,
            text,
            crate::ui::hit(rect, mouse.0, mouse.1),
            false,
            scale,
        );
    };
    draw_btn(
        gui,
        layout.done,
        &crate::ui::lang_or("gui.done", "Done"),
    );
    draw_btn(
        gui,
        layout.cancel,
        &crate::ui::lang_or("gui.cancel", "Cancel"),
    );
    draw_btn(
        gui,
        layout.output_button,
        output_label(track_output),
    );
    if minecart.is_none() {
        draw_btn(gui, layout.mode_button, &mode_label(mode));
        draw_btn(
            gui,
            layout.conditional_button,
            &conditional_label(conditional),
        );
        draw_btn(gui, layout.autoexec_button, &autoexec_label(autoexec));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn edit() -> CommandBlockEdit {
        CommandBlockEdit {
            command: "say hi".into(),
            track_output: true,
            mode: CommandBlockMode::Impulse,
            conditional: false,
            autoexec: false,
        }
    }

    /// Géométrie Vanilla à 1280×720 (`scale = 2`, GUI 640×360, cx = 320).
    #[test]
    fn layout_conforme_a_abstract_command_block_edit_screen() {
        let l = layout(1280.0, 720.0, 2.0, false);
        assert_eq!(l.title, [640.0, 40.0]);
        assert_eq!(l.command_label, [340.0, 80.0]); // (320−150)*2, 40*2
        assert_eq!(l.command_field, [340.0, 100.0, 600.0, 40.0]);
        assert_eq!(l.previous_field, [340.0, 270.0, 552.0, 40.0]);
        assert_eq!(l.output_button, [900.0, 270.0, 40.0, 40.0]); // (320+130)*2
        // height/4 + 132 = 90 + 132 = 222 GUI → 444 px.
        assert_eq!(l.done, [332.0, 444.0, 300.0, 40.0]);
        assert_eq!(l.cancel, [648.0, 444.0, 300.0, 40.0]);
        assert_eq!(l.mode_button, [332.0, 330.0, 200.0, 40.0]); // cx−154
        assert_eq!(l.conditional_button, [540.0, 330.0, 200.0, 40.0]); // cx−50
        assert_eq!(l.autoexec_button, [748.0, 330.0, 200.0, 40.0]); // cx+54
        // Sortie masquée : libellé à i=75 → (75+4)*2 ; visible : i=121 → 125*2.
        assert_eq!(l.previous_label, [340.0, 158.0]);
        let shown = layout(1280.0, 720.0, 2.0, true);
        assert_eq!(shown.previous_label, [340.0, 250.0]);
    }

    /// Libellés `CycleButton` (`booleanBuilder("O","X")` et traductions).
    #[test]
    fn libelles_des_boutons_cycliques() {
        assert_eq!(output_label(true), "O");
        assert_eq!(output_label(false), "X");
        assert_eq!(mode_label(CommandBlockMode::Chain), "Chain");
        assert_eq!(mode_label(CommandBlockMode::Repeating), "Repeat");
        assert_eq!(mode_label(CommandBlockMode::Impulse), "Impulse");
        assert_eq!(conditional_label(true), "Conditional");
        assert_eq!(conditional_label(false), "Unconditional");
        assert_eq!(autoexec_label(true), "Always Active");
        assert_eq!(autoexec_label(false), "Needs Redstone");
        // Ordre du cycle : `Mode.values()` = SEQUENCE, AUTO, REDSTONE.
        assert_eq!(
            VANILLA_MODES,
            [
                CommandBlockMode::Chain,
                CommandBlockMode::Repeating,
                CommandBlockMode::Impulse
            ]
        );
    }

    /// `updateGui` / `updatePreviousOutput`, édition, bascules et clics.
    #[test]
    fn edition_bascules_et_clics() {
        let pos = (1, 64, 2);
        // `trackOutput = true` sans sortie → previousEdit vide → masqué.
        open_editor(pos, edit(), None);
        assert!(with_editor(|e| e.previous_output.is_empty()).unwrap());
        assert!(!with_editor(|e| e.previous_visible()).unwrap());
        // Basculer output : décoché → "-" (visible), puis re-coché → "".
        with_editor_mut(|e| e.toggle_output()).unwrap();
        assert!(with_editor(|e| e.previous_output == "-").unwrap());
        with_editor_mut(|e| e.toggle_output()).unwrap();
        assert!(with_editor(|e| e.previous_output.is_empty()).unwrap());
        close_editor();

        // Avec sortie connue : cochée → texte ; décochée → "-".
        open_editor(pos, edit(), Some("ok".into()));
        assert!(with_editor(|e| e.previous_visible() && e.previous_output == "ok").unwrap());
        with_editor_mut(|e| e.toggle_output()).unwrap();
        assert!(with_editor(|e| !e.track_output && e.previous_output == "-").unwrap());
        with_editor_mut(|e| e.toggle_output()).unwrap();
        assert!(with_editor(|e| e.track_output && e.previous_output == "ok").unwrap());

        // Édition : saisie en fin, contrôle refusé, limite non atteinte ici.
        assert!(text("!"));
        assert_eq!(with_editor(|e| e.command.clone()).unwrap(), "say hi!");
        assert!(backspace());
        assert_eq!(with_editor(|e| e.command.clone()).unwrap(), "say hi");
        assert!(!with_editor_mut(|e| e.push_char('\n')).unwrap());

        // Cycle de mode (avant/arrière) depuis Impulse.
        with_editor_mut(|e| e.cycle_mode(false)).unwrap();
        assert_eq!(
            with_editor(|e| e.mode).unwrap(),
            CommandBlockMode::Chain,
            "REDSTONE → SEQUENCE (modulo)"
        );
        with_editor_mut(|e| e.cycle_mode(false)).unwrap();
        assert_eq!(with_editor(|e| e.mode).unwrap(), CommandBlockMode::Repeating);
        with_editor_mut(|e| e.cycle_mode(true)).unwrap();
        assert_eq!(with_editor(|e| e.mode).unwrap(), CommandBlockMode::Chain);
        with_editor_mut(|e| e.toggle_conditional()).unwrap();
        with_editor_mut(|e| e.toggle_autoexec()).unwrap();
        let snap = with_editor(|e| e.edit()).unwrap();
        assert_eq!(snap.command, "say hi");
        assert_eq!(snap.mode, CommandBlockMode::Chain);
        assert!(snap.conditional && snap.autoexec);

        // Clics : bascule boutons, Done, Cancel.
        let scale = 2.0;
        let (sw, sh) = (1280.0, 720.0);
        let l = layout(sw, sh, scale, true);
        let center = |r: [f32; 4]| (r[0] + r[2] / 2.0, r[1] + r[3] / 2.0);
        let (x, y) = center(l.output_button);
        assert_eq!(click(x, y, sw, sh, scale), CommandBlockAction::Consumed);
        assert!(!with_editor(|e| e.track_output).unwrap());
        let (x, y) = center(l.mode_button);
        assert_eq!(click_mod(x, y, sw, sh, scale, true), CommandBlockAction::Consumed);
        assert_eq!(with_editor(|e| e.mode).unwrap(), CommandBlockMode::Impulse);
        let (x, y) = center(l.conditional_button);
        assert_eq!(click(x, y, sw, sh, scale), CommandBlockAction::Consumed);
        assert!(!with_editor(|e| e.conditional).unwrap());
        let (x, y) = center(l.autoexec_button);
        assert_eq!(click(x, y, sw, sh, scale), CommandBlockAction::Consumed);
        assert!(!with_editor(|e| e.autoexec).unwrap());
        let (x, y) = center(l.done);
        assert_eq!(click(x, y, sw, sh, scale), CommandBlockAction::Done);
        let (x, y) = center(l.cancel);
        assert_eq!(click(x, y, sw, sh, scale), CommandBlockAction::Cancel);
        assert_eq!(confirm(), CommandBlockAction::Done);
        let closed = close_editor().expect("éditeur fermé");
        assert_eq!(closed.pos, pos);
        assert!(!editor_open());
        assert_eq!(confirm(), CommandBlockAction::Consumed);
    }
}
