// data/binds.rs — Table des touches (KeyMapping) et état runtime des keybinds.
//
// Portage fidèle de `KeyMapping` 1.20.1 : table des binds (`BINDINGS`),
// catégories Vanilla, libellés traduits, lignes de la liste `KeyBindsList`
// (catégories + entrées) et touches courantes modifiables.
//
// Le rendu et la géométrie de l'écran vivent dans `crate::ui::screens::keybinds`.
//
// ── Identité d'une touche ─────────────────────────────────────────────────────
// Une touche liée est un code Vanilla/GLFW (`InputConstants.KEY_*` = `GLFW_KEY_*`)
// pour le clavier, ou un index de bouton pour la souris (`InputConstants` :
// `key.mouse.left` = 0, `key.mouse.4` = 3). `KEY_DEFS` fait la correspondance
// avec winit (`KeyCode`, `MouseButton`), le nom `options.txt` (`key.keyboard.w`)
// et le libellé affiché (`en_us.json`). Les touches winit sans équivalent GLFW
// (médias, IME, `IntlYen`…) ne sont pas liables — GLFW ne les rapporte pas non
// plus côté Vanilla.
//
// `InputConstants.Type.SCANCODE` (`scancode.<n>`) est porté comme type de
// touche distinct (`BoundKey::Scancode`, jamais confondu avec KEYSYM) :
// `InputConstants.getKey("scancode.<n>")` le relit, `name_of`/`display_of`
// réécrivent `scancode.<n>` (repli `glfwGetKeyName(-1, n)` absent de winit).
// Écart documenté : le moteur route les entrées par `KeyCode` winit logique
// (`input.rs` `held`/`just_pressed`) ; un bind `scancode.<n>` est donc conservé
// mais ne déclenche aucune action (Vanilla le compare quand la plateforme
// rapporte `key == -1`, cas des claviers bruts).
//
// ── Persistance (`options.txt`) ───────────────────────────────────────────────
// `Options.processOptions` 1.20.1 écrit une ligne `key_<nom>` par bind
// (`"key_" + keymapping.getName()`), la valeur étant `KeyMapping.saveString()`
// = `InputConstants.Key.getName()` — donc un *nom*, pas un numéro :
//   key_key.forward:key.keyboard.w
//   key_key.attack:key.mouse.left
//   key_key.fullscreen:key.keyboard.unknown
// (le format numérique pré-1.19, `key_key.forward:87`, reste accepté en lecture
// pour la tolérance). L'ordre d'écriture est celui de `Options.keyMappings` :
// `VANILLA_BIND_ORDER` ci-dessous. `option_lines()` / `apply_option()` sont
// appelés par `crate::options::OptionsState`.

use crate::minecraft_data::lang;
use std::cell::{Cell, RefCell};
use std::time::{Duration, Instant};

use winit::event::MouseButton;
use winit::keyboard::KeyCode;

// ─────────────────────────── Table des touches ───────────────────────────────

/// Binds affichés : (id de description `key.*`, touche par défaut).
/// `keybinds_rows()` applique l'ordre Vanilla (catégorie puis nom traduit).
pub const BINDINGS: &[(&str, &str)] = &[
    // Movement
    ("key.forward", "W"),
    ("key.left", "A"),
    ("key.back", "S"),
    ("key.right", "D"),
    ("key.jump", "Space"),
    ("key.sneak", "Left Shift"),
    ("key.sprint", "Left Control"),
    // Gameplay (souris)
    ("key.attack", "Left Button"),
    ("key.use", "Right Button"),
    ("key.pickItem", "Middle Button"),
    // Inventory
    ("key.drop", "Q"),
    ("key.inventory", "E"),
    ("key.hotbar.1", "1"),
    ("key.hotbar.2", "2"),
    ("key.hotbar.3", "3"),
    ("key.hotbar.4", "4"),
    ("key.hotbar.5", "5"),
    ("key.hotbar.6", "6"),
    ("key.hotbar.7", "7"),
    ("key.hotbar.8", "8"),
    ("key.hotbar.9", "9"),
    ("key.swapOffhand", "F"),
    // Creative Mode
    ("key.saveToolbarActivator", "C"),
    ("key.loadToolbarActivator", "X"),
    // Multiplayer
    ("key.chat", "T"),
    ("key.playerlist", "Tab"),
    ("key.command", "/"),
    ("key.socialInteractions", "P"),
    // Miscellaneous
    ("key.screenshot", "F2"),
    ("key.togglePerspective", "F5"),
    ("key.fullscreen", "F11"),
    ("key.advancements", "L"),
];

/// Ordre de tri Vanilla des catégories (`KeyMapping.CATEGORY_SORT_ORDER`).
pub const CATEGORY_ORDER: &[&str] = &[
    "key.categories.movement",
    "key.categories.gameplay",
    "key.categories.inventory",
    "key.categories.creative",
    "key.categories.multiplayer",
    "key.categories.ui",
    "key.categories.misc",
];

/// Catégorie Vanilla d'un bind (`KeyMapping.getCategory`).
pub fn category_of(name: &str) -> &'static str {
    match name {
        "key.forward" | "key.left" | "key.back" | "key.right" | "key.jump" | "key.sneak"
        | "key.sprint" => "key.categories.movement",
        "key.attack" | "key.use" | "key.pickItem" => "key.categories.gameplay",
        "key.saveToolbarActivator" | "key.loadToolbarActivator" => "key.categories.creative",
        "key.chat" | "key.playerlist" | "key.command" | "key.socialInteractions" => {
            "key.categories.multiplayer"
        }
        "key.screenshot"
        | "key.togglePerspective"
        | "key.smoothCamera"
        | "key.fullscreen"
        | "key.spectatorOutlines"
        | "key.advancements" => "key.categories.misc",
        h if h.starts_with("key.hotbar.") => "key.categories.inventory",
        _ => "key.categories.misc",
    }
}

/// Traduction avec repli (les données de langue peuvent ne pas être chargées).
///
/// `pub(crate)` : le titre de l'écran (`ui::screens::keybinds::screen_title`)
/// réutilise ce repli.
pub(crate) fn tr(key: &str, fallback: &'static str) -> &'static str {
    let s = lang(key);
    if s.is_empty() {
        fallback
    } else {
        s
    }
}

/// Libellé du bouton « Reset Keys » (`controls.resetAll`).
pub fn reset_all_label() -> &'static str {
    tr("controls.resetAll", "Reset Keys")
}

/// Libellé du bouton « Reset » d'une ligne (`controls.reset`).
pub fn reset_label() -> &'static str {
    tr("controls.reset", "Reset")
}

/// Libellé du bouton « Done » (`gui.done`).
pub fn done_label() -> &'static str {
    tr("gui.done", "Done")
}

/// Description traduite d'un bind (`KeyMapping.getName` → lang).
pub fn binding_label(i: usize) -> &'static str {
    match BINDINGS.get(i) {
        Some(b) => lang(b.0),
        None => "",
    }
}

/// Libellé traduit d'une catégorie.
pub fn category_label(cat: &str) -> &'static str {
    lang(cat)
}

/// Une ligne de la liste (comme `KeyBindsList` : catégories + entrées).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum KeyRow {
    /// En-tête de catégorie (`key.categories.*`).
    Category(&'static str),
    /// Bind, index dans `BINDINGS`.
    Binding(usize),
}

fn category_rank(cat: &str) -> usize {
    CATEGORY_ORDER
        .iter()
        .position(|c| *c == cat)
        .unwrap_or(CATEGORY_ORDER.len())
}

/// Construit les lignes : catégories dans l'ordre Vanilla, binds triés par nom
/// traduit (`KeyMapping.compareTo` : catégorie puis `I18n.get(name)`).
pub fn keybinds_rows() -> Vec<KeyRow> {
    let mut order: Vec<usize> = (0..BINDINGS.len()).collect();
    // Tri stable : si les traductions ne sont pas chargées, l'ordre de la table
    // (déjà celui de Vanilla) est conservé.
    order.sort_by_key(|&i| {
        (
            category_rank(category_of(BINDINGS[i].0)),
            lang(BINDINGS[i].0),
        )
    });

    let mut rows = Vec::with_capacity(order.len() + CATEGORY_ORDER.len());
    let mut current = "";
    for i in order {
        let cat = category_of(BINDINGS[i].0);
        if cat != current {
            current = cat;
            rows.push(KeyRow::Category(cat));
        }
        rows.push(KeyRow::Binding(i));
    }
    rows
}

/// Nombre de lignes de la liste (catégories incluses) — pour `max_scroll`.
pub fn row_count() -> usize {
    keybinds_rows().len()
}

/// Index `BINDINGS` d'une ligne (None pour une catégorie).
pub fn binding_at_row(row: usize) -> Option<usize> {
    match keybinds_rows().get(row) {
        Some(KeyRow::Binding(i)) => Some(*i),
        _ => None,
    }
}

// ─────────────────────── Identité d'une touche ───────────────────────────────

/// Définition d'une touche nommée par Vanilla : code GLFW (`InputConstants`),
/// nom `options.txt` (`key.keyboard.*`), libellé affiché (`en_us.json`) et
/// touche winit correspondante.
#[derive(Clone, Copy)]
pub struct KeyDef {
    pub code: i32,
    pub name: &'static str,
    pub display: &'static str,
    pub winit: KeyCode,
}

/// Touches nommées par `InputConstants.Type.KEYSYM` 1.20.1 (donc sérialisables
/// en `key.keyboard.*`) et leur équivalent winit.
///
/// Correspondances non triviales (winit → GLFW) :
///   * `IntlBackslash` (entre Shift gauche et Z, « \ » sur clavier UK) →
///     `GLFW_KEY_WORLD_1` (161) ;
///   * `IntlRo` (entre « / » et Shift droit, clavier japonais) →
///     `GLFW_KEY_WORLD_2` (162) ;
///   * `ContextMenu` → `GLFW_KEY_MENU` (348) ;
///   * `SuperLeft` / `SuperRight` → `GLFW_KEY_LEFT_SUPER` / `RIGHT_SUPER`
///     (343 / 347).
/// `IntlYen` (entre « = » et Retour arrière) n'a pas de code GLFW : non liable,
/// comme en Vanilla.
pub const KEY_DEFS: &[KeyDef] = &[
    KeyDef {
        code: 32,
        name: "key.keyboard.space",
        display: "Space",
        winit: KeyCode::Space,
    },
    KeyDef {
        code: 39,
        name: "key.keyboard.apostrophe",
        display: "'",
        winit: KeyCode::Quote,
    },
    KeyDef {
        code: 44,
        name: "key.keyboard.comma",
        display: ",",
        winit: KeyCode::Comma,
    },
    KeyDef {
        code: 45,
        name: "key.keyboard.minus",
        display: "-",
        winit: KeyCode::Minus,
    },
    KeyDef {
        code: 46,
        name: "key.keyboard.period",
        display: ".",
        winit: KeyCode::Period,
    },
    KeyDef {
        code: 47,
        name: "key.keyboard.slash",
        display: "/",
        winit: KeyCode::Slash,
    },
    KeyDef {
        code: 48,
        name: "key.keyboard.0",
        display: "0",
        winit: KeyCode::Digit0,
    },
    KeyDef {
        code: 49,
        name: "key.keyboard.1",
        display: "1",
        winit: KeyCode::Digit1,
    },
    KeyDef {
        code: 50,
        name: "key.keyboard.2",
        display: "2",
        winit: KeyCode::Digit2,
    },
    KeyDef {
        code: 51,
        name: "key.keyboard.3",
        display: "3",
        winit: KeyCode::Digit3,
    },
    KeyDef {
        code: 52,
        name: "key.keyboard.4",
        display: "4",
        winit: KeyCode::Digit4,
    },
    KeyDef {
        code: 53,
        name: "key.keyboard.5",
        display: "5",
        winit: KeyCode::Digit5,
    },
    KeyDef {
        code: 54,
        name: "key.keyboard.6",
        display: "6",
        winit: KeyCode::Digit6,
    },
    KeyDef {
        code: 55,
        name: "key.keyboard.7",
        display: "7",
        winit: KeyCode::Digit7,
    },
    KeyDef {
        code: 56,
        name: "key.keyboard.8",
        display: "8",
        winit: KeyCode::Digit8,
    },
    KeyDef {
        code: 57,
        name: "key.keyboard.9",
        display: "9",
        winit: KeyCode::Digit9,
    },
    KeyDef {
        code: 59,
        name: "key.keyboard.semicolon",
        display: ";",
        winit: KeyCode::Semicolon,
    },
    KeyDef {
        code: 61,
        name: "key.keyboard.equal",
        display: "=",
        winit: KeyCode::Equal,
    },
    KeyDef {
        code: 65,
        name: "key.keyboard.a",
        display: "A",
        winit: KeyCode::KeyA,
    },
    KeyDef {
        code: 66,
        name: "key.keyboard.b",
        display: "B",
        winit: KeyCode::KeyB,
    },
    KeyDef {
        code: 67,
        name: "key.keyboard.c",
        display: "C",
        winit: KeyCode::KeyC,
    },
    KeyDef {
        code: 68,
        name: "key.keyboard.d",
        display: "D",
        winit: KeyCode::KeyD,
    },
    KeyDef {
        code: 69,
        name: "key.keyboard.e",
        display: "E",
        winit: KeyCode::KeyE,
    },
    KeyDef {
        code: 70,
        name: "key.keyboard.f",
        display: "F",
        winit: KeyCode::KeyF,
    },
    KeyDef {
        code: 71,
        name: "key.keyboard.g",
        display: "G",
        winit: KeyCode::KeyG,
    },
    KeyDef {
        code: 72,
        name: "key.keyboard.h",
        display: "H",
        winit: KeyCode::KeyH,
    },
    KeyDef {
        code: 73,
        name: "key.keyboard.i",
        display: "I",
        winit: KeyCode::KeyI,
    },
    KeyDef {
        code: 74,
        name: "key.keyboard.j",
        display: "J",
        winit: KeyCode::KeyJ,
    },
    KeyDef {
        code: 75,
        name: "key.keyboard.k",
        display: "K",
        winit: KeyCode::KeyK,
    },
    KeyDef {
        code: 76,
        name: "key.keyboard.l",
        display: "L",
        winit: KeyCode::KeyL,
    },
    KeyDef {
        code: 77,
        name: "key.keyboard.m",
        display: "M",
        winit: KeyCode::KeyM,
    },
    KeyDef {
        code: 78,
        name: "key.keyboard.n",
        display: "N",
        winit: KeyCode::KeyN,
    },
    KeyDef {
        code: 79,
        name: "key.keyboard.o",
        display: "O",
        winit: KeyCode::KeyO,
    },
    KeyDef {
        code: 80,
        name: "key.keyboard.p",
        display: "P",
        winit: KeyCode::KeyP,
    },
    KeyDef {
        code: 81,
        name: "key.keyboard.q",
        display: "Q",
        winit: KeyCode::KeyQ,
    },
    KeyDef {
        code: 82,
        name: "key.keyboard.r",
        display: "R",
        winit: KeyCode::KeyR,
    },
    KeyDef {
        code: 83,
        name: "key.keyboard.s",
        display: "S",
        winit: KeyCode::KeyS,
    },
    KeyDef {
        code: 84,
        name: "key.keyboard.t",
        display: "T",
        winit: KeyCode::KeyT,
    },
    KeyDef {
        code: 85,
        name: "key.keyboard.u",
        display: "U",
        winit: KeyCode::KeyU,
    },
    KeyDef {
        code: 86,
        name: "key.keyboard.v",
        display: "V",
        winit: KeyCode::KeyV,
    },
    KeyDef {
        code: 87,
        name: "key.keyboard.w",
        display: "W",
        winit: KeyCode::KeyW,
    },
    KeyDef {
        code: 88,
        name: "key.keyboard.x",
        display: "X",
        winit: KeyCode::KeyX,
    },
    KeyDef {
        code: 89,
        name: "key.keyboard.y",
        display: "Y",
        winit: KeyCode::KeyY,
    },
    KeyDef {
        code: 90,
        name: "key.keyboard.z",
        display: "Z",
        winit: KeyCode::KeyZ,
    },
    KeyDef {
        code: 91,
        name: "key.keyboard.left.bracket",
        display: "[",
        winit: KeyCode::BracketLeft,
    },
    KeyDef {
        code: 92,
        name: "key.keyboard.backslash",
        display: "\\",
        winit: KeyCode::Backslash,
    },
    KeyDef {
        code: 93,
        name: "key.keyboard.right.bracket",
        display: "]",
        winit: KeyCode::BracketRight,
    },
    KeyDef {
        code: 96,
        name: "key.keyboard.grave.accent",
        display: "`",
        winit: KeyCode::Backquote,
    },
    KeyDef {
        code: 161,
        name: "key.keyboard.world.1",
        display: "World 1",
        winit: KeyCode::IntlBackslash,
    },
    KeyDef {
        code: 162,
        name: "key.keyboard.world.2",
        display: "World 2",
        winit: KeyCode::IntlRo,
    },
    KeyDef {
        code: 256,
        name: "key.keyboard.escape",
        display: "Escape",
        winit: KeyCode::Escape,
    },
    KeyDef {
        code: 257,
        name: "key.keyboard.enter",
        display: "Enter",
        winit: KeyCode::Enter,
    },
    KeyDef {
        code: 258,
        name: "key.keyboard.tab",
        display: "Tab",
        winit: KeyCode::Tab,
    },
    KeyDef {
        code: 259,
        name: "key.keyboard.backspace",
        display: "Backspace",
        winit: KeyCode::Backspace,
    },
    KeyDef {
        code: 260,
        name: "key.keyboard.insert",
        display: "Insert",
        winit: KeyCode::Insert,
    },
    KeyDef {
        code: 261,
        name: "key.keyboard.delete",
        display: "Delete",
        winit: KeyCode::Delete,
    },
    KeyDef {
        code: 262,
        name: "key.keyboard.right",
        display: "Right Arrow",
        winit: KeyCode::ArrowRight,
    },
    KeyDef {
        code: 263,
        name: "key.keyboard.left",
        display: "Left Arrow",
        winit: KeyCode::ArrowLeft,
    },
    KeyDef {
        code: 264,
        name: "key.keyboard.down",
        display: "Down Arrow",
        winit: KeyCode::ArrowDown,
    },
    KeyDef {
        code: 265,
        name: "key.keyboard.up",
        display: "Up Arrow",
        winit: KeyCode::ArrowUp,
    },
    KeyDef {
        code: 266,
        name: "key.keyboard.page.up",
        display: "Page Up",
        winit: KeyCode::PageUp,
    },
    KeyDef {
        code: 267,
        name: "key.keyboard.page.down",
        display: "Page Down",
        winit: KeyCode::PageDown,
    },
    KeyDef {
        code: 268,
        name: "key.keyboard.home",
        display: "Home",
        winit: KeyCode::Home,
    },
    KeyDef {
        code: 269,
        name: "key.keyboard.end",
        display: "End",
        winit: KeyCode::End,
    },
    KeyDef {
        code: 280,
        name: "key.keyboard.caps.lock",
        display: "Caps Lock",
        winit: KeyCode::CapsLock,
    },
    KeyDef {
        code: 281,
        name: "key.keyboard.scroll.lock",
        display: "Scroll Lock",
        winit: KeyCode::ScrollLock,
    },
    KeyDef {
        code: 282,
        name: "key.keyboard.num.lock",
        display: "Num Lock",
        winit: KeyCode::NumLock,
    },
    KeyDef {
        code: 283,
        name: "key.keyboard.print.screen",
        display: "Print Screen",
        winit: KeyCode::PrintScreen,
    },
    KeyDef {
        code: 284,
        name: "key.keyboard.pause",
        display: "Pause",
        winit: KeyCode::Pause,
    },
    KeyDef {
        code: 290,
        name: "key.keyboard.f1",
        display: "F1",
        winit: KeyCode::F1,
    },
    KeyDef {
        code: 291,
        name: "key.keyboard.f2",
        display: "F2",
        winit: KeyCode::F2,
    },
    KeyDef {
        code: 292,
        name: "key.keyboard.f3",
        display: "F3",
        winit: KeyCode::F3,
    },
    KeyDef {
        code: 293,
        name: "key.keyboard.f4",
        display: "F4",
        winit: KeyCode::F4,
    },
    KeyDef {
        code: 294,
        name: "key.keyboard.f5",
        display: "F5",
        winit: KeyCode::F5,
    },
    KeyDef {
        code: 295,
        name: "key.keyboard.f6",
        display: "F6",
        winit: KeyCode::F6,
    },
    KeyDef {
        code: 296,
        name: "key.keyboard.f7",
        display: "F7",
        winit: KeyCode::F7,
    },
    KeyDef {
        code: 297,
        name: "key.keyboard.f8",
        display: "F8",
        winit: KeyCode::F8,
    },
    KeyDef {
        code: 298,
        name: "key.keyboard.f9",
        display: "F9",
        winit: KeyCode::F9,
    },
    KeyDef {
        code: 299,
        name: "key.keyboard.f10",
        display: "F10",
        winit: KeyCode::F10,
    },
    KeyDef {
        code: 300,
        name: "key.keyboard.f11",
        display: "F11",
        winit: KeyCode::F11,
    },
    KeyDef {
        code: 301,
        name: "key.keyboard.f12",
        display: "F12",
        winit: KeyCode::F12,
    },
    KeyDef {
        code: 302,
        name: "key.keyboard.f13",
        display: "F13",
        winit: KeyCode::F13,
    },
    KeyDef {
        code: 303,
        name: "key.keyboard.f14",
        display: "F14",
        winit: KeyCode::F14,
    },
    KeyDef {
        code: 304,
        name: "key.keyboard.f15",
        display: "F15",
        winit: KeyCode::F15,
    },
    KeyDef {
        code: 305,
        name: "key.keyboard.f16",
        display: "F16",
        winit: KeyCode::F16,
    },
    KeyDef {
        code: 306,
        name: "key.keyboard.f17",
        display: "F17",
        winit: KeyCode::F17,
    },
    KeyDef {
        code: 307,
        name: "key.keyboard.f18",
        display: "F18",
        winit: KeyCode::F18,
    },
    KeyDef {
        code: 308,
        name: "key.keyboard.f19",
        display: "F19",
        winit: KeyCode::F19,
    },
    KeyDef {
        code: 309,
        name: "key.keyboard.f20",
        display: "F20",
        winit: KeyCode::F20,
    },
    KeyDef {
        code: 310,
        name: "key.keyboard.f21",
        display: "F21",
        winit: KeyCode::F21,
    },
    KeyDef {
        code: 311,
        name: "key.keyboard.f22",
        display: "F22",
        winit: KeyCode::F22,
    },
    KeyDef {
        code: 312,
        name: "key.keyboard.f23",
        display: "F23",
        winit: KeyCode::F23,
    },
    KeyDef {
        code: 313,
        name: "key.keyboard.f24",
        display: "F24",
        winit: KeyCode::F24,
    },
    KeyDef {
        code: 314,
        name: "key.keyboard.f25",
        display: "F25",
        winit: KeyCode::F25,
    },
    KeyDef {
        code: 320,
        name: "key.keyboard.keypad.0",
        display: "Keypad 0",
        winit: KeyCode::Numpad0,
    },
    KeyDef {
        code: 321,
        name: "key.keyboard.keypad.1",
        display: "Keypad 1",
        winit: KeyCode::Numpad1,
    },
    KeyDef {
        code: 322,
        name: "key.keyboard.keypad.2",
        display: "Keypad 2",
        winit: KeyCode::Numpad2,
    },
    KeyDef {
        code: 323,
        name: "key.keyboard.keypad.3",
        display: "Keypad 3",
        winit: KeyCode::Numpad3,
    },
    KeyDef {
        code: 324,
        name: "key.keyboard.keypad.4",
        display: "Keypad 4",
        winit: KeyCode::Numpad4,
    },
    KeyDef {
        code: 325,
        name: "key.keyboard.keypad.5",
        display: "Keypad 5",
        winit: KeyCode::Numpad5,
    },
    KeyDef {
        code: 326,
        name: "key.keyboard.keypad.6",
        display: "Keypad 6",
        winit: KeyCode::Numpad6,
    },
    KeyDef {
        code: 327,
        name: "key.keyboard.keypad.7",
        display: "Keypad 7",
        winit: KeyCode::Numpad7,
    },
    KeyDef {
        code: 328,
        name: "key.keyboard.keypad.8",
        display: "Keypad 8",
        winit: KeyCode::Numpad8,
    },
    KeyDef {
        code: 329,
        name: "key.keyboard.keypad.9",
        display: "Keypad 9",
        winit: KeyCode::Numpad9,
    },
    KeyDef {
        code: 330,
        name: "key.keyboard.keypad.decimal",
        display: "Keypad Decimal",
        winit: KeyCode::NumpadDecimal,
    },
    KeyDef {
        code: 331,
        name: "key.keyboard.keypad.divide",
        display: "Keypad /",
        winit: KeyCode::NumpadDivide,
    },
    KeyDef {
        code: 332,
        name: "key.keyboard.keypad.multiply",
        display: "Keypad *",
        winit: KeyCode::NumpadMultiply,
    },
    KeyDef {
        code: 333,
        name: "key.keyboard.keypad.subtract",
        display: "Keypad -",
        winit: KeyCode::NumpadSubtract,
    },
    KeyDef {
        code: 334,
        name: "key.keyboard.keypad.add",
        display: "Keypad +",
        winit: KeyCode::NumpadAdd,
    },
    KeyDef {
        code: 335,
        name: "key.keyboard.keypad.enter",
        display: "Keypad Enter",
        winit: KeyCode::NumpadEnter,
    },
    KeyDef {
        code: 336,
        name: "key.keyboard.keypad.equal",
        display: "Keypad =",
        winit: KeyCode::NumpadEqual,
    },
    KeyDef {
        code: 340,
        name: "key.keyboard.left.shift",
        display: "Left Shift",
        winit: KeyCode::ShiftLeft,
    },
    KeyDef {
        code: 341,
        name: "key.keyboard.left.control",
        display: "Left Control",
        winit: KeyCode::ControlLeft,
    },
    KeyDef {
        code: 342,
        name: "key.keyboard.left.alt",
        display: "Left Alt",
        winit: KeyCode::AltLeft,
    },
    KeyDef {
        code: 343,
        name: "key.keyboard.left.win",
        display: "Left Win",
        winit: KeyCode::SuperLeft,
    },
    KeyDef {
        code: 344,
        name: "key.keyboard.right.shift",
        display: "Right Shift",
        winit: KeyCode::ShiftRight,
    },
    KeyDef {
        code: 345,
        name: "key.keyboard.right.control",
        display: "Right Control",
        winit: KeyCode::ControlRight,
    },
    KeyDef {
        code: 346,
        name: "key.keyboard.right.alt",
        display: "Right Alt",
        winit: KeyCode::AltRight,
    },
    KeyDef {
        code: 347,
        name: "key.keyboard.right.win",
        display: "Right Win",
        winit: KeyCode::SuperRight,
    },
    KeyDef {
        code: 348,
        name: "key.keyboard.menu",
        display: "Menu",
        winit: KeyCode::ContextMenu,
    },
];

/// Touche liée : non liée, touche clavier `InputConstants.Type.KEYSYM` (code
/// Vanilla/GLFW), touche `InputConstants.Type.SCANCODE` (code matériel brut,
/// nom `scancode.<n>`) ou bouton souris (`InputConstants.Type.MOUSE`, index
/// 0 = gauche, 1 = droit, 2 = milieu, 3+ = autres).
///
/// Comme en Vanilla (`InputConstants.Key` = `(Type, value)`), un code
/// `scancode.<n>` est **distinct** d'un code `key.keyboard.<n>` de même
/// valeur (`KeyMapping.matches` compare le type en plus de la valeur).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum BoundKey {
    Unknown,
    Keyboard(i32),
    Scancode(i32),
    Mouse(u8),
}

/// Touche winit correspondant à un code Vanilla/GLFW (`Keyboard`). Une touche
/// `Scancode` n'a pas de correspondance winit directe (le code scancode est
/// matériel) : `bind_key_code` renvoie `None` pour elle.
pub fn winit_key(code: i32) -> Option<KeyCode> {
    KEY_DEFS.iter().find(|d| d.code == code).map(|d| d.winit)
}

/// Code Vanilla/GLFW d'une touche winit (`None` : non liable, cf. `KEY_DEFS`).
pub fn code_of_winit(key: KeyCode) -> Option<i32> {
    KEY_DEFS.iter().find(|d| d.winit == key).map(|d| d.code)
}

/// Bouton winit d'un index de bouton `InputConstants`.
pub fn mouse_button(button: u8) -> Option<MouseButton> {
    match button {
        0 => Some(MouseButton::Left),
        1 => Some(MouseButton::Right),
        2 => Some(MouseButton::Middle),
        3 => Some(MouseButton::Back),
        4 => Some(MouseButton::Forward),
        _ => None,
    }
}

/// Index de bouton `InputConstants` d'un bouton winit.
pub fn mouse_button_index(button: MouseButton) -> Option<u8> {
    match button {
        MouseButton::Left => Some(0),
        MouseButton::Right => Some(1),
        MouseButton::Middle => Some(2),
        MouseButton::Back => Some(3),
        MouseButton::Forward => Some(4),
        MouseButton::Other(_) => None,
    }
}

/// Nom `options.txt` d'une touche (`InputConstants.Key.getName`) :
/// `key.keyboard.w`, `key.mouse.left`, `key.keyboard.unknown`, `scancode.<n>`,
/// ou `key.keyboard.<code>` pour un code non nommé (comme `Type.getOrCreate`).
pub fn name_of(bound: BoundKey) -> String {
    match bound {
        BoundKey::Unknown => "key.keyboard.unknown".to_string(),
        // `Type.getOrCreate(-1)` de KEYSYM est l'unique clé `unknown`.
        BoundKey::Keyboard(-1) => "key.keyboard.unknown".to_string(),
        BoundKey::Keyboard(code) => match KEY_DEFS.iter().find(|d| d.code == code) {
            Some(d) => d.name.to_string(),
            None => format!("key.keyboard.{code}"),
        },
        // `InputConstants.Type.SCANCODE` : préfixe `scancode.` + valeur brute
        // (pas de `+1` contrairement à MOUSE).
        BoundKey::Scancode(code) => format!("scancode.{code}"),
        BoundKey::Mouse(0) => "key.mouse.left".to_string(),
        BoundKey::Mouse(1) => "key.mouse.right".to_string(),
        BoundKey::Mouse(2) => "key.mouse.middle".to_string(),
        BoundKey::Mouse(b) => format!("key.mouse.{}", b as u32 + 1),
    }
}

/// Libellé affiché d'une touche (`KeyMapping.getTranslatedKeyMessage`) :
/// « W », « Left Shift », « Left Button »… `""` si non liée (l'écran affiche
/// un bouton vide, comme avant ce portage).
///
/// Pour une touche `scancode.<n>`, Vanilla appelle `GLFW.glfwGetKeyName(-1,
/// scancode)` et retombe sur la clé de traduction `scancode.<n>` (absente de
/// `en_us.json`, donc affichée telle quelle) quand GLFW ne fournit pas de nom :
/// c'est le repli retenu ici (winit n'expose pas le nom d'une touche par
/// scancode).
pub fn display_of(bound: BoundKey) -> String {
    match bound {
        BoundKey::Unknown => String::new(),
        BoundKey::Keyboard(-1) => String::new(),
        BoundKey::Keyboard(code) => match KEY_DEFS.iter().find(|d| d.code == code) {
            Some(d) => d.display.to_string(),
            None => name_of(bound),
        },
        BoundKey::Scancode(_) => name_of(bound),
        BoundKey::Mouse(0) => "Left Button".to_string(),
        BoundKey::Mouse(1) => "Right Button".to_string(),
        BoundKey::Mouse(2) => "Middle Button".to_string(),
        BoundKey::Mouse(b) => format!("Button {}", b as u32 + 1),
    }
}

/// Analyse une touche (`InputConstants.getKey`) : nom Vanilla (`key.keyboard.w`,
/// `key.mouse.left`, `key.keyboard.unknown`, `key.keyboard.<code>`,
/// `scancode.<code>`), libellé affiché (« W », « Left Shift », « Left Button »),
/// nom `Debug` de winit (celui du rebind, `format!("{:?}", KeyCode)` : « KeyW »,
/// « Digit1 »…), ou numéro hérité (pré-1.19 : « 87 »). `None` = touche inconnue
/// (ligne ignorée).
pub fn parse_key(key: &str) -> Option<BoundKey> {
    let s = key.trim();
    if s.is_empty() || s == "key.keyboard.unknown" {
        return Some(BoundKey::Unknown);
    }
    if let Some(rest) = s.strip_prefix("key.keyboard.") {
        if let Some(d) = KEY_DEFS.iter().find(|d| d.name == s) {
            return Some(BoundKey::Keyboard(d.code));
        }
        // `Type.getOrCreate` : code numérique non nommé (`key.keyboard.348`).
        // `-1` est la clé `unknown` de KEYSYM (`InputConstants.UNKNOWN`).
        return rest.parse::<i32>().ok().map(|code| {
            if code == -1 {
                BoundKey::Unknown
            } else {
                BoundKey::Keyboard(code)
            }
        });
    }
    if let Some(rest) = s.strip_prefix("key.mouse.") {
        return match rest {
            "left" => Some(BoundKey::Mouse(0)),
            "right" => Some(BoundKey::Mouse(1)),
            "middle" => Some(BoundKey::Mouse(2)),
            n => n
                .parse::<u8>()
                .ok()
                .filter(|v| *v >= 4)
                .map(|v| BoundKey::Mouse(v - 1)),
        };
    }
    // `InputConstants.Type.SCANCODE` : `getKey("scancode.<n>")` →
    // `Type.SCANCODE.getOrCreate(Integer.parseInt(n))` (n'importe quel i32).
    if let Some(rest) = s.strip_prefix("scancode.") {
        return rest.parse::<i32>().ok().map(BoundKey::Scancode);
    }
    if let Some(b) = match s {
        "Left Button" => Some(BoundKey::Mouse(0)),
        "Right Button" => Some(BoundKey::Mouse(1)),
        "Middle Button" => Some(BoundKey::Mouse(2)),
        _ => s
            .strip_prefix("Button ")
            .and_then(|n| n.parse::<u8>().ok())
            .map(|n| BoundKey::Mouse(n - 1)),
    } {
        return Some(b);
    }
    // Libellé (« W », « Left Shift ») ou nom Debug de winit (« KeyW »).
    for d in KEY_DEFS {
        if d.display == s || format!("{:?}", d.winit) == s {
            return Some(BoundKey::Keyboard(d.code));
        }
    }
    // Numéro hérité (`key_key.forward:87` avant 1.19).
    s.parse::<i32>().ok().map(BoundKey::Keyboard)
}

// ─────────────────────── État runtime des touches ────────────────────────────

thread_local! {
    /// Touches courantes (modifiables), initialisées avec les défauts de
    /// `BINDINGS`. État **par thread** : tout le moteur (boucle winit, écrans,
    /// `input.rs`) vit sur le thread principal, et les tests sont ainsi isolés
    /// les uns des autres (aucune interférence entre `cargo test` parallèles).
    static KEYS: RefCell<Vec<BoundKey>> =
        RefCell::new((0..BINDINGS.len()).map(default_bound).collect());
    /// Un bind a été modifié depuis la dernière sauvegarde `options.txt`.
    static DIRTY: Cell<bool> = const { Cell::new(false) };
    /// Instant de la dernière modification (debounce de la sauvegarde).
    static LAST_CHANGE: Cell<Instant> = Cell::new(Instant::now());
}

/// Touche par défaut du bind `i` (`KeyMapping.getDefaultKey`), dérivée du
/// libellé de `BINDINGS`.
fn default_bound(i: usize) -> BoundKey {
    BINDINGS
        .get(i)
        .and_then(|b| parse_key(b.1))
        .unwrap_or(BoundKey::Unknown)
}

fn mark_dirty() {
    DIRTY.with(|d| d.set(true));
    LAST_CHANGE.with(|t| t.set(Instant::now()));
}

/// Un bind a-t-il été modifié depuis `clear_dirty()` ?
pub fn is_dirty() -> bool {
    DIRTY.with(|d| d.get())
}

/// Marque les binds comme sauvegardés (`OptionsState::save`).
pub fn clear_dirty() {
    DIRTY.with(|d| d.set(false));
}

/// Temps écoulé depuis la dernière modification d'un bind (debounce).
pub fn last_change_elapsed() -> Duration {
    LAST_CHANGE.with(|t| t.get().elapsed())
}

/// Index `BINDINGS` d'un nom de bind (`key.forward`).
pub fn bind_index(name: &str) -> Option<usize> {
    BINDINGS.iter().position(|b| b.0 == name)
}

/// Touche courante du bind `i`.
pub fn bound_key(i: usize) -> BoundKey {
    KEYS.with(|k| k.borrow().get(i).copied())
        .unwrap_or_else(|| default_bound(i))
}

/// Touche winit du bind `i` s'il est lié au clavier.
pub fn bind_key_code(i: usize) -> Option<KeyCode> {
    match bound_key(i) {
        BoundKey::Keyboard(code) => winit_key(code),
        _ => None,
    }
}

/// Bouton winit du bind `i` s'il est lié à la souris.
pub fn bind_mouse(i: usize) -> Option<MouseButton> {
    match bound_key(i) {
        BoundKey::Mouse(b) => mouse_button(b),
        _ => None,
    }
}

/// Touche affichée pour le bind `i`.
pub fn key_of(i: usize) -> String {
    display_of(bound_key(i))
}

/// Le bind `i` est-il encore à sa touche par défaut ? (`KeyMapping.isDefault`)
pub fn is_default(i: usize) -> bool {
    bound_key(i) == default_bound(i)
}

/// Lie la touche `key` au bind `i` (`KeyMapping.setKey`). `""` = non lié ;
/// touche inconnue = ignorée (la touche précédente est conservée).
pub fn set_key(i: usize, key: &str) {
    let Some(bound) = parse_key(key) else { return };
    let changed = KEYS.with(|k| {
        let mut k = k.borrow_mut();
        if i < k.len() && k[i] != bound {
            k[i] = bound;
            true
        } else {
            false
        }
    });
    if changed {
        mark_dirty();
    }
}

/// Remet toutes les touches par défaut (bouton « Reset Keys »).
pub fn reset_keys() {
    let changed = KEYS.with(|k| {
        let mut k = k.borrow_mut();
        let mut changed = false;
        for (i, slot) in k.iter_mut().enumerate() {
            let def = default_bound(i);
            if *slot != def {
                *slot = def;
                changed = true;
            }
        }
        changed
    });
    if changed {
        mark_dirty();
    }
}

/// Au moins un bind a été modifié → le bouton « Reset Keys » est actif.
pub fn any_non_default() -> bool {
    (0..BINDINGS.len()).any(|i| !is_default(i))
}

/// Une autre touche utilise-t-elle déjà la touche du bind `i` ?
/// (→ libellé « [ touche ] » rouge + barre rouge, `KeyEntry.refreshEntry`).
pub fn has_collision(i: usize) -> bool {
    let k = bound_key(i);
    k != BoundKey::Unknown && (0..BINDINGS.len()).any(|j| j != i && bound_key(j) == k)
}

// ───────────────────── Persistance (`options.txt`) ───────────────────────────

/// Ordre des binds dans `Options.keyMappings` 1.20.1 (`Options.java` ligne 441) :
/// c'est l'ordre des lignes `key_*` dans `options.txt`. Les binds absents du
/// moteur (`key.smoothCamera`, `key.spectatorOutlines`) sont simplement sautés.
pub const VANILLA_BIND_ORDER: &[&str] = &[
    "key.attack",
    "key.use",
    "key.forward",
    "key.left",
    "key.back",
    "key.right",
    "key.jump",
    "key.sneak",
    "key.sprint",
    "key.drop",
    "key.inventory",
    "key.chat",
    "key.playerlist",
    "key.pickItem",
    "key.command",
    "key.socialInteractions",
    "key.screenshot",
    "key.togglePerspective",
    "key.smoothCamera",
    "key.fullscreen",
    "key.spectatorOutlines",
    "key.swapOffhand",
    "key.saveToolbarActivator",
    "key.loadToolbarActivator",
    "key.advancements",
    "key.hotbar.1",
    "key.hotbar.2",
    "key.hotbar.3",
    "key.hotbar.4",
    "key.hotbar.5",
    "key.hotbar.6",
    "key.hotbar.7",
    "key.hotbar.8",
    "key.hotbar.9",
];

/// Indices `BINDINGS` dans l'ordre d'écriture Vanilla.
pub fn vanilla_order() -> Vec<usize> {
    VANILLA_BIND_ORDER
        .iter()
        .filter_map(|name| bind_index(name))
        .collect()
}

/// Lignes `key_<nom>:<nom de touche>` du fichier `options.txt` (ordre Vanilla).
pub fn option_lines() -> Vec<(String, String)> {
    vanilla_order()
        .into_iter()
        .map(|i| (format!("key_{}", BINDINGS[i].0), name_of(bound_key(i))))
        .collect()
}

/// Applique une ligne `key_*` lue dans `options.txt` (`Options.processOptions`).
/// Retourne `true` si la clé correspond à un bind connu (valeur invalide :
/// ligne ignorée, touche précédente conservée).
pub fn apply_option(key: &str, value: &str) -> bool {
    let Some(name) = key.strip_prefix("key_") else {
        return false;
    };
    let Some(i) = bind_index(name) else {
        return false;
    };
    set_key(i, value);
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Les libellés des touches par défaut sont exactement ceux de `BINDINGS`
    /// (mêmes valeurs que `en_us.json`).
    #[test]
    fn libelles_des_defauts_conformes() {
        for i in 0..BINDINGS.len() {
            assert_eq!(
                display_of(default_bound(i)),
                BINDINGS[i].1,
                "bind {}",
                BINDINGS[i].0
            );
        }
    }

    /// Aller-retour code Vanilla ↔ touche winit pour toute la table.
    #[test]
    fn correspondances_winit_inversibles() {
        for d in KEY_DEFS {
            assert_eq!(code_of_winit(d.winit), Some(d.code), "{}", d.name);
            assert_eq!(winit_key(d.code), Some(d.winit), "{}", d.name);
        }
        assert_eq!(winit_key(12345), None);
        assert_eq!(code_of_winit(KeyCode::IntlYen), None);
    }

    /// Analyse des noms Vanilla, libellés, noms Debug winit et numéros hérités.
    #[test]
    fn analyse_des_touches() {
        assert_eq!(parse_key("key.keyboard.w"), Some(BoundKey::Keyboard(87)));
        assert_eq!(
            parse_key("key.keyboard.left.shift"),
            Some(BoundKey::Keyboard(340))
        );
        assert_eq!(parse_key("key.mouse.left"), Some(BoundKey::Mouse(0)));
        assert_eq!(parse_key("key.mouse.4"), Some(BoundKey::Mouse(3)));
        assert_eq!(parse_key("key.keyboard.unknown"), Some(BoundKey::Unknown));
        assert_eq!(parse_key("key.keyboard.348"), Some(BoundKey::Keyboard(348)));
        assert_eq!(parse_key("key.keyboard.-1"), Some(BoundKey::Unknown));
        // Type SCANCODE (`InputConstants.getKey("scancode.<n>")`).
        assert_eq!(parse_key("scancode.42"), Some(BoundKey::Scancode(42)));
        assert_eq!(parse_key("scancode.0"), Some(BoundKey::Scancode(0)));
        assert_eq!(parse_key("scancode.-1"), Some(BoundKey::Scancode(-1)));
        assert_eq!(parse_key("scancode.abc"), None);
        assert_eq!(parse_key("scancode."), None);
        assert_eq!(parse_key("W"), Some(BoundKey::Keyboard(87)));
        assert_eq!(parse_key("Left Shift"), Some(BoundKey::Keyboard(340)));
        assert_eq!(parse_key("Left Button"), Some(BoundKey::Mouse(0)));
        assert_eq!(parse_key("KeyW"), Some(BoundKey::Keyboard(87)));
        assert_eq!(parse_key("Digit1"), Some(BoundKey::Keyboard(49)));
        assert_eq!(parse_key("87"), Some(BoundKey::Keyboard(87)));
        assert_eq!(parse_key(""), Some(BoundKey::Unknown));
        assert_eq!(parse_key("key.keyboard.pizza"), None);
    }

    /// Noms écrits dans `options.txt` (`KeyMapping.saveString`).
    #[test]
    fn noms_vanilla_des_touches() {
        assert_eq!(name_of(BoundKey::Keyboard(87)), "key.keyboard.w");
        assert_eq!(name_of(BoundKey::Keyboard(340)), "key.keyboard.left.shift");
        assert_eq!(name_of(BoundKey::Mouse(0)), "key.mouse.left");
        assert_eq!(name_of(BoundKey::Mouse(3)), "key.mouse.4");
        assert_eq!(name_of(BoundKey::Unknown), "key.keyboard.unknown");
        assert_eq!(name_of(BoundKey::Keyboard(130)), "key.keyboard.130");
        assert_eq!(name_of(BoundKey::Keyboard(-1)), "key.keyboard.unknown");
        // Type SCANCODE : `scancode.<n>` (ni nom nominal, ni +1).
        assert_eq!(name_of(BoundKey::Scancode(42)), "scancode.42");
        assert_eq!(name_of(BoundKey::Scancode(0)), "scancode.0");
        assert_eq!(display_of(BoundKey::Scancode(42)), "scancode.42");
        // Aller-retour nom → touche → nom, sans confusion avec KEYSYM.
        assert_eq!(parse_key("scancode.42"), Some(BoundKey::Scancode(42)));
        assert_eq!(parse_key("key.keyboard.42"), Some(BoundKey::Keyboard(42)));
        assert_ne!(
            parse_key("scancode.42"),
            parse_key("key.keyboard.42"),
            "Type.SCANCODE ≠ Type.KEYSYM à valeur égale"
        );
    }

    /// Un bind `scancode.<n>` relu depuis `options.txt` est conservé tel quel
    /// et réécrit sous le même nom ; sans correspondance winit (non lié au
    /// clavier logique du moteur).
    #[test]
    fn bind_scancode_aller_retour_options() {
        reset_keys();
        let fwd = bind_index("key.forward").unwrap();
        assert!(apply_option("key_key.forward", "scancode.42"));
        assert_eq!(bound_key(fwd), BoundKey::Scancode(42));
        assert_eq!(key_of(fwd), "scancode.42");
        assert_eq!(bind_key_code(fwd), None);
        assert_eq!(bind_mouse(fwd), None);
        assert!(!is_default(fwd));
        assert!(has_collision(fwd) == false);
        let lines = option_lines();
        assert!(lines.contains(&("key_key.forward".to_string(), "scancode.42".to_string())));
        // Doublon scancode → collision entre binds.
        let left = bind_index("key.left").unwrap();
        assert!(apply_option("key_key.left", "scancode.42"));
        assert!(has_collision(fwd));
        reset_keys();
        // Valeur invalide : touche précédente conservée (ligne ignorée).
        set_key(fwd, "KeyZ");
        assert!(apply_option("key_key.forward", "scancode.abc"));
        assert_eq!(key_of(fwd), "Z");
        reset_keys();
    }

    /// L'ordre d'écriture couvre tous les binds du moteur, sans doublon.
    #[test]
    fn ordre_vanilla_des_binds() {
        let order = vanilla_order();
        assert_eq!(order.len(), BINDINGS.len());
        let mut seen = order.clone();
        seen.sort_unstable();
        seen.dedup();
        assert_eq!(seen.len(), BINDINGS.len());
        assert_eq!(order[0], bind_index("key.attack").unwrap());
        assert_eq!(order[2], bind_index("key.forward").unwrap());
        assert_eq!(*order.last().unwrap(), bind_index("key.hotbar.9").unwrap());
    }

    /// Modification + relecture par les lignes `options.txt` (état du thread).
    #[test]
    fn lignes_et_relecture() {
        reset_keys();
        let fwd = bind_index("key.forward").unwrap();
        set_key(fwd, "KeyZ");
        assert_eq!(key_of(fwd), "Z");
        let lines = option_lines();
        assert!(lines.contains(&("key_key.forward".to_string(), "key.keyboard.z".to_string())));
        reset_keys();
        assert_eq!(key_of(fwd), "W");
        assert!(apply_option("key_key.forward", "key.keyboard.z"));
        assert_eq!(key_of(fwd), "Z");
        assert!(apply_option("key_key.attack", "key.mouse.right"));
        assert_eq!(
            bound_key(bind_index("key.attack").unwrap()),
            BoundKey::Mouse(1)
        );
        assert!(!apply_option("key_key.smoothCamera", "key.keyboard.w")); // bind hors moteur
        assert!(!apply_option("optionInconnue", "1"));
        reset_keys();
        assert!(!any_non_default());
    }

    /// `is_default` compare les touches physiques, pas les libellés : un rebind
    /// vers « KeyW » reste le défaut de `key.forward`.
    #[test]
    fn defaut_compare_les_codes() {
        reset_keys();
        let fwd = bind_index("key.forward").unwrap();
        set_key(fwd, "KeyW");
        assert!(is_default(fwd));
        set_key(fwd, "key.keyboard.z");
        assert!(!is_default(fwd));
        reset_keys();
    }
}
