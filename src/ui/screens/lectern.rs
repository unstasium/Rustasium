// ui/screens/lectern.rs - Écran de lecture du bureau de lecture
// (`LecternScreen` + `BookViewScreen`, Minecraft 1.20.1).
//
// Portage de :
//   · `BookViewScreen` : fond `textures/gui/book.png` (192×192, centré
//     horizontalement, y = 2), texte de page à `(left + 36, 2 + 30)` sur
//     114 px de large et 128 px de haut (14 lignes de 9 px), indicateur
//     `book.pageIndicator` aligné à droite à `left + 148`, y = 18, boutons
//     `PageButton` 23×13 à `(left + 43, 2 + 159)` (précédent) et
//     `(left + 116, 2 + 159)` (suivant), sources `(0/23, 192/205)` de
//     `book.png` ;
//   · `BookViewScreen.render` : `FormattedText` de la page découpé par
//     `Font.split(…, 114)` (`StringSplitter.splitLines`) ; chaque glyphe porte
//     son `Style` résolu (`couleurs` nommées/#RRGGBB, gras, italique,
//     souligné, barré), rendu sans ombre (`drawString(..., false)`) ; gras =
//     double tirage décalé d'1 px GUI avec avance +1 (`GlyphInfo.
//     getAdvance(true)`), souligné à `y+8..y+9`, barré à `y+3.5..y+4.5` ;
//   · `WrittenBookAccess.getPageRaw` (`Component.Serializer.fromJson`, repli
//     `FormattedText.of` = codes legacy `§` interprétés par
//     `StringDecomposer.iterateFormatted`) et `WritableBookAccess` (texte brut,
//     codes `§` interprétés) ; `book.invalid.tag` en `DARK_RED` ;
//   · `BookViewScreen.mouseClicked` / `handleComponentClicked` : clic sur un
//     glyphe porteur d'un `clickEvent` **avant** les boutons —
//     `change_page` (`Integer.parseInt(valeur) - 1` → saut de page absolu,
//     `forcePage`) et `run_command` (valeur filtrée par
//     `SharedConstants.filterText`, doit commencer par `/`, puis fermeture de
//     l'écran comme `BookViewScreen.closeScreen`) ; zone de clic =
//     `getClickedComponentStyleAt` (`i = floor(x − left − 36)`,
//     `j = floor(y − 2 − 30)`, `i ∈ [0, 114]`, `j < 9·k + k`,
//     `l = j / 9`, style au `WidthLimitedCharSink` de largeur `i`) ;
//   · `LecternScreen` : `Done` (`gui.done`) et, si le joueur `mayBuild`,
//     `Take Book` (`lectern.take_book`) côte à côte à `y = 196` (98×20) ;
//     sinon `Done` occupe 200×20. Les boutons de page du `LecternScreen` ne
//     jouent **pas** `item.book.page_turn` côté UI (`playTurnSound = false`
//     dans le constructeur par défaut de `BookViewScreen`) : le son vient du
//     `levelEvent(1043)` déclenché par le changement de page côté serveur
//     (`SoundEvent::LecternPageTurn`, joué par l'app).
//
// État ouvert : `thread_local` comme l'écran du bloc de structure ; la
// fenêtre `GameState::Furnace` (conteneur factice `ContainerKind::Hopper`)
// route clavier/souris/rendu sans modifier les états existants. Le livre et
// la page restent dans le registre des block entities (`BlockEntity::Lectern`)
// pendant toute la session : le comparateur et la casse voient toujours
// l'état courant.
//
// Écarts documentés :
//   · l'italique est approximé par un décalage horizontal d'1 px GUI (le
//     `GuiRenderer` ne cisaille pas les quad de glyphes, contrairement à
//     `BakedGlyph.render(italic)`) ;
//   · `obfuscated` n'est pas rendu (pas de table de glyphes aléatoires dans
//     le moteur) ;
//   · les `hoverEvent` (`show_text`/`show_item`/`show_entity`) ne sont pas
//     affichés en infobulle ; les `clickEvent` `open_url`, `suggest_command`
//     et `copy_to_clipboard` sont ignorés (navigateur / saisie chat /
//     presse-papiers hors de cet écran) ;
//   · le gras ajoute 1 px GUI d'avance par glyphe (comme Vanilla) mais la
//     largeur des glyphes vient de `render::gui::char_width` (même table que
//     `font/ascii.png`), le rendu restant en police bitmap noire par défaut
//     (couleur du composant quand elle est définie).

use std::cell::RefCell;

use crate::command::components::{self, ClickAction, ClickEvent, TextSegment, TextStyle};
use crate::render::gui::GuiRenderer;
use crate::ui::WHITE;
use crate::world::block_entity::{self, BlockEntity, LecternState, Pos};

/// Texture du livre (`BookViewScreen.BOOK_LOCATION`).
pub const BOOK_TEXTURE: &str = "minecraft_textures_gui_book";
pub const BOOK_WIDTH: f32 = 192.0;
pub const BOOK_HEIGHT: f32 = 192.0;
pub const BOOK_TOP: f32 = 2.0;
pub const TEXT_WIDTH: f32 = 114.0;
pub const TEXT_HEIGHT: f32 = 128.0;
pub const TEXT_LEFT: f32 = 36.0;
pub const TEXT_TOP: f32 = 30.0;
pub const LINE_HEIGHT: f32 = 9.0;
pub const MAX_LINES: usize = 14;
const BLACK: [f32; 4] = [0.0, 0.0, 0.0, 1.0];
/// Couleur du texte sans couleur de composant (`drawString(..., 0)`).
const DEFAULT_TEXT: components::Rgb = components::BLACK;

#[derive(Debug, Clone)]
enum BookSource {
    /// Bureau de lecture d'un bloc (`LecternScreen`).
    Lectern { pos: Pos, may_build: bool },
    /// Livre tenu en main (`WrittenBookItem.use` / `WritableBookItem.use` →
    /// `BookViewScreen.BookAccess.fromItem`).
    Item {
        name: &'static str,
        meta: Option<crate::minecraft_data::ItemMeta>,
        page: i32,
    },
}

#[derive(Debug, Clone)]
struct OpenBookScreen {
    source: BookSource,
}

thread_local! {
    static OPEN: RefCell<Option<OpenBookScreen>> = const { RefCell::new(None) };
}

/// Ouvre l'écran de lecture pour le bureau à `pos`.
pub fn open(pos: Pos, may_build: bool) {
    OPEN.with(|slot| {
        *slot.borrow_mut() = Some(OpenBookScreen {
            source: BookSource::Lectern { pos, may_build },
        });
    });
}

/// Ouvre l'écran de lecture d'un livre tenu en main
/// (`BookViewScreen.BookAccess.fromItem`). `None`/`false` si la pile n'est ni
/// un `written_book` ni un `writable_book`.
pub fn open_item(book: &crate::inventory::ItemStack, meta: Option<&crate::minecraft_data::ItemMeta>) {
    let Some(name) = block_entity::lectern::stack_name(book) else {
        return;
    };
    if !matches!(name, "written_book" | "writable_book") {
        return;
    }
    OPEN.with(|slot| {
        *slot.borrow_mut() = Some(OpenBookScreen {
            source: BookSource::Item {
                name,
                meta: meta.cloned(),
                page: 0,
            },
        });
    });
}

/// Ferme l'écran s'il est ouvert ; renvoie la position du bureau fermé.
pub fn close() -> Option<Pos> {
    OPEN.with(|slot| {
        slot.borrow_mut().take().and_then(|open| match open.source {
            BookSource::Lectern { pos, .. } => Some(pos),
            BookSource::Item { .. } => None,
        })
    })
}

/// L'écran de lecture est-il ouvert ?
pub fn is_open() -> bool {
    OPEN.with(|slot| slot.borrow().is_some())
}

/// L'écran de lecture d'un livre tenu en main est-il ouvert ?
pub fn is_item_open() -> bool {
    OPEN.with(|slot| {
        slot.borrow()
            .as_ref()
            .is_some_and(|open| matches!(open.source, BookSource::Item { .. }))
    })
}

/// L'écran est-il ouvert pour le bureau à `pos` ?
pub fn is_open_at(pos: Pos) -> bool {
    OPEN.with(|slot| {
        slot.borrow().as_ref().is_some_and(|open| {
            matches!(open.source, BookSource::Lectern { pos: p, .. } if p == pos)
        })
    })
}

/// Position du bureau dont l'écran est ouvert.
pub fn open_pos() -> Option<Pos> {
    OPEN.with(|slot| {
        slot.borrow().as_ref().and_then(|open| match open.source {
            BookSource::Lectern { pos, .. } => Some(pos),
            BookSource::Item { .. } => None,
        })
    })
}

/// Le joueur ouvrant l'écran peut-il retirer le livre (`mayBuild`) ?
pub fn may_build() -> bool {
    OPEN.with(|slot| {
        slot.borrow().as_ref().is_some_and(|open| {
            matches!(open.source, BookSource::Lectern { may_build: true, .. })
        })
    })
}

/// Tourne la page d'un livre tenu en main (`BookViewScreen.pageBack`/
/// `pageForward`) : borne `0..pageCount-1`. Renvoie vrai si la page change.
pub fn item_turn_page(delta: i32) -> bool {
    OPEN.with(|slot| {
        let mut borrow = slot.borrow_mut();
        let Some(open) = borrow.as_mut() else {
            return false;
        };
        let BookSource::Item { name, meta, page } = &mut open.source else {
            return false;
        };
        let count = item_page_count(*name, meta.as_ref()) as i32;
        if count <= 0 {
            return false;
        }
        let target = (*page + delta).clamp(0, count - 1);
        if target == *page {
            return false;
        }
        *page = target;
        true
    })
}

/// Page absolue (`BookViewScreen.forcePage` : `setPage` borne la page).
pub fn item_set_page(target: i32) -> bool {
    OPEN.with(|slot| {
        let mut borrow = slot.borrow_mut();
        let Some(open) = borrow.as_mut() else {
            return false;
        };
        let BookSource::Item { name, meta, page } = &mut open.source else {
            return false;
        };
        let count = item_page_count(*name, meta.as_ref()) as i32;
        if count <= 0 {
            return false;
        }
        let target = target.clamp(0, count - 1);
        if target == *page {
            return false;
        }
        *page = target;
        true
    })
}

fn item_page_count(name: &str, meta: Option<&crate::minecraft_data::ItemMeta>) -> usize {
    match name {
        "written_book" => {
            if block_entity::lectern::is_valid_written_book(meta) {
                meta.map_or(0, |m| m.book_pages.len())
            } else {
                1
            }
        }
        "writable_book" => meta.map_or(0, |m| m.book_pages.len()),
        _ => 0,
    }
}

/// Vue immuable de la page courante pour le dessin/les clics.
#[derive(Debug, Clone, Default)]
pub struct LecternView {
    pub page: i32,
    /// Pages en texte brut (équivalent `getString()`), pour l'affichage simple.
    pub pages: Vec<String>,
    /// Pages en composants stylés (`TextSegment` avec style/clickEvent résolus).
    pub styled_pages: Vec<Vec<TextSegment>>,
}

impl LecternView {
    fn page_count(&self) -> usize {
        self.styled_pages.len().max(self.pages.len())
    }

    fn current_text(&self) -> &str {
        if self.page < 0 {
            return "";
        }
        self.pages
            .get(self.page as usize)
            .map(String::as_str)
            .unwrap_or("")
    }

    fn current_segments(&self) -> &[TextSegment] {
        if self.page < 0 {
            return &[];
        }
        self.styled_pages
            .get(self.page as usize)
            .map(Vec::as_slice)
            .unwrap_or(&[])
    }
}

/// `WrittenBookAccess.getPageRaw` : `Component.Serializer.fromJson(s)` ; en
/// cas d'échec (ou JSON `null`) repli `FormattedText.of(s)` dont les codes
/// legacy `§` sont interprétés au rendu (`StringDecomposer.iterateFormatted`).
fn parse_written_page(raw: &str) -> Vec<TextSegment> {
    match serde_json::from_str::<serde_json::Value>(raw) {
        Ok(serde_json::Value::Null) => components::parse_legacy_spans(raw),
        Ok(value) => components::from_json(&value),
        Err(_) => components::parse_legacy_spans(raw),
    }
}

/// Construit la vue stylée depuis un nom de livre, ses métadonnées et la page.
fn view_from_parts(
    book_name: Option<&str>,
    meta: Option<&crate::minecraft_data::ItemMeta>,
    page: i32,
) -> LecternView {
    let mut pages: Vec<String> = Vec::new();
    let mut styled_pages: Vec<Vec<TextSegment>> = Vec::new();
    match book_name {
        Some("written_book") => {
            if !block_entity::lectern::is_valid_written_book(meta) {
                // `WrittenBookAccess.readPages` : page unique
                // `book.invalid.tag` en `ChatFormatting.DARK_RED`.
                let msg = crate::ui::lang_or("book.invalid.tag", "* Invalid book tag *");
                pages.push(msg.clone());
                styled_pages.push(vec![TextSegment {
                    text: msg,
                    color: Some(components::DARK_RED),
                    style: TextStyle::default(),
                    click: None,
                    hover: None,
                }]);
            } else if let Some(meta) = meta {
                for raw in &meta.book_pages {
                    let segments = parse_written_page(raw);
                    pages.push(components::to_plain_text(&segments));
                    styled_pages.push(segments);
                }
            }
        }
        Some("writable_book") => {
            if let Some(meta) = meta {
                for raw in &meta.book_pages {
                    // `WritableBookAccess.getPageRaw` : `FormattedText.of(s)`
                    // (codes `§` interprétés par `StringDecomposer`).
                    let segments = components::parse_legacy_spans(raw);
                    pages.push(components::to_plain_text(&segments));
                    styled_pages.push(segments);
                }
            }
        }
        _ => {}
    }
    LecternView {
        page,
        pages,
        styled_pages,
    }
}

/// Construit la vue stylée depuis l'état du block entity.
fn view_from_state(state: &LecternState) -> LecternView {
    view_from_parts(
        block_entity::lectern::stack_name(&state.book),
        state.meta.as_ref(),
        state.page,
    )
}

/// Lit l'état du bureau ouvert dans le registre des block entities, ou le
/// livre tenu en main s'il s'agit d'un écran de livre d'item.
pub fn current_view() -> Option<LecternView> {
    OPEN.with(|slot| {
        let borrow = slot.borrow();
        let open = borrow.as_ref()?;
        match &open.source {
            BookSource::Lectern { pos, .. } => {
                let state: Option<LecternState> = match block_entity::get(*pos) {
                    Some(BlockEntity::Lectern(l)) => Some(l),
                    _ => None,
                };
                state.as_ref().map(view_from_state)
            }
            BookSource::Item { name, meta, page } => {
                Some(view_from_parts(Some(name), meta.as_ref(), *page))
            }
        }
    })
}

/// Géométrie de l'écran en pixels physiques (mêmes formules que
/// `BookViewScreen` / `LecternScreen`).
#[derive(Debug, Clone)]
pub struct LecternLayout {
    pub book: [f32; 4],
    pub back: [f32; 4],
    pub forward: [f32; 4],
    pub done: [f32; 4],
    pub take_book: Option<[f32; 4]>,
    pub indicator_right: f32,
    pub indicator_y: f32,
    pub text_x: f32,
    pub text_y: f32,
    pub line_height: f32,
}

pub fn layout(sw: f32, sh: f32, scale: f32, may_build: bool) -> LecternLayout {
    let _ = sh;
    let gui_w = sw / scale;
    let left = (gui_w - BOOK_WIDTH) / 2.0;
    let r = |x: f32, y: f32, w: f32, h: f32| [x * scale, y * scale, w * scale, h * scale];
    let (done, take_book) = if may_build {
        (
            r(gui_w / 2.0 - 100.0, 196.0, 98.0, 20.0),
            Some(r(gui_w / 2.0 + 2.0, 196.0, 98.0, 20.0)),
        )
    } else {
        (r(gui_w / 2.0 - 100.0, 196.0, 200.0, 20.0), None)
    };
    LecternLayout {
        book: r(left, BOOK_TOP, BOOK_WIDTH, BOOK_HEIGHT),
        back: r(left + 43.0, BOOK_TOP + 159.0, 23.0, 13.0),
        forward: r(left + 116.0, BOOK_TOP + 159.0, 23.0, 13.0),
        done,
        take_book,
        indicator_right: (left + 148.0) * scale,
        indicator_y: (BOOK_TOP + 16.0) * scale,
        text_x: (left + TEXT_LEFT) * scale,
        text_y: (BOOK_TOP + TEXT_TOP) * scale,
        line_height: LINE_HEIGHT * scale,
    }
}

/// Action résultant d'un clic dans l'écran de lecture.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LecternClick {
    PrevPage,
    NextPage,
    TakeBook,
    Done,
    /// `clickEvent` `change_page` : page cible **0-based** non bornée
    /// (`Integer.parseInt(valeur) - 1`, comme `BookViewScreen.
    /// handleComponentClicked` + `LecternScreen.forcePage`). L'app borne la
    /// page dans `LecternState::set_page`.
    ChangePage(i32),
    /// `clickEvent` `run_command` : valeur filtrée par `SharedConstants.
    /// filterText` (doit commencer par `/` ; l'app exécute la commande puis
    /// ferme l'écran comme `BookViewScreen.closeScreen`).
    RunCommand(String),
}

impl LecternClick {
    /// Les boutons `Done` / `Take Book` sont des `Button` Vanilla et jouent
    /// `ui.button.click` ; les boutons de page du lecteur n'ont pas de son UI
    /// (`playTurnSound = false`) — leur son est `item.book.page_turn` au bloc.
    /// Un clic sur du texte (`clickEvent`) n'est pas un `Button` : pas de son.
    pub fn plays_ui_click(&self) -> bool {
        matches!(self, LecternClick::Done | LecternClick::TakeBook)
    }
}

// ── Mise en page stylée (`Font.split` + `StringSplitter.splitLines`) ─────────

/// Caractère aplati avec son style résolu.
#[derive(Clone, Debug)]
struct FlatChar {
    ch: char,
    color: Option<components::Rgb>,
    style: TextStyle,
    click: Option<ClickEvent>,
}

/// Avance d'un glyphe en unités GUI (`GlyphInfo.getAdvance(bold)` : largeur
/// d'ink + 1, plus 1 px pour le gras).
fn glyph_advance_gui(ch: char, bold: bool) -> f32 {
    let base = crate::render::gui::char_width(ch).max(1) as f32;
    if bold {
        base + 1.0
    } else {
        base
    }
}

/// Suite ordonnée de glyphes de même style/click sur une ligne.
#[derive(Clone, Debug)]
pub struct StyledSpan {
    pub text: String,
    /// Couleur RGB résolue (`None` → noir du livre).
    pub color: Option<components::Rgb>,
    pub style: TextStyle,
    pub click: Option<ClickEvent>,
    /// Position horizontale relative au bord gauche du texte (unités GUI).
    pub x: f32,
    /// Largeur en unités GUI (avances des glyphes, gras inclus).
    pub width: f32,
}

/// Ligne mise en page (`cachedPageComponents.get(l)`).
#[derive(Clone, Debug, Default)]
pub struct StyledLine {
    pub spans: Vec<StyledSpan>,
    pub width: f32,
}

fn build_line(chars: &[FlatChar]) -> StyledLine {
    let mut spans: Vec<StyledSpan> = Vec::new();
    let mut x = 0.0f32;
    for c in chars {
        let adv = glyph_advance_gui(c.ch, c.style.bold);
        let merge = spans.last().is_some_and(|s| {
            s.color == c.color && s.style == c.style && s.click == c.click
        });
        if merge {
            let last = spans.last_mut().expect("dernier span");
            last.text.push(c.ch);
            last.width += adv;
        } else {
            spans.push(StyledSpan {
                text: c.ch.to_string(),
                color: c.color,
                style: c.style,
                click: c.click.clone(),
                x,
                width: adv,
            });
        }
        x += adv;
    }
    StyledLine { spans, width: x }
}

/// `StringSplitter.splitLines(FormattedText, 114)` : découpe les segments en
/// lignes ≤ `max_width_gui` unités GUI. Comportement exact de
/// `LineBreakFinder`/`FlatComponents.splitAt` :
///   · `\n` force une ligne (et une ligne vide finale si le texte finit par
///     `\n`) ;
///   · au dépassement, coupe après le dernier espace de la ligne (l'espace de
///     coupure est consommé) ou avant le glyphe courant s'il n'y a pas
///     d'espace ;
///   · la largeur d'un glyphe dépend de sa graisse (`getAdvance(bold)`).
pub fn wrap_segments(segments: &[TextSegment], max_width_gui: f32) -> Vec<StyledLine> {
    let mut flat: Vec<FlatChar> = Vec::new();
    for seg in segments {
        for ch in seg.text.chars() {
            flat.push(FlatChar {
                ch,
                color: seg.color,
                style: seg.style,
                click: seg.click.clone(),
            });
        }
    }
    if flat.is_empty() {
        return Vec::new();
    }
    let max_width = max_width_gui.max(1.0);
    let mut lines: Vec<StyledLine> = Vec::new();
    let mut start = 0usize;
    loop {
        let mut width = 0.0f32;
        let mut had_non_zero = false;
        let mut last_space: Option<usize> = None;
        let mut broke = false;
        let mut break_at = 0usize;
        let mut break_is_newline = false;
        let mut i = start;
        while i < flat.len() {
            let c = &flat[i];
            if c.ch == '\n' {
                break_at = i;
                break_is_newline = true;
                broke = true;
                break;
            }
            if c.ch == ' ' {
                last_space = Some(i);
            }
            let w = glyph_advance_gui(c.ch, c.style.bold);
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
            if start < flat.len() {
                lines.push(build_line(&flat[start..]));
            }
            break;
        }
        lines.push(build_line(&flat[start..break_at]));
        let break_char = flat[break_at].ch;
        let skip = usize::from(break_char == '\n' || break_char == ' ');
        start = break_at + skip;
        if start >= flat.len() {
            // `flag1` de `splitLines` : le texte se terminait par `\n`, une
            // dernière ligne vide est ajoutée.
            if break_is_newline {
                lines.push(StyledLine::default());
            }
            break;
        }
    }
    lines
}

/// Style d'un clic à la largeur `x_gui` (`StringSplitter.
/// componentStyleAtWidth` / `WidthLimitedCharSink`) : premier glyphe dont la
/// fin d'avance dépasse `x_gui` (largeur bornée à `i` unités GUI).
fn click_at_width(line: &StyledLine, x_gui: f32) -> Option<&ClickEvent> {
    let mut acc = 0.0f32;
    for span in &line.spans {
        for ch in span.text.chars() {
            acc += glyph_advance_gui(ch, span.style.bold);
            if acc > x_gui {
                return span.click.as_ref();
            }
        }
    }
    None
}

/// `SharedConstants.filterText` (`isAllowedChatCharacter` : `c != '§'`,
/// `c >= ' '`, `c != 0x7f`).
fn filter_text(text: &str) -> String {
    text.chars()
        .filter(|&c| c != '\u{00A7}' && c >= ' ' && c != '\u{007f}')
        .collect()
}

/// Résout un `clickEvent` de style comme `BookViewScreen.
/// handleComponentClicked` : `Some(Some(action))` si le clic est consommé
/// avec une action, `Some(None)` s'il est consommé sans action (commande
/// invalide), `None` s'il n'est pas consommé (laisse passer aux boutons).
fn resolve_click(click: &ClickEvent, current_page: i32) -> Option<Option<LecternClick>> {
    match click.action {
        ClickAction::ChangePage => {
            // `Integer.parseInt(s) - 1` ; échec → non consommé.
            let target = click.value.parse::<i32>().ok()?.wrapping_sub(1);
            if target != current_page {
                Some(Some(LecternClick::ChangePage(target)))
            } else {
                // `forcePage` renvoie `false` si la page est déjà courante.
                None
            }
        }
        ClickAction::RunCommand => {
            // `Screen.handleComponentClicked` : filtre puis exige `/`.
            let filtered = filter_text(&click.value);
            if filtered.starts_with('/') {
                Some(Some(LecternClick::RunCommand(filtered)))
            } else {
                // `Screen` consomme le clic (return true) ; `BookViewScreen`
                // ferme l'écran car l'action est RUN_COMMAND, sans commande.
                Some(Some(LecternClick::RunCommand(String::new())))
            }
        }
        // `open_url` / `suggest_command` / `copy_to_clipboard` : hors écran.
        _ => None,
    }
}

/// Résout un clic dans le texte de la page (avant les boutons).
fn text_click_at(
    view: &LecternView,
    mx: f32,
    my: f32,
    sw: f32,
    sh: f32,
    scale: f32,
) -> Option<LecternClick> {
    let _ = sh;
    let gui_w = sw / scale;
    let left = (gui_w - BOOK_WIDTH) / 2.0;
    // `getClickedComponentStyleAt` : coordonnées GUI relatives au texte.
    let rel_x = (mx / scale - left - TEXT_LEFT).floor();
    let rel_y = (my / scale - BOOK_TOP - TEXT_TOP).floor();
    if rel_x < 0.0 || rel_y < 0.0 {
        return None;
    }
    let lines = wrap_segments(view.current_segments(), TEXT_WIDTH);
    if lines.is_empty() {
        return None;
    }
    let k = MAX_LINES.min(lines.len());
    if rel_x > TEXT_WIDTH || rel_y >= (LINE_HEIGHT * k as f32 + k as f32) {
        return None;
    }
    let line_index = (rel_y / LINE_HEIGHT) as usize;
    let line = lines.get(line_index)?;
    let click = click_at_width(line, rel_x)?;
    let consumed = resolve_click(click, view.page)?;
    consumed
}

/// Résout un clic à `(mx, my)` (pixels) dans l'écran de lecture.
pub fn hit_action(mx: f32, my: f32, sw: f32, sh: f32, scale: f32) -> Option<LecternClick> {
    if !is_open() {
        return None;
    }
    let view = current_view().unwrap_or_default();
    // `BookViewScreen.mouseClicked` : clic sur un composant cliquable d'abord.
    if let Some(action) = text_click_at(&view, mx, my, sw, sh, scale) {
        return Some(action);
    }
    let layout = layout(sw, sh, scale, may_build());
    let count = view.page_count() as i32;
    let forward_visible = count > 0 && view.page < count - 1;
    let back_visible = count > 0 && view.page > 0;
    if forward_visible && crate::ui::hit(layout.forward, mx, my) {
        return Some(LecternClick::NextPage);
    }
    if back_visible && crate::ui::hit(layout.back, mx, my) {
        return Some(LecternClick::PrevPage);
    }
    if crate::ui::hit(layout.done, mx, my) {
        return Some(LecternClick::Done);
    }
    if let Some(take) = layout.take_book {
        if crate::ui::hit(take, mx, my) {
            return Some(LecternClick::TakeBook);
        }
    }
    None
}

/// Indicateur de page (`book.pageIndicator`, « Page %1$s of %2$s »).
pub fn page_indicator(current: usize, total: usize) -> String {
    let template = crate::ui::lang_or("book.pageIndicator", "Page %1$s of %2$s");
    template
        .replace("%1$s", &current.to_string())
        .replace("%2$s", &total.to_string())
}

/// Dessine une ligne stylée : chaque glyphe à son avance (gras : avance +1
/// et second tirage à `x + 1`), couleur du composant ou noir, italique
/// décalé d'1 px GUI, souligné/barré en rectangle de 1 px GUI.
fn draw_styled_line(
    gui: &mut GuiRenderer,
    line: &StyledLine,
    x_px: f32,
    y_px: f32,
    scale: f32,
) {
    for span in &line.spans {
        let rgb = span.color.unwrap_or(DEFAULT_TEXT);
        let rgba = [rgb[0], rgb[1], rgb[2], 1.0];
        let italic_shift = if span.style.italic { scale } else { 0.0 };
        let mut cursor = x_px + span.x * scale;
        for ch in span.text.chars() {
            let mut tmp = [0u8; 4];
            let s: &str = ch.encode_utf8(&mut tmp);
            gui.draw_text_no_shadow(s, cursor + italic_shift, y_px, scale, rgba);
            if span.style.bold {
                gui.draw_text_no_shadow(s, cursor + italic_shift + scale, y_px, scale, rgba);
            }
            cursor += glyph_advance_gui(ch, span.style.bold) * scale;
        }
        let start_x = x_px + span.x * scale - scale;
        let width_px = span.width * scale + scale;
        if span.style.strikethrough {
            gui.draw_rect(
                [start_x, y_px + 3.5 * scale, width_px, scale],
                rgba,
            );
        }
        if span.style.underlined {
            gui.draw_rect([start_x, y_px + 8.0 * scale, width_px, scale], rgba);
        }
    }
}

/// Dessine l'écran (le voile sombre en jeu est tracé par `app/gui.rs`).
pub fn draw(gui: &mut GuiRenderer, scale: f32, mouse: (f32, f32)) {
    if !is_open() {
        return;
    }
    let (sw, sh) = gui.screen;
    let layout = layout(sw, sh, scale, may_build());
    let view = current_view().unwrap_or_default();

    // Fond du livre (`blit(BOOK_LOCATION, i, 2, 0, 0, 192, 192)`). Repli
    // parchemin si la texture n'est pas dans l'atlas.
    if gui.has_region(BOOK_TEXTURE) {
        gui.draw_region(BOOK_TEXTURE, layout.book, [0.0, 0.0, 192.0, 192.0], WHITE);
    } else {
        gui.draw_rect(layout.book, [0.82, 0.78, 0.64, 1.0]);
    }

    // Indicateur de page, aligné à droite (`i - width + 192 - 44`, y=18).
    let msg = page_indicator(view.page.max(0) as usize + 1, view.page_count().max(1));
    let w = gui.text_width(&msg, scale);
    gui.draw_text_no_shadow(
        &msg,
        layout.indicator_right - w,
        layout.indicator_y,
        scale,
        BLACK,
    );

    // Texte de la page : largeur 114, hauteur 128 (14 lignes de 9 px), glyphes
    // stylés (`Font.split` + `Style`).
    let lines = wrap_segments(view.current_segments(), TEXT_WIDTH);
    for (i, line) in lines.iter().take(MAX_LINES).enumerate() {
        let y = layout.text_y + i as f32 * layout.line_height;
        draw_styled_line(gui, line, layout.text_x, y, scale);
    }

    // Boutons de page (`PageButton` 23×13, sources book.png).
    let count = view.page_count() as i32;
    if count > 0 && view.page > 0 {
        let hovered = crate::ui::hit(layout.back, mouse.0, mouse.1);
        gui.draw_region(
            BOOK_TEXTURE,
            layout.back,
            [if hovered { 23.0 } else { 0.0 }, 205.0, 23.0, 13.0],
            WHITE,
        );
    }
    if count > 0 && view.page < count - 1 {
        let hovered = crate::ui::hit(layout.forward, mouse.0, mouse.1);
        gui.draw_region(
            BOOK_TEXTURE,
            layout.forward,
            [if hovered { 23.0 } else { 0.0 }, 192.0, 23.0, 13.0],
            WHITE,
        );
    }

    // Boutons Done / Take Book (`LecternScreen.createMenuControls`).
    let done_label = crate::ui::lang_or("gui.done", "Done");
    crate::ui::draw_button_labeled(
        gui,
        layout.done,
        &done_label,
        crate::ui::hit(layout.done, mouse.0, mouse.1),
        false,
        scale,
    );
    if let Some(take) = layout.take_book {
        let take_label = crate::ui::lang_or("lectern.take_book", "Take Book");
        crate::ui::draw_button_labeled(
            gui,
            take,
            &take_label,
            crate::ui::hit(take, mouse.0, mouse.1),
            false,
            scale,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::inventory::ItemStack;
    use crate::minecraft_data::ItemMeta;

    fn data() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
    }

    #[test]
    fn layout_vanilla_1280x720() {
        // scale 2 → GUI 640×360, left = (640 − 192) / 2 = 224.
        let l = layout(1280.0, 720.0, 2.0, true);
        assert_eq!(l.book, [448.0, 4.0, 384.0, 384.0]);
        assert_eq!(l.back, [534.0, 322.0, 46.0, 26.0]);
        assert_eq!(l.forward, [680.0, 322.0, 46.0, 26.0]);
        assert_eq!(l.done, [440.0, 392.0, 196.0, 40.0]);
        assert_eq!(l.take_book, Some([644.0, 392.0, 196.0, 40.0]));
        assert_eq!(l.indicator_y, 36.0);
        assert_eq!(l.text_x, 520.0);
        assert_eq!(l.text_y, 64.0);
        assert_eq!(l.line_height, 18.0);

        // Sans `mayBuild` : Done seul sur 200 px.
        let l = layout(1280.0, 720.0, 2.0, false);
        assert_eq!(l.done, [440.0, 392.0, 400.0, 40.0]);
        assert_eq!(l.take_book, None);
    }

    #[test]
    fn indicateur_de_page_et_clics() {
        data();
        assert_eq!(page_indicator(1, 3), "Page 1 of 3");
        let _guard = crate::world::block_entity::test_lock();
        let pos = (9001, 64, 9001);
        let written = crate::minecraft_data::item_id_by_name("written_book").unwrap() as u16;
        let meta = ItemMeta {
            book_pages: vec!["un".into(), "deux".into(), "trois".into()],
            book_title: Some("T".into()),
            book_author: Some("A".into()),
            ..ItemMeta::default()
        };
        crate::world::block_entity::store(
            pos,
            BlockEntity::Lectern(LecternState::with_book(
                ItemStack::new_item(written, 1),
                Some(meta),
            )),
        );
        open(pos, true);
        let scale = 2.0;
        let l = layout(1280.0, 720.0, scale, true);
        let center = |r: [f32; 4]| (r[0] + r[2] / 2.0, r[1] + r[3] / 2.0);
        let (fx, fy) = center(l.forward);
        assert_eq!(hit_action(fx, fy, 1280.0, 720.0, scale), Some(LecternClick::NextPage));
        assert!(LecternClick::NextPage.plays_ui_click() == false);
        // Page 0 : bouton précédent invisible (pas de clic).
        let (bx, by) = center(l.back);
        assert_eq!(hit_action(bx, by, 1280.0, 720.0, scale), None);
        let (dx, dy) = center(l.done);
        assert_eq!(hit_action(dx, dy, 1280.0, 720.0, scale), Some(LecternClick::Done));
        assert!(LecternClick::Done.plays_ui_click());
        let (tx, ty) = center(l.take_book.unwrap());
        assert_eq!(hit_action(tx, ty, 1280.0, 720.0, scale), Some(LecternClick::TakeBook));
        assert!(close() == Some(pos));
        assert!(!is_open());
        crate::world::block_entity::forget(pos);
    }

    /// Styles JSON : couleurs, gras/italique, codes legacy `§`, largeur de
    /// ligne = somme des avances (gras +1 par glyphe).
    #[test]
    fn styles_json_couleurs_et_gras() {
        let segs = components::from_json_str(
            r##"{"text":"Rouge","color":"red","bold":true,"extra":[{"text":" bleu","color":"#0000FF","italic":true},{"text":"\nsouligné","underlined":true}]}"##,
        );
        let lines = wrap_segments(&segs, 114.0);
        assert_eq!(lines.len(), 2);
        let first = &lines[0];
        assert_eq!(first.spans.len(), 2);
        assert_eq!(first.spans[0].text, "Rouge");
        assert_eq!(first.spans[0].color, Some(components::RED));
        assert!(first.spans[0].style.bold);
        assert_eq!(first.spans[1].text, " bleu");
        assert_eq!(first.spans[1].color, Some([0.0, 0.0, 1.0]));
        assert!(first.spans[1].style.italic);
        // Avance exacte : gras = char_width + 2 (avance +1, boldOffset +1).
        let expected: f32 = "Rouge"
            .chars()
            .map(|c| crate::render::gui::char_width(c) as f32 + 2.0)
            .sum::<f32>()
            + " bleu"
                .chars()
                .map(|c| crate::render::gui::char_width(c) as f32)
                .sum::<f32>();
        assert!((first.width - expected).abs() < 1e-4);
        assert!((first.spans[1].x - first.spans[0].width).abs() < 1e-4);
        // Ligne 2 : style souligné hérité du composant ; la couleur du parent
        // (`red`) est héritée faute de couleur propre.
        let second = &lines[1];
        assert!(second.spans.iter().all(|s| s.style.underlined));
        assert_eq!(second.spans[0].color, Some(components::RED));
        assert_eq!(
            second.spans.iter().map(|s| s.text.as_str()).collect::<String>(),
            "souligné"
        );
        // Code legacy `§a` : couleur verte et extinction des styles
        // (`Style.applyLegacyFormat`), mêmes règles que `StringDecomposer`.
        let legacy = components::from_json_str(r##"{"text":"§avert","underlined":true}"##);
        let l = wrap_segments(&legacy, 114.0);
        assert_eq!(l[0].spans[0].color, Some(components::GREEN));
        assert!(!l[0].spans[0].style.underlined);
        assert_eq!(l[0].spans[0].text, "vert");
        // La couleur s'applique aussi aux segments suivants sans couleur
        // (héritage `Style.applyTo`).
        let inherited = components::from_json_str(
            r#"{"text":"A","color":"gold","extra":[{"text":"B"}]}"#,
        );
        let l = wrap_segments(&inherited, 114.0);
        assert!(l[0].spans.iter().all(|s| s.color == Some(components::GOLD)));
    }

    /// Découpe `StringSplitter.splitLines` : retours à la ligne, coupure au
    /// dernier espace (espace consommé), sinon coupe avant le glyphe courant,
    /// ligne vide finale après un `\n` terminal.
    #[test]
    fn decoupe_au_style_stringsplitter() {
        // Largeur de "abc" = 3 * char_width(a)=6 → 18 ; "abc def" = 18 + 4 + 18 = 40.
        let text = "abc def ghi";
        let segs = vec![TextSegment::plain(text)];
        let lines = wrap_segments(&segs, 40.0);
        assert_eq!(
            lines
                .iter()
                .map(|l| l.spans.iter().map(|s| s.text.as_str()).collect::<String>())
                .collect::<Vec<_>>(),
            vec!["abc def".to_string(), "ghi".to_string()]
        );
        // Coupe sans espace : le glyphe qui dépasse passe à la ligne suivante
        // ("abcde" = 30 ; "abcdef" = 35 > 30).
        let lines = wrap_segments(&vec![TextSegment::plain("abcdef")], 30.0);
        assert_eq!(
            lines
                .iter()
                .map(|l| l.spans.iter().map(|s| s.text.as_str()).collect::<String>())
                .collect::<Vec<_>>(),
            vec!["abcde".to_string(), "f".to_string()]
        );
        // `\n` explicite + ligne vide.
        let lines = wrap_segments(&vec![TextSegment::plain("un\ndeux\n")], 114.0);
        assert_eq!(
            lines
                .iter()
                .map(|l| l.spans.iter().map(|s| s.text.as_str()).collect::<String>())
                .collect::<Vec<_>>(),
            vec!["un".to_string(), "deux".to_string(), String::new()]
        );
        // Page vide → aucune ligne.
        assert!(wrap_segments(&[], 114.0).is_empty());
    }

    /// `clickEvent` `change_page` et `run_command` : zone de clic = glyphe,
    /// résolution avant les boutons, filtrage `SharedConstants.filterText`.
    #[test]
    fn click_events_change_page_et_run_command() {
        data();
        let _guard = crate::world::block_entity::test_lock();
        let pos = (9002, 64, 9002);
        let written = crate::minecraft_data::item_id_by_name("written_book").unwrap() as u16;
        let page = r#"{"text":"ALLER","color":"blue","clickEvent":{"action":"change_page","value":"3"}}"#;
        let meta = ItemMeta {
            book_pages: vec![
                page.into(),
                "deux".into(),
                "trois".into(),
                "quatre".into(),
            ],
            book_title: Some("T".into()),
            book_author: Some("A".into()),
            ..ItemMeta::default()
        };
        crate::world::block_entity::store(
            pos,
            BlockEntity::Lectern(LecternState::with_book(
                ItemStack::new_item(written, 1),
                Some(meta),
            )),
        );
        open(pos, true);
        let scale = 2.0;
        let l = layout(1280.0, 720.0, scale, true);
        // Clic sur le premier glyphe de la page (« ALLER »).
        let click_x = l.text_x + 2.0 * scale;
        let click_y = l.text_y + 3.0 * scale;
        assert_eq!(
            hit_action(click_x, click_y, 1280.0, 720.0, scale),
            Some(LecternClick::ChangePage(2)),
            "valeur 3 → page 0-based 2"
        );
        assert!(!LecternClick::ChangePage(2).plays_ui_click());
        // La vue expose la couleur et le clicEvent du glyphe.
        let view = current_view().unwrap();
        assert_eq!(view.pages[0], "ALLER");
        assert_eq!(view.styled_pages[0][0].color, Some(components::BLUE));
        assert_eq!(
            view.styled_pages[0][0].click.as_ref().map(|c| c.action),
            Some(ClickAction::ChangePage)
        );
        // Zone hors texte : pas de clic.
        assert_eq!(
            hit_action(l.text_x + 130.0 * scale, click_y, 1280.0, 720.0, scale),
            None
        );

        // `run_command` : valeur filtrée (les caractères de contrôle et `§`
        // sont retirés), consommée seulement si elle commence par `/`.
        let cmd_click = ClickEvent {
            action: ClickAction::RunCommand,
            value: "/say §a\u{0001}hi".to_string(),
        };
        assert_eq!(
            resolve_click(&cmd_click, 0),
            Some(Some(LecternClick::RunCommand("/say ahi".to_string())))
        );
        let bad = ClickEvent {
            action: ClickAction::RunCommand,
            value: "say hi".to_string(),
        };
        assert_eq!(
            resolve_click(&bad, 0),
            Some(Some(LecternClick::RunCommand(String::new()))),
            "commande sans `/` : clic consommé, écran fermé, rien exécuté"
        );
        // `change_page` sur la page courante → non consommé (`forcePage` false).
        let same = ClickEvent {
            action: ClickAction::ChangePage,
            value: "1".to_string(),
        };
        assert_eq!(resolve_click(&same, 0), None);
        // Valeur non entière → non consommé.
        let invalid = ClickEvent {
            action: ClickAction::ChangePage,
            value: "abc".to_string(),
        };
        assert_eq!(resolve_click(&invalid, 0), None);
        // Actions hors écran : non consommées.
        let url = ClickEvent {
            action: ClickAction::OpenUrl,
            value: "https://example.com".to_string(),
        };
        assert_eq!(resolve_click(&url, 0), None);

        close();
        crate::world::block_entity::forget(pos);
    }

    /// Livre au tag invalide : page unique `book.invalid.tag` en `DARK_RED`
    /// (`WrittenBookAccess`).
    #[test]
    fn tag_invalide_page_dark_red() {
        data();
        let _guard = crate::world::block_entity::test_lock();
        let pos = (9003, 64, 9003);
        let written = crate::minecraft_data::item_id_by_name("written_book").unwrap() as u16;
        let meta = ItemMeta {
            book_pages: vec!["page".into()],
            book_title: Some("T".into()),
            book_author: None, // tag invalide
            ..ItemMeta::default()
        };
        crate::world::block_entity::store(
            pos,
            BlockEntity::Lectern(LecternState::with_book(
                ItemStack::new_item(written, 1),
                Some(meta),
            )),
        );
        open(pos, false);
        let view = current_view().unwrap();
        assert_eq!(view.styled_pages.len(), 1);
        assert_eq!(view.styled_pages[0][0].color, Some(components::DARK_RED));
        assert_eq!(
            view.styled_pages[0][0].text,
            crate::ui::lang_or("book.invalid.tag", "* Invalid book tag *")
        );
        close();
        crate::world::block_entity::forget(pos);
    }

    /// Livre tenu en main (`BookViewScreen.BookAccess.fromItem`) : pages
    /// modifiables affichées, navigation `item_turn_page`/`item_set_page`,
    /// livre écrit stylé JSON, tag invalide en rouge, `open_pos` None (pas de
    /// bloc), fermeture.
    #[test]
    fn livre_en_main_ecran_de_lecture() {
        data();
        let writable = ItemStack::new_item(
            crate::minecraft_data::item_id_by_name("writable_book").unwrap() as u16,
            1,
        );
        let meta = ItemMeta {
            book_pages: vec!["un".into(), "deux".into(), "trois".into()],
            ..ItemMeta::default()
        };
        open_item(&writable, Some(&meta));
        assert!(is_open());
        assert!(is_item_open());
        assert_eq!(open_pos(), None);
        assert!(!may_build());
        let view = current_view().unwrap();
        assert_eq!(view.page, 0);
        assert_eq!(view.pages, vec!["un", "deux", "trois"]);
        assert!(item_turn_page(1));
        assert_eq!(current_view().unwrap().page, 1);
        assert!(item_set_page(2));
        assert!(!item_turn_page(1), "dernière page : pas de changement");
        assert!(item_turn_page(-1));
        assert_eq!(current_view().unwrap().page, 1);
        // Bouton Done pleine largeur (`may_build=false`) et pas de Take Book.
        let l = layout(1280.0, 720.0, 2.0, false);
        assert!(l.take_book.is_none());
        let (dx, dy) = (l.done[0] + l.done[2] / 2.0, l.done[1] + l.done[3] / 2.0);
        assert_eq!(
            hit_action(dx, dy, 1280.0, 720.0, 2.0),
            Some(LecternClick::Done)
        );
        assert_eq!(close(), None);
        assert!(!is_open());

        // Livre écrit : JSON stylé + `clickEvent`.
        let written = ItemStack::new_item(
            crate::minecraft_data::item_id_by_name("written_book").unwrap() as u16,
            1,
        );
        let written_meta = ItemMeta {
            book_pages: vec![r##"{"text":"Rouge","color":"red"}"##.into()],
            book_title: Some("Titre".into()),
            book_author: Some("Alice".into()),
            ..ItemMeta::default()
        };
        open_item(&written, Some(&written_meta));
        let view = current_view().unwrap();
        assert_eq!(view.pages, vec!["Rouge"]);
        assert_eq!(view.styled_pages[0][0].color, Some(components::RED));
        close();

        // Tag invalide (sans auteur) : page unique en DARK_RED.
        let invalid = ItemMeta {
            book_pages: vec!["p".into()],
            book_title: Some("T".into()),
            ..ItemMeta::default()
        };
        open_item(&written, Some(&invalid));
        let view = current_view().unwrap();
        assert_eq!(view.styled_pages.len(), 1);
        assert_eq!(view.styled_pages[0][0].color, Some(components::DARK_RED));
        close();
    }
}
