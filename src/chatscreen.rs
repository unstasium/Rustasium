// chatscreen.rs - Portage de `ChatScreen` + `ChatComponent` (1.20.1) : overlay de chat.
//
// ── Rendu des messages (ChatComponent.render) ────────────────────────────────
// Les messages s'empilent vers le haut depuis le bas de l'écran. Avec `f =
// chatScale` (« Chat Text Size ») :
//   - bloc ancré à `height - 40` (au-dessus de la hotbar) : dans l'espace mis à
//     l'échelle par `f`, le bas vaut `i1 = floor((height - 40) / f)` ;
//   - ligne j (0 = plus récente) : bas à `i4 = i1 - j * lineHeight` avec
//     `lineHeight = (int)(9 * (chatLineSpacing + 1))` ;
//   - fond `fill(-4, i4 - lineHeight, k + 8, i4)` (k = getWidth) puis
//     `translate(4, 0)` → rectangle x ∈ [0, k + 12] ;
//   - texte à `(0, i4 - 8 - 4 * chatLineSpacing)` avant translate → x = 4 ;
//   - alpha du fond  : `(int)(255 * fade * textBackgroundOpacity)` ;
//   - alpha du texte : `(int)(255 * fade * (chatOpacity * 0.9 + 0.1))` ;
//     `fade` = 1 quand le chat est focalisé, sinon `min(1, temps restant)`
//     (fondu de la dernière seconde, comme le `d3` Vanilla) ;
//   - `getWidth(chatWidth)`   = `floor(chatWidth * 280 + 40)` ;
//   - `getHeight(chatHeight)` = `floor(chatHeight * 160 + 20)` ;
//   - `getLinesPerPage()`     = `getHeight() / 9` (9 fixe, indépendant du spacing) ;
//   - `chatVisibility` filtre par expéditeur (`ChatMessageKind`) : Full = tout,
//     System = « Commands Only » (système seul), Hidden = rien ;
//   - `chatColors` éteint les codes `§` ; `chatLinks` souligne les URL
//     (`http://` / `https://`) ; `chatLinksPrompt` n'affecte pas le rendu
//     (confirmation d'ouverture : `ChatOptions::link_prompt_required`).
//
// Les lignes longues sont découpées (wraps) à `getWidth`, comme les
// `trimmedMessages` Vanilla : `wrap_legacy_line` ré-émet le code couleur actif
// au début de chaque ligne de continuation.
//
// ── Saisie (ChatScreen) ──────────────────────────────────────────────────────
// `fill(2, height - 14, width - 2, height - 2)` avec
// `getBackgroundColor(Integer.MIN_VALUE)` (noir, alpha `input_bg_alpha()`), puis
// l'`EditBox(font, 4, height - 12, width - 4, 12)` non bordé. Curseur `_`
// clignotant à 6 Hz (`cursor_visible`) après le texte saisi (`chat_cursor_x`).
// Aucun placeholder visible : Vanilla ne fournit `chat.editBox` qu'à la
// narration.
//
// ── Défilement (ChatComponent.scrollChat / resetChatScroll) ──────────────────
// `scroll` = nombre de lignes remontées (0 = en bas, message le plus récent).
// Bornes `[0, total - page]` (`scroll_chat`) ; barre à `x = getWidth + 8`
// (2 unités + surbrillance 1 px), hauteur `pageH² / totalH`, bas ancré à `i1`
// quand `scroll = 0`, alpha 96 → 170 dès que l'on défile. Couleur 0x3333AA, ou
// 0xCC3333 si `unread` (`newMessageSinceScroll`).
//
// ── Câblage attendu (app/**) ─────────────────────────────────────────────────
// Rendu (remplace l'appel à `draw_chat_screen`) :
//   let opts = chatscreen::ChatOptions::from_options(&self.opts);
//   chatscreen::draw_chat_screen_with_options(
//       &mut renderer.gui, scale, self.chat_messages.lines(), &self.chat_input,
//       self.chat_open, self.chat_scroll, self.chat_unread, blink_time, &opts);
// `blink_time` = temps continu en secondes (ex. Instant de départ → elapsed).
//
// Clavier (chat ouvert) : molette ±lignes → `scroll_chat(&mut self.chat_scroll,
// &mut self.chat_unread, d, total, page)` ; PageUp/PageDown →
// `page_scroll_delta(page)` (= page - 1, Vanilla) ; Home → `scroll_to_top` ;
// End → `reset_chat_scroll` ; bornes via
//   `let (total, page) = chatscreen::chat_scroll_bounds(&renderer.gui,
//        self.chat_messages.lines(), gh, &opts);`
// (`visual_line_count` + `chat_geometry` si besoin séparément).
// `close_chat` appelle `reset_chat_scroll` ; un message arrivé en étant remonté
// appelle `notify_new_message(self.chat_scroll, &mut self.chat_unread)`.
//
// `ChatDelay` : `self.chat_messages.set_chat_delay(opts.delay)` puis
// `self.chat_messages.tick(frame_dt)` à côté de la décrémentation de `time`.
//
// Couleurs : comme `Component.getString()` de Vanilla, le texte des lignes peut
// contenir des codes « legacy » `§` (couleurs nommées + `§x§RR§GG§BB`) que le
// rendu interprète (`command::components::parse_legacy_spans`). La structure
// [`ChatLine`] conserve en plus la couleur de base du message et son
// expéditeur ([`ChatMessageKind`]).
use std::borrow::Cow;

use crate::command::components::{self, parse_legacy_spans, TextSegment};
use crate::render::gui::GuiRenderer;

/// Marge basse : le bas du dernier message est à `height - 40`.
pub const BOTTOM_MARGIN: f32 = 40.0;
/// Décalage horizontal du contenu (`translate(4, 0)` dans `ChatComponent.render`).
pub const CHAT_OFFSET_X: f32 = 4.0;
/// Fréquence du clignotement du curseur de la zone de saisie (Hz).
pub const CURSOR_BLINK_HZ: f32 = 6.0;
/// Couleur de texte par défaut d'`EditBox` (14737632 = 0xE0E0E0).
const EDIT_TEXT: [f32; 4] = [0.878, 0.878, 0.878, 1.0];
/// Couleur de repli du texte (blanc) quand `chatColors` est éteint.
const DEFAULT_TEXT: [f32; 3] = [1.0, 1.0, 1.0];

// ─────────────────────────── Visibilité / expéditeur ─────────────────────────

/// `ChatVisibility` Vanilla (`options.chat.visibility`, cycle
/// `["Shown", "Commands Only", "Hidden"]`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChatVisibility {
    /// « Shown » : tous les messages sont affichés.
    Full,
    /// « Commands Only » : seuls les messages système sont affichés.
    System,
    /// « Hidden » : aucun message (la zone de saisie reste utilisable).
    Hidden,
}

impl ChatVisibility {
    /// Index du cycle d'options → visibilité.
    pub fn from_index(index: usize) -> Self {
        match index {
            1 => Self::System,
            2 => Self::Hidden,
            _ => Self::Full,
        }
    }
}

/// Expéditeur d'une ligne de chat (filtre de [`ChatVisibility`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChatMessageKind {
    /// Message d'un joueur (`<pseudo> …`) — masqué par « Commands Only ».
    Player,
    /// Message système (retours de commande, erreurs, infos serveur).
    System,
}

// ─────────────────────────────── Lignes / journal ────────────────────────────

/// Une ligne du journal de chat.
///
/// - `text` : texte affiché, **codes de couleur `§` inclus** (équivalent de
///   `Component.getString()`), ce qui permet à `app/gui.rs` de ne passer que
///   des `String` au rendu historique ;
/// - `color` : couleur structurée de base (`None` = blanc) ;
/// - `time` : temps d'affichage restant en secondes ;
/// - `kind` : expéditeur ([`ChatMessageKind`]) — filtre `chatVisibility`.
#[derive(Clone, Debug, PartialEq)]
pub struct ChatLine {
    pub text: String,
    pub color: Option<[f32; 3]>,
    pub time: f32,
    pub kind: ChatMessageKind,
}

impl ChatLine {
    /// Durée d'affichage Vanilla (`ChatComponent` : 200 ticks = 10 s).
    pub const DEFAULT_TIME: f32 = 10.0;

    /// Construit une ligne de **joueur** : si `color` est défini et que le texte
    /// ne commence pas déjà par un code `§`, le code couleur est préfixé.
    pub fn new(text: impl Into<String>, color: Option<[f32; 3]>, time: f32) -> Self {
        let mut text = text.into();
        if let Some(c) = color {
            if !text.starts_with('\u{00A7}') {
                text = format!("{}{}", components::legacy_code(c), text);
            }
        }
        Self {
            text,
            color,
            time,
            kind: ChatMessageKind::Player,
        }
    }

    /// Ligne de joueur (chat `<pseudo> …`), blanche.
    pub fn plain(text: impl Into<String>) -> Self {
        Self::new(text, None, Self::DEFAULT_TIME)
    }

    /// Ligne système blanche (info serveur, `/publish`…).
    pub fn system(text: impl Into<String>) -> Self {
        Self::plain(text).with_kind(ChatMessageKind::System)
    }

    /// Ligne système colorée (erreurs en rouge, infos en gris…).
    pub fn colored(text: impl Into<String>, color: Option<[f32; 3]>) -> Self {
        Self::new(text, color, Self::DEFAULT_TIME).with_kind(ChatMessageKind::System)
    }

    /// Ligne système à partir de segments colorés (composants texte).
    pub fn from_segments(segments: &[TextSegment], time: f32) -> Self {
        let text = components::to_legacy_string(segments);
        let color = segments.first().and_then(|s| s.color);
        Self {
            text,
            color,
            time,
            kind: ChatMessageKind::System,
        }
    }

    /// Change l'expéditeur (filtre `chatVisibility`).
    pub fn with_kind(mut self, kind: ChatMessageKind) -> Self {
        self.kind = kind;
        self
    }
}

/// Journal du chat : lignes colorées + vue « héritage » `(&String, f32)` pour
/// le rendu historique (`app/gui.rs`).
///
/// `chatDelay` (option « Chat Delay ») : quand il est non nul, `push` place la
/// ligne dans une file interne libérée par [`ChatLog::tick`] — appeler
/// `tick(dt)` à chaque frame (cf. en-tête du module).
#[derive(Clone, Default, Debug)]
pub struct ChatLog {
    lines: Vec<ChatLine>,
    /// Délai d'affichage (`options.chat.delay`), en secondes.
    chat_delay: f32,
    /// File des messages retardés : (temps restant, ligne).
    pending: Vec<(f32, ChatLine)>,
}

impl ChatLog {
    pub fn push(&mut self, line: ChatLine) {
        if self.chat_delay > 0.0 {
            self.pending.push((self.chat_delay, line));
        } else {
            self.lines.push(line);
        }
    }

    pub fn extend(&mut self, lines: impl IntoIterator<Item = ChatLine>) {
        for line in lines {
            self.push(line);
        }
    }

    /// `options.chat.delay` : délai avant affichage des nouveaux messages.
    pub fn set_chat_delay(&mut self, seconds: f32) {
        self.chat_delay = seconds.max(0.0);
    }

    pub fn chat_delay(&self) -> f32 {
        self.chat_delay
    }

    /// Libère les messages dont le délai est écoulé (`dt` en secondes).
    pub fn tick(&mut self, dt: f32) {
        if self.pending.is_empty() {
            return;
        }
        let mut still = Vec::new();
        for (remaining, line) in self.pending.drain(..) {
            let remaining = remaining - dt;
            if remaining <= 0.0 {
                self.lines.push(line);
            } else {
                still.push((remaining, line));
            }
        }
        self.pending = still;
    }

    /// Messages en attente de délai (`ChatDelay`).
    pub fn pending_len(&self) -> usize {
        self.pending.len()
    }

    /// Vue compatible avec l'ancien `Vec<(String, f32)>` : (texte, temps).
    ///
    /// C'est ce que consomme `app/gui.rs` (`.filter(|(_, t)| …).map(|(s, _)| s.clone())`).
    pub fn iter(&self) -> impl Iterator<Item = (&String, f32)> + '_ {
        self.lines.iter().map(|l| (&l.text, l.time))
    }

    pub fn lines(&self) -> &[ChatLine] {
        &self.lines
    }

    pub fn iter_mut(&mut self) -> impl Iterator<Item = &mut ChatLine> + '_ {
        self.lines.iter_mut()
    }

    pub fn retain(&mut self, f: impl FnMut(&ChatLine) -> bool) {
        self.lines.retain(f);
    }

    pub fn clear(&mut self) {
        self.lines.clear();
        self.pending.clear();
    }

    pub fn len(&self) -> usize {
        self.lines.len()
    }

    pub fn is_empty(&self) -> bool {
        self.lines.is_empty()
    }
}

// ─────────────────────────────── Options de chat ─────────────────────────────

/// Options de chat appliquées par le rendu (formules Vanilla 1.20.1).
///
/// Toutes les valeurs sont les valeurs brutes des sliders (0..1), sauf
/// `delay` (secondes) et `visibility` (cycle).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ChatOptions {
    /// `chatScale` (« Chat Text Size ») : échelle du bloc de messages.
    pub scale: f32,
    /// `chatWidth` (« Width ») : largeur du bloc.
    pub width: f32,
    /// `chatHeightFocused` (« Focused Height ») : lignes visibles, chat ouvert.
    pub height_focused: f32,
    /// `chatHeightUnfocused` (« Unfocused Height ») : lignes visibles, chat fermé.
    pub height_unfocused: f32,
    /// `chatLineSpacing` (« Line Spacing ») : hauteur de ligne.
    pub line_spacing: f32,
    /// `chatOpacity` (« Chat Text Opacity ») : opacité du texte.
    pub opacity: f32,
    /// `textBackgroundOpacity` : opacité du fond des messages.
    pub text_background_opacity: f32,
    /// `backgroundForChatOnly` : « Text Background: Chat » (true) / « Everywhere ».
    pub background_for_chat_only: bool,
    /// `chatVisibility` : filtrage joueur / système.
    pub visibility: ChatVisibility,
    /// `chatColors` : codes `§` interprétés (sinon tout est blanc).
    pub colors: bool,
    /// `chatLinks` : les URL sont soulignées.
    pub links: bool,
    /// `chatLinksPrompt` : confirmation avant ouverture d'un lien (hors rendu).
    pub links_prompt: bool,
    /// `chatDelay` : délai d'affichage des nouveaux messages (secondes).
    pub delay: f32,
}

impl Default for ChatOptions {
    /// Valeurs par défaut Vanilla 1.20.1 (repli hors `OptionsState`).
    fn default() -> Self {
        Self {
            scale: 1.0,
            width: 1.0,
            height_focused: 1.0,
            height_unfocused: 0.4375,
            line_spacing: 0.0,
            opacity: 1.0,
            text_background_opacity: 0.5,
            background_for_chat_only: true,
            visibility: ChatVisibility::Full,
            colors: true,
            links: true,
            links_prompt: true,
            delay: 0.0,
        }
    }
}

impl ChatOptions {
    /// Lit l'état persistant des options de l'application (`OptionsState`).
    ///
    /// À utiliser côté `app/gui.rs` / `app/keyboard.rs` :
    /// `ChatOptions::from_options(&self.opts)`.
    pub fn from_options(s: &crate::options::OptionsState) -> Self {
        use crate::options::Opt;
        Self {
            scale: s.get(Opt::ChatScale) as f32,
            width: s.get(Opt::ChatWidth) as f32,
            height_focused: s.get(Opt::ChatHeightFocused) as f32,
            height_unfocused: s.get(Opt::ChatHeightUnfocused) as f32,
            line_spacing: s.get(Opt::ChatLineSpacing) as f32,
            opacity: s.get(Opt::ChatOpacity) as f32,
            text_background_opacity: s.get(Opt::TextBackgroundOpacity) as f32,
            // Cycle `["Chat", "Everywhere"]` : index 0 = « Chat ».
            background_for_chat_only: s.index(Opt::BackgroundForChatOnly) == 0,
            visibility: ChatVisibility::from_index(s.index(Opt::ChatVisibility)),
            colors: s.index(Opt::ChatColors) == 1,
            links: s.index(Opt::ChatLinks) == 1,
            links_prompt: s.index(Opt::ChatLinksPrompt) == 1,
            delay: s.get(Opt::ChatDelay) as f32,
        }
    }

    /// Alpha du texte des messages : `(chatOpacity * 0.9 + 0.1) * fade`.
    pub fn message_text_alpha(&self, fade: f32) -> f32 {
        fade * (self.opacity * 0.9 + 0.1)
    }

    /// Alpha du fond des messages : `textBackgroundOpacity * fade`.
    pub fn message_bg_alpha(&self, fade: f32) -> f32 {
        fade * self.text_background_opacity
    }

    /// Alpha du fond de la zone de saisie : `Options.getBackgroundOpacity(0.5F)`
    /// (`getBackgroundColor(Integer.MIN_VALUE)`, RGB noir).
    pub fn input_bg_alpha(&self) -> f32 {
        if self.background_for_chat_only {
            0.5
        } else {
            self.text_background_opacity
        }
    }

    /// « Prompt on Links » : une confirmation (`ConfirmLinkScreen`) est requise
    /// avant d'ouvrir un lien. L'ouverture elle-même n'est pas câblée ici.
    pub fn link_prompt_required(&self) -> bool {
        self.links && self.links_prompt
    }
}

// ──────────────────────────────── Géométrie ──────────────────────────────────

/// `ChatComponent.getWidth(chatWidth)` = `floor(chatWidth * 280 + 40)` (unités GUI).
pub fn chat_width(width_pct: f32) -> f32 {
    (width_pct * 280.0 + 40.0).floor()
}

/// `ChatComponent.getHeight(chatHeight)` = `floor(chatHeight * 160 + 20)`.
pub fn chat_height(height_pct: f32) -> f32 {
    (height_pct * 160.0 + 20.0).floor()
}

/// `ChatComponent.getLinesPerPage()` = `getHeight() / 9` (division entière).
pub fn lines_per_page(height_pct: f32) -> usize {
    (chat_height(height_pct.clamp(0.0, 1.0)) / 9.0) as usize
}

/// `ChatComponent.getLineHeight()` = `(int)(9 * (chatLineSpacing + 1))`.
pub fn line_height(spacing: f32) -> f32 {
    (9.0 * (spacing.max(0.0) + 1.0)).floor()
}

/// Géométrie du bloc de messages, en unités « chat » (avant `scale * chatScale`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ChatGeometry {
    /// Largeur du bloc (`getWidth`).
    pub width: f32,
    /// Bas du bloc de messages : `i1 = floor((gh - 40) / chatScale)`.
    pub bottom: f32,
    /// Hauteur d'une ligne (`getLineHeight`).
    pub line_height: f32,
    /// Lignes par page (`getLinesPerPage`, hauteur focalisée ou non).
    pub page: usize,
    /// Lignes réellement affichables : `min(page, floor(bottom / line_height))`.
    pub max_visible: usize,
    /// Échelle du chat (`chatScale`), bornée à [0, 1].
    pub scale: f32,
}

/// Calcule la géométrie pour une fenêtre GUI de hauteur `gh`.
///
/// `focused` sélectionne `chatHeightFocused` (chat ouvert) ou
/// `chatHeightUnfocused` (chat fermé).
pub fn chat_geometry(gh: f32, focused: bool, opts: &ChatOptions) -> ChatGeometry {
    let scale = opts.scale.clamp(0.0, 1.0);
    let width = chat_width(opts.width.clamp(0.0, 1.0));
    let lh = line_height(opts.line_spacing);
    let height_pct = if focused {
        opts.height_focused
    } else {
        opts.height_unfocused
    };
    let page = lines_per_page(height_pct);
    let (bottom, max_visible) = if scale <= 0.0 {
        // chatScale = 0 : bloc invisible (la pose Vanilla est dégénérée).
        (0.0, 0)
    } else {
        let bottom = ((gh - BOTTOM_MARGIN) / scale).floor();
        let fit = if bottom > 0.0 {
            (bottom / lh) as usize
        } else {
            0
        };
        (bottom, page.min(fit))
    };
    ChatGeometry {
        width,
        bottom,
        line_height: lh,
        page,
        max_visible,
        scale,
    }
}

/// Nombre de lignes de message affichables (chat focalisé, options par défaut) :
/// compatibilité historique (`getLinesPerPage()` borné par la fenêtre).
pub fn visible_line_count(gh: f32) -> usize {
    chat_geometry(gh, true, &ChatOptions::default()).max_visible
}

/// Rectangle de l'`EditBox` de saisie (pixels) : `ChatScreen.init`
/// `new EditBox(font, 4, height - 12, width - 4, 12)`.
pub fn chat_input_rect(gw: f32, gh: f32, scale: f32) -> [f32; 4] {
    [
        4.0 * scale,
        (gh - 12.0) * scale,
        (gw - 4.0) * scale,
        12.0 * scale,
    ]
}

/// Fond du bandeau de saisie (pixels) : `ChatScreen.render`
/// `fill(2, height - 14, width - 2, height - 2)`.
fn chat_input_bg_rect(gw: f32, gh: f32, scale: f32) -> [f32; 4] {
    [
        2.0 * scale,
        (gh - 14.0) * scale,
        (gw - 4.0) * scale,
        12.0 * scale,
    ]
}

// ─────────────────────────────── Filtrage ────────────────────────────────────

/// Lignes visibles selon `chatVisibility` (et non expirées) :
/// Full = tout, System = « Commands Only » (système seul), Hidden = rien.
pub fn filter_messages<'a>(lines: &'a [ChatLine], visibility: ChatVisibility) -> Vec<&'a ChatLine> {
    lines
        .iter()
        .filter(|l| l.time > 0.0)
        .filter(|l| match visibility {
            ChatVisibility::Full => true,
            ChatVisibility::System => l.kind == ChatMessageKind::System,
            ChatVisibility::Hidden => false,
        })
        .collect()
}

// ─────────────────────────────── Défilement ──────────────────────────────────

/// Nombre maximal de lignes défilables : `max(0, total - page)`.
pub fn chat_scroll_max(total: usize, page: usize) -> usize {
    total.saturating_sub(page)
}

/// `ChatComponent.scrollChat(delta)` : `delta > 0` remonte dans l'historique.
///
/// Bornes `[0, total - page]` ; revenir en bas (`scroll == 0`) éteint
/// l'indicateur « nouveau message ».
pub fn scroll_chat(scroll: &mut usize, unread: &mut bool, delta: i32, total: usize, page: usize) {
    let max = chat_scroll_max(total, page) as i32;
    *scroll = ((*scroll as i32 + delta).clamp(0, max)).max(0) as usize;
    if *scroll == 0 {
        *unread = false;
    }
}

/// `ChatComponent.resetChatScroll()` : retour en bas + indicateur éteint.
///
/// À appeler à la fermeture du chat (`ChatScreen.onClose`).
pub fn reset_chat_scroll(scroll: &mut usize, unread: &mut bool) {
    *scroll = 0;
    *unread = false;
}

/// Début de l'historique (touche Home).
pub fn scroll_to_top(scroll: &mut usize, unread: &mut bool, total: usize, page: usize) {
    scroll_chat(scroll, unread, i32::MAX, total, page);
}

/// `ChatScreen.keyPressed` : PageUp/PageDown défilent d'une page moins une ligne.
pub fn page_scroll_delta(page: usize) -> i32 {
    (page as i32 - 1).max(1)
}

/// `ChatComponent.addMessage` : un message arrivé pendant que le joueur est
/// remonté dans l'historique allume l'indicateur (barre rouge 0xCC3333).
pub fn notify_new_message(scroll: usize, unread: &mut bool) {
    if scroll > 0 {
        *unread = true;
    }
}

// ───────────────────────────── Curseur de saisie ─────────────────────────────

/// `EditBox` : curseur visible une phase sur deux à [`CURSOR_BLINK_HZ`].
pub fn cursor_visible(t: f32) -> bool {
    (t * CURSOR_BLINK_HZ).rem_euclid(2.0) < 1.0
}

/// Décalage X du curseur (px) : après le texte saisi (`measure` = largeur px).
pub fn chat_cursor_x(x0: f32, input: &str, measure: impl Fn(&str) -> f32) -> f32 {
    x0 + measure(input)
}

// ─────────────────────────────── Wraps ───────────────────────────────────────

/// Découpe un texte « legacy » (`§`) en lignes visuelles ≤ `max_width`.
///
/// - `measure` mesure la largeur d'un texte **sans codes** (unités GUI) ;
/// - coupe à l'espace qui précède le débordement, sinon au milieu du mot
///   (comme `Font.split`) ;
/// - chaque ligne de continuation ré-émet le code couleur actif pour rester
///   autonome (`§c…`, `§r` si nécessaire).
pub fn wrap_legacy_line(text: &str, max_width: f32, measure: impl Fn(&str) -> f32) -> Vec<String> {
    let glyphs = legacy_chars(text);
    if glyphs.is_empty() {
        return vec![String::new()];
    }
    let has_codes = text.contains('\u{00A7}');
    let char_w = |ch: char| {
        let mut buf = [0u8; 4];
        measure(ch.encode_utf8(&mut buf))
    };
    let mut out = Vec::new();
    let mut i = 0usize;
    while i < glyphs.len() {
        // Un saut de ligne ne commence pas par des espaces.
        while i < glyphs.len() && glyphs[i].0 == ' ' {
            i += 1;
        }
        if i >= glyphs.len() {
            break;
        }
        let mut width = 0.0;
        let mut last_space: Option<usize> = None;
        let mut j = i;
        while j < glyphs.len() {
            let adv = char_w(glyphs[j].0);
            if width + adv > max_width && j > i {
                break;
            }
            width += adv;
            if glyphs[j].0 == ' ' {
                last_space = Some(j);
            }
            j += 1;
        }
        let (end, next) = if j >= glyphs.len() {
            (glyphs.len(), glyphs.len())
        } else if let Some(sp) = last_space {
            if sp > i {
                (sp, sp + 1)
            } else {
                (j, j)
            }
        } else {
            (j, j)
        };
        let end = end.max(i + 1);
        let mut piece = String::new();
        match glyphs[i].1 {
            Some(c) => piece.push_str(&components::legacy_code(c)),
            None if has_codes && i > 0 => piece.push_str("\u{00A7}r"),
            None => {}
        }
        for (ch, _) in &glyphs[i..end] {
            piece.push(*ch);
        }
        out.push(piece);
        i = next.max(end).min(glyphs.len());
    }
    out
}

/// Décode un texte legacy en glyphes `(char, couleur)` — codes `§` consommés.
fn legacy_chars(text: &str) -> Vec<(char, Option<[f32; 3]>)> {
    let mut out = Vec::new();
    for span in parse_legacy_spans(text) {
        for ch in span.text.chars() {
            out.push((ch, span.color));
        }
    }
    out
}

/// Largeur (px) d'un texte legacy : somme des segments hors codes `§`.
fn legacy_text_width(gui: &GuiRenderer, text: &str, scale: f32) -> f32 {
    parse_legacy_spans(text)
        .iter()
        .map(|s| gui.text_width(&s.text, scale))
        .sum()
}

/// Lignes visuelles (après wraps) du journal pour les options données.
///
/// Utilisé pour les bornes du défilement côté `app/**`
/// (`scroll_chat(..., total = visual_line_count(...), ...)`).
pub fn visual_line_count(gui: &GuiRenderer, lines: &[ChatLine], opts: &ChatOptions) -> usize {
    let filtered = filter_messages(lines, opts.visibility);
    expand_visual(gui, &filtered, chat_width(opts.width.clamp(0.0, 1.0))).len()
}

/// Bornes de défilement `(total, page)` pour une fenêtre GUI de hauteur `gh`.
///
/// Raccourci de câblage :
/// `let (total, page) = chatscreen::chat_scroll_bounds(&renderer.gui,
/// self.chat_messages.lines(), gh, &opts);`
pub fn chat_scroll_bounds(
    gui: &GuiRenderer,
    lines: &[ChatLine],
    gh: f32,
    opts: &ChatOptions,
) -> (usize, usize) {
    (
        visual_line_count(gui, lines, opts),
        chat_geometry(gh, true, opts).max_visible,
    )
}

/// Étend des lignes de journal en lignes visuelles (`Cow` : emprunt quand la
/// ligne tient dans la largeur du bloc).
fn expand_visual<'a>(
    gui: &GuiRenderer,
    lines: &[&'a ChatLine],
    max_width: f32,
) -> Vec<(Cow<'a, str>, f32)> {
    let mut out = Vec::new();
    for &l in lines {
        if legacy_text_width(gui, &l.text, 1.0) <= max_width {
            out.push((Cow::Borrowed(l.text.as_str()), l.time));
        } else {
            for piece in wrap_legacy_line(&l.text, max_width, |s| gui.text_width(s, 1.0)) {
                out.push((Cow::Owned(piece), l.time));
            }
        }
    }
    out
}

// ─────────────────────────────── Rendu ───────────────────────────────────────

/// URL simple (`http://` / `https://`) — `options.chat.links` souligne les liens.
pub fn is_web_link(word: &str) -> bool {
    word.starts_with("http://") || word.starts_with("https://")
}

/// Souligne les URL d'un segment sans codes (`options.chat.links`).
fn underline_links(
    gui: &mut GuiRenderer,
    text: &str,
    x: f32,
    y: f32,
    font_scale: f32,
    color: [f32; 4],
) {
    let bytes = text.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i].is_ascii_whitespace() {
            i += 1;
            continue;
        }
        let start = i;
        while i < bytes.len() && !bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        let word = &text[start..i];
        if is_web_link(word) {
            let px = x + gui.text_width(&text[..start], font_scale);
            let w = gui.text_width(word, font_scale);
            gui.draw_rect([px, y + 8.0 * font_scale, w, font_scale.max(1.0)], color);
        }
    }
}

/// Dessine une ligne colorée : segments `§` côte à côte, largeur par glyphe.
///
/// `colors = false` (`chatColors`) force le blanc ; `links` souligne les URL.
fn draw_line(
    gui: &mut GuiRenderer,
    text: &str,
    x: f32,
    y: f32,
    font_scale: f32,
    alpha: f32,
    colors: bool,
    links: bool,
) {
    if alpha <= 0.0 {
        return;
    }
    let mut cursor = x;
    for span in parse_legacy_spans(text) {
        let c = if colors {
            span.color.unwrap_or(DEFAULT_TEXT)
        } else {
            DEFAULT_TEXT
        };
        if links {
            underline_links(
                gui,
                &span.text,
                cursor,
                y,
                font_scale,
                [c[0], c[1], c[2], alpha],
            );
        }
        gui.draw_text(&span.text, cursor, y, font_scale, [c[0], c[1], c[2], alpha]);
        cursor += gui.text_width(&span.text, font_scale);
    }
}

/// Cible cliquable d'un lien web dans l'overlay de chat (`ChatScreen.mouseClicked`
/// → `Screen.handleComponentClicked` avec `ClickEvent.Action.OPEN_URL`).
///
/// Reproduit la géométrie exacte du rendu ([`draw_chat_screen_with_options`]) :
/// mêmes lignes visuelles (filtrage `chatVisibility`, wraps), même défilement
/// borné, même échelle `scale × chatScale`, même origine `(4, i4 - 8 - 4×spacing)`.
/// Un clic sur un mot `http://` / `https://` souligné par `options.chat.links`
/// renvoie son URL ; sinon `None`. `links = false` désactive la détection,
/// comme `Screen.handleComponentClicked` (`if (!options.chatLinks().get())`).
#[allow(clippy::too_many_arguments)]
pub fn chat_link_at_with<F>(
    measure: F,
    scale: f32,
    gh: f32,
    lines: &[ChatLine],
    scroll: usize,
    chat_open: bool,
    opts: &ChatOptions,
    mx: f32,
    my: f32,
) -> Option<String>
where
    F: Fn(&str, f32) -> f32,
{
    if !opts.links {
        return None;
    }
    let geo = chat_geometry(gh, chat_open, opts);
    if geo.scale <= 0.0 || geo.max_visible == 0 {
        return None;
    }
    let filtered = filter_messages(lines, opts.visibility);
    // Mêmes lignes visuelles que `expand_visual`, avec la mesure fournie.
    let visual: Vec<Cow<'_, str>> = {
        let mut out = Vec::new();
        for l in &filtered {
            let width_unit: f32 = parse_legacy_spans(&l.text)
                .iter()
                .map(|seg| measure(&seg.text, 1.0))
                .sum();
            if width_unit <= geo.width {
                out.push(Cow::Borrowed(l.text.as_str()));
            } else {
                for piece in
                    wrap_legacy_line(&l.text, geo.width, |s| measure(s, 1.0))
                {
                    out.push(Cow::Owned(piece));
                }
            }
        }
        out
    };
    let total = visual.len();
    let page = geo.max_visible;
    let max_scroll = chat_scroll_max(total, page);
    let scroll = if chat_open { scroll.min(max_scroll) } else { 0 };
    let end = total.saturating_sub(scroll);
    let start = end.saturating_sub(page);
    let fs = scale * geo.scale;
    let spacing = opts.line_spacing.max(0.0);
    for (j, text) in visual[start..end].iter().rev().enumerate() {
        let i4 = geo.bottom - j as f32 * geo.line_height;
        let top = (i4 - 8.0 - 4.0 * spacing) * fs;
        if my < top || my >= top + 9.0 * fs {
            continue;
        }
        let mut cursor = CHAT_OFFSET_X * fs;
        for span in parse_legacy_spans(text) {
            let bytes = span.text.as_bytes();
            let mut i = 0usize;
            while i < bytes.len() {
                if bytes[i].is_ascii_whitespace() {
                    i += 1;
                    continue;
                }
                let word_start = i;
                while i < bytes.len() && !bytes[i].is_ascii_whitespace() {
                    i += 1;
                }
                let word = &span.text[word_start..i];
                if is_web_link(word) {
                    let px = cursor + measure(&span.text[..word_start], fs);
                    let w = measure(word, fs);
                    if mx >= px && mx < px + w {
                        return Some(word.to_string());
                    }
                }
            }
            cursor += measure(&span.text, fs);
        }
    }
    None
}

/// Variante de [`chat_link_at_with`] mesurant avec `gui.text_width`.
#[allow(clippy::too_many_arguments)]
pub fn chat_link_at(
    gui: &GuiRenderer,
    scale: f32,
    gh: f32,
    lines: &[ChatLine],
    scroll: usize,
    chat_open: bool,
    opts: &ChatOptions,
    mx: f32,
    my: f32,
) -> Option<String> {
    chat_link_at_with(
        |s, fs| gui.text_width(s, fs),
        scale,
        gh,
        lines,
        scroll,
        chat_open,
        opts,
        mx,
        my,
    )
}

/// Dessine l'overlay de chat avec les options Vanilla : messages empilés en bas
/// (filtre `chatVisibility`, wraps, `chatScale`/`chatWidth`/`chatHeight`,
/// `chatLineSpacing`, opacités, `chatColors`, `chatLinks`) + défilement +
/// (si ouvert) la ligne de saisie et son curseur clignotant.
///
/// **Signature à câbler depuis `app/gui.rs`** (remplace `draw_chat_screen`) :
/// - `scale` : échelle GUI (`menu::gui_scale`) ;
/// - `lines` : journal complet (`ChatLog::lines()`) — le filtrage `time > 0` et
///   `chatVisibility` est fait ici ;
/// - `input` / `chat_open` : saisie et focus ;
/// - `scroll` : lignes remontées (0 = en bas) — voir [`scroll_chat`] ;
/// - `unread` : `newMessageSinceScroll` (barre rouge) ;
/// - `blink_time` : temps continu en secondes (clignotement du curseur) ;
/// - `opts` : `ChatOptions::from_options(&self.opts)`.
#[allow(clippy::too_many_arguments)]
pub fn draw_chat_screen_with_options(
    gui: &mut GuiRenderer,
    scale: f32,
    lines: &[ChatLine],
    input: &str,
    chat_open: bool,
    scroll: usize,
    unread: bool,
    blink_time: f32,
    opts: &ChatOptions,
) {
    let (sw, sh) = gui.screen;
    let gw = sw / scale;
    let gh = sh / scale;
    let geo = chat_geometry(gh, chat_open, opts);

    // ── Messages (ChatComponent.render) ──
    if geo.scale > 0.0 {
        let filtered = filter_messages(lines, opts.visibility);
        let visual: Vec<(Cow<str>, f32)> = {
            let g: &GuiRenderer = gui;
            expand_visual(g, &filtered, geo.width)
        };
        let total = visual.len();
        let page = geo.max_visible;
        let max_scroll = chat_scroll_max(total, page);
        // Fermé : toujours en bas (le câblage remet `scroll` à zéro à la fermeture).
        let scroll = if chat_open { scroll.min(max_scroll) } else { 0 };
        let end = total.saturating_sub(scroll);
        let start = end.saturating_sub(page);
        let fs = scale * geo.scale; // échelle des glyphes (pixels)
        let spacing = opts.line_spacing.max(0.0);
        for (j, (text, time)) in visual[start..end].iter().rev().enumerate() {
            let i4 = geo.bottom - j as f32 * geo.line_height;
            let fade = if chat_open { 1.0 } else { time.clamp(0.0, 1.0) };
            gui.draw_rect(
                [
                    0.0,
                    (i4 - geo.line_height) * fs,
                    (geo.width + 12.0) * fs,
                    geo.line_height * fs,
                ],
                [0.0, 0.0, 0.0, opts.message_bg_alpha(fade)],
            );
            draw_line(
                gui,
                text,
                CHAT_OFFSET_X * fs,
                (i4 - 8.0 - 4.0 * spacing) * fs,
                fs,
                opts.message_text_alpha(fade),
                opts.colors,
                opts.links,
            );
        }

        // ── Barre de défilement (focalisé uniquement, si plus de lignes que la page) ──
        if chat_open && page > 0 && total > page {
            let total_h = total as f32 * geo.line_height;
            let page_h = page as f32 * geo.line_height;
            let bar_h = page_h * page_h / total_h;
            let frac = if max_scroll > 0 {
                scroll as f32 / max_scroll as f32
            } else {
                0.0
            };
            let travel = (page_h - bar_h).max(0.0);
            let bar_bottom = geo.bottom - frac * travel;
            let alpha = if scroll > 0 {
                170.0 / 255.0
            } else {
                96.0 / 255.0
            };
            // 0xCC3333 : nouveau message depuis le défilement ; 0x3333AA sinon.
            let color = if unread {
                [0.8, 0.2, 0.2, alpha]
            } else {
                [0.2, 0.2, 0.667, alpha]
            };
            let x = (geo.width + 8.0) * fs;
            gui.draw_rect([x, (bar_bottom - bar_h) * fs, 2.0 * fs, bar_h * fs], color);
            // Surbrillance 1 px (13421772 = 0xCCCCCC) juste à droite de la barre.
            gui.draw_rect(
                [x + fs, (bar_bottom - bar_h) * fs, fs, bar_h * fs],
                [0.8, 0.8, 0.8, alpha],
            );
        }
    }

    // ── Ligne de saisie (ChatScreen.render + EditBox non bordé) ──
    // Aucun placeholder dessiné : Vanilla ne fournit `chat.editBox` qu'à la
    // narration, l'EditBox affiche uniquement le texte saisi + le curseur.
    if chat_open {
        gui.draw_rect(
            chat_input_bg_rect(gw, gh, scale),
            [0.0, 0.0, 0.0, opts.input_bg_alpha()],
        );
        let r = chat_input_rect(gw, gh, scale);
        gui.draw_text(input, r[0], r[1], scale, EDIT_TEXT);
        if cursor_visible(blink_time) {
            let cx = chat_cursor_x(r[0], input, |s| gui.text_width(s, scale));
            gui.draw_text("_", cx, r[1], scale, EDIT_TEXT);
        }
    }
}

/// Compatibilité : ancienne signature `&[String]` (appelée par `app/gui.rs`).
///
/// Lignes de joueur, options Vanilla par défaut, scroll 0, curseur visible
/// (`blink_time = 0`). Les nouveaux appels doivent utiliser
/// [`draw_chat_screen_with_options`].
pub fn draw_chat_screen(
    gui: &mut GuiRenderer,
    scale: f32,
    messages: &[String],
    input: &str,
    chat_open: bool,
    indicator: bool,
) {
    let lines: Vec<ChatLine> = messages
        .iter()
        .map(|s| ChatLine::plain(s.clone()))
        .collect();
    draw_chat_screen_with_options(
        gui,
        scale,
        &lines,
        input,
        chat_open,
        0,
        indicator,
        0.0,
        &ChatOptions::default(),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    fn opts() -> ChatOptions {
        ChatOptions::default()
    }

    // ── Géométrie (chatHeightFocused/Unfocused, chatWidth, chatScale, spacing) ──

    #[test]
    fn lignes_par_page_focused_unfocused() {
        // getLinesPerPage = getHeight(pct)/9 avec getHeight = floor(pct*160+20).
        assert_eq!(lines_per_page(1.0), 20);
        assert_eq!(lines_per_page(0.4375), 10);
        assert_eq!(lines_per_page(0.5), 11);
        assert_eq!(lines_per_page(0.0), 2); // getHeight(0) = 20 → 20/9
        let o = opts();
        assert_eq!(chat_geometry(400.0, true, &o).page, 20);
        assert_eq!(chat_geometry(400.0, false, &o).page, 10);
        assert_eq!(chat_geometry(400.0, true, &o).max_visible, 20);
        assert_eq!(chat_geometry(400.0, false, &o).max_visible, 10);
        // Hauteur focalisée réduite (50 %) : 11 lignes.
        let mut o2 = o;
        o2.height_focused = 0.5;
        assert_eq!(chat_geometry(400.0, true, &o2).max_visible, 11);
        // Fenêtre courte : borné par la place disponible (i1 / lineHeight).
        assert_eq!(chat_geometry(140.0, true, &o).max_visible, 11);
        assert_eq!(chat_geometry(40.0, true, &o).max_visible, 0);
    }

    #[test]
    fn largeur_selon_chat_width() {
        // getWidth = floor(chatWidth * 280 + 40).
        assert_eq!(chat_width(1.0), 320.0);
        assert_eq!(chat_width(0.5), 180.0);
        assert_eq!(chat_width(0.0), 40.0);
        let mut o = opts();
        o.width = 0.5;
        assert_eq!(chat_geometry(400.0, true, &o).width, 180.0);
        o.width = 0.0;
        assert_eq!(chat_geometry(400.0, true, &o).width, 40.0);
    }

    #[test]
    fn echelle_du_chat_appliquee() {
        let mut o = opts();
        o.scale = 0.5;
        let g = chat_geometry(400.0, true, &o);
        // i1 = floor((height - 40) / chatScale) = floor(360 / 0.5).
        assert_eq!(g.bottom, 720.0);
        assert_eq!(g.scale, 0.5);
        assert_eq!(g.max_visible, 20);
        // chatScale = 0 : bloc invisible.
        o.scale = 0.0;
        let g = chat_geometry(400.0, true, &o);
        assert_eq!(g.bottom, 0.0);
        assert_eq!(g.max_visible, 0);
        // Échelle bornée à 1 (slider 0..1).
        o.scale = 2.0;
        assert_eq!(chat_geometry(400.0, true, &o).scale, 1.0);
    }

    #[test]
    fn espacement_de_lignes() {
        // getLineHeight = (int)(9 * (chatLineSpacing + 1)).
        assert_eq!(line_height(0.0), 9.0);
        assert_eq!(line_height(0.5), 13.0); // floor(13.5)
        assert_eq!(line_height(1.0), 18.0);
        let mut o = opts();
        o.line_spacing = 1.0;
        let g = chat_geometry(400.0, true, &o);
        assert_eq!(g.line_height, 18.0);
        assert_eq!(g.max_visible, 20); // floor(360 / 18) = 20
    }

    #[test]
    fn visible_line_count_bounds() {
        // Plafond du chat focalisé : getHeight(1.0)/9 = 180/9 = 20.
        assert_eq!(visible_line_count(400.0), 20);
        assert_eq!(visible_line_count(240.0), 20); // fenêtre GUI minimale : 20 lignes tiennent
                                                   // Petites fenêtres : borné par floor((gh - 40) / 9).
        assert_eq!(visible_line_count(140.0), 11);
        assert_eq!(visible_line_count(40.0), 0);
    }

    // ── Visibilité ──

    #[test]
    fn filtrage_par_visibilite() {
        let player = ChatLine::plain("<Joueur> salut");
        let sys = ChatLine::system("Teleported to 0, 64, 0");
        let mut expired = ChatLine::plain("vieux");
        expired.time = 0.0;
        let lines = vec![player, sys, expired];
        assert_eq!(filter_messages(&lines, ChatVisibility::Full).len(), 2);
        let sys_only = filter_messages(&lines, ChatVisibility::System);
        assert_eq!(sys_only.len(), 1);
        assert_eq!(sys_only[0].kind, ChatMessageKind::System);
        assert!(filter_messages(&lines, ChatVisibility::Hidden).is_empty());
        // Index du cycle d'options.
        assert_eq!(ChatVisibility::from_index(0), ChatVisibility::Full);
        assert_eq!(ChatVisibility::from_index(1), ChatVisibility::System);
        assert_eq!(ChatVisibility::from_index(2), ChatVisibility::Hidden);
        assert_eq!(ChatVisibility::from_index(9), ChatVisibility::Full);
    }

    // ── Défilement ──

    #[test]
    fn bornes_du_scroll() {
        let mut scroll = 0usize;
        let mut unread = false;
        assert_eq!(chat_scroll_max(30, 20), 10);
        assert_eq!(chat_scroll_max(5, 20), 0);
        scroll_chat(&mut scroll, &mut unread, 5, 30, 20);
        assert_eq!(scroll, 5);
        scroll_chat(&mut scroll, &mut unread, 50, 30, 20);
        assert_eq!(scroll, 10, "borné à total - page");
        notify_new_message(scroll, &mut unread);
        assert!(unread);
        scroll_chat(&mut scroll, &mut unread, -1, 30, 20);
        assert_eq!(scroll, 9);
        assert!(unread, "encore remonté : indicateur conservé");
        scroll_chat(&mut scroll, &mut unread, -100, 30, 20);
        assert_eq!(scroll, 0);
        assert!(!unread, "retour en bas : indicateur éteint");
        // Rien à défiler quand tout tient à l'écran.
        scroll_chat(&mut scroll, &mut unread, 3, 5, 20);
        assert_eq!(scroll, 0);
        // Home / End.
        scroll_to_top(&mut scroll, &mut unread, 30, 20);
        assert_eq!(scroll, 10);
        assert!(!unread, "notify non appelé : indicateur inchangé");
        reset_chat_scroll(&mut scroll, &mut unread);
        assert_eq!(scroll, 0);
        // PageUp/PageDown : page - 1 lignes (Vanilla).
        assert_eq!(page_scroll_delta(20), 19);
        assert_eq!(page_scroll_delta(0), 1);
    }

    // ── Curseur ──

    #[test]
    fn curseur_clignotant() {
        // 6 Hz : une phase d'une seconde divisée par 6 (visible / caché).
        assert!(cursor_visible(0.0));
        assert!(cursor_visible(0.1)); // 0.6 < 1
        assert!(!cursor_visible(1.0 / CURSOR_BLINK_HZ)); // phase 1 → éteint
        assert!(!cursor_visible(0.2)); // 1.2 % 2 = 1.2
        assert!(cursor_visible(1.0 / 3.0)); // 2.0 % 2 = 0
                                            // Position : après la largeur du texte saisi.
        assert_eq!(chat_cursor_x(4.0, "", |_| 0.0), 4.0);
        assert_eq!(chat_cursor_x(4.0, "abc", |s| s.len() as f32 * 7.0), 25.0);
    }

    // ── Wraps ──

    #[test]
    fn wrap_des_lignes_longues() {
        let w = |s: &str| s.chars().count() as f32; // 1 unité par glyphe
        assert_eq!(
            wrap_legacy_line("hello world foo", 5.0, w),
            vec!["hello", "world", "foo"]
        );
        assert_eq!(
            wrap_legacy_line("abcdefgh", 3.0, w),
            vec!["abc", "def", "gh"]
        );
        assert_eq!(wrap_legacy_line("", 10.0, w), vec![""]);
        // Tout tient : une seule ligne, codes conservés.
        assert_eq!(
            wrap_legacy_line("\u{00A7}asalut", 100.0, w),
            vec!["\u{00A7}asalut"]
        );
        // Les couleurs sont ré-émises sur les lignes de continuation.
        let pieces = wrap_legacy_line("\u{00A7}cErreur tres longue", 6.0, w);
        assert_eq!(pieces[0], "\u{00A7}cErreur");
        assert_eq!(pieces[1], "\u{00A7}ctres");
        assert_eq!(pieces[2], "\u{00A7}clongue");
        // Texte sans code coupé : pas de `§r` parasite en tête de continuation.
        assert_eq!(wrap_legacy_line("aaa bbb", 3.0, w), vec!["aaa", "bbb"]);
    }

    #[test]
    fn detection_des_liens() {
        assert!(is_web_link("https://example.com"));
        assert!(is_web_link("http://x"));
        assert!(!is_web_link("ftp://example.com"));
        assert!(!is_web_link("example.com"));
        assert!(!is_web_link("https:/"));
    }

    // ── Opacités ──

    #[test]
    fn alpha_du_fond_et_du_texte() {
        let o = opts();
        assert!((o.message_text_alpha(1.0) - 1.0).abs() < 1e-6); // 0.9 + 0.1
        assert!((o.message_bg_alpha(1.0) - 0.5).abs() < 1e-6);
        assert!((o.input_bg_alpha() - 0.5).abs() < 1e-6);
        let mut o2 = o;
        o2.text_background_opacity = 0.2;
        o2.background_for_chat_only = false;
        assert!((o2.input_bg_alpha() - 0.2).abs() < 1e-6);
        assert!((o2.message_bg_alpha(0.5) - 0.1).abs() < 1e-6);
        o2.background_for_chat_only = true;
        assert!((o2.input_bg_alpha() - 0.5).abs() < 1e-6);
        o2.opacity = 0.0;
        assert!((o2.message_text_alpha(1.0) - 0.1).abs() < 1e-6);
    }

    // ── Lignes / journal ──

    #[test]
    fn chatline_et_segments() {
        let segs = vec![
            TextSegment::new("Erreur", Some(components::RED)),
            TextSegment::new(" suite", None),
        ];
        let line = ChatLine::from_segments(&segs, 5.0);
        assert_eq!(line.text, "\u{00A7}cErreur\u{00A7}r suite");
        assert_eq!(line.color, Some(components::RED));
        assert_eq!(line.time, 5.0);
        assert_eq!(line.kind, ChatMessageKind::System);
        // `plain` : aucun code, expéditeur joueur.
        assert_eq!(ChatLine::plain("salut").text, "salut");
        assert_eq!(ChatLine::plain("salut").color, None);
        assert_eq!(ChatLine::plain("salut").kind, ChatMessageKind::Player);
        // `system` : ligne système.
        assert_eq!(ChatLine::system("ok").kind, ChatMessageKind::System);
        // `with_kind` change l'expéditeur.
        assert_eq!(
            ChatLine::plain("x").with_kind(ChatMessageKind::System).kind,
            ChatMessageKind::System
        );
    }

    #[test]
    fn chatlog_iter_compat_avec_gui() {
        // Reproduit l'expression exacte de `app/gui.rs` (compat type).
        let mut log = ChatLog::default();
        log.push(ChatLine::colored("erreur", Some(components::RED)));
        log.push(ChatLine::plain("ok"));
        let mut zero = ChatLine::plain("expire");
        zero.time = 0.0;
        log.push(zero);
        let visible: Vec<String> = log
            .iter()
            .filter(|(_, t)| *t > 0.0)
            .map(|(s, _)| s.clone())
            .collect();
        assert_eq!(
            visible,
            vec!["\u{00A7}cerreur".to_string(), "ok".to_string()]
        );

        // Décrément + purge (utilisé par `app/frame.rs`).
        for line in log.iter_mut() {
            line.time -= 1.0;
        }
        log.retain(|l| l.time > 0.0);
        assert_eq!(log.len(), 2);
    }

    #[test]
    fn chatlog_delai_vanilla() {
        let mut log = ChatLog::default();
        log.set_chat_delay(0.5);
        log.push(ChatLine::system("a"));
        assert_eq!(log.len(), 0, "message retardé, pas encore affiché");
        assert_eq!(log.pending_len(), 1);
        log.tick(0.2);
        assert_eq!(log.len(), 0);
        log.push(ChatLine::system("b"));
        log.tick(0.4); // « a » arrive à échéance, « b » non (0.4 < 0.5)
        assert_eq!(log.len(), 1);
        assert_eq!(log.lines()[0].text, "a");
        log.tick(0.2);
        assert_eq!(log.len(), 2);
        assert_eq!(log.lines()[1].text, "b");
        assert_eq!(log.pending_len(), 0);
        // Délai 0 : publication immédiate (comportement historique).
        log.set_chat_delay(0.0);
        log.push(ChatLine::system("c"));
        assert_eq!(log.len(), 3);
    }

    #[test]
    fn clic_sur_lien_web_dans_le_chat() {
        use crate::chatscreen::ChatLine;
        let measure = |s: &str, fs: f32| s.chars().count() as f32 * 6.0 * fs;
        let lines = vec![ChatLine::plain("hello https://ok.example/x world")];
        let opts = ChatOptions::default();
        // Défaut : gh = 400 → bottom = 360, ligne 0 dessinée à y = 352..361 px.
        let (mx, my) = (100.0, 355.0);
        // « hello » = 30 px, URL « https://ok.example/x » = 120 px à partir de x=4+36=40.
        let hit = chat_link_at_with(measure, 1.0, 400.0, &lines, 0, true, &opts, mx, my);
        assert_eq!(hit.as_deref(), Some("https://ok.example/x"));
        // Hors de l'URL : préfixe et suffixe.
        assert_eq!(
            chat_link_at_with(measure, 1.0, 400.0, &lines, 0, true, &opts, 10.0, 355.0),
            None
        );
        assert_eq!(
            chat_link_at_with(measure, 1.0, 400.0, &lines, 0, true, &opts, 250.0, 355.0),
            None
        );
        // Hors de la ligne.
        assert_eq!(
            chat_link_at_with(measure, 1.0, 400.0, &lines, 0, true, &opts, 100.0, 100.0),
            None
        );
        // Option « Web Links » désactivée : aucun lien cliquable.
        let mut no_links = opts.clone();
        no_links.links = false;
        assert_eq!(
            chat_link_at_with(measure, 1.0, 400.0, &lines, 0, true, &no_links, 100.0, 355.0),
            None
        );
    }

    // ── OptionsState ──

    #[test]
    fn options_depuis_options_state() {
        let s = crate::options::OptionsState::default();
        let o = ChatOptions::from_options(&s);
        assert_eq!(o.scale, 1.0);
        assert_eq!(o.width, 1.0);
        assert_eq!(o.height_focused, 1.0);
        assert_eq!(o.visibility, ChatVisibility::Full);
        assert!(o.colors && o.links && o.links_prompt);

        let mut s = crate::options::OptionsState::default();
        s.set(crate::options::Opt::ChatScale, 0.5);
        s.set_index(crate::options::Opt::ChatVisibility, 2);
        s.set_index(crate::options::Opt::ChatColors, 0);
        s.set_index(crate::options::Opt::ChatLinks, 0);
        let o = ChatOptions::from_options(&s);
        assert_eq!(o.scale, 0.5);
        assert_eq!(o.visibility, ChatVisibility::Hidden);
        assert!(!o.colors);
        assert!(!o.links);
        assert!(!o.link_prompt_required());
    }
}
