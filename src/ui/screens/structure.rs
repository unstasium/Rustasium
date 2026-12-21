// ui/screens/structure.rs — Écran du bloc de structure
// (`StructureBlockEditScreen`, Minecraft 1.20.1).
//
// L'écran Vanilla dessine `textures/gui/container/structure.png` ; cette
// texture n'est pas présente dans les ressources extraites du moteur. Le
// dessin de secours reprend donc le **positionnement exact** de
// `StructureBlockEditScreen.init/render` (champs de 20 px, boutons 50×20,
// rotations 40×20, Done/Cancel 150×20) sur le gradient en jeu standard, sans
// dépendre de `render/gui/**` (hors périmètre).
//
// État : comme `container/**` est hors périmètre, l'éditeur vit dans un
// `thread_local` (une seule session locale). `App::close_container` le
// récupère et le réécrit dans le registre des block entities.
//
// Champs/visibilité par mode (identiques à `updateMode`) :
//   · SAVE : nom, position, taille, SAVE, DETECT, include entities, show air ;
//   · LOAD : nom, position, intégrité/graine, LOAD, include entities, miroir,
//     4 rotations, show bounding box ;
//   · CORNER : nom seulement ;
//   · DATA : metadata seulement.

use std::cell::RefCell;

use crate::render::gui::GuiRenderer;
use crate::ui::WHITE;
use crate::world::block_entity::structure::{
    StructureMode, StructureState, MAX_OFFSET_PER_AXIS, MAX_SIZE_PER_AXIS,
};
use crate::world::gen::structure::piece::{Mirror, Rotation};
use crate::world::tick::Pos;

/// Champ texte actif de l'écran.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum StructureField {
    Name,
    PosX,
    PosY,
    PosZ,
    SizeX,
    SizeY,
    SizeZ,
    Integrity,
    Seed,
    Data,
}

impl StructureField {
    /// Ordre de tabulation Vanilla (`setInitialFocus(nameEdit)`).
    pub const ALL: [StructureField; 10] = [
        StructureField::Name,
        StructureField::PosX,
        StructureField::PosY,
        StructureField::PosZ,
        StructureField::SizeX,
        StructureField::SizeY,
        StructureField::SizeZ,
        StructureField::Integrity,
        StructureField::Seed,
        StructureField::Data,
    ];

    /// Longueur maximale de l'EditBox (Vanilla).
    pub fn max_length(self) -> usize {
        match self {
            StructureField::Name | StructureField::Data => 128,
            StructureField::Seed => 31,
            _ => 15,
        }
    }

    /// Champ suivant (`next` + Tab).
    pub fn next(self) -> StructureField {
        let i = Self::ALL.iter().position(|f| *f == self).unwrap_or(0);
        Self::ALL[(i + 1) % Self::ALL.len()]
    }

    /// Champ précédent (Shift+Tab).
    pub fn prev(self) -> StructureField {
        let i = Self::ALL.iter().position(|f| *f == self).unwrap_or(0);
        Self::ALL[(i + Self::ALL.len() - 1) % Self::ALL.len()]
    }
}

/// Action renvoyée par un clic (l'app effectue les actions qui touchent le
/// monde : SAVE/LOAD/DETECT/Done/Cancel).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StructureAction {
    /// Clic consommé sans action particulière.
    Consumed,
    /// Bouton Done (`onDone` → UPDATE_DATA + fermeture).
    Done,
    /// Bouton Cancel (`onCancel` → restauration + fermeture).
    Cancel,
    /// Bouton SAVE (`UpdateType.SAVE_AREA`).
    Save,
    /// Bouton LOAD (`UpdateType.LOAD_AREA`).
    Load,
    /// Bouton DETECT (`UpdateType.SCAN_AREA`).
    Detect,
}

/// Éditeur ouvert.
#[derive(Debug, Clone)]
pub struct StructureEditor {
    /// Position du bloc.
    pub pos: Pos,
    /// État édité.
    pub state: StructureState,
    /// État à l'ouverture (Cancel restaure ces valeurs).
    pub initial: StructureState,
    /// Champ actif.
    pub field: StructureField,
    /// Tampons texte (les champs numériques ne sont appliqués qu'à
    /// `apply_fields`, comme le paquet `ServerboundSetStructureBlockPacket`).
    pub buffers: Vec<(StructureField, String)>,
    /// Message de statut (succès/échec save/load, comme le chat Vanilla).
    pub message: Option<String>,
}

impl StructureEditor {
    fn new(pos: Pos, state: StructureState) -> Self {
        let buffers = StructureField::ALL
            .iter()
            .map(|&field| (field, buffer_for(&state, field)))
            .collect();
        Self {
            pos,
            initial: state.clone(),
            state,
            field: StructureField::Name,
            buffers,
            message: None,
        }
    }

    /// Tampon d'un champ.
    pub fn buffer(&self, field: StructureField) -> &str {
        self.buffers
            .iter()
            .find(|(f, _)| *f == field)
            .map(|(_, s)| s.as_str())
            .unwrap_or("")
    }

    fn buffer_mut(&mut self, field: StructureField) -> &mut String {
        if !self.buffers.iter().any(|(f, _)| *f == field) {
            self.buffers.push((field, String::new()));
        }
        self.buffers
            .iter_mut()
            .find(|(f, _)| *f == field)
            .map(|(_, s)| s)
            .expect("tampon ajouté")
    }

    /// Ajoute un caractère au champ actif, avec validation par type
    /// (`EditBox.charTyped` + `isValidCharacterForName` pour le nom).
    pub fn push_char(&mut self, ch: char) -> bool {
        if ch.is_control() {
            return false;
        }
        let field = self.field;
        let current_len = self.buffer(field).chars().count();
        if current_len >= field.max_length() {
            return false;
        }
        let allowed = match field {
            StructureField::Name => {
                ch.is_ascii_lowercase()
                    || ch.is_ascii_digit()
                    || matches!(ch, '_' | '-' | '.' | '/' | ':')
            }
            StructureField::PosX
            | StructureField::PosY
            | StructureField::PosZ
            | StructureField::SizeX
            | StructureField::SizeY
            | StructureField::SizeZ
            | StructureField::Seed => ch.is_ascii_digit() || ch == '-',
            StructureField::Integrity => ch.is_ascii_digit() || ch == '.',
            StructureField::Data => true,
        };
        if !allowed {
            return false;
        }
        self.buffer_mut(field).push(ch);
        true
    }

    /// Retire le dernier caractère (Backspace).
    pub fn backspace(&mut self) -> bool {
        let field = self.field;
        let buffer = self.buffer_mut(field);
        if buffer.pop().is_some() {
            return true;
        }
        false
    }

    /// Remplace l'état édité et réinitialise les tampons (après DETECT/LOAD).
    pub fn set_state(&mut self, state: StructureState) {
        self.state = state;
        for field in StructureField::ALL {
            let value = buffer_for(&self.state, field);
            *self.buffer_mut(field) = value;
        }
    }

    /// Applique les tampons texte dans l'état (bornes Vanilla).
    pub fn apply_fields(&mut self) {
        let text = |s: &str| s.to_string();
        self.state.name = self.buffer(StructureField::Name).to_string();
        self.state.pos = (
            parse_i32(self.buffer(StructureField::PosX)),
            parse_i32(self.buffer(StructureField::PosY)),
            parse_i32(self.buffer(StructureField::PosZ)),
        );
        self.state.size = (
            parse_i32(self.buffer(StructureField::SizeX)),
            parse_i32(self.buffer(StructureField::SizeY)),
            parse_i32(self.buffer(StructureField::SizeZ)),
        );
        self.state.integrity = parse_f32(self.buffer(StructureField::Integrity)).clamp(0.0, 1.0);
        self.state.seed = parse_i64(self.buffer(StructureField::Seed));
        self.state.metadata = text(self.buffer(StructureField::Data));
        self.state.clamp();
        // Les nombres bornés sont réécrits dans les tampons (Vanilla garde le
        // texte saisi, mais le serveur clamp à la réception).
        for field in [
            StructureField::PosX,
            StructureField::PosY,
            StructureField::PosZ,
            StructureField::SizeX,
            StructureField::SizeY,
            StructureField::SizeZ,
            StructureField::Integrity,
            StructureField::Seed,
        ] {
            let value = buffer_for(&self.state, field);
            *self.buffer_mut(field) = value;
        }
    }
}

thread_local! {
    static EDITOR: RefCell<Option<StructureEditor>> = const { RefCell::new(None) };
}

/// Ouvre l'écran pour ce bloc (`usedBy` → `openStructureBlock`).
pub fn open_editor(pos: Pos, state: StructureState) {
    EDITOR.with(|slot| *slot.borrow_mut() = Some(StructureEditor::new(pos, state)));
}

/// L'éditeur est-il ouvert ?
pub fn editor_open() -> bool {
    EDITOR.with(|slot| slot.borrow().is_some())
}

/// Récupère et ferme l'éditeur (Done/Cancel) ; `None` s'il n'était pas ouvert.
pub fn close_editor() -> Option<StructureEditor> {
    EDITOR.with(|slot| slot.borrow_mut().take())
}

/// Lecture de l'état édité (dessin/actions) sans retirer l'éditeur.
pub fn with_editor<R>(f: impl FnOnce(&StructureEditor) -> R) -> Option<R> {
    EDITOR.with(|slot| slot.borrow().as_ref().map(f))
}

/// Mutation de l'éditeur.
pub fn with_editor_mut<R>(f: impl FnOnce(&mut StructureEditor) -> R) -> Option<R> {
    EDITOR.with(|slot| slot.borrow_mut().as_mut().map(f))
}

/// Message de statut (Succès/Échec), affiché sous le titre.
pub fn set_message(message: impl Into<String>) {
    with_editor_mut(|editor| editor.message = Some(message.into()));
}

fn buffer_for(state: &StructureState, field: StructureField) -> String {
    match field {
        StructureField::Name => state.name.clone(),
        StructureField::PosX => state.pos.0.to_string(),
        StructureField::PosY => state.pos.1.to_string(),
        StructureField::PosZ => state.pos.2.to_string(),
        StructureField::SizeX => state.size.0.to_string(),
        StructureField::SizeY => state.size.1.to_string(),
        StructureField::SizeZ => state.size.2.to_string(),
        StructureField::Integrity => format_integrity(state.integrity),
        StructureField::Seed => state.seed.to_string(),
        StructureField::Data => state.metadata.clone(),
    }
}

/// `DecimalFormat("0.0###")` de Vanilla.
fn format_integrity(value: f32) -> String {
    let mut s = format!("{value:.4}");
    while s.ends_with('0') {
        s.pop();
    }
    if s.ends_with('.') {
        s.push('0');
    }
    s
}

fn parse_i32(s: &str) -> i32 {
    s.trim().parse().unwrap_or(0)
}

fn parse_i64(s: &str) -> i64 {
    s.trim().parse().unwrap_or(0)
}

fn parse_f32(s: &str) -> f32 {
    s.trim().parse().unwrap_or(1.0)
}

/// Géométrie en pixels de l'écran (unités GUI × `scale`).
#[derive(Debug, Clone)]
pub struct StructureLayout {
    pub panel: [f32; 4],
    pub name: [f32; 4],
    pub pos: [[f32; 4]; 3],
    pub size: [[f32; 4]; 3],
    pub integrity: [f32; 4],
    pub seed: [f32; 4],
    pub data: [f32; 4],
    pub done: [f32; 4],
    pub cancel: [f32; 4],
    pub save: [f32; 4],
    pub load: [f32; 4],
    pub mode: [f32; 4],
    pub detect: [f32; 4],
    pub include_entities: [f32; 4],
    pub mirror: [f32; 4],
    pub show_air: [f32; 4],
    pub show_bounding_box: [f32; 4],
    pub rotations: [[f32; 4]; 4],
    /// Origine (unité GUI) du titre et des libellés.
    pub title: [f32; 2],
    pub name_label: [f32; 2],
    pub position_label: [f32; 2],
    pub include_entities_label: [f32; 2],
    pub size_label: [f32; 2],
    pub detect_label: [f32; 2],
    pub show_air_label: [f32; 2],
    pub integrity_label: [f32; 2],
    pub show_bounding_box_label: [f32; 2],
    pub data_label: [f32; 2],
    pub mode_label: [f32; 2],
}

/// `StructureBlockEditScreen.init/render` : mêmes coordonnées, converties en
/// pixels physiques (`scale`).
pub fn layout(sw: f32, sh: f32, scale: f32) -> StructureLayout {
    let w = sw / scale;
    let h = sh / scale;
    let cx = w / 2.0;
    let r = |x: f32, y: f32, ww: f32, hh: f32| [x * scale, y * scale, ww * scale, hh * scale];
    let p = |x: f32, y: f32| [x * scale, y * scale];
    StructureLayout {
        panel: r(0.0, 0.0, w, h),
        name: r(cx - 152.0, 40.0, 300.0, 20.0),
        pos: [
            r(cx - 152.0, 80.0, 80.0, 20.0),
            r(cx - 72.0, 80.0, 80.0, 20.0),
            r(cx + 8.0, 80.0, 80.0, 20.0),
        ],
        size: [
            r(cx - 152.0, 120.0, 80.0, 20.0),
            r(cx - 72.0, 120.0, 80.0, 20.0),
            r(cx + 8.0, 120.0, 80.0, 20.0),
        ],
        integrity: r(cx - 152.0, 120.0, 80.0, 20.0),
        seed: r(cx - 72.0, 120.0, 80.0, 20.0),
        data: r(cx - 152.0, 120.0, 240.0, 20.0),
        done: r(cx - 4.0 - 150.0, 210.0, 150.0, 20.0),
        cancel: r(cx + 4.0, 210.0, 150.0, 20.0),
        save: r(cx + 4.0 + 100.0, 185.0, 50.0, 20.0),
        load: r(cx + 4.0 + 100.0, 185.0, 50.0, 20.0),
        mode: r(cx - 4.0 - 150.0, 185.0, 50.0, 20.0),
        detect: r(cx + 4.0 + 100.0, 120.0, 50.0, 20.0),
        include_entities: r(cx + 4.0 + 100.0, 160.0, 50.0, 20.0),
        mirror: r(cx - 20.0, 185.0, 40.0, 20.0),
        show_air: r(cx + 4.0 + 100.0, 80.0, 50.0, 20.0),
        show_bounding_box: r(cx + 4.0 + 100.0, 80.0, 50.0, 20.0),
        rotations: [
            r(cx - 1.0 - 40.0 - 1.0 - 40.0 - 20.0, 185.0, 40.0, 20.0),
            r(cx - 1.0 - 40.0 - 20.0, 185.0, 40.0, 20.0),
            r(cx + 1.0 + 20.0, 185.0, 40.0, 20.0),
            r(cx + 1.0 + 40.0 + 1.0 + 20.0, 185.0, 40.0, 20.0),
        ],
        title: p(cx, 10.0),
        name_label: p(cx - 153.0, 30.0),
        position_label: p(cx - 153.0, 70.0),
        include_entities_label: p(cx + 154.0, 150.0),
        size_label: p(cx - 153.0, 110.0),
        detect_label: p(cx + 154.0, 110.0),
        show_air_label: p(cx + 154.0, 70.0),
        integrity_label: p(cx - 153.0, 110.0),
        show_bounding_box_label: p(cx + 154.0, 70.0),
        data_label: p(cx - 153.0, 110.0),
        mode_label: p(cx - 153.0, 174.0),
    }
}

fn field_visible(mode: StructureMode, field: StructureField) -> bool {
    match mode {
        StructureMode::Save => matches!(
            field,
            StructureField::Name
                | StructureField::PosX
                | StructureField::PosY
                | StructureField::PosZ
                | StructureField::SizeX
                | StructureField::SizeY
                | StructureField::SizeZ
        ),
        StructureMode::Load => matches!(
            field,
            StructureField::Name
                | StructureField::PosX
                | StructureField::PosY
                | StructureField::PosZ
                | StructureField::Integrity
                | StructureField::Seed
        ),
        StructureMode::Corner => field == StructureField::Name,
        StructureMode::Data => field == StructureField::Data,
    }
}

/// Rectangle d'un champ (même source que le dessin/les clics).
pub fn field_rect(layout: &StructureLayout, field: StructureField) -> [f32; 4] {
    match field {
        StructureField::Name => layout.name,
        StructureField::PosX => layout.pos[0],
        StructureField::PosY => layout.pos[1],
        StructureField::PosZ => layout.pos[2],
        StructureField::SizeX => layout.size[0],
        StructureField::SizeY => layout.size[1],
        StructureField::SizeZ => layout.size[2],
        StructureField::Integrity => layout.integrity,
        StructureField::Seed => layout.seed,
        StructureField::Data => layout.data,
    }
}

/// Exécute un clic à `(mx, my)` pixels : met à jour champ/toggles, renvoie
/// l'action que l'app doit exécuter (monde) ou `Consumed`.
pub fn click(mx: f32, my: f32, sw: f32, sh: f32, scale: f32) -> StructureAction {
    let layout = layout(sw, sh, scale);
    let hit = crate::ui::hit;
    with_editor_mut(|editor| {
        let mode = editor.state.mode;
        for field in StructureField::ALL {
            if field_visible(mode, field) && hit(field_rect(&layout, field), mx, my) {
                editor.field = field;
                return StructureAction::Consumed;
            }
        }
        if hit(layout.done, mx, my) {
            editor.apply_fields();
            return StructureAction::Done;
        }
        if hit(layout.cancel, mx, my) {
            return StructureAction::Cancel;
        }
        match mode {
            StructureMode::Save => {
                if hit(layout.save, mx, my) {
                    editor.apply_fields();
                    return StructureAction::Save;
                }
                if hit(layout.detect, mx, my) {
                    editor.apply_fields();
                    return StructureAction::Detect;
                }
                if hit(layout.include_entities, mx, my) {
                    editor.state.ignore_entities = !editor.state.ignore_entities;
                    return StructureAction::Consumed;
                }
                if hit(layout.show_air, mx, my) {
                    editor.state.show_air = !editor.state.show_air;
                    return StructureAction::Consumed;
                }
            }
            StructureMode::Load => {
                if hit(layout.load, mx, my) {
                    editor.apply_fields();
                    return StructureAction::Load;
                }
                if hit(layout.include_entities, mx, my) {
                    editor.state.ignore_entities = !editor.state.ignore_entities;
                    return StructureAction::Consumed;
                }
                if hit(layout.mirror, mx, my) {
                    editor.state.mirror = match editor.state.mirror {
                        Mirror::None => Mirror::LeftRight,
                        Mirror::LeftRight => Mirror::FrontBack,
                        Mirror::FrontBack => Mirror::None,
                    };
                    return StructureAction::Consumed;
                }
                if hit(layout.show_bounding_box, mx, my) {
                    editor.state.show_bounding_box = !editor.state.show_bounding_box;
                    return StructureAction::Consumed;
                }
                for (i, rect) in layout.rotations.iter().enumerate() {
                    if hit(*rect, mx, my) {
                        editor.state.rotation = match i {
                            0 => Rotation::None,
                            1 => Rotation::Clockwise90,
                            2 => Rotation::Clockwise180,
                            _ => Rotation::CounterClockwise90,
                        };
                        return StructureAction::Consumed;
                    }
                }
            }
            StructureMode::Corner | StructureMode::Data => {}
        }
        if hit(layout.mode, mx, my) {
            editor.state.mode = editor.state.mode.next();
            return StructureAction::Consumed;
        }
        StructureAction::Consumed
    })
    .unwrap_or(StructureAction::Consumed)
}

/// Texte saisi (`on_container_text`).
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

/// Retour arrière (`on_container_backspace`).
pub fn backspace() -> bool {
    with_editor_mut(StructureEditor::backspace).unwrap_or(false)
}

/// Champ suivant/précédent (Tab / Shift+Tab).
pub fn cycle_field(delta: i32) -> bool {
    with_editor_mut(|editor| {
        editor.field = if delta >= 0 {
            editor.field.next()
        } else {
            editor.field.prev()
        };
    })
    .is_some()
}

fn draw_field(
    gui: &mut GuiRenderer,
    scale: f32,
    rect: [f32; 4],
    text: &str,
    active: bool,
) {
    gui.draw_rect(rect, [0.0, 0.0, 0.0, 0.85]);
    let border = if active {
        [1.0, 1.0, 1.0, 1.0]
    } else {
        [0.45, 0.45, 0.45, 1.0]
    };
    gui.draw_rect([rect[0], rect[1], rect[2], scale], border);
    gui.draw_rect(
        [rect[0], rect[1] + rect[3] - scale, rect[2], scale],
        border,
    );
    gui.draw_rect([rect[0], rect[1], scale, rect[3]], border);
    gui.draw_rect(
        [rect[0] + rect[2] - scale, rect[1], scale, rect[3]],
        border,
    );
    let shown = if active {
        format!("{text}_")
    } else {
        text.to_string()
    };
    gui.draw_text(
        &shown,
        rect[0] + 4.0 * scale,
        rect[1] + 6.0 * scale,
        scale,
        WHITE,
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
    let hovered = enabled && crate::ui::hit(rect, mouse.0, mouse.1);
    let color = if !enabled {
        [0.2, 0.2, 0.2, 1.0]
    } else if hovered {
        [0.45, 0.45, 0.45, 1.0]
    } else {
        [0.3, 0.3, 0.3, 1.0]
    };
    gui.draw_rect(rect, color);
    let tw = gui.text_width(label, scale);
    gui.draw_text(
        label,
        rect[0] + (rect[2] - tw) / 2.0,
        rect[1] + 6.0 * scale,
        scale,
        if enabled { WHITE } else { [0.55, 0.55, 0.55, 1.0] },
    );
}

fn label(gui: &mut GuiRenderer, scale: f32, pos: [f32; 2], text: &str) {
    gui.draw_text(text, pos[0], pos[1], scale, [0.41, 0.41, 0.41, 1.0]);
}

fn label_right(gui: &mut GuiRenderer, scale: f32, pos: [f32; 2], text: &str) {
    let w = gui.text_width(text, scale);
    gui.draw_text(text, pos[0] - w, pos[1], scale, [0.41, 0.41, 0.41, 1.0]);
}

/// Dessine l'écran (le gradient de fond est déjà tracé par `app/gui.rs`).
pub fn draw(gui: &mut GuiRenderer, scale: f32, mouse: (f32, f32)) {
    let (sw, sh) = gui.screen;
    let layout = layout(sw, sh, scale);
    let Some(snapshot) = with_editor(|editor| {
        let mode = editor.state.mode;
        let mut texts = Vec::new();
        for field in StructureField::ALL {
            if field_visible(mode, field) {
                texts.push((field, editor.buffer(field).to_string()));
            }
        }
        (
            mode,
            editor.state.clone(),
            editor.field,
            texts,
            editor.message.clone(),
        )
    }) else {
        return;
    };
    let (mode, state, active, texts, message) = snapshot;

    let title = crate::ui::lang_or(
        "block.minecraft.structure_block",
        "Structure Block",
    );
    let tw = gui.text_width(&title, scale);
    gui.draw_text(
        &title,
        layout.title[0] - tw / 2.0,
        layout.title[1],
        scale,
        WHITE,
    );

    if mode != StructureMode::Data {
        label(
            gui,
            scale,
            layout.name_label,
            &crate::ui::lang_or("structure_block.structure_name", "Structure Name"),
        );
    }
    if matches!(mode, StructureMode::Save | StructureMode::Load) {
        label(
            gui,
            scale,
            layout.position_label,
            &crate::ui::lang_or("structure_block.position", "Relative Position"),
        );
        label_right(
            gui,
            scale,
            layout.include_entities_label,
            &crate::ui::lang_or("structure_block.include_entities", "Include Entities:"),
        );
    }
    if mode == StructureMode::Save {
        label(
            gui,
            scale,
            layout.size_label,
            &crate::ui::lang_or("structure_block.size", "Structure Size"),
        );
        label_right(
            gui,
            scale,
            layout.detect_label,
            &crate::ui::lang_or(
                "structure_block.detect_size",
                "Detect Structure Size and Position:",
            ),
        );
        label_right(
            gui,
            scale,
            layout.show_air_label,
            &crate::ui::lang_or("structure_block.show_air", "Show Invisible Blocks:"),
        );
    }
    if mode == StructureMode::Load {
        label(
            gui,
            scale,
            layout.integrity_label,
            &crate::ui::lang_or(
                "structure_block.integrity",
                "Structure Integrity and Seed",
            ),
        );
        label_right(
            gui,
            scale,
            layout.show_bounding_box_label,
            &crate::ui::lang_or(
                "structure_block.show_boundingbox",
                "Show Bounding Box:",
            ),
        );
    }
    if mode == StructureMode::Data {
        label(
            gui,
            scale,
            layout.data_label,
            &crate::ui::lang_or(
                "structure_block.custom_data",
                "Custom Data Tag Name",
            ),
        );
    }
    let mode_info = crate::ui::lang_or(&mode.info_key(), mode.serialized_name());
    label(gui, scale, layout.mode_label, &mode_info);

    for (field, text) in &texts {
        let rect = field_rect(&layout, *field);
        draw_field(gui, scale, rect, text, *field == active);
    }

    let on_off = |value: bool| {
        if value {
            "ON".to_string()
        } else {
            "OFF".to_string()
        }
    };
    if mode == StructureMode::Save {
        draw_button(gui, scale, layout.save, &crate::ui::lang_or("structure_block.button.save", "SAVE"), true, mouse);
        draw_button(gui, scale, layout.detect, &crate::ui::lang_or("structure_block.button.detect_size", "DETECT"), true, mouse);
        draw_button(
            gui,
            scale,
            layout.include_entities,
            &on_off(!state.ignore_entities),
            true,
            mouse,
        );
        draw_button(
            gui,
            scale,
            layout.show_air,
            &on_off(state.show_air),
            true,
            mouse,
        );
    } else if mode == StructureMode::Load {
        draw_button(gui, scale, layout.load, &crate::ui::lang_or("structure_block.button.load", "LOAD"), true, mouse);
        draw_button(
            gui,
            scale,
            layout.include_entities,
            &on_off(!state.ignore_entities),
            true,
            mouse,
        );
        let mirror = match state.mirror {
            Mirror::None => "|",
            Mirror::LeftRight => "←→",
            Mirror::FrontBack => "↑↓",
        };
        draw_button(gui, scale, layout.mirror, mirror, true, mouse);
        draw_button(
            gui,
            scale,
            layout.show_bounding_box,
            &on_off(state.show_bounding_box),
            true,
            mouse,
        );
        let labels = ["0", "90", "180", "270"];
        let selected = match state.rotation {
            Rotation::None => Some(0),
            Rotation::Clockwise90 => Some(1),
            Rotation::Clockwise180 => Some(2),
            Rotation::CounterClockwise90 => Some(3),
        };
        for (i, rect) in layout.rotations.iter().enumerate() {
            draw_button(gui, scale, *rect, labels[i], selected != Some(i), mouse);
        }
    }

    let mode_label = crate::ui::lang_or(&mode.label_key(), mode.serialized_name());
    draw_button(gui, scale, layout.mode, &mode_label, true, mouse);
    draw_button(gui, scale, layout.done, &crate::ui::lang_or("gui.done", "Done"), true, mouse);
    draw_button(gui, scale, layout.cancel, &crate::ui::lang_or("gui.cancel", "Cancel"), true, mouse);

    if let Some(message) = message {
        let mw = gui.text_width(&message, scale);
        gui.draw_text(
            &message,
            layout.title[0] - mw / 2.0,
            layout.done[1] + 24.0 * scale,
            scale,
            WHITE,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state() -> StructureState {
        let mut s = StructureState::default();
        s.name = "demo".to_string();
        s.mode = StructureMode::Save;
        s.pos = (1, 2, 3);
        s.size = (4, 5, 6);
        s
    }

    #[test]
    fn layout_matches_vanilla_button_positions() {
        let l = layout(1280.0, 720.0, 2.0);
        // width = 640, cx = 320 (unités GUI), ×2 pour les pixels.
        assert_eq!(l.name, [336.0, 80.0, 600.0, 40.0]);
        assert_eq!(l.pos[0], [336.0, 160.0, 160.0, 40.0]);
        assert_eq!(l.pos[1], [496.0, 160.0, 160.0, 40.0]);
        assert_eq!(l.pos[2], [656.0, 160.0, 160.0, 40.0]);
        assert_eq!(l.done, [332.0, 420.0, 300.0, 40.0]);
        assert_eq!(l.cancel, [648.0, 420.0, 300.0, 40.0]);
        assert_eq!(l.save, [848.0, 370.0, 100.0, 40.0]);
        assert_eq!(l.mode, [332.0, 370.0, 100.0, 40.0]);
        assert_eq!(l.detect, [848.0, 240.0, 100.0, 40.0]);
        assert_eq!(l.include_entities, [848.0, 320.0, 100.0, 40.0]);
        assert_eq!(l.mirror, [600.0, 370.0, 80.0, 40.0]);
        assert_eq!(l.rotations[0], [436.0, 370.0, 80.0, 40.0]);
        assert_eq!(l.rotations[1], [518.0, 370.0, 80.0, 40.0]);
        assert_eq!(l.rotations[2], [682.0, 370.0, 80.0, 40.0]);
        assert_eq!(l.rotations[3], [764.0, 370.0, 80.0, 40.0]);
    }

    #[test]
    fn field_visibility_matches_update_mode() {
        assert!(field_visible(StructureMode::Save, StructureField::SizeX));
        assert!(!field_visible(StructureMode::Save, StructureField::Integrity));
        assert!(field_visible(StructureMode::Load, StructureField::Integrity));
        assert!(field_visible(StructureMode::Load, StructureField::Seed));
        assert!(!field_visible(StructureMode::Load, StructureField::SizeX));
        assert!(field_visible(StructureMode::Corner, StructureField::Name));
        assert!(!field_visible(StructureMode::Corner, StructureField::PosX));
        assert!(field_visible(StructureMode::Data, StructureField::Data));
        assert!(!field_visible(StructureMode::Data, StructureField::Name));
    }

    #[test]
    fn editor_text_is_validated_and_clamped() {
        open_editor((1, 2, 3), state());
        assert!(editor_open());
        with_editor_mut(|e| {
            e.field = StructureField::Name;
            assert!(!e.push_char('A'), "majuscules refusées par ResourceLocation");
            assert!(e.push_char('/'));
            assert!(e.push_char('a'));
            e.field = StructureField::PosX;
            assert!(!e.push_char('x'));
            assert!(e.push_char('9'));
            e.field = StructureField::Integrity;
            assert!(e.push_char('.'));
            assert!(e.push_char('5'));
            e.field = StructureField::SizeX;
            assert!(e.push_char('9'));
            assert!(e.push_char('9'));
            e.apply_fields();
            assert_eq!(e.state.size.0, MAX_SIZE_PER_AXIS);
            assert_eq!(e.state.pos.0, 19);
            assert!(e.state.integrity <= 1.0);
        });
        close_editor();
    }

    #[test]
    fn click_cycles_mode_mirror_and_rotation() {
        open_editor((0, 0, 0), state());
        let l = layout(1280.0, 720.0, 2.0);
        // Clic sur le mode : Save → Load.
        click(
            l.mode[0] + 1.0,
            l.mode[1] + 1.0,
            1280.0,
            720.0,
            2.0,
        );
        assert_eq!(
            with_editor(|e| e.state.mode).unwrap(),
            StructureMode::Load
        );
        // Miroir : None → LeftRight.
        click(l.mirror[0] + 1.0, l.mirror[1] + 1.0, 1280.0, 720.0, 2.0);
        assert_eq!(
            with_editor(|e| e.state.mirror).unwrap(),
            Mirror::LeftRight
        );
        // Rotation 90.
        click(
            l.rotations[1][0] + 1.0,
            l.rotations[1][1] + 1.0,
            1280.0,
            720.0,
            2.0,
        );
        assert_eq!(
            with_editor(|e| e.state.rotation).unwrap(),
            Rotation::Clockwise90
        );
        close_editor();
    }

    #[test]
    fn done_and_cancel_actions_close_editor() {
        open_editor((0, 0, 0), state());
        let l = layout(1280.0, 720.0, 2.0);
        let action = click(l.done[0] + 1.0, l.done[1] + 1.0, 1280.0, 720.0, 2.0);
        assert_eq!(action, StructureAction::Done);
        assert!(close_editor().is_some());

        open_editor((0, 0, 0), state());
        let action = click(
            l.cancel[0] + 1.0,
            l.cancel[1] + 1.0,
            1280.0,
            720.0,
            2.0,
        );
        assert_eq!(action, StructureAction::Cancel);
        assert!(close_editor().is_some());
    }
}
