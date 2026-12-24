// ui/screens/jigsaw.rs — Écran d'édition des blocs jigsaw
// (`JigsawBlockEditScreen`, Minecraft 1.20.1).
//
// Portage fidèle de la géométrie et des contrôles Vanilla (`width`/`height` en
// unités GUI, multipliées par `scale` pour les pixels) :
//   · `poolEdit` 300×20 à `(width/2 − 152, 20)`, 128 caractères max, valeur
//     `JigsawBlockEntity.getPool().location().toString()`, focus initial ;
//     libellé `jigsaw_block.pool` (« Target Pool: ») gris `0xA0A0A0` à
//     `(width/2 − 153, 10)` ;
//   · `nameEdit` à `(width/2 − 152, 55)` (128 max), libellé `jigsaw_block.name`
//     (« Name: ») à `y = 45` ;
//   · `targetEdit` à `(width/2 − 152, 90)` (128 max), libellé
//     `jigsaw_block.target` (« Target Name: ») à `y = 80` ;
//   · `finalStateEdit` à `(width/2 − 152, 125)` (256 max), libellé
//     `jigsaw_block.final_state` (« Turns into: ») à `y = 115` ;
//   · bouton `jointButton` (`CycleButton<JointType>`, `ROLLABLE`/`ALIGNED`,
//     libellés `jigsaw_block.joint.rollable`/`.aligned`) à
//     `(width/2 − 152 + i, 150, 300 − i, 20)` avec `i = font.width(« Joint
//     Type: ») + 10` ; visible et actif **seulement** si la face avant est
//     verticale (`JigsawBlock.getFrontFacing(state).getAxis().isVertical()`) ;
//     le libellé `jigsaw_block.joint_label` est alors dessiné en blanc à
//     `(width/2 − 153, 156)` ;
//   · curseur `levels` (`AbstractSliderButton` 100×20 à
//     `(width/2 − 154, 180)`, valeur initiale 0.0, `clampedLerp(0, 7, value)`
//     → `levels` 0..7, libellé `jigsaw_block.levels` = « Levels: %s ») ;
//   · `keepJigsaws` (`CycleButton.onOffBuilder(true)`, 100×20 à
//     `(width/2 − 50, 180)`, libellé `jigsaw_block.keep_jigsaws`) ;
//   · `generateButton` 100×20 à `(width/2 + 54, 180)`, libellé
//     `jigsaw_block.generate` ; `Done` 150×20 à `(width/2 − 154, 210)` et
//     `Cancel` 150×20 à `(width/2 + 4, 210)` ;
//   · validité (`updateValidity`) : `ResourceLocation.isValidResourceLocation`
//     sur `name`, `target` et `pool` → `Done` et `Generate` actifs seulement
//     si les trois sont valides ;
//   · `Generate` = `onDone()` (envoi des champs) puis `sendGenerate()`
//     (niveaux + `keepJigsaws`), l'écran se ferme ; Entrée/Entrée pavé sur
//     `Done` actif → `onDone` ; Échap → `onCancel` (ferme sans appliquer).
//
// Runtime :
//   · le bouton Generate renvoie `JigsawAction::Generate(JigsawGenerate)`
//     (après `onDone` : les champs sont appliqués au block entity) ;
//     `app/containers.rs` consomme l'action et exécute
//     `JigsawBlockEntity.generate` → `JigsawPlacement.generateJigsaw`
//     (`world/gen/structure/runtime.rs::generate_jigsaw_in_world`) ;
//   · l'ouverture par clic droit (`JigsawBlock.use`, créatif/op) est câblée
//     dans `app/gameplay.rs` et `app/containers.rs`.
//
// Écarts documentés :
//   · le curseur ne gère que le clic (position → valeur) sans glissement
//     continu ;
//   · `Tab`/`Shift+Tab` ne parcourt que les quatre champs texte (Vanilla
//     inclut boutons et curseur dans l'ordre de tabulation).

use std::cell::RefCell;

use crate::render::gui::GuiRenderer;
use crate::ui::WHITE;
use crate::world::block_entity::jigsaw::{
    is_valid_resource_location, JigsawJoint, JigsawState,
};
use crate::world::tick::Pos;

/// Champs texte de l'écran (`Order` = init/tabulation).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JigsawField {
    Pool,
    Name,
    Target,
    FinalState,
}

impl JigsawField {
    pub const ALL: [JigsawField; 4] = [
        JigsawField::Pool,
        JigsawField::Name,
        JigsawField::Target,
        JigsawField::FinalState,
    ];

    pub fn max_length(self) -> usize {
        match self {
            JigsawField::FinalState => 256,
            _ => 128,
        }
    }

    pub fn next(self) -> JigsawField {
        let i = Self::ALL.iter().position(|f| *f == self).unwrap_or(0);
        Self::ALL[(i + 1) % Self::ALL.len()]
    }

    pub fn prev(self) -> JigsawField {
        let i = Self::ALL.iter().position(|f| *f == self).unwrap_or(0);
        Self::ALL[(i + Self::ALL.len() - 1) % Self::ALL.len()]
    }
}

/// Données du paquet `ServerboundJigsawGeneratePacket` (`levels`, `keepJigsaws`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct JigsawGenerate {
    pub levels: u8,
    pub keep_jigsaws: bool,
}

/// Action renvoyée par un clic ou Entrée.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JigsawAction {
    Consumed,
    Done,
    Cancel,
    Generate(JigsawGenerate),
}

/// État de l'écran d'édition ouvert.
#[derive(Debug, Clone)]
pub struct JigsawEditor {
    pub pos: Pos,
    pub pool: String,
    pub name: String,
    pub target: String,
    pub final_state: String,
    pub joint: JigsawJoint,
    /// Face avant verticale (`JigsawBlock.getFrontFacing(...).getAxis().
    /// isVertical()`) : affiche et active le bouton `joint`.
    pub front_vertical: bool,
    pub field: JigsawField,
    /// `JigsawBlockEditScreen.levels` (`int levels;` initial 0).
    pub levels: u8,
    /// Valeur du `AbstractSliderButton` 0..1 (initiale 0.0).
    pub slider_value: f32,
    pub keep_jigsaws: bool,
}

impl JigsawEditor {
    fn new(pos: Pos, state: JigsawState, front_vertical: bool) -> Self {
        Self {
            pos,
            pool: state.pool,
            name: state.name,
            target: state.target,
            final_state: state.final_state,
            joint: state.joint,
            front_vertical,
            field: JigsawField::Pool,
            levels: 0,
            slider_value: 0.0,
            keep_jigsaws: true,
        }
    }

    /// Tampon d'un champ.
    pub fn buffer(&self, field: JigsawField) -> &str {
        match field {
            JigsawField::Pool => &self.pool,
            JigsawField::Name => &self.name,
            JigsawField::Target => &self.target,
            JigsawField::FinalState => &self.final_state,
        }
    }

    fn buffer_mut(&mut self, field: JigsawField) -> &mut String {
        match field {
            JigsawField::Pool => &mut self.pool,
            JigsawField::Name => &mut self.name,
            JigsawField::Target => &mut self.target,
            JigsawField::FinalState => &mut self.final_state,
        }
    }

    /// `updateValidity` : `name`, `target` et `pool` sont des
    /// `ResourceLocation` valides.
    pub fn valid(&self) -> bool {
        is_valid_resource_location(&self.name)
            && is_valid_resource_location(&self.target)
            && is_valid_resource_location(&self.pool)
    }

    /// Saisie dans le champ actif (`EditBox.charTyped` + `setMaxLength`).
    pub fn push_char(&mut self, ch: char) -> bool {
        if ch.is_control() {
            return false;
        }
        let field = self.field;
        if self.buffer(field).chars().count() >= field.max_length() {
            return false;
        }
        self.buffer_mut(field).push(ch);
        true
    }

    /// Retour arrière dans le champ actif.
    pub fn backspace(&mut self) -> bool {
        let field = self.field;
        self.buffer_mut(field).pop().is_some()
    }

    /// Champ suivant/précédent (`Tab` / `Shift+Tab`).
    pub fn cycle_field(&mut self, backward: bool) {
        self.field = if backward {
            self.field.prev()
        } else {
            self.field.next()
        };
    }

    /// `AbstractSliderButton.applyValue` : `levels = floor(clampedLerp(0, 7,
    /// value))`.
    pub fn set_slider_value(&mut self, value: f32) {
        self.slider_value = value.clamp(0.0, 1.0);
        self.levels = (self.slider_value.clamp(0.0, 1.0) * 7.0).floor() as u8;
    }

    /// `CycleButton<JointType>` : `[ROLLABLE, ALIGNED]` (deux valeurs, le
    /// cycle avant/arrière bascule pareillement).
    pub fn cycle_joint(&mut self, _backward: bool) {
        self.joint = match self.joint {
            JigsawJoint::Rollable => JigsawJoint::Aligned,
            JigsawJoint::Aligned => JigsawJoint::Rollable,
        };
    }

    /// État à appliquer au block entity (`ServerboundSetJigsawBlockPacket`).
    pub fn edit_state(&self) -> JigsawState {
        JigsawState {
            name: self.name.clone(),
            target: self.target.clone(),
            pool: self.pool.clone(),
            final_state: self.final_state.clone(),
            joint: self.joint,
        }
    }

    /// Données de génération (`ServerboundJigsawGeneratePacket`).
    pub fn generate(&self) -> JigsawGenerate {
        JigsawGenerate {
            levels: self.levels,
            keep_jigsaws: self.keep_jigsaws,
        }
    }
}

thread_local! {
    static EDITOR: RefCell<Option<JigsawEditor>> = const { RefCell::new(None) };
}

/// Ouvre l'écran pour le bloc jigsaw à `pos`.
pub fn open_editor(pos: Pos, state: JigsawState, front_vertical: bool) {
    EDITOR.with(|slot| {
        *slot.borrow_mut() = Some(JigsawEditor::new(pos, state, front_vertical));
    });
}

/// L'éditeur est-il ouvert ?
pub fn editor_open() -> bool {
    EDITOR.with(|slot| slot.borrow().is_some())
}

/// Récupère et ferme l'éditeur (`Done`/`Cancel`/`Generate`).
pub fn close_editor() -> Option<JigsawEditor> {
    EDITOR.with(|slot| slot.borrow_mut().take())
}

pub fn with_editor<R>(f: impl FnOnce(&JigsawEditor) -> R) -> Option<R> {
    EDITOR.with(|slot| slot.borrow().as_ref().map(f))
}

pub fn with_editor_mut<R>(f: impl FnOnce(&mut JigsawEditor) -> R) -> Option<R> {
    EDITOR.with(|slot| slot.borrow_mut().as_mut().map(f))
}

/// Largeur GUI d'un texte avec la police bitmap (`font.width` = ceil de la
/// somme des avances).
pub fn text_width_gui(text: &str) -> f32 {
    text.chars()
        .map(|c| crate::render::gui::char_width(c).max(1) as f32)
        .sum::<f32>()
        .ceil()
}

/// Libellé du bouton de joint (`JigsawBlockEntity.JointType.
/// getTranslatedName`).
pub fn joint_label(joint: JigsawJoint) -> String {
    match joint {
        JigsawJoint::Rollable => crate::ui::lang_or("jigsaw_block.joint.rollable", "Rollable"),
        JigsawJoint::Aligned => crate::ui::lang_or("jigsaw_block.joint.aligned", "Aligned"),
    }
}

/// `Component.translatable("jigsaw_block.levels", levels)`.
pub fn levels_label(levels: u8) -> String {
    let template = crate::ui::lang_or("jigsaw_block.levels", "Levels: %s");
    template.replace("%s", &levels.to_string())
}

/// Géométrie en pixels physiques.
#[derive(Debug, Clone)]
pub struct JigsawLayout {
    pub pool_label: [f32; 2],
    pub pool_field: [f32; 4],
    pub name_label: [f32; 2],
    pub name_field: [f32; 4],
    pub target_label: [f32; 2],
    pub target_field: [f32; 4],
    pub final_state_label: [f32; 2],
    pub final_state_field: [f32; 4],
    pub joint_label: [f32; 2],
    pub joint_button: [f32; 4],
    pub levels_slider: [f32; 4],
    pub keep_jigsaws: [f32; 4],
    pub generate: [f32; 4],
    pub done: [f32; 4],
    pub cancel: [f32; 4],
}

/// `JigsawBlockEditScreen.init/render`.
pub fn layout(sw: f32, sh: f32, scale: f32) -> JigsawLayout {
    let _ = sh;
    let w = sw / scale;
    let cx = w / 2.0;
    let r = |x: f32, y: f32, ww: f32, hh: f32| [x * scale, y * scale, ww * scale, hh * scale];
    let p = |x: f32, y: f32| [x * scale, y * scale];
    let label = crate::ui::lang_or("jigsaw_block.joint_label", "Joint Type:");
    let i = text_width_gui(&label) + 10.0;
    JigsawLayout {
        pool_label: p(cx - 153.0, 10.0),
        pool_field: r(cx - 152.0, 20.0, 300.0, 20.0),
        name_label: p(cx - 153.0, 45.0),
        name_field: r(cx - 152.0, 55.0, 300.0, 20.0),
        target_label: p(cx - 153.0, 80.0),
        target_field: r(cx - 152.0, 90.0, 300.0, 20.0),
        final_state_label: p(cx - 153.0, 115.0),
        final_state_field: r(cx - 152.0, 125.0, 300.0, 20.0),
        joint_label: p(cx - 153.0, 156.0),
        joint_button: r(cx - 152.0 + i, 150.0, 300.0 - i, 20.0),
        levels_slider: r(cx - 154.0, 180.0, 100.0, 20.0),
        keep_jigsaws: r(cx - 50.0, 180.0, 100.0, 20.0),
        generate: r(cx + 54.0, 180.0, 100.0, 20.0),
        done: r(cx - 4.0 - 150.0, 210.0, 150.0, 20.0),
        cancel: r(cx + 4.0, 210.0, 150.0, 20.0),
    }
}

/// Rectangle d'un champ texte (même source que dessin/clic).
pub fn field_rect(layout: &JigsawLayout, field: JigsawField) -> [f32; 4] {
    match field {
        JigsawField::Pool => layout.pool_field,
        JigsawField::Name => layout.name_field,
        JigsawField::Target => layout.target_field,
        JigsawField::FinalState => layout.final_state_field,
    }
}

/// Clic à `(mx, my)` ; `shift` inverse le cycle des `CycleButton`.
pub fn click_mod(
    mx: f32,
    my: f32,
    sw: f32,
    sh: f32,
    scale: f32,
    shift: bool,
) -> JigsawAction {
    let l = layout(sw, sh, scale);
    let hit = crate::ui::hit;
    with_editor_mut(|editor| {
        for field in JigsawField::ALL {
            if hit(field_rect(&l, field), mx, my) {
                editor.field = field;
                return JigsawAction::Consumed;
            }
        }
        if editor.front_vertical && hit(l.joint_button, mx, my) {
            editor.cycle_joint(shift);
            return JigsawAction::Consumed;
        }
        if hit(l.levels_slider, mx, my) {
            // Curseur : poignée de 8 GUI px, comme `AbstractSliderButton`.
            let track = (l.levels_slider[2] - 8.0 * scale).max(1.0);
            let t = ((mx - l.levels_slider[0] - 4.0 * scale) / track).clamp(0.0, 1.0);
            editor.set_slider_value(t);
            return JigsawAction::Consumed;
        }
        if hit(l.keep_jigsaws, mx, my) {
            editor.keep_jigsaws = !editor.keep_jigsaws;
            return JigsawAction::Consumed;
        }
        let valid = editor.valid();
        if hit(l.generate, mx, my) {
            if valid {
                return JigsawAction::Generate(editor.generate());
            }
            return JigsawAction::Consumed;
        }
        if hit(l.done, mx, my) {
            return if valid {
                JigsawAction::Done
            } else {
                JigsawAction::Consumed
            };
        }
        if hit(l.cancel, mx, my) {
            return JigsawAction::Cancel;
        }
        JigsawAction::Consumed
    })
    .unwrap_or(JigsawAction::Consumed)
}

/// Clic sans modificateur.
pub fn click(mx: f32, my: f32, sw: f32, sh: f32, scale: f32) -> JigsawAction {
    click_mod(mx, my, sw, sh, scale, false)
}

/// Saisie clavier (`on_container_text`), dans le champ actif.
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

/// Retour arrière dans le champ actif.
pub fn backspace() -> bool {
    with_editor_mut(JigsawEditor::backspace).unwrap_or(false)
}

/// Tab / Shift+Tab (`cycle_field`).
pub fn cycle_field(backward: bool) -> bool {
    with_editor_mut(|editor| editor.cycle_field(backward)).is_some()
}

/// Entrée / Entrée pavé numérique : `onDone` si valide (`keyPressed` exige
/// `doneButton.active`).
pub fn confirm() -> JigsawAction {
    with_editor(|editor| {
        if editor.valid() {
            JigsawAction::Done
        } else {
            JigsawAction::Consumed
        }
    })
    .unwrap_or(JigsawAction::Consumed)
}

fn label(gui: &mut GuiRenderer, scale: f32, pos: [f32; 2], text: &str) {
    gui.draw_text(
        text,
        pos[0],
        pos[1],
        scale,
        [160.0 / 255.0, 160.0 / 255.0, 160.0 / 255.0, 1.0],
    );
}

fn draw_button(
    gui: &mut GuiRenderer,
    scale: f32,
    rect: [f32; 4],
    label: &str,
    enabled: bool,
    mouse: (f32, f32),
) {
    if !enabled {
        // Widget désactivé : fond grisé, libellé gris clair (Button.renderWidget).
        let hovered = false;
        crate::ui::draw_button_labeled(gui, rect, label, hovered, true, scale);
        return;
    }
    crate::ui::draw_button_labeled(
        gui,
        rect,
        label,
        crate::ui::hit(rect, mouse.0, mouse.1),
        false,
        scale,
    );
}

/// Dessine l'écran (le fond dégradé est déjà tracé par `app/gui.rs`).
pub fn draw(gui: &mut GuiRenderer, scale: f32, mouse: (f32, f32)) {
    let (sw, sh) = gui.screen;
    let l = layout(sw, sh, scale);
    let Some(snapshot) = with_editor(|editor| {
        (
            editor.pool.clone(),
            editor.name.clone(),
            editor.target.clone(),
            editor.final_state.clone(),
            editor.joint,
            editor.front_vertical,
            editor.field,
            editor.slider_value,
            editor.levels,
            editor.keep_jigsaws,
            editor.valid(),
        )
    }) else {
        return;
    };
    let (
        pool,
        name,
        target,
        final_state,
        joint,
        front_vertical,
        active_field,
        slider_value,
        levels,
        keep_jigsaws,
        valid,
    ) = snapshot;

    // Libellés des champs (`drawString(..., 10526880)`).
    label(
        gui,
        scale,
        l.pool_label,
        &crate::ui::lang_or("jigsaw_block.pool", "Target Pool:"),
    );
    label(
        gui,
        scale,
        l.name_label,
        &crate::ui::lang_or("jigsaw_block.name", "Name:"),
    );
    label(
        gui,
        scale,
        l.target_label,
        &crate::ui::lang_or("jigsaw_block.target", "Target Name:"),
    );
    label(
        gui,
        scale,
        l.final_state_label,
        &crate::ui::lang_or("jigsaw_block.final_state", "Turns into:"),
    );

    // Champs texte (`EditBox.renderWidget` ; focus = bordure blanche).
    for (field, value) in [
        (JigsawField::Pool, pool.as_str()),
        (JigsawField::Name, name.as_str()),
        (JigsawField::Target, target.as_str()),
        (JigsawField::FinalState, final_state.as_str()),
    ] {
        crate::ui::screens::select_world::draw_edit_box(
            gui,
            scale,
            field_rect(&l, field),
            value,
            "",
            field == active_field,
        );
    }

    // Bouton de joint : libellé blanc + bouton uniquement si face verticale.
    if front_vertical {
        let joint_text = crate::ui::lang_or("jigsaw_block.joint_label", "Joint Type:");
        gui.draw_text(&joint_text, l.joint_label[0], l.joint_label[1], scale, WHITE);
        draw_button(
            gui,
            scale,
            l.joint_button,
            &joint_label(joint),
            true,
            mouse,
        );
    }

    // Curseur `levels` (`AbstractSliderButton` : piste + poignée + texte).
    crate::ui::screens::options::draw_slider(
        gui,
        scale,
        l.levels_slider,
        slider_value,
        &levels_label(levels),
        crate::ui::hit(l.levels_slider, mouse.0, mouse.1),
    );
    // `keepJigsaws` et `Generate` / Done / Cancel.
    draw_button(
        gui,
        scale,
        l.keep_jigsaws,
        &crate::ui::lang_or("jigsaw_block.keep_jigsaws", "Keep Jigsaws"),
        true,
        mouse,
    );
    draw_button(
        gui,
        scale,
        l.generate,
        &crate::ui::lang_or("jigsaw_block.generate", "Generate"),
        valid,
        mouse,
    );
    draw_button(
        gui,
        scale,
        l.done,
        &crate::ui::lang_or("gui.done", "Done"),
        valid,
        mouse,
    );
    draw_button(
        gui,
        scale,
        l.cancel,
        &crate::ui::lang_or("gui.cancel", "Cancel"),
        true,
        mouse,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state() -> JigsawState {
        let mut s = JigsawState::new();
        s.name = "minecraft:village/plains/streets/corner_01".into();
        s.target = "minecraft:village/plains/houses".into();
        s.pool = "minecraft:village/plains/houses".into();
        s.final_state = "minecraft:oak_planks".into();
        s.joint = JigsawJoint::Rollable;
        s
    }

    /// Géométrie Vanilla à 1280×720 (`scale = 2`, GUI 640×360, cx = 320).
    #[test]
    fn layout_conforme_a_jigsaw_block_edit_screen() {
        let l = layout(1280.0, 720.0, 2.0);
        assert_eq!(l.pool_field, [336.0, 40.0, 600.0, 40.0]); // (320−152)*2, 20*2
        assert_eq!(l.name_field, [336.0, 110.0, 600.0, 40.0]);
        assert_eq!(l.target_field, [336.0, 180.0, 600.0, 40.0]);
        assert_eq!(l.final_state_field, [336.0, 250.0, 600.0, 40.0]);
        assert_eq!(l.pool_label, [334.0, 20.0]); // (320−153)*2, 10*2
        assert_eq!(l.name_label, [334.0, 90.0]);
        assert_eq!(l.target_label, [334.0, 160.0]);
        assert_eq!(l.final_state_label, [334.0, 230.0]);
        assert_eq!(l.joint_label, [334.0, 312.0]);
        // i = font.width("Joint Type:") + 10 (GUI) = 54 + 10 = 64.
        let i = text_width_gui("Joint Type:") + 10.0;
        assert_eq!(i, 64.0);
        assert_eq!(
            l.joint_button,
            [(320.0 - 152.0 + i) * 2.0, 300.0, (300.0 - i) * 2.0, 40.0]
        );
        assert_eq!(l.levels_slider, [332.0, 360.0, 200.0, 40.0]); // cx−154
        assert_eq!(l.keep_jigsaws, [540.0, 360.0, 200.0, 40.0]); // cx−50
        assert_eq!(l.generate, [748.0, 360.0, 200.0, 40.0]); // cx+54
        assert_eq!(l.done, [332.0, 420.0, 300.0, 40.0]); // cx−154, 210*2
        assert_eq!(l.cancel, [648.0, 420.0, 300.0, 40.0]); // cx+4, 210*2
    }

    /// Libellés (replis `en_us.json`) et validité `ResourceLocation`.
    #[test]
    fn libelles_validite_et_edition() {
        assert_eq!(joint_label(JigsawJoint::Rollable), "Rollable");
        assert_eq!(joint_label(JigsawJoint::Aligned), "Aligned");
        assert_eq!(levels_label(0), "Levels: 0");
        assert_eq!(levels_label(7), "Levels: 7");

        let pos = (3, 70, -2);
        open_editor(pos, state(), true);
        assert!(with_editor(|e| e.valid()).unwrap());
        assert_eq!(with_editor(|e| e.field).unwrap(), JigsawField::Pool);
        // Saisie dans le champ focalisé (`pool`), max 128.
        assert!(text("_x"));
        assert_eq!(with_editor(|e| e.pool.clone()).unwrap(), "minecraft:village/plains/houses_x");
        assert!(backspace());
        assert_eq!(with_editor(|e| e.pool.clone()).unwrap(), "minecraft:village/plains/houses_");
        assert!(backspace());
        assert_eq!(with_editor(|e| e.pool.clone()).unwrap(), "minecraft:village/plains/houses");
        // Une majuscule rend `name` invalide → Done/Generate inactifs.
        let mut e = close_editor().expect("éditeur");
        e.field = JigsawField::Name;
        assert!(e.push_char('A'));
        assert!(!e.valid());
        assert!(e.backspace());
        assert!(e.valid());

        // Tabulation : Pool → Name → Target → FinalState → Pool.
        e.field = JigsawField::Pool;
        e.cycle_field(false);
        assert_eq!(e.field, JigsawField::Name);
        e.cycle_field(false);
        assert_eq!(e.field, JigsawField::Target);
        e.cycle_field(false);
        assert_eq!(e.field, JigsawField::FinalState);
        e.cycle_field(false);
        assert_eq!(e.field, JigsawField::Pool);
        e.cycle_field(true);
        assert_eq!(e.field, JigsawField::FinalState);
        // Limites : 128 pour name/target/pool, 256 pour final_state.
        for field in [JigsawField::Pool, JigsawField::Name, JigsawField::Target] {
            assert_eq!(field.max_length(), 128);
        }
        assert_eq!(JigsawField::FinalState.max_length(), 256);

        // Curseur : `floor(clampedLerp(0, 7, value))`.
        e.set_slider_value(0.0);
        assert_eq!(e.levels, 0);
        e.set_slider_value(0.5);
        assert_eq!(e.levels, 3, "floor(3.5)");
        e.set_slider_value(1.0);
        assert_eq!(e.levels, 7);
        e.set_slider_value(2.0);
        assert_eq!(e.slider_value, 1.0, "clampé");
        // Cycle du joint [ROLLABLE, ALIGNED].
        e.joint = JigsawJoint::Rollable;
        e.cycle_joint(false);
        assert_eq!(e.joint, JigsawJoint::Aligned);
        e.cycle_joint(false);
        assert_eq!(e.joint, JigsawJoint::Rollable);
        e.cycle_joint(true);
        assert_eq!(e.joint, JigsawJoint::Aligned);
        // État édité et paquet de génération.
        e.joint = JigsawJoint::Aligned;
        e.keep_jigsaws = false;
        e.levels = 4;
        let edited = e.edit_state();
        assert_eq!(edited.name, "minecraft:village/plains/streets/corner_01");
        assert_eq!(edited.joint, JigsawJoint::Aligned);
        assert_eq!(
            e.generate(),
            JigsawGenerate {
                levels: 4,
                keep_jigsaws: false
            }
        );
    }

    /// Clics : sélection de champ, joint seulement si vertical, slider,
    /// keepJigsaws, Done/Generate actifs si valides, Cancel.
    #[test]
    fn clics_et_actions() {
        let (sw, sh, scale) = (1280.0, 720.0, 2.0);
        let l = layout(sw, sh, scale);
        let center = |r: [f32; 4]| (r[0] + r[2] / 2.0, r[1] + r[3] / 2.0);

        open_editor((0, 64, 0), state(), true);
        // Clic sur le champ Name → focus.
        let (x, y) = center(l.name_field);
        assert_eq!(click(x, y, sw, sh, scale), JigsawAction::Consumed);
        assert_eq!(with_editor(|e| e.field).unwrap(), JigsawField::Name);
        // Clic sur le bouton joint (vertical) → cycle Rollable → Aligned.
        let (x, y) = center(l.joint_button);
        assert_eq!(click(x, y, sw, sh, scale), JigsawAction::Consumed);
        assert_eq!(with_editor(|e| e.joint).unwrap(), JigsawJoint::Aligned);
        assert_eq!(
            click_mod(x, y, sw, sh, scale, true),
            JigsawAction::Consumed
        );
        assert_eq!(with_editor(|e| e.joint).unwrap(), JigsawJoint::Rollable);
        // Curseur : clic au centre → 0.5 → levels 3.
        let (x, y) = center(l.levels_slider);
        assert_eq!(click(x, y, sw, sh, scale), JigsawAction::Consumed);
        assert!(with_editor(|e| (e.slider_value - 0.5).abs() < 1e-6).unwrap());
        assert_eq!(with_editor(|e| e.levels).unwrap(), 3);
        // Keep Jigsaws bascule (initialement true).
        assert!(with_editor(|e| e.keep_jigsaws).unwrap());
        let (x, y) = center(l.keep_jigsaws);
        assert_eq!(click(x, y, sw, sh, scale), JigsawAction::Consumed);
        assert!(!with_editor(|e| e.keep_jigsaws).unwrap());
        // Generate renvoie les données du paquet.
        let (x, y) = center(l.generate);
        assert_eq!(
            click(x, y, sw, sh, scale),
            JigsawAction::Generate(JigsawGenerate {
                levels: 3,
                keep_jigsaws: false
            })
        );
        let (x, y) = center(l.done);
        assert_eq!(click(x, y, sw, sh, scale), JigsawAction::Done);
        assert_eq!(confirm(), JigsawAction::Done);
        let (x, y) = center(l.cancel);
        assert_eq!(click(x, y, sw, sh, scale), JigsawAction::Cancel);

        // Invalidité : Done et Generate Inactifs → clic consommé sans action,
        // Entrée consommée sans action.
        with_editor_mut(|e| e.name.push('!')).unwrap();
        let (x, y) = center(l.done);
        assert_eq!(click(x, y, sw, sh, scale), JigsawAction::Consumed);
        let (x, y) = center(l.generate);
        assert_eq!(click(x, y, sw, sh, scale), JigsawAction::Consumed);
        assert_eq!(confirm(), JigsawAction::Consumed);
        // Cancel reste actif.
        let (x, y) = center(l.cancel);
        assert_eq!(click(x, y, sw, sh, scale), JigsawAction::Cancel);
        close_editor();

        // Face avant horizontale : le bouton joint est inactif/invisible.
        open_editor((0, 64, 0), state(), false);
        let (x, y) = center(l.joint_button);
        assert_eq!(click(x, y, sw, sh, scale), JigsawAction::Consumed);
        assert_eq!(with_editor(|e| e.joint).unwrap(), JigsawJoint::Rollable);
        close_editor();
        assert!(!editor_open());
        assert_eq!(confirm(), JigsawAction::Consumed);
    }
}
