// world/block_entity/sign.rs - Panneaux droits, muraux et suspendus
// (`SignBlockEntity` / `HangingSignBlockEntity`, Minecraft 1.20.1).
//
// Portage de `SignBlockEntity` + `HangingSignBlockEntity`
// (mcp_reborn/.../block/entity/{SignBlockEntity,HangingSignBlockEntity}.java)
// + `SignBlock.use` / `openTextEdit` :
//   · `SignState` : les **4 lignes** du texte avant (`frontText`) et arrière
//     (`backText`), `is_waxed`, couleur (`DyeColor`) et `has_glowing_text`
//     par face — partagé entre panneaux droits/muraux (`minecraft:sign`) et
//     suspendus (`minecraft:hanging_sign`, champ `hanging`) ;
//   · bornes Vanilla : `MAX_TEXT_LINE_WIDTH = 90` **pixels** pour un panneau
//     droit (`SignBlockEntity`), `60` pour un suspendu
//     (`HangingSignBlockEntity.getMaxTextLineWidth`) ; hauteur de ligne 10/9.
//     Le moteur n'a pas de métriques de police dans la couche de données →
//     l'écran de saisie simple (`ui::container`) borne à [`MAX_LINE_CHARS`] =
//     15 caractères, l'équivalent usuel de 90 px dans la police par défaut
//     (glyphe + espacement = 6 px). La valeur suspendue (60 px) reste
//     [`HANGING_MAX_TEXT_LINE_WIDTH`] pour le rendu.
//   · interactions `SignBlock.use` portées : cirage au miel
//     (`HoneycombItem`, `is_waxed = true`), teinture (`DyeItem`, couleur de la
//     face regardée), encre lumineuse / encre noire
//     (`has_glowing_text`), verrouillage de l'édition si ciré, sons
//     `block.sign.waxed_interact_fail`, `item.honeycomb.wax_on`,
//     `item.dye.use`, `item.glow_ink_sac.use`, `item.ink_sac.use`.
//
// ── Rendu du texte ───────────────────────────────────────────────────────────
// Vanilla : `SignRenderer` / `HangingSignRenderer` dessinent les 4 lignes
// centrées sur la planche, couleur/glow par face (`front_text`/`back_text`).
// Le moteur expose les données via le registre (`front_lines_at`,
// `state_at`, `BlockEntity::Sign`) et `app/frame.rs` les transmet à
// `render/block_entity.rs` (quads teintés ; pas de police rastérisée).
//
// ── Édition (clic droit) ─────────────────────────────────────────────────────
// `SignBlock.use` → `openTextEdit` : le moteur ouvre un `Container` marqueur
// (`App::open_sign_editor`, `Container::new_sign`) routé par l'état d'écran
// générique `GameState::Furnace` ; la saisie réutilise `on_container_text` /
// `on_container_backspace` (l'`EditBox` du chat/écran existant, 15 caractères
// par ligne). Échap/Done ferme et **sauvegarde dans le registre** (le champ
// `hanging` est conservé). Les panneaux cirés (`is_waxed`) ne s'éditent pas
// (`mayBuild` requis : survie/créatif ; aventure/spectateur refusés).
//
// ── Écarts documentés ────────────────────────────────────────────────────────
//   · `filtered_messages` n'est pas modélisé comme liste séparée : un NBT
//     importé non édité le conserve tel quel ; une édition le retire (comme
//     Vanilla quand le texte brut change sans filtrage actif) ;
//   · `ClickEvent` : seul le `clickEvent` de style **racine** de chaque ligne
//     (`SignText.getMessages` → `Component.getStyle()`) est lu/écrit/persisté ;
//     les styles de composants (`color`/`bold`/`extra`…) restent hors du
//     modèle texte simple : un panneau non édité conserve son NBT brut, mais
//     réécrire une ligne émet `{"text":…}` avec le seul `clickEvent` (ces
//     styles sont alors perdus, écart documenté). À l'usage (`SignBlock.use`), seules les
//     actions `RUN_COMMAND` sont exécutées (`SignBlockEntity.
//     executeClickCommandsIfPresent`), avant le test `isWaxed`, puis la
//     commande est exécutée via `crate::command` (le dispatcher n'offre pas de
//     pile source positionnée au centre du panneau : la position/rotation
//     source restent celles du joueur, écart documenté) ; `suggest_command`,
//     `open_url`, `change_page` et `copy_to_clipboard` sont parsés et
//     conservés mais pas exécutés côté serveur (comportement Vanilla du clic
//     sur panneau) ;
//   · les deux faces sont éditables : `SignBlockEntity.isFacingFrontText`
//     choisit `front_text` ou `back_text`, l'écran de saisie (`Container::
//     sign_front`) écrit la face choisie et conserve l'autre ;
//   · le texte 3D est rendu par quads colorés (pas de rastérisation de
//     police) ;
//   · `WallHangingSignBlock.canSurvive` est le `Block.canSurvive` par défaut
//     (`true`) en 1.20.1 ; la contrainte d'accroche (`canPlace`) est vérifiée
//     à la pose par `HangingSignItem` et exposée par [`wall_can_place`] ;
//   · `updateShape` n'est rejoué que sur la casse joueur (cascade support
//     ci-dessous) ; un remplacement par commande/explosion ne planifie pas de
//     tick de support dédié.

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

use super::{BlockEntity, Pos};
use crate::command::components::{ClickAction, ClickEvent};
use mc_anvil::nbt::Tag;

/// Lignes d'un panneau (`SignText` : 4 messages).
pub const SIGN_LINES: usize = 4;
/// Largeur maximale d'une ligne en **pixels** (`SignBlockEntity.
/// MAX_TEXT_LINE_WIDTH` = 90, `AbstractSignEditScreen`).
pub const MAX_TEXT_LINE_WIDTH: i32 = 90;
/// Largeur maximale d'une ligne d'un panneau suspendu en pixels
/// (`HangingSignBlockEntity.getMaxTextLineWidth` = 60).
pub const HANGING_MAX_TEXT_LINE_WIDTH: i32 = 60;
/// Hauteur de ligne d'un panneau suspendu (`HangingSignBlockEntity` = 9).
pub const HANGING_TEXT_LINE_HEIGHT: i32 = 9;
/// Plafond moteur d'une ligne en caractères (écran de saisie simple) :
/// ≈ 90 px / 6 px par glyphe de la police par défaut.
pub const MAX_LINE_CHARS: usize = 15;
/// Nombre d'`i64` par ligne persistée (2 `char` u32 par `i64`).
const LINE_CHUNKS: usize = MAX_LINE_CHARS.div_ceil(2);

/// Couleurs de texte d'un panneau, dans l'ordre des `DyeColor` Vanilla
/// (`DyeColor.getId()` 0..15). `color` NBT porte le nom (`black`, `red`…).
pub const SIGN_COLORS: [&str; 16] = [
    "white",
    "orange",
    "magenta",
    "light_blue",
    "yellow",
    "lime",
    "pink",
    "gray",
    "light_gray",
    "cyan",
    "purple",
    "blue",
    "brown",
    "green",
    "red",
    "black",
];

/// Couleur Vanilla par défaut (`SignText.DEFAULT_COLOR` = `black`).
pub const SIGN_DEFAULT_COLOR: &str = "black";

/// Indice persistant (`block_entities.json`, `data` ne porte que des `i64`)
/// d'un nom de couleur ; les noms inconnus retombent sur `black`.
pub fn color_index(name: &str) -> i64 {
    SIGN_COLORS
        .iter()
        .position(|c| *c == name)
        .unwrap_or(SIGN_COLORS.len() - 1) as i64
}

/// Nom de couleur d'un indice persisté (hors bornes → `black`).
pub fn color_name(index: i64) -> &'static str {
    usize::try_from(index)
        .ok()
        .and_then(|i| SIGN_COLORS.get(i).copied())
        .unwrap_or(SIGN_DEFAULT_COLOR)
}

/// RGBA (linéaire 0..1, alpha 1) d'une couleur de panneau — hook de rendu.
/// `black` reste le noir pur déjà exposé par le moteur.
pub fn color_rgba(name: &str) -> [f32; 4] {
    let rgb = match name {
        "white" => 0xFF_FF_FF,
        "orange" => 0xF9_80_1D,
        "magenta" => 0xC7_4E_BD,
        "light_blue" => 0x3A_B3_DA,
        "yellow" => 0xFE_D8_3D,
        "lime" => 0x80_C7_1F,
        "pink" => 0xF3_8B_AA,
        "gray" => 0x47_4F_52,
        "light_gray" => 0x9D_9D_97,
        "cyan" => 0x16_9C_9C,
        "purple" => 0x89_32_B8,
        "blue" => 0x3C_44_AA,
        "brown" => 0x83_54_32,
        "green" => 0x5E_7C_16,
        "red" => 0xB0_2E_26,
        _ => return [0.0, 0.0, 0.0, 1.0],
    };
    [
        ((rgb >> 16) & 0xFF) as f32 / 255.0,
        ((rgb >> 8) & 0xFF) as f32 / 255.0,
        (rgb & 0xFF) as f32 / 255.0,
        1.0,
    ]
}

/// État d'un panneau (`SignBlockEntity` : `frontText`, `backText`, `isWaxed`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SignState {
    /// Texte **avant** (`frontText`, face du joueur à l'édition).
    pub front: [String; SIGN_LINES],
    /// Texte **arrière** (`backText`, conservé à la persistance ; l'écran de
    /// saisie simple n'édite que l'avant — documenté).
    pub back: [String; SIGN_LINES],
    /// `is_waxed` (miel) : édition et retrait de texte refusés, teinture/
    /// encre refusées (`HoneycombItem.tryApplyToSign`).
    pub waxed: bool,
    /// `true` pour un panneau suspendu (`HangingSignBlockEntity`, BE NBT
    /// `minecraft:hanging_sign`) ; `false` pour un panneau droit/mural.
    pub hanging: bool,
    /// `front_text.color` (nom de `DyeColor`, défaut `black`).
    pub front_color: String,
    /// `front_text.has_glowing_text`.
    pub front_glowing: bool,
    /// `back_text.color` (défaut `black`).
    pub back_color: String,
    /// `back_text.has_glowing_text`.
    pub back_glowing: bool,
    /// `clickEvent` (`RUN_COMMAND`, `SUGGEST_COMMAND`, `OPEN_URL`, …) de style
    /// racine de chaque ligne de `front_text`.
    pub front_clicks: [Option<ClickEvent>; SIGN_LINES],
    /// `clickEvent` de style racine de chaque ligne de `back_text`.
    pub back_clicks: [Option<ClickEvent>; SIGN_LINES],
}

impl Default for SignState {
    fn default() -> Self {
        Self {
            front: Default::default(),
            back: Default::default(),
            waxed: false,
            hanging: false,
            front_color: SIGN_DEFAULT_COLOR.to_string(),
            front_glowing: false,
            back_color: SIGN_DEFAULT_COLOR.to_string(),
            back_glowing: false,
            front_clicks: std::array::from_fn(|_| None),
            back_clicks: std::array::from_fn(|_| None),
        }
    }
}

impl SignState {
    /// Vrai si les 8 lignes (avant + arrière) sont vides.
    pub fn is_empty(&self) -> bool {
        self.front
            .iter()
            .chain(self.back.iter())
            .all(|l| l.is_empty())
    }

    /// Vrai si le panneau peut être édité (`!is_waxed`).
    pub fn is_editable(&self) -> bool {
        !self.waxed
    }

    /// `SignText.hasMessage` : au moins une ligne non vide sur la face.
    pub fn has_message(&self, front: bool) -> bool {
        let lines = if front { &self.front } else { &self.back };
        lines.iter().any(|l| !l.is_empty())
    }

    /// `SignText.setColor` : change la couleur d'une face ; `false` si la
    /// couleur est invalide ou inchangée (Vanilla renvoie le même objet).
    pub fn set_color(&mut self, front: bool, color: &str) -> bool {
        if !SIGN_COLORS.contains(&color) {
            return false;
        }
        let slot = if front {
            &mut self.front_color
        } else {
            &mut self.back_color
        };
        if slot == color {
            return false;
        }
        *slot = color.to_string();
        true
    }

    /// `SignText.setHasGlowingText` ; `false` si déjà dans cet état.
    pub fn set_glowing(&mut self, front: bool, glowing: bool) -> bool {
        let slot = if front {
            &mut self.front_glowing
        } else {
            &mut self.back_glowing
        };
        if *slot == glowing {
            return false;
        }
        *slot = glowing;
        true
    }

    /// `SignBlockEntity.setWaxed` ; `false` si déjà ciré/non ciré.
    pub fn set_waxed(&mut self, waxed: bool) -> bool {
        if self.waxed == waxed {
            return false;
        }
        self.waxed = waxed;
        true
    }

    /// Nettoie une ligne : caractères de contrôle retirés, plafond
    /// [`MAX_LINE_CHARS`] (`AbstractSignEditScreen` : `setMaxLength`).
    pub fn sanitize_line(text: &str) -> String {
        text.chars()
            .filter(|c| !c.is_control())
            .take(MAX_LINE_CHARS)
            .collect()
    }

    /// Écrit une ligne (`setMessage`), bornée et nettoyée.
    pub fn set_line(&mut self, front: bool, line: usize, text: &str) {
        if line >= SIGN_LINES {
            return;
        }
        let cleaned = Self::sanitize_line(text);
        if front {
            self.front[line] = cleaned;
        } else {
            self.back[line] = cleaned;
        }
    }

    /// Ajoute un caractère à la fin d'une ligne ; `false` si refusé (contrôle
    /// ou plafond atteint).
    pub fn push_char(&mut self, front: bool, line: usize, ch: char) -> bool {
        if line >= SIGN_LINES || ch.is_control() {
            return false;
        }
        let target = if front {
            &mut self.front[line]
        } else {
            &mut self.back[line]
        };
        if target.chars().count() >= MAX_LINE_CHARS {
            return false;
        }
        target.push(ch);
        true
    }

    /// Retire le dernier caractère d'une ligne (Backspace) ; `false` si vide.
    pub fn pop_char(&mut self, front: bool, line: usize) -> bool {
        if line >= SIGN_LINES {
            return false;
        }
        let target = if front {
            &mut self.front[line]
        } else {
            &mut self.back[line]
        };
        if target.pop().is_some() {
            true
        } else {
            false
        }
    }

    /// `clickEvent` racine des 4 lignes d'une face.
    pub fn click_events(&self, front: bool) -> &[Option<ClickEvent>; SIGN_LINES] {
        if front {
            &self.front_clicks
        } else {
            &self.back_clicks
        }
    }

    /// Définit (ou retire) le `clickEvent` racine d'une ligne.
    pub fn set_click_event(
        &mut self,
        front: bool,
        line: usize,
        click: Option<ClickEvent>,
    ) {
        if line >= SIGN_LINES {
            return;
        }
        if front {
            self.front_clicks[line] = click;
        } else {
            self.back_clicks[line] = click;
        }
    }

    /// `SignBlockEntity.executeClickCommandsIfPresent` : commandes
    /// `RUN_COMMAND` des 4 lignes de la face, dans l'ordre (`getMessages`).
    /// Les autres actions (`suggest_command`, `open_url`…) ne sont pas
    /// exécutées côté serveur par Vanilla.
    pub fn click_commands(&self, front: bool) -> Vec<String> {
        self.click_events(front)
            .iter()
            .filter_map(|click| match click {
                Some(c) if c.action == ClickAction::RunCommand => Some(c.value.clone()),
                _ => None,
            })
            .collect()
    }

    /// `SignText.hasAnyClickCommands` (style racine, actions `RUN_COMMAND`).
    pub fn has_any_click_command(&self, front: bool) -> bool {
        self.click_events(front)
            .iter()
            .any(|click| matches!(click, Some(c) if c.action == ClickAction::RunCommand))
    }
}

// ─────────────────── Commandes au clic (exécutées par l'app) ─────────────────
//
// `SignBlock.use` exécute les commandes côté serveur **pendant** que l'app
// tient le verrou du monde ; le dispatcher (`crate::command`) reprend le
// verrou : les commandes sont donc mises en file ici puis exécutées par l'app
// dès le verrou relâché (`App::run_pending_sign_commands`).

fn pending_commands() -> &'static Mutex<Vec<(String, [f64; 3])>> {
    static QUEUE: OnceLock<Mutex<Vec<(String, [f64; 3])>>> = OnceLock::new();
    QUEUE.get_or_init(|| Mutex::new(Vec::new()))
}

/// Met une commande de panneau en file (ordre des lignes conservé) avec la
/// position de la source Vanilla (`Vec3.atCenterOf(pos)`).
pub fn queue_click_command(command: impl Into<String>, source_pos: [f64; 3]) {
    if let Ok(mut q) = pending_commands().lock() {
        q.push((command.into(), source_pos));
    }
}

/// Draine les commandes de panneaux en attente : `(commande, position source)`.
pub fn take_pending_click_commands() -> Vec<(String, [f64; 3])> {
    pending_commands()
        .lock()
        .map(|mut q| std::mem::take(&mut *q))
        .unwrap_or_default()
}

// ─────────────────────────── Persistance (i64) ───────────────────────────────
//
// `SavedBlockEntity.data` ne porte que des `i64` (`saves.rs`) : chaque ligne est
// encodée en blocs de 8 octets — 2 `char` (u32) par `i64`, clés
// `front_<ligne>_<k>` / `back_<ligne>_<k>`. Un `char` nul (jamais saisissable,
// `sanitize_line` filtre les contrôles) termine la ligne.

/// Écrit le texte dans `data` (`to_saved`), cirage, couleurs et glow compris.
pub fn save_text(state: &SignState, data: &mut std::collections::HashMap<String, i64>) {
    data.insert("waxed".to_string(), state.waxed as i64);
    data.insert("front_color".to_string(), color_index(&state.front_color));
    data.insert("front_glowing".to_string(), state.front_glowing as i64);
    data.insert("back_color".to_string(), color_index(&state.back_color));
    data.insert("back_glowing".to_string(), state.back_glowing as i64);
    for (line, text) in state.front.iter().enumerate() {
        save_line(data, "front", line, text);
    }
    for (line, text) in state.back.iter().enumerate() {
        save_line(data, "back", line, text);
    }
}

fn save_line(
    data: &mut std::collections::HashMap<String, i64>,
    side: &str,
    line: usize,
    text: &str,
) {
    let mut chars = text.chars();
    for k in 0..LINE_CHUNKS {
        let c1 = chars.next().map(|c| c as u32).unwrap_or(0);
        let c2 = chars.next().map(|c| c as u32).unwrap_or(0);
        let packed = (c1 as u64) | ((c2 as u64) << 32);
        data.insert(format!("{side}_{line}_{k}"), packed as i64);
    }
}

/// Relit le texte depuis `data` (`from_saved`), lignes absentes = vides.
pub fn load_text(data: &std::collections::HashMap<String, i64>) -> SignState {
    let mut state = SignState::default();
    for line in 0..SIGN_LINES {
        state.front[line] = load_line(data, "front", line);
        state.back[line] = load_line(data, "back", line);
    }
    state.waxed = data.get("waxed").copied().unwrap_or(0) != 0;
    state.front_color = color_name(
        data.get("front_color")
            .copied()
            .unwrap_or_else(|| color_index(SIGN_DEFAULT_COLOR)),
    )
    .to_string();
    state.front_glowing = data.get("front_glowing").copied().unwrap_or(0) != 0;
    state.back_color = color_name(
        data.get("back_color")
            .copied()
            .unwrap_or_else(|| color_index(SIGN_DEFAULT_COLOR)),
    )
    .to_string();
    state.back_glowing = data.get("back_glowing").copied().unwrap_or(0) != 0;
    state
}

/// Clés `extra` de `SavedBlockEntity` pour les `clickEvent` racine des lignes
/// (le format JSON natif accepte des chaînes, contrairement à `data: i64`).
pub const EXTRA_FRONT_CLICKS: &str = "front_click_events";
pub const EXTRA_BACK_CLICKS: &str = "back_click_events";

fn clicks_to_json(clicks: &[Option<ClickEvent>; SIGN_LINES]) -> serde_json::Value {
    serde_json::Value::Array(
        clicks
            .iter()
            .map(|click| match click {
                Some(c) => serde_json::json!({
                    "action": c.action.name(),
                    "value": c.value,
                }),
                None => serde_json::Value::Null,
            })
            .collect(),
    )
}

fn clicks_from_json(value: &serde_json::Value) -> [Option<ClickEvent>; SIGN_LINES] {
    let mut out: [Option<ClickEvent>; SIGN_LINES] = std::array::from_fn(|_| None);
    if let Some(items) = value.as_array() {
        for (slot, item) in out.iter_mut().zip(items.iter()).take(SIGN_LINES) {
            let Some(obj) = item.as_object() else {
                continue;
            };
            let action = obj
                .get("action")
                .and_then(|v| v.as_str())
                .and_then(ClickAction::parse);
            let val = obj.get("value").and_then(|v| v.as_str());
            if let (Some(action), Some(value)) = (action, val) {
                *slot = Some(ClickEvent {
                    action,
                    value: value.to_string(),
                });
            }
        }
    }
    out
}

/// Écrit les `clickEvent` des deux faces dans `SavedBlockEntity.extra`.
pub fn save_clicks(state: &SignState, extra: &mut HashMap<String, serde_json::Value>) {
    if state.front_clicks.iter().any(Option::is_some) {
        extra.insert(EXTRA_FRONT_CLICKS.to_string(), clicks_to_json(&state.front_clicks));
    }
    if state.back_clicks.iter().any(Option::is_some) {
        extra.insert(EXTRA_BACK_CLICKS.to_string(), clicks_to_json(&state.back_clicks));
    }
}

/// Relit les `clickEvent` persistés dans `SavedBlockEntity.extra`.
pub fn load_clicks(state: &mut SignState, extra: &HashMap<String, serde_json::Value>) {
    if let Some(value) = extra.get(EXTRA_FRONT_CLICKS) {
        state.front_clicks = clicks_from_json(value);
    }
    if let Some(value) = extra.get(EXTRA_BACK_CLICKS) {
        state.back_clicks = clicks_from_json(value);
    }
}

fn load_line(data: &std::collections::HashMap<String, i64>, side: &str, line: usize) -> String {
    let mut out = String::new();
    for k in 0..LINE_CHUNKS {
        let packed = data
            .get(&format!("{side}_{line}_{k}"))
            .copied()
            .unwrap_or(0) as u64;
        for c in [packed as u32, (packed >> 32) as u32] {
            if c == 0 {
                return out;
            }
            match char::from_u32(c) {
                Some(ch) if !ch.is_control() => out.push(ch),
                _ => return out,
            }
        }
    }
    // Troncature **par caractères** (une donnée forgée peut dépasser 15) :
    // `String::truncate` découperait un caractère multi-octets (panic).
    out.chars().take(MAX_LINE_CHARS).collect()
}

// ───────────────────────────── Bloc / registre ───────────────────────────────

/// Vrai si l'id de bloc est un **panneau droit ou mural** (`*_sign`, hors
/// suspendus). Les suspendus `*_hanging_sign` / `*_wall_hanging_sign` sont
/// couverts par [`is_hanging_sign_block`].
pub fn is_sign_block(id: u16) -> bool {
    let name = crate::minecraft_data::block_name(id);
    name.ends_with("_sign") && !name.contains("hanging")
}

/// Vrai si l'id de bloc est un **panneau suspendu**, de plafond
/// (`*_hanging_sign`) ou mural (`*_wall_hanging_sign`) — `HangingSignBlockEntity`.
pub fn is_hanging_sign_block(id: u16) -> bool {
    crate::minecraft_data::block_name(id).ends_with("_hanging_sign")
}

/// Vrai si l'id de bloc est un panneau suspendu **mural** (`*_wall_hanging_sign`).
pub fn is_wall_hanging_sign_block(id: u16) -> bool {
    crate::minecraft_data::block_name(id).ends_with("_wall_hanging_sign")
}

/// Panneau suspendu de plafond correspondant (`oak_wall_hanging_sign` →
/// `oak_hanging_sign`), ou lui-même s'il l'est déjà.
pub fn ceiling_hanging_sign_for(id: u16) -> Option<u16> {
    let name = crate::minecraft_data::block_name(id);
    let base = name.strip_suffix("_wall_hanging_sign")?;
    crate::minecraft_data::id_by_name(&format!("{base}_hanging_sign"))
}

/// Panneau suspendu mural correspondant (`oak_hanging_sign` →
/// `oak_wall_hanging_sign`), ou lui-même s'il l'est déjà.
pub fn wall_hanging_sign_for(id: u16) -> Option<u16> {
    let name = crate::minecraft_data::block_name(id);
    if name.ends_with("_wall_hanging_sign") {
        return Some(id);
    }
    let base = name.strip_suffix("_hanging_sign")?;
    crate::minecraft_data::id_by_name(&format!("{base}_wall_hanging_sign"))
}

/// Panneau mural correspondant à un panneau droit (`oak_sign` →
/// `oak_wall_sign`), ou lui-même s'il l'est déjà.
pub fn wall_sign_for(id: u16) -> Option<u16> {
    let name = crate::minecraft_data::block_name(id);
    if name.ends_with("_wall_sign") {
        return Some(id);
    }
    let base = name.strip_suffix("_sign")?;
    crate::minecraft_data::id_by_name(&format!("{base}_wall_sign"))
}

/// `getBlockSupportShape` d'un état pour les tests d'accroche : les panneaux
/// suspendus surchargent leur forme (`CeilingHangingSignBlock.getShape` /
/// `WallHangingSignBlock.getShape`), les autres blocs utilisent leur forme de
/// collision.
fn support_shape_boxes(state: u16) -> &'static [[f32; 6]] {
    use crate::world::chunk::Face;
    let id = crate::world::block::block_of_state(state);
    let name = crate::minecraft_data::block_name(id);
    const HALF_S: f32 = 1.0 / 16.0;
    if name.ends_with("_wall_hanging_sign") {
        // `PLANK_*` + planche (WallHangingSignBlock.SHAPE_*).
        const NS: [[f32; 6]; 2] = [
            [0.0, 14.0 * HALF_S, 6.0 * HALF_S, 1.0, 1.0, 10.0 * HALF_S],
            [
                HALF_S,
                0.0,
                7.0 * HALF_S,
                15.0 * HALF_S,
                10.0 * HALF_S,
                9.0 * HALF_S,
            ],
        ];
        const EW: [[f32; 6]; 2] = [
            [6.0 * HALF_S, 14.0 * HALF_S, 0.0, 10.0 * HALF_S, 1.0, 1.0],
            [
                7.0 * HALF_S,
                0.0,
                HALF_S,
                9.0 * HALF_S,
                10.0 * HALF_S,
                15.0 * HALF_S,
            ],
        ];
        let facing = crate::world::block::property(state, "facing").unwrap_or("north");
        return if matches!(facing, "east" | "west") {
            &EW
        } else {
            &NS
        };
    }
    if name.ends_with("_hanging_sign") {
        // `CeilingHangingSignBlock.AABBS` (rotations 0/4/8/12) et `SHAPE`.
        const NS: [[f32; 6]; 1] = [[
            HALF_S,
            0.0,
            7.0 * HALF_S,
            15.0 * HALF_S,
            10.0 * HALF_S,
            9.0 * HALF_S,
        ]];
        const EW: [[f32; 6]; 1] = [[
            7.0 * HALF_S,
            0.0,
            HALF_S,
            9.0 * HALF_S,
            10.0 * HALF_S,
            15.0 * HALF_S,
        ]];
        const DEFAULT: [[f32; 6]; 1] = [[
            3.0 * HALF_S,
            0.0,
            3.0 * HALF_S,
            13.0 * HALF_S,
            1.0,
            13.0 * HALF_S,
        ]];
        let rotation = crate::world::block::property(state, "rotation")
            .and_then(|r| r.parse::<u32>().ok())
            .unwrap_or(0);
        return match rotation & 15 {
            0 | 8 => &NS,
            4 | 12 => &EW,
            _ => &DEFAULT,
        };
    }
    let _ = Face::Down;
    crate::physics::collision::block_collision_boxes_for_state(state)
}

/// `BlockState.isFaceSturdy(..., SupportType.CENTER)` : la face `dir` de la
/// forme de support couvre le carré central 2×2 (`CENTER_SUPPORT_SHAPE`).
pub fn face_sturdy_center(state: u16, dir: crate::world::chunk::Face) -> bool {
    let boxes = support_shape_boxes(state);
    // `SupportType.CENTER_SUPPORT_SHAPE` = Block.box(7, 0, 7, 9, 10, 9).
    crate::world::block_model::face_slice_contains(
        boxes,
        dir,
        [
            7.0 / 16.0,
            0.0,
            7.0 / 16.0,
            9.0 / 16.0,
            10.0 / 16.0,
            9.0 / 16.0,
        ],
    )
}

/// `Block.isFaceFull(getBlockSupportShape(...).getFaceShape(dir))`.
fn face_sturdy_full(state: u16, dir: crate::world::chunk::Face) -> bool {
    crate::world::block_model::is_face_full(support_shape_boxes(state), dir)
}

fn facing_axis(facing: &str) -> u8 {
    match facing {
        "east" | "west" => 0,
        "up" | "down" => 1,
        _ => 2,
    }
}

fn clockwise_of(facing: &str) -> &'static str {
    match facing {
        "north" => "east",
        "east" => "south",
        "south" => "west",
        _ => "north",
    }
}

fn counter_clockwise_of(facing: &str) -> &'static str {
    match facing {
        "north" => "west",
        "west" => "south",
        "south" => "east",
        _ => "north",
    }
}

fn face_of_name(name: &str) -> crate::world::chunk::Face {
    use crate::world::chunk::Face;
    match name {
        "north" => Face::North,
        "south" => Face::South,
        "west" => Face::West,
        "east" => Face::East,
        "up" => Face::Up,
        _ => Face::Down,
    }
}

fn neighbor_pos(pos: Pos, facing: &str) -> Pos {
    let (dx, dz) = match facing {
        "north" => (0, -1),
        "south" => (0, 1),
        "west" => (-1, 0),
        "east" => (1, 0),
        _ => (0, 0),
    };
    (pos.0 + dx, pos.1, pos.2 + dz)
}

/// `WallHangingSignBlock.canAttachTo` : support mural d'un panneau suspendu
/// mural dans la direction `toward` (direction de la face du voisin tournée
/// vers le panneau).
fn can_attach_to(
    world: &crate::world::world::World,
    state_facing: &str,
    neighbor: Pos,
    toward: &str,
) -> bool {
    let neighbor_state = world.get_state_world(neighbor.0, neighbor.1, neighbor.2);
    let neighbor_id = crate::world::block::block_of_state(neighbor_state);
    if is_wall_hanging_sign_block(neighbor_id) {
        let facing = crate::world::block::property(neighbor_state, "facing").unwrap_or("north");
        return facing_axis(facing) == facing_axis(state_facing);
    }
    face_sturdy_full(neighbor_state, face_of_name(toward))
}

/// `WallHangingSignBlock.canPlace` : au moins un voisin latéral (axe
/// perpendiculaire au `facing`) est un panneau suspendu mural de même axe ou
/// une face pleine (`SupportType.FULL`).
pub fn wall_can_place(
    world: &crate::world::world::World,
    state: u16,
    pos: Pos,
) -> bool {
    let facing = crate::world::block::property(state, "facing").unwrap_or("north");
    let cw = clockwise_of(facing);
    let ccw = counter_clockwise_of(facing);
    can_attach_to(world, facing, neighbor_pos(pos, cw), ccw)
        || can_attach_to(world, facing, neighbor_pos(pos, ccw), cw)
}

/// `BlockState.canSurvive` des panneaux (1.20.1) :
///   · droit : bloc solide en dessous (`StandingSignBlock`) ;
///   · mural : bloc solide derrière (`WallSignBlock`) ;
///   · suspendu plafond : bloc au-dessus avec face dessous `CENTER`
///     (`CeilingHangingSignBlock.canSurvive`) ;
///   · suspendu mural : `Block.canSurvive` par défaut (`true`) en 1.20.1 —
///     l'accroche de pose est [`wall_can_place`].
pub fn can_survive(world: &crate::world::world::World, state: u16, pos: Pos) -> bool {
    use crate::world::block::{block_of_state, property};
    use crate::world::chunk::{Face, Chunk};
    let (x, y, z) = pos;
    let id = block_of_state(state);
    let name = crate::minecraft_data::block_name(id);
    if is_hanging_sign_block(id) {
        if is_wall_hanging_sign_block(id) {
            return true;
        }
        let above = world.get_state_world(x, y + 1, z);
        return face_sturdy_center(above, Face::Down);
    }
    if name.ends_with("_wall_sign") {
        let facing = property(state, "facing").unwrap_or("north");
        let opposite = match facing {
            "north" => "south",
            "south" => "north",
            "east" => "west",
            _ => "east",
        };
        let behind = neighbor_pos(pos, opposite);
        let behind_state = world.get_state_world(behind.0, behind.1, behind.2);
        return Chunk::is_solid(block_of_state(behind_state));
    }
    if is_sign_block(id) {
        let below = world.get_state_world(x, y - 1, z);
        return Chunk::is_solid(block_of_state(below));
    }
    true
}

/// Positions des panneaux qui perdent leur support quand le bloc à `changed`
/// est retiré/remplacé (`updateShape` : `Direction.UP` pour un suspendu
/// plafond, `DOWN` pour un droit, `facing.opposite` pour un mural). Renvoie
/// les positions à casser, sans modifier le monde.
pub fn signs_supported_by(changed: Pos) -> Vec<Pos> {
    let (x, y, z) = changed;
    vec![
        (x, y - 1, z), // panneau suspendu accroché au bloc retiré (au-dessus)
        (x, y + 1, z), // panneau droit posé sur le bloc retiré
        (x - 1, y, z),
        (x + 1, y, z),
        (x, y, z - 1),
        (x, y, z + 1),
    ]
}

/// Lignes **avant** d'un panneau sauvegardé au registre (`None` si aucun
/// panneau à cette position). Lecture seule : hook de rendu (`SignRenderer`),
/// ne jamais `take` l'état pour dessiner.
pub fn front_lines_at(pos: Pos) -> Option<[String; SIGN_LINES]> {
    match super::get(pos) {
        Some(BlockEntity::Sign(s)) => Some(s.front.clone()),
        _ => None,
    }
}

/// État du panneau au registre (`None` si absent ou autre type).
pub fn state_at(pos: Pos) -> Option<SignState> {
    match super::get(pos) {
        Some(BlockEntity::Sign(s)) => Some(s),
        _ => None,
    }
}

// ─────────────────────────── Sérialisation Anvil ────────────────────────────

/// Sérialise un panneau au format `SignBlockEntity` / `HangingSignBlockEntity`
/// 1.20.1 (mêmes clés `front_text`, `back_text`, `is_waxed` ; `id` vaut
/// `minecraft:hanging_sign` pour un suspendu).
///
/// `original` (NBT brut du chunk, même `id`) est réutilisé quand il
/// correspond : `color`, `has_glowing_text`, `filtered_messages` et tout champ
/// inconnu sont conservés. Les `messages` ne sont réécrits que si le texte
/// moteur diffère du texte brut (comparaison du composant `text`), ce qui
/// laisse intact un panneau importé non édité. Aucun champ n'est inventé
/// hormis les valeurs par défaut Vanilla (`color` = `black`,
/// `has_glowing_text` = `0b`) pour un panneau créé par le moteur.
pub fn to_anvil(
    original: Option<&Tag>,
    state: &SignState,
    x: i32,
    y: i32,
    z: i32,
) -> mc_anvil::nbt::Tag {
    use mc_anvil::nbt::Tag;

    let id = if state.hanging {
        "minecraft:hanging_sign"
    } else {
        "minecraft:sign"
    };
    let same_id = original.and_then(|tag| tag.get("id")).and_then(Tag::as_str) == Some(id);
    let mut tag = if same_id {
        original
            .cloned()
            .unwrap_or_else(|| Tag::Compound(Vec::new()))
    } else {
        Tag::Compound(Vec::new())
    };
    tag.set("id", Tag::String(id.to_string()));
    tag.set("x", Tag::Int(x));
    tag.set("y", Tag::Int(y));
    tag.set("z", Tag::Int(z));
    tag.set("is_waxed", Tag::Byte(state.waxed as i8));

    tag.set(
        "front_text",
        text_side(
            original,
            "front_text",
            &state.front,
            &state.front_clicks,
            &state.front_color,
            state.front_glowing,
        ),
    );
    tag.set(
        "back_text",
        text_side(
            original,
            "back_text",
            &state.back,
            &state.back_clicks,
            &state.back_color,
            state.back_glowing,
        ),
    );
    tag
}

fn text_side(
    original: Option<&Tag>,
    key: &str,
    lines: &[String; SIGN_LINES],
    clicks: &[Option<ClickEvent>; SIGN_LINES],
    color: &str,
    glowing: bool,
) -> mc_anvil::nbt::Tag {
    use mc_anvil::nbt::Tag;

    let raw = original.and_then(|tag| tag.get(key));
    let mut side = raw
        .and_then(Tag::as_compound)
        .map(|entries| entries.to_vec())
        .unwrap_or_default();

    let raw_messages: Option<Vec<String>> = raw
        .and_then(|tag| tag.get("messages"))
        .and_then(Tag::as_list)
        .map(|list| {
            list.iter()
                .filter_map(|message| message.as_str().map(str::to_string))
                .collect()
        });
    let unchanged = raw_messages.as_ref().is_some_and(|messages| {
        messages.len() == SIGN_LINES
            && messages.iter().zip(lines.iter()).zip(clicks.iter()).all(
                |((raw, line), click)| {
                    message_component(raw).is_some_and(|(text, raw_click)| {
                        text == *line && raw_click == *click
                    })
                },
            )
    });

    let messages: Vec<Tag> = if unchanged {
        raw_messages
            .unwrap_or_default()
            .into_iter()
            .map(Tag::String)
            .collect()
    } else {
        lines
            .iter()
            .zip(clicks.iter())
            .map(|(line, click)| Tag::String(message_json_with_click(line, click.as_ref())))
            .collect()
    };

    let has_color = side.iter().any(|(k, _)| k == "color");
    let has_glow = side.iter().any(|(k, _)| k == "has_glowing_text");
    let mut replaced = |key: &str, value: Tag| {
        if let Some((_, slot)) = side.iter_mut().find(|(k, _)| k == key) {
            *slot = value;
        } else {
            side.push((key.to_string(), value));
        }
    };
    replaced(
        "messages",
        Tag::List {
            elem_type: 8,
            items: messages,
        },
    );
    // Couleur/glow : l'état moteur prime dès qu'il n'est plus la valeur par
    // défaut ; sinon un panneau importé non édité garde son NBT brut.
    if color != SIGN_DEFAULT_COLOR || !has_color {
        replaced("color", Tag::String(color.to_string()));
    }
    if glowing || !has_glow {
        replaced("has_glowing_text", Tag::Byte(glowing as i8));
    }
    if !unchanged {
        // Une liste filtrée obsolète ne correspondrait plus aux `messages`.
        side.retain(|(k, _)| k != "filtered_messages");
    }
    Tag::Compound(side)
}

/// Lit un panneau depuis son NBT Java (`SignBlockEntity`), en conservant les
/// valeurs par défaut Vanilla quand un champ manque. Les champs inconnus ne
/// sont pas perdus à l'export : le compound brut d'origine est réutilisé par
/// [`to_anvil`].
pub fn from_anvil(tag: &Tag) -> SignState {
    let mut state = SignState::default();
    state.waxed = tag.get("is_waxed").and_then(Tag::as_i8).unwrap_or(0) != 0;
    state.hanging = tag.get("id").and_then(Tag::as_str) == Some("minecraft:hanging_sign");
    for (key, lines, clicks, color, glowing) in [
        (
            "front_text",
            &mut state.front,
            &mut state.front_clicks,
            &mut state.front_color,
            &mut state.front_glowing,
        ),
        (
            "back_text",
            &mut state.back,
            &mut state.back_clicks,
            &mut state.back_color,
            &mut state.back_glowing,
        ),
    ] {
        let Some(side) = tag.get(key) else {
            continue;
        };
        if let Some(list) = side.get("messages").and_then(Tag::as_list) {
            for (i, message) in list.iter().take(SIGN_LINES).enumerate() {
                if let Some(raw) = message.as_str() {
                    let (text, click) = message_component(raw).unwrap_or_default();
                    // Pas de plafond moteur ici : un panneau Java peut porter
                    // une ligne plus large que 15 caractères ; la conserver
                    // évite de réécrire ses `messages` à l'export.
                    lines[i] = text.chars().filter(|c| !c.is_control()).collect();
                    clicks[i] = click;
                }
            }
        }
        if let Some(name) = side.get("color").and_then(Tag::as_str) {
            if SIGN_COLORS.contains(&name) {
                *color = name.to_string();
            }
        }
        *glowing = side
            .get("has_glowing_text")
            .and_then(Tag::as_i8)
            .unwrap_or(0)
            != 0;
    }
    state
}

/// Texte + `clickEvent` racine d'un composant JSON Vanilla
/// (`{"text":"...","clickEvent":{"action":"run_command","value":"/..."}}`).
fn message_component(raw: &str) -> Option<(String, Option<ClickEvent>)> {
    let value: serde_json::Value = serde_json::from_str(raw).ok()?;
    if let Some(text) = value.as_str() {
        return Some((text.to_string(), None));
    }
    let text = value
        .get("text")
        .and_then(serde_json::Value::as_str)
        .unwrap_or("")
        .to_string();
    let click = value.get("clickEvent").and_then(|event| {
        let action = event
            .get("action")
            .and_then(serde_json::Value::as_str)
            .and_then(ClickAction::parse)?;
        let val = event.get("value").and_then(serde_json::Value::as_str)?;
        Some(ClickEvent {
            action,
            value: val.to_string(),
        })
    });
    Some((text, click))
}

/// Composant texte minimal `{"text":"..."}` (+ `clickEvent` éventuel).
fn message_json_with_click(line: &str, click: Option<&ClickEvent>) -> String {
    let mut value = serde_json::json!({ "text": line });
    if let Some(click) = click {
        value["clickEvent"] = serde_json::json!({
            "action": click.action.name(),
            "value": click.value,
        });
    }
    value.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn line_is_bounded_to_15_chars_and_control_free() {
        let mut s = SignState::default();
        s.set_line(true, 0, "abcdefghijklmnopqrstuvwxyz"); // 26 chars
        assert_eq!(s.front[0], "abcdefghijklmno", "15 caractères max");
        s.set_line(true, 1, "a\u{7}b\nc");
        assert_eq!(s.front[1], "abc", "contrôles retirés");
        assert!(!s.push_char(true, 0, 'Z'), "plafond atteint : refusé");
        assert_eq!(s.front[0], "abcdefghijklmno");
        assert!(s.pop_char(true, 0));
        assert!(s.push_char(true, 0, 'Z'));
        assert_eq!(s.front[0], "abcdefghijklmnZ");
        assert!(!s.push_char(true, 0, '\n'), "contrôle refusé");
        let mut empty = SignState::default();
        assert!(!empty.pop_char(true, 0), "ligne vide : rien à retirer");
        assert!(
            !empty.pop_char(true, SIGN_LINES),
            "ligne hors bornes : ignorée"
        );
        assert!(empty.is_empty());
    }

    #[test]
    fn persistence_round_trip_preserves_unicode() {
        let mut s = SignState::default();
        s.set_line(true, 0, "éàç û");
        s.set_line(true, 3, "fin");
        s.set_line(false, 1, "dos");
        s.waxed = true;
        let mut data = std::collections::HashMap::new();
        save_text(&s, &mut data);
        let back = load_text(&data);
        assert_eq!(back, s, "texte unicode conservé");

        // Une ligne trop longue relue depuis un `data` forgé est tronquée.
        let mut long = SignState::default();
        long.front[0] = "x".repeat(40);
        let mut data = std::collections::HashMap::new();
        save_text(&long, &mut data);
        let back = load_text(&data);
        assert_eq!(
            back.front[0].chars().count(),
            MAX_LINE_CHARS,
            "tronqué à 15"
        );
    }

    #[test]
    fn sign_block_predicate_matches_standing_and_wall_signs_only() {
        if !crate::minecraft_data::init() {
            return;
        }
        let oak = crate::minecraft_data::id_by_name("oak_sign").unwrap();
        let wall = crate::minecraft_data::id_by_name("oak_wall_sign").unwrap();
        let hanging = crate::minecraft_data::id_by_name("oak_hanging_sign").unwrap();
        assert!(is_sign_block(oak));
        assert!(is_sign_block(wall));
        assert!(!is_sign_block(hanging), "suspendu : autre BlockEntity");
        assert!(!is_sign_block(crate::world::chunk::BLOCK_STONE));
    }

    fn raw_sign(front: &str) -> Tag {
        let messages = Tag::List {
            elem_type: 8,
            items: vec![
                Tag::String(format!(r#"{{"text":"{front}"}}"#)),
                Tag::String(r#"{"text":""}"#.into()),
                Tag::String(r#"{"text":""}"#.into()),
                Tag::String(r#"{"text":""}"#.into()),
            ],
        };
        Tag::Compound(vec![
            ("id".to_string(), Tag::String("minecraft:sign".into())),
            ("x".to_string(), Tag::Int(1)),
            ("y".to_string(), Tag::Int(2)),
            ("z".to_string(), Tag::Int(3)),
            ("is_waxed".to_string(), Tag::Byte(0)),
            (
                "front_text".to_string(),
                Tag::Compound(vec![
                    ("messages".to_string(), messages),
                    ("color".to_string(), Tag::String("red".into())),
                    ("has_glowing_text".to_string(), Tag::Byte(1)),
                    (
                        "filtered_messages".to_string(),
                        Tag::List {
                            elem_type: 8,
                            items: vec![Tag::String(r#"{"text":"filtre"}"#.into())],
                        },
                    ),
                ]),
            ),
            (
                "back_text".to_string(),
                Tag::Compound(vec![
                    (
                        "messages".to_string(),
                        Tag::List {
                            elem_type: 8,
                            items: vec![Tag::String(r#"{"text":""}"#.into()); 4],
                        },
                    ),
                    ("color".to_string(), Tag::String("blue".into())),
                    ("has_glowing_text".to_string(), Tag::Byte(0)),
                ]),
            ),
            ("UnknownField".to_string(), Tag::String("gardé".into())),
        ])
    }

    /// Panneau importé non édité : NBT brut conservé (couleur, glow, filtre,
    /// champ inconnu) et messages inchangés.
    #[test]
    fn sign_serializer_preserves_untouched_raw() {
        let raw = raw_sign("Bonjour");
        let mut state = SignState::default();
        state.front[0] = "Bonjour".to_string();
        let out = to_anvil(Some(&raw), &state, 1, 2, 3);
        assert_eq!(out, raw);
    }

    /// Ligne éditée : seul `messages` change ; couleur/glow/champs inconnus
    /// restent, la liste filtrée obsolète est retirée.
    #[test]
    fn sign_serializer_updates_messages_and_keeps_metadata() {
        let raw = raw_sign("Bonjour");
        let mut state = SignState::default();
        state.front[0] = "Salut".to_string();
        state.back[0] = "Dos".to_string();
        state.waxed = true;
        let out = to_anvil(Some(&raw), &state, 1, 2, 3);
        assert_eq!(out.get("is_waxed").and_then(Tag::as_i8), Some(1));
        assert_eq!(out.get("UnknownField").and_then(Tag::as_str), Some("gardé"));
        let front = out.get("front_text").unwrap();
        assert_eq!(front.get("color").and_then(Tag::as_str), Some("red"));
        assert_eq!(front.get("has_glowing_text").and_then(Tag::as_i8), Some(1));
        assert!(
            front.get("filtered_messages").is_none(),
            "filtre obsolète retiré"
        );
        let messages = front.get("messages").and_then(Tag::as_list).unwrap();
        assert_eq!(
            messages[0].as_str(),
            Some(r#"{"text":"Salut"}"#),
            "JSON texte réécrit"
        );
        let back = out.get("back_text").unwrap();
        assert_eq!(back.get("color").and_then(Tag::as_str), Some("blue"));
        assert_eq!(
            back.get("messages")
                .and_then(Tag::as_list)
                .and_then(|l| l.first())
                .and_then(Tag::as_str),
            Some(r#"{"text":"Dos"}"#)
        );
    }

    /// Panneau créé par le moteur : valeurs Vanilla par défaut, IDs/coords.
    #[test]
    fn sign_serializer_creates_vanilla_defaults() {
        let mut state = SignState::default();
        state.front[0] = "a".to_string();
        let out = to_anvil(None, &state, 4, 70, -6);
        assert_eq!(out.get("id").and_then(Tag::as_str), Some("minecraft:sign"));
        assert_eq!(out.get("x").and_then(Tag::as_i32), Some(4));
        assert_eq!(out.get("y").and_then(Tag::as_i32), Some(70));
        let front = out.get("front_text").unwrap();
        assert_eq!(front.get("color").and_then(Tag::as_str), Some("black"));
        assert_eq!(front.get("has_glowing_text").and_then(Tag::as_i8), Some(0));
    }

    #[test]
    fn hanging_sign_predicates_are_distinct_from_standing_and_wall_signs() {
        if !crate::minecraft_data::init() {
            return;
        }
        for name in [
            "oak_hanging_sign",
            "oak_wall_hanging_sign",
            "bamboo_wall_hanging_sign",
            "crimson_hanging_sign",
        ] {
            let id = crate::minecraft_data::id_by_name(name).unwrap();
            assert!(is_hanging_sign_block(id), "{name} suspendu");
            assert!(!is_sign_block(id), "{name} hors panneaux droits");
        }
        for name in ["oak_sign", "oak_wall_sign", "bamboo_sign"] {
            let id = crate::minecraft_data::id_by_name(name).unwrap();
            assert!(is_sign_block(id), "{name} droit/mural");
            assert!(!is_hanging_sign_block(id), "{name} non suspendu");
        }
        assert!(!is_hanging_sign_block(crate::world::chunk::BLOCK_STONE));
        assert!(is_wall_hanging_sign_block(
            crate::minecraft_data::id_by_name("oak_wall_hanging_sign").unwrap()
        ));
        assert_eq!(
            wall_hanging_sign_for(crate::minecraft_data::id_by_name("oak_hanging_sign").unwrap()),
            crate::minecraft_data::id_by_name("oak_wall_hanging_sign")
        );
        assert_eq!(
            ceiling_hanging_sign_for(
                crate::minecraft_data::id_by_name("oak_wall_hanging_sign").unwrap()
            ),
            crate::minecraft_data::id_by_name("oak_hanging_sign")
        );
    }

    fn raw_hanging_sign(front: &str) -> Tag {
        Tag::Compound(vec![
            ("id".to_string(), Tag::String("minecraft:hanging_sign".into())),
            ("x".to_string(), Tag::Int(1)),
            ("y".to_string(), Tag::Int(2)),
            ("z".to_string(), Tag::Int(3)),
            ("is_waxed".to_string(), Tag::Byte(1)),
            (
                "front_text".to_string(),
                Tag::Compound(vec![
                    (
                        "messages".to_string(),
                        Tag::List {
                            elem_type: 8,
                            items: vec![
                                Tag::String(format!(r#"{{"text":"{front}"}}"#)),
                                Tag::String(r#"{"text":""}"#.into()),
                                Tag::String(r#"{"text":""}"#.into()),
                                Tag::String(r#"{"text":""}"#.into()),
                            ],
                        },
                    ),
                    ("color".to_string(), Tag::String("red".into())),
                    ("has_glowing_text".to_string(), Tag::Byte(1)),
                ]),
            ),
            (
                "back_text".to_string(),
                Tag::Compound(vec![
                    (
                        "messages".to_string(),
                        Tag::List {
                            elem_type: 8,
                            items: vec![Tag::String(r#"{"text":""}"#.into()); 4],
                        },
                    ),
                    ("color".to_string(), Tag::String("blue".into())),
                    ("has_glowing_text".to_string(), Tag::Byte(0)),
                ]),
            ),
            ("UnknownHangingTag".to_string(), Tag::String("gardé".into())),
        ])
    }

    #[test]
    fn click_event_parsed_exporte_et_persiste() {
        let raw = Tag::Compound(vec![
            ("id".to_string(), Tag::String("minecraft:sign".into())),
            ("x".to_string(), Tag::Int(1)),
            ("y".to_string(), Tag::Int(2)),
            ("z".to_string(), Tag::Int(3)),
            ("is_waxed".to_string(), Tag::Byte(0)),
            (
                "front_text".to_string(),
                Tag::Compound(vec![
                    (
                        "messages".to_string(),
                        Tag::List {
                            elem_type: 8,
                            items: vec![
                                Tag::String(
                                    r#"{"text":"/say hi","clickEvent":{"action":"run_command","value":"/say hi"}}"#
                                        .into(),
                                ),
                                Tag::String(
                                    r#"{"text":"suggest","clickEvent":{"action":"suggest_command","value":"/help"}}"#
                                        .into(),
                                ),
                                Tag::String(
                                    r#"{"text":"site","clickEvent":{"action":"open_url","value":"https://example.org"}}"#
                                        .into(),
                                ),
                                Tag::String(r#"{"text":""}"#.into()),
                            ],
                        },
                    ),
                    ("color".to_string(), Tag::String("black".into())),
                    ("has_glowing_text".to_string(), Tag::Byte(0)),
                ]),
            ),
            (
                "back_text".to_string(),
                Tag::Compound(vec![
                    (
                        "messages".to_string(),
                        Tag::List {
                            elem_type: 8,
                            items: vec![
                                Tag::String(
                                    r#"{"text":"dos","clickEvent":{"action":"run_command","value":"/time set night"}}"#
                                        .into(),
                                ),
                                Tag::String(r#"{"text":""}"#.into()),
                                Tag::String(r#"{"text":""}"#.into()),
                                Tag::String(r#"{"text":""}"#.into()),
                            ],
                        },
                    ),
                    ("color".to_string(), Tag::String("black".into())),
                    ("has_glowing_text".to_string(), Tag::Byte(0)),
                ]),
            ),
        ]);
        let mut state = from_anvil(&raw);
        assert_eq!(state.front[0], "/say hi");
        assert_eq!(
            state.front_clicks[0],
            Some(ClickEvent {
                action: ClickAction::RunCommand,
                value: "/say hi".into(),
            })
        );
        assert_eq!(
            state.front_clicks[1].as_ref().map(|c| c.action),
            Some(ClickAction::SuggestCommand)
        );
        assert_eq!(
            state.front_clicks[2].as_ref().map(|c| c.action),
            Some(ClickAction::OpenUrl)
        );
        // Seul `run_command` s'exécute au clic (face avant puis arrière).
        assert_eq!(state.click_commands(true), vec!["/say hi".to_string()]);
        assert_eq!(
            state.click_commands(false),
            vec!["/time set night".to_string()]
        );
        assert!(state.has_any_click_command(true));
        // NBT non édité : compound brut conservé (y compris styles inconnus).
        let out = to_anvil(Some(&raw), &state, 1, 2, 3);
        assert_eq!(out, raw);
        // Édition du texte : le clickEvent de la ligne est réécrit dans le JSON.
        state.set_line(true, 0, "Salut");
        state.set_click_event(true, 0, None);
        let out = to_anvil(Some(&raw), &state, 1, 2, 3);
        let messages = out
            .get("front_text")
            .and_then(|t| t.get("messages"))
            .and_then(Tag::as_list)
            .unwrap();
        assert_eq!(messages[0].as_str(), Some(r#"{"text":"Salut"}"#));
        let line1: serde_json::Value =
            serde_json::from_str(messages[1].as_str().unwrap()).unwrap();
        assert_eq!(line1["text"], "suggest");
        assert_eq!(line1["clickEvent"]["action"], "suggest_command");
        assert_eq!(line1["clickEvent"]["value"], "/help");
        // Persistance native : `extra` conserve les clickEvents des 2 faces.
        let mut extra = HashMap::new();
        save_clicks(&state, &mut extra);
        let mut loaded = SignState::default();
        load_clicks(&mut loaded, &extra);
        assert_eq!(loaded.front_clicks, state.front_clicks);
        assert_eq!(loaded.back_clicks, state.back_clicks);
        assert_eq!(
            loaded.click_commands(false),
            vec!["/time set night".to_string()]
        );
        // Modification d'un clickEvent seul : les `messages` sont réécrits.
        state.set_click_event(
            false,
            0,
            Some(ClickEvent {
                action: ClickAction::RunCommand,
                value: "/say back".into(),
            }),
        );
        let out = to_anvil(Some(&raw), &state, 1, 2, 3);
        let back_msg = out
            .get("back_text")
            .and_then(|t| t.get("messages"))
            .and_then(Tag::as_list)
            .and_then(|l| l.first())
            .and_then(Tag::as_str)
            .unwrap();
        let back_json: serde_json::Value = serde_json::from_str(back_msg).unwrap();
        assert_eq!(back_json["text"], "dos");
        assert_eq!(back_json["clickEvent"]["action"], "run_command");
        assert_eq!(back_json["clickEvent"]["value"], "/say back");
    }

    #[test]
    fn hanging_sign_anvil_round_trip_preserves_untouched_raw_and_edits() {
        let raw = raw_hanging_sign("Suspendu");
        let state = from_anvil(&raw);
        assert!(state.hanging);
        assert_eq!(state.front[0], "Suspendu");
        assert_eq!(state.front_color, "red");
        assert!(state.front_glowing);
        assert_eq!(state.back_color, "blue");
        assert!(state.waxed);
        // Import non édité : compound brut conservé à l'identique.
        let out = to_anvil(Some(&raw), &state, 1, 2, 3);
        assert_eq!(out.get("id").and_then(Tag::as_str), Some("minecraft:hanging_sign"));
        assert_eq!(out, raw, "NBT suspendu non édité conservé tel quel");

        // Édition : messages réécrits, couleur/glow/champs inconnus gardés.
        let mut edited = state.clone();
        edited.set_line(true, 0, "Modifié");
        edited.back_color = "green".into();
        let out = to_anvil(Some(&raw), &edited, 1, 2, 3);
        assert_eq!(
            out.get("UnknownHangingTag").and_then(Tag::as_str),
            Some("gardé")
        );
        let front = out.get("front_text").unwrap();
        assert_eq!(
            front
                .get("messages")
                .and_then(Tag::as_list)
                .and_then(|l| l.first())
                .and_then(Tag::as_str),
            Some(r#"{"text":"Modifié"}"#)
        );
        assert_eq!(front.get("color").and_then(Tag::as_str), Some("red"));
        let back = out.get("back_text").unwrap();
        assert_eq!(back.get("color").and_then(Tag::as_str), Some("green"));

        // Création moteur : id suspendu explicite.
        let created = to_anvil(None, &SignState { hanging: true, ..Default::default() }, 4, 5, 6);
        assert_eq!(
            created.get("id").and_then(Tag::as_str),
            Some("minecraft:hanging_sign")
        );
        assert!(!from_anvil(&created).waxed);
        assert!(from_anvil(&created).hanging);
    }

    #[test]
    fn sign_state_applicator_mutators_match_vanilla_changed_semantics() {
        let mut s = SignState::default();
        assert!(!s.has_message(true));
        assert!(s.set_color(true, "red"), "couleur noire → rouge changée");
        assert!(!s.set_color(true, "red"), "même couleur : false");
        assert!(!s.set_color(true, "not_a_color"));
        assert!(s.set_color(false, "blue"));
        assert!(s.set_glowing(true, true));
        assert!(s.front_glowing);
        assert!(!s.set_glowing(true, true));
        assert!(s.set_glowing(true, false));
        assert!(s.set_glowing(false, true));
        assert!(s.back_glowing);
        assert!(!s.set_waxed(false));
        assert!(s.set_waxed(true));
        assert!(!s.set_waxed(true));
        s.set_line(true, 2, "x");
        assert!(s.has_message(true));
        assert!(!s.has_message(false));
    }

    #[test]
    fn hanging_sign_can_survive_and_wall_can_place() {
        if !crate::minecraft_data::init() {
            return;
        }
        use crate::world::block::{default_state, state_with};
        use crate::world::chunk::{Chunk, BLOCK_AIR, BLOCK_STONE};
        use std::sync::{Arc, Mutex};
        let mut world = crate::world::world::World::with_seed(9);
        world
            .chunks
            .insert((0, 0), Arc::new(Mutex::new(Chunk::new(0, 0))));
        let ceiling = crate::minecraft_data::id_by_name("oak_hanging_sign").unwrap();
        let wall = crate::minecraft_data::id_by_name("oak_wall_hanging_sign").unwrap();
        let stone = default_state(BLOCK_STONE);

        // Suspendu plafond : support au-dessus (face DOWN CENTER).
        let pos = (5, 100, 5);
        world.set_state_world(5, 101, 5, stone);
        let ceiling_state = state_with(
            ceiling,
            &[
                ("attached", "false"),
                ("rotation", "0"),
                ("waterlogged", "false"),
            ],
        )
        .unwrap();
        assert!(can_survive(&world, ceiling_state, pos));
        world.set_state_world(5, 101, 5, BLOCK_AIR);
        assert!(!can_survive(&world, ceiling_state, pos));

        // Chaînage sous un panneau suspendu (forme de support de plafond).
        world.set_state_world(
            5,
            101,
            5,
            state_with(ceiling, &[("attached", "false"), ("rotation", "0")]).unwrap(),
        );
        assert!(can_survive(&world, ceiling_state, pos));

        // Suspendu mural : `canSurvive` 1.20.1 = true ; `canPlace` exige un
        // support latéral (face pleine) ou un mur suspendu de même axe.
        let wall_state = state_with(wall, &[("facing", "east")]).unwrap();
        let wpos = (8, 100, 5);
        assert!(!wall_can_place(&world, wall_state, wpos));
        world.set_state_world(8, 100, 6, stone); // voisin sud (clockwise d'est)
        assert!(wall_can_place(&world, wall_state, wpos));
        world.set_state_world(8, 100, 6, BLOCK_AIR);
        assert!(!wall_can_place(&world, wall_state, wpos));

        // Panneaux droits/muraux : support solide.
        let sign = crate::minecraft_data::id_by_name("oak_sign").unwrap();
        let standing = default_state(sign);
        let spos = (10, 100, 10);
        assert!(!can_survive(&world, standing, spos));
        world.set_state_world(10, 99, 10, stone);
        assert!(can_survive(&world, standing, spos));
        let wall_sign = crate::minecraft_data::id_by_name("oak_wall_sign").unwrap();
        let ws = state_with(wall_sign, &[("facing", "north")]).unwrap();
        assert!(!can_survive(&world, ws, (12, 100, 10)));
        world.set_state_world(12, 100, 11, stone);
        assert!(can_survive(&world, ws, (12, 100, 10)));
    }
}
