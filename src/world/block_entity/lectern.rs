// world/block_entity/lectern.rs - Bureau de lecture (`LecternBlockEntity`,
// `LecternBlock`, `LecternMenu`, `BookViewScreen`, Minecraft 1.20.1).
//
// Portage de :
//   · `net.minecraft.world.level.block.entity.LecternBlockEntity` : un slot
//     livre (`book`), `page` courante, `pageCount` dérivé de `pages` ;
//     `hasBook()` n'est vrai que pour `writable_book` / `written_book` ;
//     sortie comparateur `getRedstoneSignal()` = `floor(page / (pageCount - 1)
//     × 14) + 1` (1.0 si `pageCount <= 1`) ;
//   · `WrittenBookItem` / `WritableBookItem` : pages (`pages`), titre
//     (`title`), auteur (`author`) portés par `ItemMeta` ; les pages d'un
//     `written_book` sont des composants texte JSON 1.20.1 : `display_pages()`
//     en fournit le texte brut (`BookViewScreen.WrittenBookAccess`), et
//     l'écran `ui/screens/lectern.rs` relit `state.book`/`state.meta` pour
//     rendre styles, couleurs et `clickEvent` (repli `book.invalid.tag` en
//     `DARK_RED` quand le tag est invalide) ;
//   · `LecternBlock` : état de bloc `has_book` / `powered` / `facing` géré
//     dans `world/block/lectern.rs` (tick planifié 2 ticks, son de tourne-page).
//
// Écarts documentés :
//   · `LecternBlockEntity.setBook` appelle `WrittenBookItem.resolveBookComponents`
//     côté serveur (résolution des sélecteurs/scores dans les composants JSON) :
//     les pages importées sont conservées telles quelles et rendues via
//     `command::components` (styles/couleurs/clickEvent), sans réécriture du
//     NBT ;
//   · le cache `pageCount` de Vanilla est recalculé depuis `ItemMeta.book_pages`
//     (même résultat pour un livre valide) ; une page hors bornes est bornée à
//     `0` quand le livre n'a aucune page (Vanilla `Mth.clamp(x, 0, -1)` peut
//     produire `-1` dans ce cas dégénéré) ;
//   · les champs NBT inconnus du livre rangé dans le bureau ne sont pas
//     conservés (limite commune à `ItemMeta`, aucun compound brut n'est stocké
//     dans `LecternState`) ;
//   · `book.invalid.tag` est rendu en `DARK_RED` par l'écran
//     `ui/screens/lectern.rs` (`display_pages()` n'en garde que le texte) ;
//   · `ItemMeta` ne distingue pas une clé `pages` absente d'une liste vide
//     (un `written_book` sans clé `pages` est donc traité comme un livre à
//      0 page plutôt que comme un tag invalide) ;
//   · `LecternBlock.getStateForPlacement` + `BlockItem.updateCustomBlockEntityTag`
//     posent un bureau déjà rempli quand l'item porte `BlockEntityTag.Book`
//     (pick-block créatif) : `ItemMeta::block_entity_book` analyse/écrit ce
//     sous-tag et `App::place_block` charge le livre (pile + métadonnées) dans
//     le `LecternState` avec `has_book=true` ; hors créatif, le livre n'est
//     pas chargé (comme `canUseGameMasterBlocks` / `onlyOpCanSetNbt`) ;
//   · une explosion détruit le bureau sans lâcher le livre (comportement
//     commun aux blocs à entité du moteur ; seule la casse/minage passe par
//     `drop_at`) ;
//   · en créatif, poser un livre ne le consomme pas (cohérence avec la pose
//     de bloc du moteur) ; le code Java `WrittenBookItem.useOn` fait un
//     `split(1)` sans test `instabuild` — écart assumé sur consigne ;
//   · le rendu du livre (`LecternRenderer`) utilise `BookModel` avec
//     `setupAnim(0.0, 0.1, 0.9, 1.2)` fixe ; les pages ne changent pas le
//     modèle (comme Vanilla).
use crate::inventory::ItemStack;
use crate::minecraft_data::ItemMeta;

use super::Pos;

/// Slot livre (`LecternBlockEntity.SLOT_BOOK`).
pub const SLOT_BOOK: usize = 0;
/// Nombre de slots (`LecternBlockEntity.NUM_SLOTS`).
pub const NUM_SLOTS: usize = 1;
/// Délai du tick planifié remettant `powered=false`
/// (`LecternBlock.PAGE_CHANGE_IMPULSE_TICKS`).
pub const PAGE_CHANGE_IMPULSE_TICKS: u32 = 2;
/// Tag Vanilla `ItemTags.LECTERN_BOOKS`.
pub const LECTERN_BOOKS: [&str; 2] = ["written_book", "writable_book"];
/// Longueur maximale du titre (`WrittenBookItem.TITLE_MAX_LENGTH`).
pub const TITLE_MAX_LENGTH: usize = 32;
/// Longueur maximale d'une page (`WrittenBookItem.PAGE_LENGTH`).
pub const PAGE_MAX_LENGTH: usize = 32767;

/// Vrai si l'id de bloc est un bureau de lecture.
pub fn is_block(id: u16) -> bool {
    crate::minecraft_data::block_name(id) == "lectern"
}

/// Id de bloc du bureau de lecture (`0` si les données manquent).
pub fn lectern_block() -> u16 {
    crate::minecraft_data::id_by_name("lectern").unwrap_or(0)
}

/// Nom technique d'une pile (`written_book`, `writable_book`, …).
pub fn stack_name(stack: &ItemStack) -> Option<&'static str> {
    if stack.is_empty() {
        return None;
    }
    if stack.item {
        crate::minecraft_data::item_name_by_id(stack.id as u32)
    } else {
        let name = crate::minecraft_data::block_name(stack.id);
        (!name.is_empty() && name != "?").then_some(name)
    }
}

/// Vrai si le nom d'item appartient à `ItemTags.LECTERN_BOOKS`
/// (`written_book`, `writable_book`).
pub fn is_lectern_book_name(name: &str) -> bool {
    let name = name.strip_prefix("minecraft:").unwrap_or(name);
    LECTERN_BOOKS.contains(&name)
}

/// `LecternBlockEntity.hasBook()` / `ItemStack.is(ItemTags.LECTERN_BOOKS)`.
pub fn is_lectern_book(stack: &ItemStack) -> bool {
    stack_name(stack).is_some_and(is_lectern_book_name)
}

/// Vrai si la pile est un `written_book` ou `writable_book`.
pub fn is_written_book(stack: &ItemStack) -> bool {
    stack_name(stack) == Some("written_book")
}

/// Vrai si la pile est un `writable_book`.
pub fn is_writable_book(stack: &ItemStack) -> bool {
    stack_name(stack) == Some("writable_book")
}

/// État d'un bureau de lecture : le livre posé (pile + métadonnées) et la
/// page courante.
#[derive(Debug, Clone, PartialEq)]
pub struct LecternState {
    /// Pile du livre (`ItemStack.EMPTY` si vide). Toujours `count = 1` une
    /// fois posé (`split(1)`).
    pub book: ItemStack,
    /// Métadonnées du livre (`pages`, `title`, `author`… ; `ItemMeta`).
    pub meta: Option<ItemMeta>,
    /// Page courante (base 0, `LecternBlockEntity.page`).
    pub page: i32,
}

impl Default for LecternState {
    fn default() -> Self {
        Self::new()
    }
}

impl LecternState {
    pub fn new() -> Self {
        Self {
            book: ItemStack::EMPTY,
            meta: None,
            page: 0,
        }
    }

    /// Bureau contenant un livre (`setBook` : `page = 0`).
    pub fn with_book(book: ItemStack, meta: Option<ItemMeta>) -> Self {
        let mut state = Self::new();
        state.set_book(book, meta);
        state
    }

    /// `LecternBlockEntity.hasBook()` : livre écrit ou modifiable.
    pub fn has_book(&self) -> bool {
        is_lectern_book(&self.book)
    }

    /// `WrittenBookItem.getPageCount` : nombre de pages du livre (0 sans
    /// livre ou sans page).
    pub fn page_count(&self) -> usize {
        if self.book.is_empty() {
            return 0;
        }
        self.meta.as_ref().map_or(0, |meta| meta.book_pages.len())
    }

    /// `setBook` : remplace le livre et remet la page à 0.
    pub fn set_book(&mut self, book: ItemStack, meta: Option<ItemMeta>) {
        self.book = book;
        self.meta = meta;
        self.page = 0;
    }

    /// `clearContent` : vide le bureau et remet la page à 0.
    pub fn clear(&mut self) {
        self.book = ItemStack::EMPTY;
        self.meta = None;
        self.page = 0;
    }

    /// Borne `page` comme `LecternBlockEntity.setPage` / `load`.
    pub fn clamp_page(&self, page: i32) -> i32 {
        let count = self.page_count();
        if count == 0 {
            0
        } else {
            page.clamp(0, count as i32 - 1)
        }
    }

    /// `setPage` : change la page si la valeur bornée diffère ; renvoie `true`
    /// si la page a effectivement changé (déclenche `signalPageChange`).
    pub fn set_page(&mut self, page: i32) -> bool {
        let next = self.clamp_page(page);
        if next != self.page {
            self.page = next;
            true
        } else {
            false
        }
    }

    /// `LecternBlockEntity.getRedstoneSignal()` : sortie analogique 0-15.
    pub fn redstone_signal(&self) -> u8 {
        let page_count = self.page_count() as f32;
        let f = if page_count > 1.0 {
            self.page as f32 / (page_count - 1.0)
        } else {
            1.0
        };
        ((f * 14.0).floor() as i32 + if self.has_book() { 1 } else { 0 }).clamp(0, 15) as u8
    }

    /// Pages affichables par `BookViewScreen.BookAccess.fromItem` en texte brut
    /// (composants JSON de `written_book` convertis, pages brutes de
    /// `writable_book`). Un `written_book` au tag invalide expose une unique
    /// page `book.invalid.tag` comme Vanilla. L'écran stylé vit dans
    /// `ui/screens/lectern.rs`.
    pub fn display_pages(&self) -> Vec<String> {
        display_pages_for(&self.book, self.meta.as_ref())
    }
}

/// Vrai si `WrittenBookItem.makeSureTagIsValid` accepte le livre : pages
/// valides (≤ 32767 unités UTF-16), titre présent (≤ 32) et auteur présent.
pub fn is_valid_written_book(meta: Option<&ItemMeta>) -> bool {
    let Some(meta) = meta else {
        return false;
    };
    let Some(title) = &meta.book_title else {
        return false;
    };
    if title.encode_utf16().count() > TITLE_MAX_LENGTH {
        return false;
    }
    if meta.book_author.is_none() {
        return false;
    }
    !meta
        .book_pages
        .iter()
        .any(|page| page.encode_utf16().count() > PAGE_MAX_LENGTH)
}

/// `WrittenBookItem.resolveBookComponents` (sous-ensemble sans commandes ni
/// entités) : si le tag existe et n'est pas déjà `resolved`, marque
/// `resolved=true` ; si le tag est valide, normalise chaque page qui n'est pas
/// déjà un composant JSON en littéral `{"text": …}`.
///
/// Renvoie `Some(meta)` si la métadonnée doit être réécrite, `None` si le tag
/// est absent ou déjà résolu (aucun changement, comme Vanilla).
///
/// Écart documenté : les pages déjà JSON valides ne sont pas re-sérialisées
/// (`Component.Serializer.toJson` de Vanilla réordonne/classe les composants)
/// et les sélecteurs/scores ne sont pas résolus (aucun contexte serveur).
pub fn resolve_written_book_meta(meta: Option<&ItemMeta>) -> Option<ItemMeta> {
    let meta = meta?;
    if meta.book_resolved {
        return None;
    }
    let mut out = meta.clone();
    out.book_resolved = true;
    if !is_valid_written_book(Some(meta)) {
        return Some(out);
    }
    out.book_pages = meta
        .book_pages
        .iter()
        .map(|raw| match serde_json::from_str::<serde_json::Value>(raw) {
            Ok(serde_json::Value::Null) | Err(_) => {
                serde_json::json!({ "text": raw }).to_string()
            }
            Ok(_) => raw.clone(),
        })
        .collect();
    Some(out)
}

/// Pages affichées d'un livre (`BookViewScreen.BookAccess.fromItem`).
pub fn display_pages_for(book: &ItemStack, meta: Option<&ItemMeta>) -> Vec<String> {
    match stack_name(book) {
        Some("written_book") => {
            if !is_valid_written_book(meta) {
                return vec![crate::ui::lang_or(
                    "book.invalid.tag",
                    "* Invalid book tag *",
                )];
            }
            meta.map(|meta| {
                meta.book_pages
                    .iter()
                    .map(|raw| {
                        // `Component.Serializer.fromJson` puis rendu texte du
                        // composant (styles/événements non rendus dans la page).
                        let segments = crate::command::components::from_json_str(raw);
                        crate::command::components::to_plain_text(&segments)
                    })
                    .collect()
            })
            .unwrap_or_default()
        }
        Some("writable_book") => meta
            .map(|meta| meta.book_pages.clone())
            .unwrap_or_default(),
        _ => Vec::new(),
    }
}

/// `LecternBlock.getAnalogOutputSignal` côté block entity : signal du bureau
/// à `pos` (`None` si aucun `LecternState` enregistré).
pub fn signal_at(pos: Pos) -> Option<u8> {
    match super::get(pos) {
        Some(super::BlockEntity::Lectern(state)) => Some(state.redstone_signal()),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::minecraft_data::{item_id_by_name, ItemMeta};

    fn data() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
    }

    fn book(name: &str, count: u8) -> ItemStack {
        let id = item_id_by_name(name).expect(name) as u16;
        ItemStack::new_item(id, count)
    }

    fn meta_with_pages(pages: &[&str]) -> ItemMeta {
        ItemMeta {
            book_pages: pages.iter().map(|s| s.to_string()).collect(),
            book_title: Some("Carnet".to_string()),
            book_author: Some("Steve".to_string()),
            ..ItemMeta::default()
        }
    }

    #[test]
    fn livre_lectern_et_pages() {
        data();
        let written = book("written_book", 1);
        let writable = book("writable_book", 1);
        let stone = ItemStack::new_item(item_id_by_name("stone").unwrap() as u16, 1);
        assert!(is_lectern_book(&written));
        assert!(is_lectern_book(&writable));
        assert!(!is_lectern_book(&stone));
        assert!(!is_lectern_book(&ItemStack::EMPTY));
        assert!(is_block(lectern_block()));

        let mut state = LecternState::with_book(
            written,
            Some(meta_with_pages(&["page 1", "page 2", "page 3"])),
        );
        assert!(state.has_book());
        assert_eq!(state.page, 0);
        assert_eq!(state.page_count(), 3);
        // setPage borne et signale uniquement un vrai changement.
        assert!(state.set_page(1));
        assert_eq!(state.page, 1);
        assert!(!state.set_page(1), "même page : pas de changement");
        assert!(state.set_page(99), "borné à la dernière page");
        assert_eq!(state.page, 2);
        assert!(!state.set_page(99), "déjà à la dernière page");
        assert!(state.set_page(-5), "borné à la première page");
        assert_eq!(state.page, 0);
    }

    #[test]
    fn sortie_analogique_selon_la_page() {
        data();
        let written = book("written_book", 1);
        // 3 pages : 0 → 1, 1 → floor(0.5 × 14) + 1 = 8, 2 → 15.
        let mut state = LecternState::with_book(
            written,
            Some(meta_with_pages(&["un", "deux", "trois"])),
        );
        assert_eq!(state.redstone_signal(), 1);
        state.set_page(1);
        assert_eq!(state.redstone_signal(), 8);
        state.set_page(2);
        assert_eq!(state.redstone_signal(), 15);

        // Une seule page (ou aucune) : f = 1.0 → 15 si livre présent.
        let one = LecternState::with_book(written, Some(meta_with_pages(&["seule"])));
        assert_eq!(one.page_count(), 1);
        assert_eq!(one.redstone_signal(), 15);
        let zero = LecternState::with_book(written, Some(meta_with_pages(&[])));
        assert_eq!(zero.page_count(), 0);
        assert_eq!(zero.redstone_signal(), 15);

        // Deux pages : 1 puis 15.
        let mut two = LecternState::with_book(
            written,
            Some(meta_with_pages(&["a", "b"])),
        );
        assert_eq!(two.redstone_signal(), 1);
        two.set_page(1);
        assert_eq!(two.redstone_signal(), 15);

        // Bureau vide : 0 page, signal 14 (formule Vanilla) mais le bloc
        // n'appelle `getRedstoneSignal` que si `has_book=true`.
        let empty = LecternState::new();
        assert!(!empty.has_book());
        assert_eq!(empty.page_count(), 0);
        assert_eq!(empty.redstone_signal(), 14);
    }

    #[test]
    fn pages_affichees_composants_json_et_livre_invalide() {
        data();
        let written = book("written_book", 1);
        let meta = meta_with_pages(&[
            "{\"text\":\"Bonjour \",\"extra\":[{\"text\":\"monde\",\"color\":\"red\"}]}",
            "Texte brut non JSON",
            "\"chaîne JSON\"",
        ]);
        let pages = display_pages_for(&written, Some(&meta));
        assert_eq!(pages, vec!["Bonjour monde", "Texte brut non JSON", "chaîne JSON"]);

        // Tag invalide (titre manquant) : une seule page d'avertissement.
        let mut invalid = meta.clone();
        invalid.book_title = None;
        assert!(!is_valid_written_book(Some(&invalid)));
        assert_eq!(
            display_pages_for(&written, Some(&invalid)),
            vec!["* Invalid book tag *"]
        );
        assert_eq!(
            display_pages_for(&written, None),
            vec!["* Invalid book tag *"]
        );

        // Un livre modifiable n'est pas interprété comme du JSON.
        let writable = book("writable_book", 1);
        let meta_w = ItemMeta {
            book_pages: vec!["{\"text\":\"pas du json\"}".to_string()],
            ..ItemMeta::default()
        };
        assert_eq!(
            display_pages_for(&writable, Some(&meta_w)),
            vec!["{\"text\":\"pas du json\"}"]
        );

        // Autre item : aucune page.
        let stone = ItemStack::new_item(item_id_by_name("stone").unwrap() as u16, 1);
        assert!(display_pages_for(&stone, Some(&meta)).is_empty());
    }
}
