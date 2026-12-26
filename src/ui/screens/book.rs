// ui/screens/book.rs — Écran d'édition d'un livre modifiable
// (`BookEditScreen`, Minecraft 1.20.1).
//
// Portage de `BookEditScreen` + `TextFieldHelper` (partie texte) :
//   · fond `textures/gui/book.png` (192×192, y = 2), texte de page à
//     `(left + 36, 32)` sur 114 px, lignes de 9 px ;
//   · indicateur `book.pageIndicator` aligné à droite à `left + 148`, y = 18 ;
//   · curseur clignotant (`frameTick / 6 % 2 == 0`) : barre verticale 1×10
//     hors fin de texte, glyphe `_` en fin de page ;
//   · boutons de page `PageButton` (23×13 à `left + 43` / `left + 116`,
//     y = 161, sources `book.png`) : précédent masqué en page 0 ou en
//     signature, suivant toujours visible en édition (ajoute une page vide
//     jusqu'à 100 pages) ;
//   · mode édition : `book.signButton` et `gui.done` (98×20 à
//     `width/2 − 100` / `width/2 + 2`, y = 196) ;
//   · mode signature : titre `book.editTitle` centré à y = 34, ligne de titre
//     centrée à y = 50 (curseur `_` noir/gris alterné), auteur
//     `book.byAuthor` gris foncé centré à y = 60, avertissement
//     `book.finalizeWarning` découpé à 114 px à partir de y = 82 ;
//     boutons `book.finalizeButton` (actif si le titre non vide après `trim`)
//     et `gui.cancel` ;
//   · règles de saisie : caractères autorisés `SharedConstants.
//     isAllowedChatCharacter` (`c != '§'`, `c >= ' '`, `c != 0x7f`) ; page
//     validée par `length < 1024` (UTF-16) et hauteur `wordWrapHeight ≤ 128`
//     (14 lignes de 9 px) ; titre validé par `length < 16` (UTF-16) ;
//   · navigation : flèches gauche/droite (Ctrl = mot), haut/bas (ligne
//     précédente/suivante avec colonne conservée), Début/Fin (Ctrl = début/fin
//     du document), Page précédente/suivante, Entrée = nouvelle ligne (ou
//     finalisation en signature), Retour arrière / Suppr, Maj = sélection ;
//     Ctrl+A = tout sélectionner ; clic dans le texte = curseur ;
//   · `saveChanges(false)` (`gui.done`) : retire les pages vides finales,
//     envoie les pages au serveur (`ServerboundEditBookPacket` sans titre) →
//     `updateBookContents` : le `writable_book` garde ses pages ;
//   · `saveChanges(true)` (`Sign and Close`) : retire les pages vides
//     finales, crée un `written_book` (copie du tag, `author` = nom du joueur,
//     `title` = titre `trim`) et convertit chaque page en composant JSON
//     `{"text": …}` (`ServerGamePacketListenerImpl.signBook`).
//
// Écarts documentés :
//   · pas de presse-papiers ni de mise en forme (`§` ignoré / non interprété) :
//     Ctrl+C/X/V sont consommés sans effet ; le collage multi-caractères
//     passe quand même par la validation de page ;
//   · pas de sélection par double-clic ni glisser-déposer (`mouseDragged`
//     étendu) : seul le clic simple positionne le curseur, Maj+flèches
//     sélectionne ;
//   · les index de curseur/sélection sont des index de `char` Rust (les
//     longueurs de validation restent en unités UTF-16 comme Java) ;
//   · le paquet réseau et le filtrage de texte serveur (`filtered_pages` /
//     `filtered_title`) ne sont pas modélisés (monde solo) : les pages
//     brutes sont écrites directement dans `ItemMeta` ;
//   · `updateLocalCopy` côté serveur (`updateBookPages`) remplace la liste
//     `pages` ; une liste vide est représentée par `ItemMeta` sans page
//     (limite commune, cf. `world/block_entity/lectern.rs`).

use std::cell::RefCell;

use crate::render::gui::GuiRenderer;
use crate::ui::WHITE;
use crate::ui::screens::lectern::{BOOK_TEXTURE, BOOK_TOP, BOOK_WIDTH, MAX_LINES, TEXT_WIDTH};

/// Largeur de la zone de texte d'une page (`BookEditScreen.TEXT_WIDTH`).
pub const PAGE_TEXT_WIDTH: f32 = 114.0;
/// Longueur maximale d'une page en édition (`length < 1024`, UTF-16).
pub const PAGE_EDIT_LENGTH: usize = 1024;
/// Longueur maximale du titre en édition (`length < 16`, UTF-16).
pub const TITLE_EDIT_LENGTH: usize = 16;
/// Nombre maximal de pages (`WrittenBookItem.MAX_PAGES`).
pub const MAX_PAGES: usize = 100;
/// Largeur/image du livre (`BookViewScreen.IMAGE_WIDTH`).
pub const BOOK_HEIGHT: f32 = 192.0;
const BLACK: [f32; 4] = [0.0, 0.0, 0.0, 1.0];
const DARK_GRAY: [f32; 4] = [64.0 / 255.0, 64.0 / 255.0, 64.0 / 255.0, 1.0];
const GRAY: [f32; 4] = [128.0 / 255.0, 128.0 / 255.0, 128.0 / 255.0, 1.0];

fn glyph_advance(ch: char) -> f32 {
    crate::render::gui::char_width(ch).max(1) as f32
}

fn utf16_len(s: &str) -> usize {
    s.encode_utf16().count()
}

fn char_count(s: &str) -> usize {
    s.chars().count()
}

fn byte_of_char(s: &str, idx: usize) -> usize {
    s.char_indices()
        .nth(idx)
        .map(|(b, _)| b)
        .unwrap_or(s.len())
}

fn slice_chars(s: &str, start: usize, end: usize) -> String {
    s.chars()
        .skip(start)
        .take(end.saturating_sub(start))
        .collect()
}

fn replace_chars(s: &str, start: usize, end: usize, insert: &str) -> String {
    let a = byte_of_char(s, start);
    let b = byte_of_char(s, end);
    format!("{}{}{}", &s[..a], insert, &s[b..])
}

/// `SharedConstants.isAllowedChatCharacter` : `c != '§' && c >= ' ' && c != 0x7f`.
pub fn is_allowed_chat_char(ch: char) -> bool {
    ch != '\u{00A7}' && ch >= ' ' && ch != '\u{007f}'
}

/// Une ligne mise en page de la page en édition (indices en `char`).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct EditLine {
    /// Premier caractère de la ligne dans le texte (les espaces/sauts de
    /// ligne consommés à la coupure précédente sont sautés).
    pub start: usize,
    /// Fin de la tranche (peut inclure le `\n` ou l'espace de coupure).
    pub end: usize,
    /// Contenu affiché (`StringUtils.stripEnd(s, " \n")`).
    pub contents: String,
    /// Nombre de caractères de `contents`.
    pub contents_len: usize,
}

/// Découpe le texte brut d'une page en lignes de 114 px (`StringSplitter.
/// splitLines` avec `keepEmpty = false` pour la hauteur, et les positions des
/// lignes pour `DisplayCache`). Ne renvoie aucune ligne pour un texte vide.
pub fn split_edit_lines(text: &str) -> Vec<EditLine> {
    let chars: Vec<char> = text.chars().collect();
    if chars.is_empty() {
        return Vec::new();
    }
    let max_width = PAGE_TEXT_WIDTH;
    let mut lines = Vec::new();
    let mut start = 0usize;
    let push_line = |lines: &mut Vec<EditLine>, start: usize, end: usize| {
        let raw: String = chars[start..end].iter().collect();
        let stripped = raw.trim_end_matches([' ', '\n']);
        lines.push(EditLine {
            start,
            end,
            contents: stripped.to_string(),
            contents_len: stripped.chars().count(),
        });
    };
    loop {
        let mut width = 0.0f32;
        let mut had_non_zero = false;
        let mut last_space: Option<usize> = None;
        let mut broke = false;
        let mut break_at = 0usize;
        let mut break_is_newline = false;
        let mut i = start;
        while i < chars.len() {
            let c = chars[i];
            if c == '\n' {
                break_at = i;
                break_is_newline = true;
                broke = true;
                break;
            }
            if c == ' ' {
                last_space = Some(i);
            }
            let w = glyph_advance(c);
            width += w;
            if had_non_zero && width > max_width {
                break_at = last_space.unwrap_or(i);
                break_is_newline = false;
                broke = true;
                break;
            }
            if w != 0.0 {
                had_non_zero = true;
            }
            i += 1;
        }
        if !broke {
            push_line(&mut lines, start, chars.len());
            break;
        }
        push_line(&mut lines, start, break_at);
        let break_char = chars[break_at];
        let skip = usize::from(break_char == '\n' || break_char == ' ');
        start = break_at + skip;
        if start >= chars.len() {
            if break_is_newline {
                push_line(&mut lines, start, start);
            }
            break;
        }
    }
    lines
}

/// `Font.wordWrapHeight(text, 114) <= 128`.
fn page_height_ok(text: &str) -> bool {
    split_edit_lines(text).len() <= MAX_LINES
}

/// Prédicat `TextFieldHelper` d'une page : `length < 1024` (UTF-16) et
/// hauteur découpée ≤ 128.
pub fn page_text_allowed(text: &str) -> bool {
    utf16_len(text) < PAGE_EDIT_LENGTH && page_height_ok(text)
}

/// Prédicat `TextFieldHelper` du titre : `length < 16` (UTF-16).
pub fn title_allowed(text: &str) -> bool {
    utf16_len(text) < TITLE_EDIT_LENGTH
}

/// `StringSplitter.getWordPosition(text, dir, pos, true)` (indices `char`).
pub fn word_position(chars: &[char], dir: i32, pos: usize, stop_on_space: bool) -> usize {
    let mut i = pos.min(chars.len()) as i32;
    let len = chars.len() as i32;
    let left = dir < 0;
    for _ in 0..dir.abs() {
        if left {
            while stop_on_space
                && i > 0
                && (chars[(i - 1) as usize] == ' ' || chars[(i - 1) as usize] == '\n')
            {
                i -= 1;
            }
            while i > 0 && chars[(i - 1) as usize] != ' ' && chars[(i - 1) as usize] != '\n' {
                i -= 1;
            }
        } else {
            let mut found: Option<i32> = None;
            let mut k = i as usize;
            while k < chars.len() {
                if chars[k] == ' ' || chars[k] == '\n' {
                    found = Some(k as i32);
                    break;
                }
                k += 1;
            }
            if let Some(idx) = found {
                i = idx;
                if stop_on_space {
                    while i < len && (chars[i as usize] == ' ' || chars[i as usize] == '\n') {
                        i += 1;
                    }
                }
            } else {
                i = len;
            }
        }
    }
    i.clamp(0, len) as usize
}

/// État de l'écran d'édition ouvert.
#[derive(Debug, Clone)]
pub struct BookEditor {
    /// Slot d'inventaire du livre modifiable (main/off-hand).
    pub slot: usize,
    pub pages: Vec<String>,
    pub current_page: usize,
    pub title: String,
    pub is_signing: bool,
    pub is_modified: bool,
    pub frame_tick: u32,
    /// Curseur (index `char` dans la page courante).
    pub cursor: usize,
    /// Ancre de sélection (index `char`).
    pub selection: usize,
}

impl BookEditor {
    /// `BookEditScreen(Player, ItemStack, InteractionHand)` : charge les pages
    /// existantes, sinon une page vide.
    pub fn new(slot: usize, pages: Vec<String>) -> Self {
        let pages = if pages.is_empty() {
            vec![String::new()]
        } else {
            pages
        };
        let len = char_count(pages.first().map(String::as_str).unwrap_or(""));
        Self {
            slot,
            pages,
            current_page: 0,
            title: String::new(),
            is_signing: false,
            is_modified: false,
            frame_tick: 0,
            cursor: len,
            selection: len,
        }
    }

    pub fn current_text(&self) -> &str {
        self.pages
            .get(self.current_page)
            .map(String::as_str)
            .unwrap_or("")
    }

    fn set_current_text(&mut self, text: String) {
        if let Some(page) = self.pages.get_mut(self.current_page) {
            if *page != text {
                *page = text;
            }
            self.is_modified = true;
        }
    }

    pub fn select_all(&mut self) {
        let len = char_count(self.current_text());
        self.selection = 0;
        self.cursor = len;
    }

    /// `TextFieldHelper.insertText` : remplace la sélection puis insère si le
    /// prédicat de page accepte le résultat.
    pub fn insert_text(&mut self, insert: &str) {
        let text = self.current_text().to_string();
        let mut base = text.clone();
        if self.selection != self.cursor {
            let a = self.selection.min(self.cursor);
            let b = self.selection.max(self.cursor);
            base = replace_chars(&text, a, b, "");
            self.cursor = a;
            self.selection = a;
        }
        let cursor = self.cursor.min(char_count(&base));
        let candidate = replace_chars(&base, cursor, cursor, insert);
        if page_text_allowed(&candidate) {
            self.set_current_text(candidate);
            let new_cursor = cursor + char_count(insert);
            self.cursor = new_cursor;
            self.selection = new_cursor;
        }
    }

    /// `TextFieldHelper.removeCharsFromCursor` (`amount` signé) ; `word`
    /// ajoute un pas par mot (`Ctrl+Retour arrière`/`Suppr`).
    pub fn remove_chars_from_cursor(&mut self, amount: i32, word: bool) {
        let text = self.current_text().to_string();
        if text.is_empty() {
            return;
        }
        if self.selection != self.cursor {
            let a = self.selection.min(self.cursor);
            let b = self.selection.max(self.cursor);
            let new = replace_chars(&text, a, b, "");
            self.set_current_text(new);
            self.cursor = a;
            self.selection = a;
            return;
        }
        let chars: Vec<char> = text.chars().collect();
        let cur = self.cursor.min(chars.len());
        let delta = if word {
            let target = word_position(&chars, amount.signum(), cur, true);
            target as i32 - cur as i32
        } else {
            amount
        };
        let target = (cur as i32 + delta).clamp(0, chars.len() as i32) as usize;
        let lo = target.min(cur);
        let hi = target.max(cur);
        let new = replace_chars(&text, lo, hi, "");
        self.set_current_text(new);
        if amount < 0 || word {
            self.cursor = lo;
            self.selection = lo;
        } else {
            self.cursor = lo;
            self.selection = self.selection.min(char_count(self.current_text()));
        }
    }

    /// `TextFieldHelper.moveBy` : pas caractère ou mot.
    pub fn move_by(&mut self, dir: i32, shift: bool, word: bool) {
        let text = self.current_text().to_string();
        let chars: Vec<char> = text.chars().collect();
        let cur = self.cursor.min(chars.len());
        let next = if word {
            word_position(&chars, dir, cur, true)
        } else if dir < 0 {
            cur.saturating_sub(1)
        } else {
            (cur + 1).min(chars.len())
        };
        self.cursor = next;
        if !shift {
            self.selection = next;
        }
    }

    pub fn set_cursor_pos(&mut self, pos: usize, shift: bool) {
        let len = char_count(self.current_text());
        self.cursor = pos.min(len);
        if !shift {
            self.selection = self.cursor;
        }
    }

    fn lines(&self) -> Vec<EditLine> {
        split_edit_lines(self.current_text())
    }

    fn find_line_from_pos(lines: &[EditLine], pos: usize) -> usize {
        match lines.iter().position(|l| l.start == pos) {
            Some(k) => k,
            None => {
                // `Arrays.binarySearch` sur `lineStarts` croissant.
                let ins = lines.iter().filter(|l| l.start < pos).count();
                ins.saturating_sub(1)
            }
        }
    }

    /// `DisplayCache.changeLine`.
    pub fn change_line(&mut self, delta: i32, shift: bool) {
        let text = self.current_text().to_string();
        let chars: Vec<char> = text.chars().collect();
        let mut lines = self.lines();
        if lines.is_empty() {
            lines.push(EditLine {
                start: 0,
                end: 0,
                contents: String::new(),
                contents_len: 0,
            });
        }
        let cur = self.cursor.min(chars.len());
        let k = Self::find_line_from_pos(&lines, cur);
        let j = k as i32 + delta;
        if j >= 0 && (j as usize) < lines.len() {
            let l = cur - lines[k].start;
            let target = &lines[j as usize];
            self.set_cursor_pos(target.start + l.min(target.contents_len), shift);
        }
    }

    fn line_start(&self, pos: usize) -> usize {
        let mut lines = self.lines();
        if lines.is_empty() {
            lines.push(EditLine::default());
        }
        let k = Self::find_line_from_pos(&lines, pos);
        lines[k].start
    }

    fn line_end(&self, pos: usize) -> usize {
        let mut lines = self.lines();
        if lines.is_empty() {
            lines.push(EditLine::default());
        }
        let k = Self::find_line_from_pos(&lines, pos);
        lines[k].start + lines[k].contents_len
    }

    pub fn key_home(&mut self, ctrl: bool, shift: bool) {
        let pos = if ctrl { 0 } else { self.line_start(self.cursor) };
        self.set_cursor_pos(pos, shift);
    }

    pub fn key_end(&mut self, ctrl: bool, shift: bool) {
        let pos = if ctrl {
            char_count(self.current_text())
        } else {
            self.line_end(self.cursor)
        };
        self.set_cursor_pos(pos, shift);
    }

    fn erase_empty_trailing_pages(&mut self) {
        while self.pages.last().is_some_and(|p| p.is_empty()) {
            self.pages.pop();
        }
        if self.current_page >= self.pages.len() {
            self.current_page = self.pages.len().saturating_sub(1);
        }
    }

    fn append_page_to_book(&mut self) {
        if self.pages.len() < MAX_PAGES {
            self.pages.push(String::new());
            self.is_modified = true;
        }
    }

    pub fn page_back(&mut self) -> bool {
        let old = self.current_page;
        if self.current_page > 0 {
            self.current_page -= 1;
            self.cursor = char_count(self.current_text());
            self.selection = self.cursor;
        }
        old != self.current_page
    }

    pub fn page_forward(&mut self) -> bool {
        let old = self.current_page;
        if self.current_page + 1 < self.pages.len() {
            self.current_page += 1;
        } else {
            self.append_page_to_book();
            if self.current_page + 1 < self.pages.len() {
                self.current_page += 1;
            }
        }
        if old != self.current_page {
            self.cursor = char_count(self.current_text());
            self.selection = self.cursor;
        }
        old != self.current_page
    }

    /// `BookEditScreen.charTyped` : ajoute un caractère autorisé à la page ou
    /// au titre en signature.
    pub fn char_typed(&mut self, ch: char) -> bool {
        if !is_allowed_chat_char(ch) {
            return false;
        }
        if self.is_signing {
            let candidate = format!("{}{}", self.title, ch);
            if title_allowed(&candidate) {
                self.title = candidate;
            }
            self.is_modified = true;
            return true;
        }
        self.insert_text(&ch.to_string());
        true
    }

    /// Saisie multi-caractères (événement texte) : chaque caractère passe par
    /// `charTyped`.
    pub fn text(&mut self, text: &str) -> bool {
        let mut consumed = false;
        for ch in text.chars() {
            consumed |= self.char_typed(ch);
        }
        consumed
    }

    pub fn backspace(&mut self) -> bool {
        if self.is_signing {
            self.title.pop();
            self.is_modified = true;
            return true;
        }
        self.remove_chars_from_cursor(-1, false);
        true
    }

    pub fn backspace_word(&mut self) -> bool {
        if self.is_signing {
            self.title.pop();
            self.is_modified = true;
            return true;
        }
        self.remove_chars_from_cursor(-1, true);
        true
    }

    pub fn delete(&mut self) -> bool {
        if self.is_signing {
            return false;
        }
        self.remove_chars_from_cursor(1, false);
        true
    }

    pub fn delete_word(&mut self) -> bool {
        if self.is_signing {
            return false;
        }
        self.remove_chars_from_cursor(1, true);
        true
    }

    /// `BookEditScreen.keyPressed` Entrée : en édition insère `\n`, en
    /// signature finalise si le titre n'est pas vide.
    pub fn enter(&mut self) -> BookEditAction {
        if self.is_signing {
            if !self.title.trim().is_empty() {
                return BookEditAction::Finalize;
            }
            return BookEditAction::Consumed;
        }
        self.insert_text("\n");
        BookEditAction::Consumed
    }

    /// `saveChanges(sign)` : retire les pages vides finales, prépare la mise
    /// à jour du slot ; `None` si le livre n'a pas été modifié.
    pub fn save_changes(&mut self, sign: bool) -> Option<BookSave> {
        if !self.is_modified {
            return None;
        }
        self.erase_empty_trailing_pages();
        let pages = if sign {
            self.pages
                .iter()
                .map(|p| literal_component(p))
                .collect()
        } else {
            self.pages.clone()
        };
        Some(BookSave {
            slot: self.slot,
            pages,
            title: self.title.trim().to_string(),
            signed: sign,
        })
    }

    /// Clic : boutons d'abord (`super.mouseClicked`), puis zone de texte.
    pub fn click(
        &mut self,
        mx: f32,
        my: f32,
        sw: f32,
        sh: f32,
        scale: f32,
        shift: bool,
    ) -> BookEditAction {
        let layout = layout(sw, sh, scale, self.is_signing, !self.title.trim().is_empty());
        let hit = crate::ui::hit;
        if self.is_signing {
            if hit(layout.left_button, mx, my) {
                if !self.title.trim().is_empty() {
                    return BookEditAction::Finalize;
                }
                return BookEditAction::Consumed;
            }
            if hit(layout.right_button, mx, my) {
                self.is_signing = false;
                return BookEditAction::Consumed;
            }
            return BookEditAction::Consumed;
        }
        if hit(layout.left_button, mx, my) {
            self.is_signing = true;
            return BookEditAction::Consumed;
        }
        if hit(layout.right_button, mx, my) {
            return BookEditAction::Done;
        }
        let back_visible = self.current_page > 0;
        if back_visible && hit(layout.back, mx, my) {
            self.page_back();
            return BookEditAction::PageChanged;
        }
        if hit(layout.forward, mx, my) {
            self.page_forward();
            return BookEditAction::PageChanged;
        }
        // Zone de texte : `convertScreenToLocal` puis `getIndexAtPosition`.
        let gui_x = mx / scale;
        let gui_y = my / scale;
        let left = (sw / scale - BOOK_WIDTH) / 2.0;
        let local_x = (gui_x.floor() as i32) - (left + 36.0) as i32;
        let local_y = (gui_y.floor() as i32) - 32;
        if local_x >= 0 && local_y >= 0 && local_x <= 114 && local_y < 128 {
            if let Some(index) = self.index_at_position(local_x as f32, local_y) {
                self.set_cursor_pos(index, shift);
            }
        }
        BookEditAction::Consumed
    }

    fn index_at_position(&self, local_x: f32, local_y: i32) -> Option<usize> {
        let text = self.current_text();
        let chars: Vec<char> = text.chars().collect();
        if chars.is_empty() {
            return Some(0);
        }
        let mut lines = self.lines();
        if lines.is_empty() {
            lines.push(EditLine::default());
        }
        // Division entière tronquée comme Java (`Pos2i.y / 9`).
        let i = local_y / 9;
        if i < 0 {
            return Some(0);
        }
        let i = i as usize;
        if i >= lines.len() {
            return Some(chars.len());
        }
        let line = &lines[i];
        // `StringSplitter.plainIndexAtWidth` : `WidthLimitedCharSink`.
        let content_chars: Vec<char> = line.contents.chars().collect();
        let mut remaining = local_x;
        let mut pos = 0usize;
        for (idx, ch) in content_chars.iter().enumerate() {
            remaining -= glyph_advance(*ch);
            if remaining >= 0.0 {
                pos = idx + 1;
            } else {
                break;
            }
        }
        Some(line.start + pos)
    }

    fn cursor_display(&self) -> (f32, f32, bool) {
        let text = self.current_text();
        let chars: Vec<char> = text.chars().collect();
        if chars.is_empty() {
            return (0.0, 0.0, true);
        }
        let cursor = self.cursor.min(chars.len());
        let at_end = cursor == chars.len();
        let mut lines = self.lines();
        if lines.is_empty() {
            lines.push(EditLine::default());
        }
        if at_end && text.ends_with('\n') {
            return (0.0, lines.len() as f32 * 9.0, true);
        }
        let k = Self::find_line_from_pos(&lines, cursor);
        let line = &lines[k.min(lines.len() - 1)];
        let start = line.start.min(chars.len());
        let end = cursor.min(chars.len()).max(start);
        let width: f32 = chars[start..end].iter().map(|c| glyph_advance(*c)).sum();
        (width, k as f32 * 9.0, at_end)
    }
}

/// Résultat d'enregistrement d'un livre édité.
#[derive(Debug, Clone, PartialEq)]
pub struct BookSave {
    pub slot: usize,
    /// Pages à écrire dans `ItemMeta.book_pages` (JSON `{"text":…}` si signé).
    pub pages: Vec<String>,
    /// Titre `trim` (signature).
    pub title: String,
    pub signed: bool,
}

/// Composant littéral JSON (`Component.Serializer.toJson(Component.literal(s))`).
pub fn literal_component(text: &str) -> String {
    serde_json::json!({ "text": text }).to_string()
}

/// Action résultant d'un clic ou d'Entrée dans l'écran d'édition.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BookEditAction {
    /// Clic/saisie consommé sans action de fermeture.
    Consumed,
    /// Bouton de page pressé (`PageButton`, joue `item.book.page_turn` s'il y
    /// a changement de page).
    PageChanged,
    /// `gui.done` : `saveChanges(false)` puis fermeture.
    Done,
    /// `book.finalizeButton` : `saveChanges(true)` puis fermeture.
    Finalize,
}

/// Géométrie en pixels physiques (`BookEditScreen.init/render`).
#[derive(Debug, Clone)]
pub struct BookEditLayout {
    pub book: [f32; 4],
    pub back: [f32; 4],
    pub forward: [f32; 4],
    /// `book.signButton` (édition) ou `book.finalizeButton` (signature).
    pub left_button: [f32; 4],
    /// `gui.done` (édition) ou `gui.cancel` (signature).
    pub right_button: [f32; 4],
    pub indicator_right: f32,
    pub indicator_y: f32,
    pub text_x: f32,
    pub text_y: f32,
    pub line_height: f32,
}

/// Géométrie Vanilla de `BookEditScreen`.
pub fn layout(sw: f32, sh: f32, scale: f32, signing: bool, finalize_active: bool) -> BookEditLayout {
    let _ = (sh, signing, finalize_active);
    let gui_w = sw / scale;
    let left = (gui_w - BOOK_WIDTH) / 2.0;
    let r = |x: f32, y: f32, w: f32, h: f32| [x * scale, y * scale, w * scale, h * scale];
    BookEditLayout {
        book: r(left, BOOK_TOP, BOOK_WIDTH, BOOK_HEIGHT),
        back: r(left + 43.0, BOOK_TOP + 159.0, 23.0, 13.0),
        forward: r(left + 116.0, BOOK_TOP + 159.0, 23.0, 13.0),
        left_button: r(gui_w / 2.0 - 100.0, 196.0, 98.0, 20.0),
        right_button: r(gui_w / 2.0 + 2.0, 196.0, 98.0, 20.0),
        indicator_right: (left + 148.0) * scale,
        indicator_y: (BOOK_TOP + 16.0) * scale,
        text_x: (left + 36.0) * scale,
        text_y: (BOOK_TOP + 30.0) * scale,
        line_height: 9.0 * scale,
    }
}

thread_local! {
    static EDITOR: RefCell<Option<BookEditor>> = const { RefCell::new(None) };
}

/// Ouvre l'éditeur pour le livre modifiable du slot `slot`.
pub fn open_editor(slot: usize, pages: Vec<String>) {
    EDITOR.with(|cell| *cell.borrow_mut() = Some(BookEditor::new(slot, pages)));
}

/// L'éditeur est-il ouvert ?
pub fn editor_open() -> bool {
    EDITOR.with(|cell| cell.borrow().is_some())
}

/// Ferme l'éditeur sans enregistrer (`Échap`/`onClose`).
pub fn close_editor() -> Option<BookEditor> {
    EDITOR.with(|cell| cell.borrow_mut().take())
}

pub fn with_editor<R>(f: impl FnOnce(&BookEditor) -> R) -> Option<R> {
    EDITOR.with(|cell| cell.borrow().as_ref().map(f))
}

pub fn with_editor_mut<R>(f: impl FnOnce(&mut BookEditor) -> R) -> Option<R> {
    EDITOR.with(|cell| cell.borrow_mut().as_mut().map(f))
}

pub fn tick() {
    with_editor_mut(|e| e.frame_tick = e.frame_tick.wrapping_add(1));
}

pub fn text(text: &str) -> bool {
    with_editor_mut(|e| e.text(text)).unwrap_or(false)
}

pub fn backspace() -> bool {
    with_editor_mut(BookEditor::backspace).unwrap_or(false)
}

pub fn backspace_word() -> bool {
    with_editor_mut(BookEditor::backspace_word).unwrap_or(false)
}

pub fn delete() -> bool {
    with_editor_mut(BookEditor::delete).unwrap_or(false)
}

pub fn delete_word() -> bool {
    with_editor_mut(BookEditor::delete_word).unwrap_or(false)
}

pub fn move_by(dir: i32, shift: bool, word: bool) {
    with_editor_mut(|e| e.move_by(dir, shift, word));
}

pub fn move_line(delta: i32, shift: bool) {
    with_editor_mut(|e| e.change_line(delta, shift));
}

pub fn key_home(ctrl: bool, shift: bool) {
    with_editor_mut(|e| e.key_home(ctrl, shift));
}

pub fn key_end(ctrl: bool, shift: bool) {
    with_editor_mut(|e| e.key_end(ctrl, shift));
}

pub fn select_all() {
    with_editor_mut(BookEditor::select_all);
}

pub fn page_back() -> bool {
    with_editor_mut(BookEditor::page_back).unwrap_or(false)
}

pub fn page_forward() -> bool {
    with_editor_mut(BookEditor::page_forward).unwrap_or(false)
}

/// Entrée : renvoie `Finalize` si la signature peut être validée (titre non
/// vide), sinon insère un saut de ligne (édition) ou consomme (signature vide).
pub fn enter() -> BookEditAction {
    with_editor_mut(BookEditor::enter).unwrap_or(BookEditAction::Consumed)
}

/// Enregistre et ferme l'éditeur (`gui.done` / `Sign and Close`).
pub fn save_and_close(sign: bool) -> Option<BookSave> {
    EDITOR.with(|cell| {
        let mut borrow = cell.borrow_mut();
        let editor = borrow.as_mut()?;
        let saved = editor.save_changes(sign);
        *borrow = None;
        saved
    })
}

/// Résout un clic dans l'éditeur.
pub fn click(
    mx: f32,
    my: f32,
    sw: f32,
    sh: f32,
    scale: f32,
    shift: bool,
) -> BookEditAction {
    with_editor_mut(|e| e.click(mx, my, sw, sh, scale, shift)).unwrap_or(BookEditAction::Consumed)
}

/// Le clic `(mx, my)` tombe-t-il sur un bouton qui joue `ui.button.click`
/// (Done / Sign / Finalize / Cancel) ? Les boutons de page jouent
/// `item.book.page_turn` et renvoient `false` ici.
pub fn hit_ui_button(mx: f32, my: f32, sw: f32, sh: f32, scale: f32) -> bool {
    with_editor(|e| {
        let l = layout(sw, sh, scale, e.is_signing, !e.title.trim().is_empty());
        crate::ui::hit(l.left_button, mx, my) || crate::ui::hit(l.right_button, mx, my)
    })
    .unwrap_or(false)
}

/// Indicateur de page (`book.pageIndicator`, réutilise le format Vanilla).
fn page_indicator(current: usize, total: usize) -> String {
    crate::ui::screens::lectern::page_indicator(current, total)
}

fn centered_x(gui: &GuiRenderer, text: &str, left_gui: f32, width_gui: f32, scale: f32) -> f32 {
    let tw = gui.text_width(text, scale);
    (left_gui + (width_gui - tw / scale) / 2.0) * scale
}

/// Dessine l'écran d'édition (le voile sombre est tracé par `app/gui.rs`).
pub fn draw(gui: &mut GuiRenderer, scale: f32, mouse: (f32, f32)) {
    let Some(editor) = with_editor(BookEditor::clone) else {
        return;
    };
    let (sw, sh) = gui.screen;
    let layout = layout(
        sw,
        sh,
        scale,
        editor.is_signing,
        !editor.title.trim().is_empty(),
    );
    let left_gui = (sw / scale - BOOK_WIDTH) / 2.0;

    // Fond du livre (repli parchemin sans atlas).
    if gui.has_region(BOOK_TEXTURE) {
        gui.draw_region(BOOK_TEXTURE, layout.book, [0.0, 0.0, 192.0, 192.0], WHITE);
    } else {
        gui.draw_rect(layout.book, [0.82, 0.78, 0.64, 1.0]);
    }

    if editor.is_signing {
        // `EDIT_TITLE_LABEL` centré à y = 34.
        let label = crate::ui::lang_or("book.editTitle", "Enter Book Title:");
        let lx = centered_x(gui, &label, left_gui + 36.0, TEXT_WIDTH, scale);
        gui.draw_text_no_shadow(&label, lx, 34.0 * scale, scale, BLACK);

        // Titre + curseur `_` (noir si clignotement actif, gris sinon).
        let blink = (editor.frame_tick / 6) % 2 == 0;
        let cursor_color = if blink { BLACK } else { GRAY };
        let cursor_w = gui.text_width("_", scale);
        let title_w = gui.text_width(&editor.title, scale);
        let total = title_w + cursor_w;
        let tx = (left_gui + 36.0 + (TEXT_WIDTH - total / scale) / 2.0) * scale;
        let ty = 50.0 * scale;
        gui.draw_text_no_shadow(&editor.title, tx, ty, scale, BLACK);
        gui.draw_text_no_shadow("_", tx + title_w, ty, scale, cursor_color);

        // Auteur (`book.byAuthor`, gris foncé) centré à y = 60.
        let owner_fmt = crate::ui::lang_or("book.byAuthor", "by %1$s");
        let owner = owner_fmt.replace("%1$s", "Player");
        let ox = centered_x(gui, &owner, left_gui + 36.0, TEXT_WIDTH, scale);
        gui.draw_text_no_shadow(&owner, ox, 60.0 * scale, scale, DARK_GRAY);

        // Avertissement (`book.finalizeWarning`) découpé à 114 px, y = 82.
        let warn = crate::ui::lang_or(
            "book.finalizeWarning",
            "Note! When you sign the book, it will no longer be editable.",
        );
        let segs = vec![crate::command::components::TextSegment::plain(&warn)];
        let lines = crate::ui::screens::lectern::wrap_segments(&segs, TEXT_WIDTH);
        for (i, line) in lines.iter().take(MAX_LINES).enumerate() {
            let text: String = line.spans.iter().map(|s| s.text.as_str()).collect();
            gui.draw_text_no_shadow(
                &text,
                layout.text_x,
                (82.0 + i as f32 * 9.0) * scale,
                scale,
                BLACK,
            );
        }
    } else {
        // Indicateur de page en haut à droite (`left + 148`, y = 18).
        let msg = page_indicator(
            editor.current_page + 1,
            editor.pages.len().max(1),
        );
        let w = gui.text_width(&msg, scale);
        gui.draw_text_no_shadow(
            &msg,
            layout.indicator_right - w,
            layout.indicator_y,
            scale,
            BLACK,
        );

        let lines = editor.lines();
        // Surlignage de sélection (bleu `0xFF0000FF` de `guiTextHighlight`).
        if editor.selection != editor.cursor {
            let sel_lo = editor.selection.min(editor.cursor);
            let sel_hi = editor.selection.max(editor.cursor);
            let text = editor.current_text();
            let chars: Vec<char> = text.chars().collect();
            for (i, line) in lines.iter().enumerate() {
                let line_end = line.start + line.contents_len;
                let a = sel_lo.max(line.start);
                let b = sel_hi.min(line_end);
                if a < b {
                    let x_a: f32 = chars
                        .get(line.start..a)
                        .unwrap_or(&[])
                        .iter()
                        .map(|c| glyph_advance(*c))
                        .sum();
                    let x_b: f32 = chars
                        .get(line.start..b)
                        .unwrap_or(&[])
                        .iter()
                        .map(|c| glyph_advance(*c))
                        .sum();
                    let y = layout.text_y + i as f32 * layout.line_height;
                    gui.draw_rect(
                        [
                            layout.text_x + x_a * scale,
                            y,
                            (x_b - x_a).max(1.0) * scale,
                            layout.line_height,
                        ],
                        [0.0, 0.0, 1.0, 1.0],
                    );
                }
            }
        }

        // Lignes de la page (texte noir, sans ombre).
        for (i, line) in lines.iter().take(MAX_LINES).enumerate() {
            let y = layout.text_y + i as f32 * layout.line_height;
            gui.draw_text_no_shadow(&line.contents, layout.text_x, y, scale, BLACK);
        }

        // Curseur clignotant (`frameTick / 6 % 2 == 0`).
        if (editor.frame_tick / 6) % 2 == 0 {
            let (cx, cy, at_end) = editor.cursor_display();
            let x_px = (left_gui + 36.0 + cx) * scale;
            let y_px = (BOOK_TOP + 30.0 + cy) * scale;
            if at_end {
                gui.draw_text_no_shadow("_", x_px, y_px, scale, BLACK);
            } else {
                gui.draw_rect(
                    [x_px, y_px - scale, scale, 10.0 * scale],
                    BLACK,
                );
            }
        }
    }

    // Boutons de page (`PageButton`, visibles en édition uniquement).
    if !editor.is_signing {
        if editor.current_page > 0 {
            let hovered = crate::ui::hit(layout.back, mouse.0, mouse.1);
            gui.draw_region(
                BOOK_TEXTURE,
                layout.back,
                [if hovered { 23.0 } else { 0.0 }, 205.0, 23.0, 13.0],
                WHITE,
            );
        }
        let hovered = crate::ui::hit(layout.forward, mouse.0, mouse.1);
        gui.draw_region(
            BOOK_TEXTURE,
            layout.forward,
            [if hovered { 23.0 } else { 0.0 }, 192.0, 23.0, 13.0],
            WHITE,
        );
    }

    // Boutons du bas (`Button`).
    let draw_btn = |gui: &mut GuiRenderer, rect: [f32; 4], label: &str, disabled: bool| {
        crate::ui::draw_button_labeled(
            gui,
            rect,
            label,
            crate::ui::hit(rect, mouse.0, mouse.1) && !disabled,
            disabled,
            scale,
        );
    };
    if editor.is_signing {
        let finalize_disabled = editor.title.trim().is_empty();
        draw_btn(
            gui,
            layout.left_button,
            &crate::ui::lang_or("book.finalizeButton", "Sign and Close"),
            finalize_disabled,
        );
        draw_btn(
            gui,
            layout.right_button,
            &crate::ui::lang_or("gui.cancel", "Cancel"),
            false,
        );
    } else {
        draw_btn(
            gui,
            layout.left_button,
            &crate::ui::lang_or("book.signButton", "Sign"),
            false,
        );
        draw_btn(
            gui,
            layout.right_button,
            &crate::ui::lang_or("gui.done", "Done"),
            false,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn editor(pages: &[&str]) -> BookEditor {
        BookEditor::new(0, pages.iter().map(|s| s.to_string()).collect())
    }

    fn center(r: [f32; 4]) -> (f32, f32) {
        (r[0] + r[2] / 2.0, r[1] + r[3] / 2.0)
    }

    #[test]
    fn caracteres_et_limites_de_validation() {
        assert!(is_allowed_chat_char('a'));
        assert!(is_allowed_chat_char(' '));
        assert!(!is_allowed_chat_char('\u{00A7}'));
        assert!(!is_allowed_chat_char('\n'));
        assert!(!is_allowed_chat_char('\u{0001}'));
        assert!(!is_allowed_chat_char('\u{007f}'));

        // Page : `length < 1024` (UTF-16) et ≤ 14 lignes de 9 px. La
        // hauteur borne déjà une page ASCII (≤ 14 × 57 caractères étroits) ;
        // 14 lignes de « . » pleines (114 px exactement) sont acceptées.
        let max_lines = vec![".".repeat(57); 14].join("\n");
        assert!(page_text_allowed(&max_lines));
        let too_wide = format!("{}x", max_lines);
        assert!(!page_text_allowed(&too_wide), "15e ligne refusée");
        // 14 lignes courts (14 × 9 = 126 ≤ 128) acceptées, 15 refusées.
        let fourteen = vec!["a"; 14].join("\n");
        assert!(page_text_allowed(&fourteen));
        let fifteen = vec!["a"; 15].join("\n");
        assert!(!page_text_allowed(&fifteen));
        // Un mot de 1024 caractères dépasse largement la hauteur.
        assert!(!page_text_allowed(&"a".repeat(1024)));
        // Titre : `length < 16` (UTF-16).
        assert!(title_allowed(&"a".repeat(15)));
        assert!(!title_allowed(&"a".repeat(16)));
        assert!(!title_allowed(&"\u{1F600}".repeat(8)), "16 unités UTF-16");
    }

    #[test]
    fn decoupage_des_lignes_de_page() {
        let lines = split_edit_lines("un\ndeux\n");
        assert_eq!(
            lines
                .iter()
                .map(|l| (l.contents.as_str(), l.start))
                .collect::<Vec<_>>(),
            vec![("un", 0), ("deux", 3), ("", 8)]
        );
        // "abc def ghi" avec une largeur réduite équivalente (40 px) : on
        // vérifie la coupure au dernier espace sur 114 px avec un long texte.
        let text = "aaa bbb ccc ddd eee fff ggg hhh iii jjj kkk lll mmm nnn ooo";
        let lines = split_edit_lines(text);
        assert!(lines.len() >= 2, "le texte dépasse 114 px et se découpe");
        for line in &lines {
            let w: f32 = line.contents.chars().map(glyph_advance).sum();
            assert!(w <= PAGE_TEXT_WIDTH + 0.001, "ligne {line:?} trop large ({w})");
        }
        // Un mot plus long que 114 px est coupé au caractère.
        let long = "a".repeat(40);
        let lines = split_edit_lines(&long);
        assert_eq!(lines[0].contents.chars().count(), 19, "19 × 6 = 114 px");
        assert_eq!(
            lines.iter().map(|l| l.contents.chars().count()).sum::<usize>(),
            40
        );
    }

    #[test]
    fn saisie_curseur_suppression_et_saut_de_ligne() {
        let mut e = editor(&[]);
        assert_eq!(e.pages, vec![String::new()]);
        assert_eq!(e.cursor, 0);
        assert!(e.text("Bonjour"));
        assert_eq!(e.current_text(), "Bonjour");
        assert_eq!(e.cursor, 7);
        assert!(e.is_modified);

        // Flèche gauche puis insertion au milieu.
        e.move_by(-1, false, false);
        assert_eq!(e.cursor, 6);
        e.insert_text("!");
        assert_eq!(e.current_text(), "Bonjou!r");
        assert_eq!(e.cursor, 7);

        // Retour arrière / Suppr.
        assert!(e.backspace());
        assert_eq!(e.current_text(), "Bonjour");
        assert_eq!(e.cursor, 6);
        assert!(e.delete());
        assert_eq!(e.current_text(), "Bonjou");
        assert_eq!(e.cursor, 6);

        // Entrée insère un saut de ligne.
        e.key_end(true, false);
        assert_eq!(e.enter(), BookEditAction::Consumed);
        assert_eq!(e.current_text(), "Bonjou\n");
        assert_eq!(e.cursor, 7);

        // Navigation de ligne et Début/Fin.
        e.insert_text("uite");
        assert_eq!(e.current_text(), "Bonjou\nuite");
        e.key_home(false, false);
        assert_eq!(e.cursor, 7, "début de la 2e ligne");
        e.key_end(false, false);
        assert_eq!(e.cursor, 11);
        e.key_home(true, false);
        assert_eq!(e.cursor, 0);
        e.key_end(true, false);
        assert_eq!(e.cursor, 11);
        e.change_line(-1, false);
        assert_eq!(e.cursor, 4, "colonne 4 sur la première ligne");
        assert_eq!(e.current_text().chars().nth(e.cursor), Some('o'));

        // Sélection tout + remplacement.
        e.select_all();
        assert_eq!((e.selection, e.cursor), (0, 11));
        e.insert_text("ok");
        assert_eq!(e.current_text(), "ok");
        assert_eq!((e.selection, e.cursor), (2, 2));

        // Pas par mot (Ctrl+flèche).
        e.key_end(true, false);
        e.insert_text(" deux trois");
        e.move_by(-1, false, true);
        assert_eq!(e.cursor, 8, "début de « trois »");
        e.move_by(1, false, true);
        assert_eq!(e.cursor, 13);
        e.move_by(-1, true, true);
        assert_eq!((e.selection, e.cursor), (13, 8));
        e.insert_text("quatre");
        assert_eq!(e.current_text(), "ok deux quatre");
    }

    #[test]
    fn refus_de_depassement_de_page() {
        let mut e = editor(&[]);
        let max_page = vec![".".repeat(57); 14].join("\n");
        e.insert_text(&max_page);
        assert_eq!(e.current_text(), max_page);
        let count = e.current_text().chars().count();
        e.insert_text("b");
        assert_eq!(
            e.current_text().chars().count(),
            count,
            "15e ligne refusée (hauteur > 128)"
        );
        // 15 lignes refusées à l'insertion du 15e saut de ligne.
        let mut e2 = editor(&[]);
        e2.insert_text(&vec!["a"; 14].join("\n"));
        assert_eq!(e2.pages[0].lines().count(), 14);
        e2.key_end(true, false);
        e2.enter();
        assert_eq!(e2.pages[0].lines().count(), 14, "nouvelle ligne refusée");
    }

    #[test]
    fn boutons_pages_et_clics() {
        let mut e = editor(&["page un"]);
        let (sw, sh) = (1280.0, 720.0);
        let scale = 2.0;
        let l = layout(sw, sh, scale, false, false);
        // Géométrie Vanilla : GUI 640×360, left = 224.
        assert_eq!(l.book, [448.0, 4.0, 384.0, 384.0]);
        assert_eq!(l.back, [534.0, 322.0, 46.0, 26.0]);
        assert_eq!(l.forward, [680.0, 322.0, 46.0, 26.0]);
        assert_eq!(l.left_button, [440.0, 392.0, 196.0, 40.0]);
        assert_eq!(l.right_button, [644.0, 392.0, 196.0, 40.0]);
        assert_eq!(l.indicator_y, 36.0);
        assert_eq!(l.text_x, 520.0);
        assert_eq!(l.text_y, 64.0);

        // Suivant : ajoute une page vide et s'y déplace.
        let (fx, fy) = center(l.forward);
        assert_eq!(
            e.click(fx, fy, sw, sh, scale, false),
            BookEditAction::PageChanged
        );
        assert_eq!(e.pages, vec!["page un".to_string(), String::new()]);
        assert_eq!(e.current_page, 1);
        // Précédent revient en page 0.
        let (bx, by) = center(l.back);
        assert_eq!(
            e.click(bx, by, sw, sh, scale, false),
            BookEditAction::PageChanged
        );
        assert_eq!(e.current_page, 0);

        // Sign entre en mode signature ; Finalize désactivé sans titre ;
        // Cancel revient à l'édition ; Sign puis Done.
        let (sx, sy) = center(l.left_button);
        assert_eq!(e.click(sx, sy, sw, sh, scale, false), BookEditAction::Consumed);
        assert!(e.is_signing);
        let sign_l = layout(sw, sh, scale, true, false);
        let (fx, fy) = center(sign_l.left_button);
        assert_eq!(
            e.click(fx, fy, sw, sh, scale, false),
            BookEditAction::Consumed,
            "titre vide : finalize inactif"
        );
        assert!(e.is_signing);
        let (cx, cy) = center(sign_l.right_button);
        e.click(cx, cy, sw, sh, scale, false);
        assert!(!e.is_signing);
        // Titre saisi puis annulé à nouveau.
        e.click(sx, sy, sw, sh, scale, false);
        e.text("Mon titre");
        assert_eq!(e.title, "Mon titre");
        e.click(cx, cy, sw, sh, scale, false);
        assert_eq!(e.title, "Mon titre", "annuler la signature garde le titre ? (vanilla garde le champ)");
        let (dx, dy) = center(layout(sw, sh, scale, false, true).right_button);
        assert_eq!(
            e.click(dx, dy, sw, sh, scale, false),
            BookEditAction::Done
        );
    }

    #[test]
    fn titre_saisie_et_signature() {
        let mut e = editor(&["Bonjour"]);
        e.move_by(1, false, false);
        e.char_typed('!');
        assert_eq!(e.current_text(), "Bonjour!");
        let l = layout(1280.0, 720.0, 2.0, false, false);
        let (sx, sy) = center(l.left_button);
        e.click(sx, sy, 1280.0, 720.0, 2.0, false);
        assert!(e.is_signing);
        // 15 caractères max (length < 16), le 16e est refusé.
        for _ in 0..15 {
            assert!(e.char_typed('x'));
        }
        assert_eq!(e.title.chars().count(), 15);
        e.char_typed('y');
        assert_eq!(e.title.chars().count(), 15);
        // Retour arrière puis titre réel (max 15 caractères).
        e.backspace();
        assert_eq!(e.title.chars().count(), 14);
        e.backspace();
        assert_eq!(e.title.chars().count(), 13);
        e.backspace();
        assert_eq!(e.title.chars().count(), 12);
        e.title.clear();
        for c in "  Mon Livre  ".chars() {
            assert!(e.char_typed(c));
        }
        assert_eq!(e.title, "  Mon Livre  ");
        e.title.clear();
        for c in "Titre été".chars() {
            assert!(e.char_typed(c));
        }
        assert_eq!(e.title, "Titre été");
        assert_eq!(e.title.chars().count(), 9);
        // Un titre avec espaces autour est trimé à la signature.
        let mut e2 = editor(&["Page 1", "Page 2", ""]);
        e2.is_modified = true;
        e2.is_signing = true;
        e2.title = "  Mon Livre  ".to_string();
        let save = e2.save_changes(true).expect("livre modifié");
        assert!(save.signed);
        assert_eq!(save.title, "Mon Livre");
        // Pages vides finales supprimées et converties en composants JSON.
        assert_eq!(
            save.pages,
            vec![
                literal_component("Page 1"),
                literal_component("Page 2")
            ]
        );
        assert_eq!(save.pages[0], r#"{"text":"Page 1"}"#);

        // Entrée en signature : refusée si le titre est vide, sinon Finalize.
        let mut e3 = editor(&["a"]);
        e3.is_signing = true;
        assert_eq!(e3.enter(), BookEditAction::Consumed);
        e3.title = "   ".to_string();
        assert_eq!(e3.enter(), BookEditAction::Consumed);
        e3.title = "T".to_string();
        assert_eq!(e3.enter(), BookEditAction::Finalize);
    }

    #[test]
    fn enregistrement_sans_signature_et_suppression_des_pages_vides() {
        let mut e = editor(&["un", "deux"]);
        // Non modifié : `save_changes` n'envoie rien (comme Vanilla).
        assert!(e.save_changes(false).is_none());
        e.page_forward();
        assert_eq!(e.pages.len(), 2, "pas de nouvelle page au-delà de la dernière");
        e.page_back();
        e.page_forward();
        e.page_forward(); // ajoute une page vide (3e) puis s'y place
        assert_eq!(e.pages.len(), 3);
        assert_eq!(e.current_page, 2);
        let save = e.save_changes(false).expect("modifié");
        assert!(!save.signed);
        assert_eq!(save.pages, vec!["un".to_string(), "deux".to_string()]);
        assert_eq!(save.title, "");

        // Limite de 100 pages (`appendPageToBook`).
        let mut e = editor(&["p"]);
        for _ in 0..150 {
            e.page_forward();
        }
        assert_eq!(e.pages.len(), MAX_PAGES);
        assert_eq!(e.current_page, MAX_PAGES - 1);
    }

    #[test]
    fn clic_dans_le_texte_positionne_le_curseur() {
        let mut e = editor(&["abcdef"]);
        let (sw, sh) = (1280.0, 720.0);
        let scale = 2.0;
        // Clic à 2 caractères du début de la ligne : x GUI = left+36 + 12.
        let l = layout(sw, sh, scale, false, false);
        // largeur de 2 caractères ('a'=6, 'b'=6 → 12 px GUI → 24 px physiques).
        let x = l.text_x + 12.0 * scale + 1.0;
        let y = l.text_y + 2.0;
        assert_eq!(
            e.click(x, y, sw, sh, scale, false),
            BookEditAction::Consumed
        );
        assert_eq!(e.cursor, 2);
        // Maj+clic étend la sélection.
        let x = l.text_x + 24.0 * scale + 1.0;
        e.click(x, y, sw, sh, scale, true);
        assert_eq!((e.selection, e.cursor), (2, 4));
        // Clic sous le texte (sans ligne correspondante) : fin du texte.
        let y = l.text_y + 20.0 * scale;
        e.click(l.text_x, y, sw, sh, scale, false);
        assert_eq!(e.cursor, 6);
    }
}
