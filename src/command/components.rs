// command/components.rs — Composants texte JSON de Vanilla → segments
// `(texte, couleur, styles, événements)` + codes couleurs/styles « legacy » `§`
// (comme `Component` / `Style` / `Component.Serializer` de 1.20.1).
//
// Contenu (`Component.Serializer.deserialize`) :
//   - chaînes, nombres et booléens (littéraux) ; tableaux (le premier élément
//     devient la racine, les suivants ses frères — ils héritent de son style) ;
//   - `{"text": …}` (vide accepté), `{"translate": …}` avec `fallback` et
//     arguments `with` (`%s`, `%N$s`, `%%`) — les arguments composants gardent
//     leur style (`unwrapTextArgument` : un littéral sans style devient une
//     chaîne simple) ;
//   - `{"score": {name, objective}}` (pas de tableau de scores dans le moteur
//     → texte vide, comportement `visit` par défaut de Vanilla) ;
//   - `{"selector": …}` (le motif brut est affiché — `SelectorContents.visit`) ;
//   - `{"keybind": …}` (repli serveur `KeybindResolver` : le nom brut) ;
//   - `{"nbt": …}` (pas d'accès NBT → texte vide, `visit` par défaut) ;
//   - `{"extra": […]}` (héritage du style du parent, imbriqué).
//
// Style (`Style.Serializer`) : `color` (16 couleurs nommées + `#RRGGBB`),
// `bold`/`italic`/`underlined`/`strikethrough`/`obfuscated`, `clickEvent`,
// `hoverEvent`. L'héritage suit `Style.applyTo` : un enfant sans propriété
// reprend celle du parent ; `extra` et les frères héritent via `Component.visit`.
//
// Événements : exposés dans [`TextSegment`] (`click`/`hover`) — l'UI pourra les
// exploiter plus tard (l'API ne les utilisé pas encore) :
//   - [`ClickEvent`] : `open_url`, `run_command`, `suggest_command`,
//     `copy_to_clipboard`, `change_page` (`open_file` est refusé côté serveur) ;
//   - [`HoverEvent`] : `show_text`, `show_item`, `show_entity`.
use serde_json::{Map, Value};

/// Couleur RGB (0..1) ; `None` = couleur par défaut (blanc).
pub type Rgb = [f32; 3];

/// Styles de texte résolus (`Style` de Vanilla, héritage déjà appliqué).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TextStyle {
    pub bold: bool,
    pub italic: bool,
    pub underlined: bool,
    pub strikethrough: bool,
    pub obfuscated: bool,
}

impl TextStyle {
    /// Vrai si aucun style n'est actif (couleur mise à part).
    pub fn is_plain(self) -> bool {
        !(self.bold || self.italic || self.underlined || self.strikethrough || self.obfuscated)
    }

    /// Styles de `self` absents de `other` (booléens à activer).
    fn added_over(self, other: Self) -> Self {
        Self {
            bold: self.bold && !other.bold,
            italic: self.italic && !other.italic,
            underlined: self.underlined && !other.underlined,
            strikethrough: self.strikethrough && !other.strikethrough,
            obfuscated: self.obfuscated && !other.obfuscated,
        }
    }
}

/// Action d'un `clickEvent` (`ClickEvent.Action`, `isAllowedFromServer`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClickAction {
    OpenUrl,
    RunCommand,
    SuggestCommand,
    ChangePage,
    CopyToClipboard,
}

impl ClickAction {
    /// Nom JSON de l'action (`ClickEvent.Action.getName`).
    pub fn name(self) -> &'static str {
        match self {
            ClickAction::OpenUrl => "open_url",
            ClickAction::RunCommand => "run_command",
            ClickAction::SuggestCommand => "suggest_command",
            ClickAction::ChangePage => "change_page",
            ClickAction::CopyToClipboard => "copy_to_clipboard",
        }
    }

    /// `ClickEvent.Action.getByName` — `open_file` est refusé côté serveur.
    pub fn parse(name: &str) -> Option<Self> {
        match name {
            "open_url" => Some(ClickAction::OpenUrl),
            "run_command" => Some(ClickAction::RunCommand),
            "suggest_command" => Some(ClickAction::SuggestCommand),
            "change_page" => Some(ClickAction::ChangePage),
            "copy_to_clipboard" => Some(ClickAction::CopyToClipboard),
            _ => None,
        }
    }
}

/// `clickEvent` d'un segment (action + valeur).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClickEvent {
    pub action: ClickAction,
    pub value: String,
}

/// `hoverEvent` d'un segment (`HoverEvent.Action`).
#[derive(Clone, Debug, PartialEq)]
pub enum HoverEvent {
    /// `show_text` : composant affiché en infobulle.
    ShowText(Vec<TextSegment>),
    /// `show_item` : `{"id": …, "count": …, "tag": …}` (ou l'id seul).
    ShowItem {
        id: String,
        count: i32,
        tag: Option<String>,
    },
    /// `show_entity` : `{"type": …, "id": …, "name": …}`.
    ShowEntity {
        type_id: String,
        id: String,
        name: Option<Vec<TextSegment>>,
    },
}

impl HoverEvent {
    /// Nom JSON de l'action (`HoverEvent.Action.getName`).
    pub fn action_name(&self) -> &'static str {
        match self {
            HoverEvent::ShowText(_) => "show_text",
            HoverEvent::ShowItem { .. } => "show_item",
            HoverEvent::ShowEntity { .. } => "show_entity",
        }
    }
}

/// Un morceau de texte avec sa couleur, ses styles et ses événements.
///
/// `style`/`click`/`hover` sont **hérités** du parent lors de la conversion
/// (`Style.applyTo`) ; `TextSegment::new` construit un segment neutre.
#[derive(Clone, Debug, PartialEq)]
pub struct TextSegment {
    pub text: String,
    pub color: Option<Rgb>,
    /// Styles résolus (héritage appliqué).
    pub style: TextStyle,
    /// `clickEvent` (hérité si absent).
    pub click: Option<ClickEvent>,
    /// `hoverEvent` (hérité si absent).
    pub hover: Option<HoverEvent>,
}

impl TextSegment {
    pub fn new(text: impl Into<String>, color: Option<Rgb>) -> Self {
        Self {
            text: text.into(),
            color,
            style: TextStyle::default(),
            click: None,
            hover: None,
        }
    }

    pub fn plain(text: impl Into<String>) -> Self {
        Self::new(text, None)
    }
}

pub const BLACK: Rgb = [0.0, 0.0, 0.0];
pub const DARK_BLUE: Rgb = [0.0, 0.0, 170.0 / 255.0];
pub const DARK_GREEN: Rgb = [0.0, 170.0 / 255.0, 0.0];
pub const DARK_AQUA: Rgb = [0.0, 170.0 / 255.0, 170.0 / 255.0];
pub const DARK_RED: Rgb = [170.0 / 255.0, 0.0, 0.0];
pub const DARK_PURPLE: Rgb = [170.0 / 255.0, 0.0, 170.0 / 255.0];
pub const GOLD: Rgb = [1.0, 170.0 / 255.0, 0.0];
pub const GRAY: Rgb = [170.0 / 255.0, 170.0 / 255.0, 170.0 / 255.0];
pub const DARK_GRAY: Rgb = [85.0 / 255.0, 85.0 / 255.0, 85.0 / 255.0];
pub const BLUE: Rgb = [85.0 / 255.0, 85.0 / 255.0, 1.0];
pub const GREEN: Rgb = [85.0 / 255.0, 1.0, 85.0 / 255.0];
pub const AQUA: Rgb = [85.0 / 255.0, 1.0, 1.0];
/// `ChatFormatting.RED` (0xFF5555) : messages d'erreur.
pub const RED: Rgb = [1.0, 85.0 / 255.0, 85.0 / 255.0];
pub const LIGHT_PURPLE: Rgb = [1.0, 85.0 / 255.0, 1.0];
/// `ChatFormatting.YELLOW` (0xFFFF55).
pub const YELLOW: Rgb = [1.0, 1.0, 85.0 / 255.0];
pub const WHITE: Rgb = [1.0, 1.0, 1.0];

/// Table des 16 couleurs Vanilla (nom → RGB) et leur code `§`.
pub const NAMED_COLORS: [(&str, char, Rgb); 16] = [
    ("black", '0', BLACK),
    ("dark_blue", '1', DARK_BLUE),
    ("dark_green", '2', DARK_GREEN),
    ("dark_aqua", '3', DARK_AQUA),
    ("dark_red", '4', DARK_RED),
    ("dark_purple", '5', DARK_PURPLE),
    ("gold", '6', GOLD),
    ("gray", '7', GRAY),
    ("dark_gray", '8', DARK_GRAY),
    ("blue", '9', BLUE),
    ("green", 'a', GREEN),
    ("aqua", 'b', AQUA),
    ("red", 'c', RED),
    ("light_purple", 'd', LIGHT_PURPLE),
    ("yellow", 'e', YELLOW),
    ("white", 'f', WHITE),
];

/// Résout une couleur nommée ou `#RRGGBB`.
pub fn parse_color(name: &str) -> Option<Rgb> {
    for (n, _, c) in NAMED_COLORS {
        if n == name {
            return Some(c);
        }
    }
    let hex = name.strip_prefix('#')?;
    if hex.len() != 6 || !hex.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    let v = u32::from_str_radix(hex, 16).ok()?;
    Some([
        ((v >> 16) & 0xFF) as f32 / 255.0,
        ((v >> 8) & 0xFF) as f32 / 255.0,
        (v & 0xFF) as f32 / 255.0,
    ])
}

// ── Style JSON (`Style.Serializer`) ─────────────────────────────────────────

/// `Style` JSON brut : propriétés **optionnelles** (l'héritage se fait par
/// `apply_to`, comme `Style.applyTo`).
#[derive(Clone, Debug, Default)]
struct Style {
    color: Option<Rgb>,
    bold: Option<bool>,
    italic: Option<bool>,
    underlined: Option<bool>,
    strikethrough: Option<bool>,
    obfuscated: Option<bool>,
    click: Option<ClickEvent>,
    hover: Option<HoverEvent>,
}

impl Style {
    fn from_json(obj: &Map<String, Value>) -> Self {
        Self {
            color: obj
                .get("color")
                .and_then(|c| c.as_str())
                .and_then(parse_color),
            bold: optional_flag(obj, "bold"),
            italic: optional_flag(obj, "italic"),
            underlined: optional_flag(obj, "underlined"),
            strikethrough: optional_flag(obj, "strikethrough"),
            obfuscated: optional_flag(obj, "obfuscated"),
            click: obj.get("clickEvent").and_then(parse_click_event),
            hover: obj.get("hoverEvent").and_then(parse_hover_event),
        }
    }

    /// `Style.applyTo` : ce style l'emporte, `parent` complète les absents.
    fn apply_to(&self, parent: &Style) -> Style {
        Style {
            color: self.color.or(parent.color),
            bold: self.bold.or(parent.bold),
            italic: self.italic.or(parent.italic),
            underlined: self.underlined.or(parent.underlined),
            strikethrough: self.strikethrough.or(parent.strikethrough),
            obfuscated: self.obfuscated.or(parent.obfuscated),
            click: self.click.clone().or_else(|| parent.click.clone()),
            hover: self.hover.clone().or_else(|| parent.hover.clone()),
        }
    }

    /// `Style.isEmpty` : aucune propriété définie.
    fn is_empty(&self) -> bool {
        self.color.is_none()
            && self.bold.is_none()
            && self.italic.is_none()
            && self.underlined.is_none()
            && self.strikethrough.is_none()
            && self.obfuscated.is_none()
            && self.click.is_none()
            && self.hover.is_none()
    }

    /// Styles résolus (booléens concrets, `None` → false).
    fn flags(&self) -> TextStyle {
        TextStyle {
            bold: self.bold.unwrap_or(false),
            italic: self.italic.unwrap_or(false),
            underlined: self.underlined.unwrap_or(false),
            strikethrough: self.strikethrough.unwrap_or(false),
            obfuscated: self.obfuscated.unwrap_or(false),
        }
    }

    /// Construit un segment avec ce style résolu.
    fn segment(&self, text: impl Into<String>) -> TextSegment {
        TextSegment {
            text: text.into(),
            color: self.color,
            style: self.flags(),
            click: self.click.clone(),
            hover: self.hover.clone(),
        }
    }
}

/// `Style.Serializer.getOptionalFlag` (`null` = non défini).
fn optional_flag(obj: &Map<String, Value>, key: &str) -> Option<bool> {
    let v = obj.get(key)?;
    v.as_bool()
        .or_else(|| v.as_str().map(|s| s.eq_ignore_ascii_case("true")))
}

/// `Style.Serializer.getClickEvent` : action connue (`isAllowedFromServer`) et
/// valeur présente, sinon `None`.
fn parse_click_event(value: &Value) -> Option<ClickEvent> {
    let obj = value.as_object()?;
    let action = ClickAction::parse(obj.get("action").and_then(|a| a.as_str())?)?;
    let value = obj.get("value").and_then(|v| v.as_str())?.to_string();
    Some(ClickEvent { action, value })
}

/// `HoverEvent.deserialize` : `contents` (ou `value` pour `show_text`).
fn parse_hover_event(value: &Value) -> Option<HoverEvent> {
    let obj = value.as_object()?;
    let action = obj.get("action").and_then(|a| a.as_str())?;
    let contents = obj.get("contents").or_else(|| obj.get("value"))?;
    match action {
        "show_text" => Some(HoverEvent::ShowText(from_json(contents))),
        "show_item" => parse_show_item(contents),
        "show_entity" => parse_show_entity(contents),
        _ => None,
    }
}

/// `HoverEvent.ItemStackInfo.create` : `"minecraft:stone"` ou
/// `{"id": …, "count": …, "tag": …}`.
fn parse_show_item(contents: &Value) -> Option<HoverEvent> {
    if let Some(id) = contents.as_str() {
        return Some(HoverEvent::ShowItem {
            id: id.to_string(),
            count: 1,
            tag: None,
        });
    }
    let obj = contents.as_object()?;
    let id = obj.get("id").and_then(|i| i.as_str())?.to_string();
    let count = obj.get("count").and_then(|c| c.as_i64()).unwrap_or(1) as i32;
    let tag = obj.get("tag").and_then(|t| t.as_str()).map(str::to_string);
    Some(HoverEvent::ShowItem { id, count, tag })
}

/// `HoverEvent.EntityTooltipInfo.create` : `{"type", "id", "name"}`.
fn parse_show_entity(contents: &Value) -> Option<HoverEvent> {
    let obj = contents.as_object()?;
    let type_id = obj.get("type").and_then(|t| t.as_str())?.to_string();
    let id = obj.get("id").and_then(|i| i.as_str())?.to_string();
    let name = obj.get("name").map(from_json);
    Some(HoverEvent::ShowEntity { type_id, id, name })
}

// ── Conversion JSON → segments (`Component.Serializer`) ─────────────────────

/// `Component.Serializer.fromJson` : convertit un composant JSON en segments.
pub fn from_json(value: &Value) -> Vec<TextSegment> {
    let mut out = Vec::new();
    collect(value, &Style::default(), &mut out);
    out
}

/// Variante depuis une chaîne JSON (erreur de parsing → texte littéral).
pub fn from_json_str(json: &str) -> Vec<TextSegment> {
    match serde_json::from_str::<Value>(json) {
        Ok(v) => from_json(&v),
        Err(_) => vec![TextSegment::plain(json)],
    }
}

fn collect(value: &Value, parent: &Style, out: &mut Vec<TextSegment>) {
    match value {
        Value::Null => {}
        Value::Bool(b) => out.push(parent.segment(b.to_string())),
        Value::Number(n) => out.push(parent.segment(n.to_string())),
        Value::String(s) => push_text(s, parent, out),
        Value::Array(items) => collect_array(items, parent, out),
        Value::Object(obj) => {
            let style = Style::from_json(obj).apply_to(parent);
            if let Some(text) = obj.get("text").and_then(json_text) {
                push_text(&text, &style, out);
            } else if let Some(key) = obj.get("translate").and_then(|t| t.as_str()) {
                let template =
                    translate_template(key, obj.get("fallback").and_then(|f| f.as_str()));
                let args = obj
                    .get("with")
                    .and_then(|w| w.as_array())
                    .cloned()
                    .unwrap_or_default();
                collect_translate(&template, &args, &style, out);
            } else if obj.contains_key("score") {
                // `ScoreContents` n'implémente pas `visit` : rien à afficher
                // sans tableau de scores (le serveur résout la valeur).
            } else if let Some(selector) = obj.get("selector").and_then(|s| s.as_str()) {
                // `SelectorContents.visit` : le motif brut est affiché.
                push_text(selector, &style, out);
            } else if let Some(keybind) = obj.get("keybind").and_then(|k| k.as_str()) {
                // Repli serveur `KeybindResolver` : le nom brut de la touche.
                push_text(keybind, &style, out);
            } else if obj.contains_key("nbt") {
                // `NbtContents` sans source résolue : rien (visit par défaut).
            }

            if let Some(extra) = obj.get("extra").and_then(|e| e.as_array()) {
                for child in extra {
                    collect(child, &style, out);
                }
            }
        }
    }
}

/// Tableau JSON : le premier élément devient la racine, les suivants sont
/// ajoutés (`append`) — ils héritent donc du style du premier (`Component.visit`).
fn collect_array(items: &[Value], parent: &Style, out: &mut Vec<TextSegment>) {
    let Some((first, rest)) = items.split_first() else {
        return;
    };
    collect(first, parent, out);
    let sibling_style = match first {
        Value::Object(obj) => Style::from_json(obj).apply_to(parent),
        _ => parent.clone(),
    };
    for item in rest {
        collect(item, &sibling_style, out);
    }
}

/// `TranslatableContents.decompose` : parties littérales du gabarit + arguments.
fn collect_translate(template: &str, args: &[Value], style: &Style, out: &mut Vec<TextSegment>) {
    for part in decompose_template(template) {
        match part {
            TemplatePart::Text(text) => push_text(&text, style, out),
            TemplatePart::Arg(index) => match args.get(index) {
                // `unwrapTextArgument` : un littéral sans style est un texte
                // simple (visité avec le style du translatable).
                Some(value) => match unwrapped_text(value) {
                    Some(text) => push_text(&text, style, out),
                    None => collect(value, style, out),
                },
                None => {}
            },
        }
    }
}

/// Une partie du gabarit de traduction (`TranslatableContents.decompose`).
enum TemplatePart {
    Text(String),
    Arg(usize),
}

/// `TranslatableContents.decomposeTemplate` simplifié : `%%`, `%s`, `%N$s`
/// (les autres formats sont laissés littéraux, cf. `TranslatableFormatException`).
fn decompose_template(template: &str) -> Vec<TemplatePart> {
    let chars: Vec<char> = template.chars().collect();
    let mut parts = Vec::new();
    let mut buf = String::new();
    let mut i = 0;
    let mut next_arg = 0usize;
    while i < chars.len() {
        if chars[i] != '%' {
            buf.push(chars[i]);
            i += 1;
            continue;
        }
        // `%%` → `%`.
        if i + 1 < chars.len() && chars[i + 1] == '%' {
            buf.push('%');
            i += 2;
            continue;
        }
        // `%N$s` indicé.
        let mut j = i + 1;
        let mut index = String::new();
        while j < chars.len() && chars[j].is_ascii_digit() {
            index.push(chars[j]);
            j += 1;
        }
        if !index.is_empty() && j < chars.len() && chars[j] == '$' {
            j += 1;
        } else {
            j = i + 1;
            index.clear();
        }
        if j < chars.len() && chars[j] == 's' {
            if !buf.is_empty() {
                parts.push(TemplatePart::Text(std::mem::take(&mut buf)));
            }
            let n = if index.is_empty() {
                let n = next_arg;
                next_arg += 1;
                n
            } else {
                index.parse::<usize>().unwrap_or(1).saturating_sub(1)
            };
            parts.push(TemplatePart::Arg(n));
            i = j + 1;
        } else {
            buf.push('%');
            i += 1;
        }
    }
    if !buf.is_empty() {
        parts.push(TemplatePart::Text(buf));
    }
    parts
}

/// `GsonHelper.getAsString` : chaînes, nombres et booléens littéraux.
fn json_text(value: &Value) -> Option<String> {
    match value {
        Value::String(s) => Some(s.clone()),
        Value::Number(n) => Some(n.to_string()),
        Value::Bool(b) => Some(b.to_string()),
        _ => None,
    }
}

/// `Component.Serializer.unwrapTextArgument` : littéral sans style ni frères.
fn unwrapped_text(value: &Value) -> Option<String> {
    match value {
        Value::String(s) => Some(s.clone()),
        Value::Number(n) => Some(n.to_string()),
        Value::Bool(b) => Some(b.to_string()),
        Value::Object(obj) => {
            let style = Style::from_json(obj);
            let has_siblings = obj
                .get("extra")
                .and_then(|e| e.as_array())
                .map(|a| !a.is_empty())
                .unwrap_or(false);
            if style.is_empty() && !has_siblings {
                obj.get("text").and_then(json_text)
            } else {
                None
            }
        }
        _ => None,
    }
}

/// Clé de traduction résolue (repli : `fallback` puis la clé elle-même —
/// `Language.getOrDefault(key, fallback)`).
fn translate_template(key: &str, fallback: Option<&str>) -> String {
    let s = crate::minecraft_data::lang(key);
    if !s.is_empty() {
        return s.to_string();
    }
    match fallback {
        Some(f) => f.to_string(),
        None => key.to_string(),
    }
}

/// Rendu texte brut d'un gabarit (`format_translate`) — utilisé pour les
/// arguments simples et exposé pour les appelants qui n'ont pas besoin des
/// styles (équivalent textuel de `TranslatableContents.decompose`).
pub fn format_translate(template: &str, args: &[String]) -> String {
    let mut out = String::new();
    for part in decompose_template(template) {
        match part {
            TemplatePart::Text(text) => out.push_str(&text),
            TemplatePart::Arg(index) => {
                if let Some(arg) = args.get(index) {
                    out.push_str(arg);
                }
            }
        }
    }
    out
}

/// Texte d'un composant chaîne : les codes `§` sont interprétés (comme le
/// rendu du chat, cf. [`parse_legacy_spans`]) et priment sur le style du
/// composant (`Style.applyLegacyFormat` s'applique après `Component.visit`).
fn push_text(text: &str, style: &Style, out: &mut Vec<TextSegment>) {
    // `Component.literal("")` ne produit aucun glyphe.
    if text.is_empty() {
        return;
    }
    if text.contains('\u{00A7}') {
        for mut seg in parse_legacy_spans_from(text, style.color, style.flags()) {
            // Les codes ne touchent ni le clic ni le survol.
            seg.click = style.click.clone();
            seg.hover = style.hover.clone();
            out.push(seg);
        }
    } else {
        out.push(style.segment(text));
    }
}

/// Texte brut (sans couleurs) d'une liste de segments.
pub fn to_plain_text(segments: &[TextSegment]) -> String {
    segments.iter().map(|s| s.text.as_str()).collect()
}

/// `§` d'un code couleur : nommé si possible, sinon `§x§R§R§G§G§B§B` (1.16+).
pub fn legacy_code(color: Rgb) -> String {
    for (_, code, named) in NAMED_COLORS {
        if (named[0] - color[0]).abs() < 1e-4
            && (named[1] - color[1]).abs() < 1e-4
            && (named[2] - color[2]).abs() < 1e-4
        {
            return format!("\u{00A7}{}", code);
        }
    }
    let r = (color[0] * 255.0).round() as u32;
    let g = (color[1] * 255.0).round() as u32;
    let b = (color[2] * 255.0).round() as u32;
    format!(
        "\u{00A7}x\u{00A7}{}\u{00A7}{}\u{00A7}{}\u{00A7}{}\u{00A7}{}\u{00A7}{}",
        hex_char((r >> 4) & 0xF),
        hex_char(r & 0xF),
        hex_char((g >> 4) & 0xF),
        hex_char(g & 0xF),
        hex_char((b >> 4) & 0xF),
        hex_char(b & 0xF),
    )
}

fn hex_char(v: u32) -> char {
    std::char::from_digit(v, 16).unwrap_or('0')
}

/// Code `§` d'un style (`§k`/`§l`/`§m`/`§n`/`§o`).
fn legacy_style_codes(added: TextStyle) -> Vec<char> {
    let mut codes = Vec::new();
    if added.obfuscated {
        codes.push('k');
    }
    if added.bold {
        codes.push('l');
    }
    if added.strikethrough {
        codes.push('m');
    }
    if added.underlined {
        codes.push('n');
    }
    if added.italic {
        codes.push('o');
    }
    codes
}

/// Sérialise des segments en texte « legacy » `§` (couleurs + styles, équivalent
/// de `Component.getString()` enrichi des styles), utilisé par
/// [`crate::chatscreen::ChatLine`].
///
/// Une couleur réinitialise les styles (`Style.applyLegacyFormat`) : quand un
/// style doit s'éteindre, on émet `§r` puis on reconstruit couleur + styles.
pub fn to_legacy_string(segments: &[TextSegment]) -> String {
    let mut out = String::new();
    let mut color: Option<Rgb> = None;
    let mut style = TextStyle::default();
    for seg in segments {
        let color_changed = seg.color != color;
        // Un code couleur éteint les styles : il ne peut pas servir à en
        // allumer un. Sans changement de couleur, il faut `§r` pour éteindre.
        let must_reset = !color_changed && !style.added_over(seg.style).is_plain();
        if must_reset {
            out.push_str("\u{00A7}r");
            color = None;
            style = TextStyle::default();
        }
        if seg.color != color {
            match seg.color {
                Some(c) => out.push_str(&legacy_code(c)),
                None => out.push_str("\u{00A7}r"),
            }
            color = seg.color;
            style = TextStyle::default();
        }
        let added = seg.style.added_over(style);
        for code in legacy_style_codes(added) {
            out.push('\u{00A7}');
            out.push(code);
        }
        style = seg.style;
        out.push_str(&seg.text);
    }
    out
}

/// Découpe un texte « legacy » en segments (codes `§0-9a-f`, `§r`, `§x§R…`,
/// styles `§k`/`§l`/`§m`/`§n`/`§o`).
///
/// Comme Vanilla (`Style.applyLegacyFormat`) : un code couleur **éteint** tous
/// les styles, `§r` remet à zéro, un code de style allume le sien sans toucher
/// au reste ; un code inconnu est ignoré.
pub fn parse_legacy_spans(text: &str) -> Vec<TextSegment> {
    parse_legacy_spans_from(text, None, TextStyle::default())
}

/// Variante avec style initial (utilisée quand le composant JSON qui porte le
/// texte définit déjà couleur/styles : les codes priment dessus).
fn parse_legacy_spans_from(
    text: &str,
    initial_color: Option<Rgb>,
    initial_style: TextStyle,
) -> Vec<TextSegment> {
    let mut out: Vec<TextSegment> = Vec::new();
    let mut color = initial_color;
    let mut style = initial_style;
    let mut buf = String::new();
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '\u{00A7}' {
            buf.push(c);
            continue;
        }
        let mut probe = chars.clone();
        let Some(code) = probe.next() else { break };
        let next_color: Option<Option<Rgb>>;
        let mut next_style = style;
        let mut commit_style = false;
        match code {
            'r' => {
                chars = probe;
                next_color = Some(None);
                next_style = TextStyle::default();
            }
            'x' => {
                // `§x§R§R§G§G§B§B` (1.16+) : si malformé, seul `§x` est
                // consommé et le texte continue (codes suivants interprétés).
                let mut hex_probe = probe.clone();
                let mut hex = String::new();
                let mut ok = true;
                for _ in 0..6 {
                    if hex_probe.next() != Some('\u{00A7}') {
                        ok = false;
                        break;
                    }
                    match hex_probe.next() {
                        Some(h) if h.is_ascii_hexdigit() => hex.push(h),
                        _ => {
                            ok = false;
                            break;
                        }
                    }
                }
                if ok {
                    chars = hex_probe;
                    let v = u32::from_str_radix(&hex, 16).unwrap_or(0);
                    next_color = Some(Some([
                        ((v >> 16) & 0xFF) as f32 / 255.0,
                        ((v >> 8) & 0xFF) as f32 / 255.0,
                        (v & 0xFF) as f32 / 255.0,
                    ]));
                } else {
                    chars = probe;
                    next_color = None;
                }
            }
            'k' | 'l' | 'm' | 'n' | 'o' => {
                chars = probe;
                next_color = None;
                commit_style = true;
                match code {
                    'k' => next_style.obfuscated = true,
                    'l' => next_style.bold = true,
                    'm' => next_style.strikethrough = true,
                    'n' => next_style.underlined = true,
                    _ => next_style.italic = true,
                }
            }
            _ => {
                if let Some((_, _, named)) = NAMED_COLORS.iter().find(|(_, c, _)| *c == code) {
                    chars = probe;
                    next_color = Some(Some(*named));
                    // Une couleur éteint les styles (`Style.applyLegacyFormat`).
                    next_style = TextStyle::default();
                } else {
                    // Code inconnu : ignoré, texte conservé.
                    chars = probe;
                    next_color = None;
                }
            }
        }
        if let Some(new_color) = next_color {
            if !buf.is_empty() {
                out.push(segment_for(std::mem::take(&mut buf), color, style));
            }
            color = new_color;
            style = next_style;
        } else if commit_style {
            if !buf.is_empty() {
                out.push(segment_for(std::mem::take(&mut buf), color, style));
            }
            style = next_style;
        }
    }
    if !buf.is_empty() {
        out.push(segment_for(buf, color, style));
    }
    out
}

fn segment_for(text: String, color: Option<Rgb>, style: TextStyle) -> TextSegment {
    TextSegment {
        text,
        color,
        style,
        click: None,
        hover: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// Segment neutre stylé (tests).
    fn styled(text: &str, color: Option<Rgb>, style: TextStyle) -> TextSegment {
        TextSegment {
            text: text.to_string(),
            color,
            style,
            click: None,
            hover: None,
        }
    }

    #[test]
    fn texte_simple_et_couleurs() {
        assert_eq!(
            from_json(&json!("Hello")),
            vec![TextSegment::plain("Hello")]
        );
        assert_eq!(
            from_json(&json!({"text": "Hi", "color": "red"})),
            vec![TextSegment::new("Hi", Some(RED))]
        );
        assert_eq!(
            from_json(&json!({"text": "Hi", "color": "#00FF00"})),
            vec![TextSegment::new("Hi", Some([0.0, 1.0, 0.0]))]
        );
        // Couleur inconnue → héritée (None).
        assert_eq!(
            from_json(&json!({"text": "Hi", "color": "chartreuse"})),
            vec![TextSegment::plain("Hi")]
        );
        // `text` vide : aucun segment (`Component.empty()`).
        assert!(from_json(&json!({"text": ""})).is_empty());
        // `GsonHelper.getAsString` : un nombre/ booléen littéral devient texte.
        assert_eq!(to_plain_text(&from_json(&json!({"text": 12}))), "12");
        assert_eq!(to_plain_text(&from_json(&json!({"text": true}))), "true");
    }

    #[test]
    fn extra_herite_du_parent() {
        let v = json!({
            "text": "a",
            "color": "gold",
            "extra": [
                {"text": "b"},
                {"text": "c", "color": "green"},
                {"text": "d", "extra": [{"text": "e"}]}
            ]
        });
        let segs = from_json(&v);
        assert_eq!(segs.len(), 5);
        assert_eq!(segs[0], TextSegment::new("a", Some(GOLD)));
        assert_eq!(segs[1], TextSegment::new("b", Some(GOLD)));
        assert_eq!(segs[2], TextSegment::new("c", Some(GREEN)));
        assert_eq!(segs[3], TextSegment::new("d", Some(GOLD)));
        assert_eq!(segs[4], TextSegment::new("e", Some(GOLD)));
    }

    #[test]
    fn tableaux_et_primitifs() {
        let segs = from_json(&json!(["a", 12, true]));
        assert_eq!(to_plain_text(&segs), "a12true");
        // Le premier élément devient la racine : ses frères héritent de son style.
        let segs = from_json(&json!([{"text": "a", "bold": true}, {"text": "b"}]));
        assert_eq!(segs.len(), 2);
        assert!(
            segs[0].style.bold && segs[1].style.bold,
            "héritage entre frères"
        );
    }

    #[test]
    fn styles_et_heritage() {
        // `Style.applyTo` : l'enfant redéfinit, sinon il hérite.
        let v = json!({
            "text": "a",
            "color": "red",
            "bold": true,
            "extra": [
                {"text": "b"},
                {"text": "c", "bold": false, "italic": true},
                {"text": "d", "extra": [{"text": "e", "underlined": true}]}
            ]
        });
        let segs = from_json(&v);
        assert_eq!(
            segs[0],
            styled(
                "a",
                Some(RED),
                TextStyle {
                    bold: true,
                    ..Default::default()
                }
            )
        );
        // `b` hérite de la couleur et du gras.
        assert_eq!(
            segs[1],
            styled(
                "b",
                Some(RED),
                TextStyle {
                    bold: true,
                    ..Default::default()
                }
            )
        );
        // `c` éteint le gras et allume l'italique (couleur héritée).
        assert_eq!(
            segs[2],
            styled(
                "c",
                Some(RED),
                TextStyle {
                    italic: true,
                    ..Default::default()
                }
            )
        );
        // `d` garde le gras du parent, `e` ajoute le souligné.
        assert_eq!(
            segs[3],
            styled(
                "d",
                Some(RED),
                TextStyle {
                    bold: true,
                    ..Default::default()
                }
            )
        );
        assert_eq!(
            segs[4],
            styled(
                "e",
                Some(RED),
                TextStyle {
                    bold: true,
                    underlined: true,
                    ..Default::default()
                }
            )
        );

        // Tous les styles.
        let segs = from_json(&json!({
            "text": "x", "bold": true, "italic": true, "underlined": true,
            "strikethrough": true, "obfuscated": true
        }));
        assert_eq!(
            segs[0].style,
            TextStyle {
                bold: true,
                italic: true,
                underlined: true,
                strikethrough: true,
                obfuscated: true,
            }
        );
    }

    #[test]
    fn click_event_et_hover_event() {
        let segs = from_json(&json!({
            "text": "lien",
            "clickEvent": {"action": "open_url", "value": "https://example.org"},
            "hoverEvent": {"action": "show_text", "contents": {"text": "infobulle", "color": "gray"}}
        }));
        assert_eq!(
            segs[0].click,
            Some(ClickEvent {
                action: ClickAction::OpenUrl,
                value: "https://example.org".into()
            })
        );
        match &segs[0].hover {
            Some(HoverEvent::ShowText(parts)) => {
                assert_eq!(to_plain_text(parts), "infobulle");
                assert_eq!(parts[0].color, Some(GRAY));
            }
            other => panic!("show_text attendu, obtenu {other:?}"),
        }

        // `run_command` + `show_item` (objet) + `show_entity`.
        let segs = from_json(&json!({
            "text": "x",
            "clickEvent": {"action": "run_command", "value": "/say hi"},
            "hoverEvent": {"action": "show_item", "contents": {"id": "minecraft:stone", "count": 3}}
        }));
        assert_eq!(
            segs[0].click,
            Some(ClickEvent {
                action: ClickAction::RunCommand,
                value: "/say hi".into()
            })
        );
        assert_eq!(
            segs[0].hover,
            Some(HoverEvent::ShowItem {
                id: "minecraft:stone".into(),
                count: 3,
                tag: None
            })
        );

        let segs = from_json(&json!({
            "text": "y",
            "hoverEvent": {"action": "show_entity", "contents": {"type": "minecraft:zombie", "id": "uuid-1", "name": {"text": "Zombie"}}}
        }));
        match &segs[0].hover {
            Some(HoverEvent::ShowEntity { type_id, id, name }) => {
                assert_eq!(type_id, "minecraft:zombie");
                assert_eq!(id, "uuid-1");
                assert_eq!(to_plain_text(name.as_deref().unwrap_or(&[])), "Zombie");
            }
            other => panic!("show_entity attendu, obtenu {other:?}"),
        }

        // Action inconnue / non autorisée → ignorée.
        let segs = from_json(&json!({
            "text": "z",
            "clickEvent": {"action": "open_file", "value": "/etc/passwd"},
            "hoverEvent": {"action": "show_achievement", "contents": "x"}
        }));
        assert_eq!(segs[0].click, None);
        assert_eq!(segs[0].hover, None);
    }

    #[test]
    fn click_event_herite_du_parent() {
        let segs = from_json(&json!({
            "text": "a",
            "clickEvent": {"action": "copy_to_clipboard", "value": "copie"},
            "extra": [{"text": "b"}]
        }));
        assert_eq!(
            segs[1].click,
            Some(ClickEvent {
                action: ClickAction::CopyToClipboard,
                value: "copie".into()
            })
        );
    }

    #[test]
    fn translate_repli_sur_la_cle() {
        // Clé inconnue → la clé elle-même (comportement demandé).
        let segs = from_json(&json!({"translate": "cle.inconnue.xyz"}));
        assert_eq!(to_plain_text(&segs), "cle.inconnue.xyz");
        // `fallback` prioritaire si la clé est absente.
        let segs = from_json(&json!({"translate": "cle.inconnue.xyz", "fallback": "Repli"}));
        assert_eq!(to_plain_text(&segs), "Repli");
    }

    #[test]
    fn translate_avec_arguments() {
        // Données Prismarine chargées : la clé existe en anglais.
        assert!(crate::minecraft_data::init(), "minecraft_data_json absent");
        let segs = from_json(&json!({
            "translate": "commands.teleport.success.location.single",
            "with": ["Player", 1.5, 64, 8]
        }));
        assert_eq!(to_plain_text(&segs), "Teleported Player to 1.5, 64, 8");
        // `%1$s` indicé.
        let segs = from_json(
            &json!({"translate": "commands.gamerule.set", "with": ["keepInventory", "true"]}),
        );
        assert_eq!(
            to_plain_text(&segs),
            "Gamerule keepInventory is now set to: true"
        );
    }

    #[test]
    fn translate_arguments_styles() {
        // Données Prismarine chargées : `commands.message.display.incoming`.
        assert!(crate::minecraft_data::init(), "minecraft_data_json absent");
        // Un argument composant garde son style ; le gabarit prend celui du
        // translatable (`TranslatableContents.visit` + `unwrapTextArgument`).
        let segs = from_json(&json!({
            "translate": "commands.message.display.incoming",
            "with": [{"text": "Alice", "color": "gold", "bold": true}, {"text": "salut"}],
            "color": "gray",
            "italic": true
        }));
        assert_eq!(to_plain_text(&segs), "Alice whispers to you: salut");
        let alice = &segs[0];
        assert_eq!(alice.text, "Alice");
        assert_eq!(alice.color, Some(GOLD));
        assert!(
            alice.style.bold && alice.style.italic,
            "arg stylé + héritage du parent"
        );
        let tail = &segs[1];
        assert_eq!(tail.color, Some(GRAY));
        assert!(tail.style.italic);

        // Argument littéral simple (chaîne) : style du translatable, pas de
        // style propre.
        let segs = from_json(&json!({
            "translate": "commands.message.display.incoming",
            "with": ["Bob", "coucou"],
            "color": "gray"
        }));
        assert_eq!(to_plain_text(&segs), "Bob whispers to you: coucou");
        assert!(segs.iter().all(|s| s.color == Some(GRAY)));
        assert!(segs.iter().all(|s| s.style.is_plain()));
    }

    #[test]
    fn format_translate_pourcent() {
        assert_eq!(format_translate("100%% %s", &["ok".to_string()]), "100% ok");
        assert_eq!(
            format_translate("%2$s puis %1$s", &["a".to_string(), "b".to_string()]),
            "b puis a"
        );
    }

    #[test]
    fn score_selector_keybind_et_nbt() {
        // `score` : pas de tableau de scores → rien (`visit` par défaut).
        let segs = from_json(&json!({"score": {"name": "Player", "objective": "obj"}}));
        assert!(segs.is_empty());
        // `selector` : motif brut (`SelectorContents.visit`).
        let segs = from_json(&json!({"selector": "@a", "color": "green"}));
        assert_eq!(segs, vec![TextSegment::new("@a", Some(GREEN))]);
        // `keybind` : repli serveur (`KeybindResolver`) = nom brut.
        let segs = from_json(&json!({"keybind": "key.jump"}));
        assert_eq!(to_plain_text(&segs), "key.jump");
        // `nbt` : pas d'accès NBT → rien (`visit` par défaut).
        let segs = from_json(&json!({"nbt": "Health", "entity": "@s"}));
        assert!(segs.is_empty());
        // `extra` s'applique après ces contenus.
        let segs =
            from_json(&json!({"score": {"name": "P", "objective": "o"}, "extra": [{"text": "!"}]}));
        assert_eq!(to_plain_text(&segs), "!");
    }

    #[test]
    fn codes_legacy_et_retour() {
        let segs = vec![
            TextSegment::new("Err", Some(RED)),
            TextSegment::new(" ok", None),
            TextSegment::new(" #", Some(GOLD)),
        ];
        let legacy = to_legacy_string(&segs);
        assert_eq!(legacy, "\u{00A7}cErr\u{00A7}r ok\u{00A7}6 #");
        let back = parse_legacy_spans(&legacy);
        assert_eq!(back, segs);
    }

    #[test]
    fn codes_legacy_styles_et_retour() {
        let bold = TextStyle {
            bold: true,
            ..Default::default()
        };
        let bold_underline = TextStyle {
            bold: true,
            underlined: true,
            ..Default::default()
        };
        let segs = vec![
            styled("gras", Some(RED), bold),
            styled(" normal", Some(RED), TextStyle::default()),
            styled(" souligné", Some(RED), bold_underline),
        ];
        let legacy = to_legacy_string(&segs);
        assert_eq!(
            legacy,
            "\u{00A7}c\u{00A7}lgras\u{00A7}r\u{00A7}c normal\u{00A7}l\u{00A7}n souligné"
        );
        assert_eq!(parse_legacy_spans(&legacy), segs);

        // Une couleur éteint les styles (Vanilla `applyLegacyFormat`).
        let segs = parse_legacy_spans("\u{00A7}lgras\u{00A7}ccouleur");
        assert!(segs[0].style.bold);
        assert!(segs[1].style.is_plain(), "le code couleur éteint le gras");
        assert_eq!(segs[1].color, Some(RED));
    }

    #[test]
    fn codes_legacy_hex_et_inconnus() {
        let segs = parse_legacy_spans(
            "\u{00A7}x\u{00A7}f\u{00A7}f\u{00A7}f\u{00A7}f\u{00A7}5\u{00A7}5texte\u{00A7}l gras",
        );
        assert_eq!(segs[0].color, Some(YELLOW));
        assert!(!segs[0].style.bold);
        assert!(segs[1].style.bold, "§l allume le gras");
        assert_eq!(to_plain_text(&segs), "texte gras");
        // Code inconnu : ignoré, texte conservé.
        let segs = parse_legacy_spans("a\u{00A7}zb");
        assert_eq!(to_plain_text(&segs), "ab");
        // Code hexadécimal malformé : ignoré sans perdre le texte.
        let segs = parse_legacy_spans("\u{00A7}x\u{00A7}1\u{00A7}2fin");
        assert_eq!(to_plain_text(&segs), "fin");
        // Aller-retour hex + styles (`legacy_code` arrondit sur 8 bits : la
        // couleur de test est exactement représentable).
        let segs = vec![styled(
            "hex",
            Some([1.0, 0.0, 128.0 / 255.0]),
            TextStyle {
                italic: true,
                ..Default::default()
            },
        )];
        let legacy = to_legacy_string(&segs);
        assert!(legacy.contains("\u{00A7}x"));
        assert_eq!(parse_legacy_spans(&legacy), segs);
    }
}
