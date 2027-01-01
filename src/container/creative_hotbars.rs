// container/creative_hotbars.rs - Barres d'action sauvegardées du créatif
// (`HotbarManager`, `Hotbar`, `CreativeModeInventoryScreen.handleHotbarLoadOrSave`,
// Minecraft Java 1.20.1).
//
// Portage fidèle :
//   · 9 groupes de 9 piles (`Inventory.getSelectionSize()`), chargés/écrits
//     dans `hotbar.nbt` à la racine du jeu (`HotbarManager` : compound
//     `{DataVersion: 3465, "0": ListTag, …, "8": ListTag}`, chaque liste
//     contenant 9 compounds `ItemStack.save`, vides pour les slots vides) ;
//   · lecture paresseuse (`HotbarManager.get` → `load`), écriture sur
//     sauvegarde seulement (`HotbarManager.save`) ;
//   · `handleHotbarLoadOrSave` : chargement / sauvegarde du groupe `i` depuis
//     les 9 premiers slots de l'inventaire du joueur, message d'action bar
//     `inventory.hotbarSaved` (`%1$s` = touche de chargement, `%2$s` = touche
//     `key.hotbar.<i>`), et dans l'onglet Saved Hotbars papier verrouillé
//     (`inventory.hotbarInfo`, `CustomCreativeLock`) sur la diagonale de chaque
//     groupe vide.
//
// Écarts documentés (aucune invention) :
//   · `DataFixTypes.HOTBAR` / `DataFixer` absents : le `DataVersion` lu n'est
//     pas migré (les piles 1.20.1 sont relues directement) ;
//   · `ItemStack.isItemEnabled(enabledFeatures)` : tous les items du registre
//     sont considérés activés (pas de FeatureFlagSet dans le moteur) ;
//   · le message de l'action bar est posé directement via `Gui.setOverlayMessage`
//     (`TitleDisplay::set_actionbar`, 60 ticks), sans synthèse vocale
//     (`Narrator`) ni diffusion réseau (`broadcastChanges`).

use std::path::{Path, PathBuf};

use mc_anvil::nbt::{self, Tag};

use crate::data::binds;
use crate::inventory::{Inventory, ItemStack};
use crate::minecraft_data::{item_stack_from_nbt, item_stack_meta_from_nbt, ItemMeta};
use crate::ui::lang_or;

/// Nombre de groupes sauvegardés (`HotbarManager.NUM_HOTBAR_GROUPS`).
pub const HOTBAR_GROUPS: usize = 9;
/// Taille d'une barre (`Inventory.getSelectionSize()`).
pub const HOTBAR_SLOTS: usize = 9;
/// Nom du fichier à la racine du jeu (`new File(gameDirectory, "hotbar.nbt")`).
pub const HOTBAR_FILE: &str = "hotbar.nbt";
/// `SharedConstants.getCurrentVersion().getDataVersion().getVersion()` 1.20.1
/// (`NbtUtils.addCurrentDataVersion`).
pub const HOTBAR_DATA_VERSION: i32 = 3465;

/// Une barre sauvegardée : 9 piles + leurs métadonnées (`ItemMeta`).
#[derive(Clone, Debug, PartialEq)]
pub struct SavedHotbar {
    pub stacks: [ItemStack; HOTBAR_SLOTS],
    pub metas: [Option<ItemMeta>; HOTBAR_SLOTS],
}

impl Default for SavedHotbar {
    fn default() -> Self {
        Self {
            stacks: [ItemStack::EMPTY; HOTBAR_SLOTS],
            metas: std::array::from_fn(|_| None),
        }
    }
}

/// `ItemStack.save` d'une pile moteur pour `hotbar.nbt` : nom Java (`id`
/// `minecraft:…`) résolu depuis l'identité **bloc** ou **item** de la pile
/// (contrairement à `item_stack_to_nbt`, qui suppose un id d'item), `Count`,
/// puis compound `tag` (champs connus d'`ItemMeta` + `Damage`).
fn stack_to_java_nbt(stack: ItemStack, meta: Option<&ItemMeta>) -> Tag {
    if stack.is_empty() {
        return Tag::Compound(Vec::new());
    }
    let name = if stack.item {
        crate::minecraft_data::item_name_by_id(stack.id as u32)
    } else {
        let n = crate::minecraft_data::block_name(stack.id);
        (n != "unknown").then_some(n)
    };
    let Some(name) = name else {
        return Tag::Compound(Vec::new());
    };
    let short = name.strip_prefix("minecraft:").unwrap_or(name);
    let mut nested = Tag::Compound(Vec::new());
    if let Some(meta) = meta {
        meta.write_to_nbt_for_item(&mut nested, short);
    }
    let damage = meta
        .map(|m| m.damage)
        .filter(|d| *d != 0)
        .unwrap_or(stack.damage as i32);
    if damage != 0 {
        nested.set("Damage", Tag::Int(damage));
    } else {
        nested.remove("Damage");
    }
    let mut entries = vec![
        (
            "id".to_string(),
            Tag::String(format!("minecraft:{short}")),
        ),
        (
            "Count".to_string(),
            Tag::Byte(stack.count.min(127) as i8),
        ),
    ];
    if matches!(&nested, Tag::Compound(v) if !v.is_empty()) {
        entries.push(("tag".to_string(), nested));
    }
    Tag::Compound(entries)
}

/// `ItemStack.of` pour `hotbar.nbt` : convertit l'identifiant Java en
/// représentation moteur (`ItemStack::new(block)` si un bloc homonyme existe,
/// sinon `new_item`), conserve `Count`, `Damage` et le compound `tag`.
fn stack_from_java_nbt(item: &Tag) -> Option<(ItemStack, Option<ItemMeta>)> {
    let parsed = item_stack_from_nbt(item);
    if parsed.is_empty() {
        return None;
    }
    let id = item.get("id").and_then(Tag::as_str)?;
    let short = id.strip_prefix("minecraft:").unwrap_or(id);
    let mut stack = match crate::minecraft_data::id_by_name(short) {
        Some(block) => ItemStack::new(block, parsed.count),
        None => {
            let item_id = crate::minecraft_data::item_id_by_name(short)
                .and_then(|id| u16::try_from(id).ok())?;
            ItemStack::new_item(item_id, parsed.count)
        }
    };
    stack.damage = parsed.damage;
    let mut meta = item_stack_meta_from_nbt(item).filter(|m| !m.is_empty());
    if let Some(m) = meta.as_mut() {
        if m.damage == 0 && stack.damage != 0 {
            m.damage = stack.damage as i32;
        }
    }
    Some((stack, meta))
}

impl SavedHotbar {
    /// `Hotbar.isEmpty()` : les 9 piles sont-elles vides ?
    pub fn is_empty(&self) -> bool {
        self.stacks.iter().all(|s| s.is_empty())
    }

    /// Pile du slot `i` (`0..9`) avec ses métadonnées.
    pub fn slot(&self, i: usize) -> Option<(ItemStack, Option<ItemMeta>)> {
        let stack = *self.stacks.get(i)?;
        if stack.is_empty() {
            return None;
        }
        Some((stack, self.metas.get(i).and_then(Option::clone)))
    }

    /// `Hotbar.set(j, stack.copy())` : remplace le slot `j` et ses métadonnées.
    pub fn set_slot(&mut self, j: usize, stack: ItemStack, meta: Option<ItemMeta>) {
        if j >= HOTBAR_SLOTS {
            return;
        }
        if stack.is_empty() {
            self.stacks[j] = ItemStack::EMPTY;
            self.metas[j] = None;
        } else {
            self.stacks[j] = stack;
            self.metas[j] = meta;
        }
    }

    /// `Hotbar.createTag()` : `ListTag` de 9 compounds `ItemStack.save`.
    pub fn create_tag(&self) -> Tag {
        let items = (0..HOTBAR_SLOTS)
            .map(|i| stack_to_java_nbt(self.stacks[i], self.metas[i].as_ref()))
            .collect();
        Tag::List {
            elem_type: 10,
            items,
        }
    }

    /// `Hotbar.fromTag(ListTag)` : relit les 9 premières piles de la liste
    /// (les entrées absentes/mal formées deviennent vides, comme `getCompound`
    /// qui renvoie un compound vide ; une pile vide n'a pas de `tag`).
    pub fn from_tag(list: Option<&[Tag]>) -> Self {
        let mut out = Self::default();
        let Some(items) = list else {
            return out;
        };
        for (i, item) in items.iter().take(HOTBAR_SLOTS).enumerate() {
            let Some((stack, meta)) = stack_from_java_nbt(item) else {
                continue;
            };
            out.stacks[i] = stack;
            out.metas[i] = meta;
        }
        out
    }

    /// `HotbarManager.save()` : compound `{DataVersion, "0".."8"}`.
    pub fn manager_nbt(hotbars: &[SavedHotbar; HOTBAR_GROUPS]) -> Tag {
        let mut entries = Vec::with_capacity(HOTBAR_GROUPS + 1);
        entries.push(("DataVersion".to_string(), Tag::Int(HOTBAR_DATA_VERSION)));
        for (i, hotbar) in hotbars.iter().enumerate() {
            entries.push((i.to_string(), hotbar.create_tag()));
        }
        Tag::Compound(entries)
    }

    /// `HotbarManager.load()` : relit les 9 clés `"0"`..`"8"`. Une clé absente
    /// laisse le groupe vide (`fromTag` sur liste vide).
    pub fn manager_from_nbt(tag: &Tag) -> [SavedHotbar; HOTBAR_GROUPS] {
        std::array::from_fn(|i| {
            let list = tag
                .get(&i.to_string())
                .and_then(Tag::as_list);
            SavedHotbar::from_tag(list)
        })
    }
}

/// `HotbarManager` : les 9 barres + persistance `hotbar.nbt`.
#[derive(Clone, Debug)]
pub struct HotbarManager {
    hotbars: [SavedHotbar; HOTBAR_GROUPS],
    path: PathBuf,
    loaded: bool,
}

impl Default for HotbarManager {
    fn default() -> Self {
        Self {
            hotbars: std::array::from_fn(|_| SavedHotbar::default()),
            path: PathBuf::from(HOTBAR_FILE),
            loaded: false,
        }
    }
}

impl HotbarManager {
    pub fn new() -> Self {
        Self::default()
    }

    /// Chemin du fichier `hotbar.nbt` utilisé.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Les données ont-elles été lues (ou considérées absentes) ?
    pub fn is_loaded(&self) -> bool {
        self.loaded
    }

    /// Charge depuis un chemin explicite (`HotbarManager.load`) ; un fichier
    /// absent/corrompu laisse les 9 groupes vides (comme Java qui journalise
    /// l'erreur et continue).
    pub fn load_from(&mut self, path: impl Into<PathBuf>) {
        self.path = path.into();
        self.loaded = true;
        self.hotbars = std::array::from_fn(|_| SavedHotbar::default());
        let Ok(bytes) = std::fs::read(&self.path) else {
            return;
        };
        let Ok(root) = nbt::parse(&bytes) else {
            return;
        };
        if root.tag.as_compound().is_some() {
            self.hotbars = SavedHotbar::manager_from_nbt(&root.tag);
        }
    }

    /// Charge le fichier par défaut si ce n'est pas déjà fait (`get` paresseux).
    pub fn ensure_loaded(&mut self) {
        if !self.loaded {
            let path = self.path.clone();
            self.load_from(path);
        }
    }

    /// Écrit `hotbar.nbt` (`HotbarManager.save`). Sans chargement préalable
    /// (tests sans fenêtre), ne touche pas au disque — même convention que
    /// `OptionsState::save`.
    pub fn save(&self) {
        if !self.loaded {
            return;
        }
        let root = nbt::Root::new(SavedHotbar::manager_nbt(&self.hotbars));
        let bytes = nbt::write(&root);
        let _ = std::fs::write(&self.path, bytes);
    }

    /// Barre `i` (`0..9`), chargée paresseusement si besoin (`get`).
    pub fn get(&mut self, i: usize) -> SavedHotbar {
        if i >= HOTBAR_GROUPS {
            return SavedHotbar::default();
        }
        self.ensure_loaded();
        self.hotbars[i].clone()
    }

    /// Instantané sans chargement disque (affichage de l'onglet Saved Hotbars
    /// quand la persistance n'est pas encore active, ex. tests headless).
    pub fn snapshot(&self) -> [SavedHotbar; HOTBAR_GROUPS] {
        self.hotbars.clone()
    }

    /// `HotbarManager.get(i)` sans chargement implicite : utilisé par l'UI
    /// pour ne pas lire `hotbar.nbt` depuis un état de test sans fenêtre.
    pub fn loaded_snapshot(&self, i: usize) -> SavedHotbar {
        self.hotbars.get(i).cloned().unwrap_or_default()
    }

    /// `handleHotbarLoadOrSave(..., save=true)` : recopie les 9 premiers slots
    /// de l'inventaire dans le groupe `i` (`hotbar.set(j, item.copy())`) puis
    /// sauvegarde.
    pub fn store_inventory(&mut self, i: usize, inv: &Inventory) {
        if i >= HOTBAR_GROUPS {
            return;
        }
        let mut bar = SavedHotbar::default();
        for j in 0..HOTBAR_SLOTS {
            let stack = inv.slots[j];
            let meta = if stack.is_empty() {
                None
            } else {
                inv.meta_cloned(j)
            };
            bar.set_slot(j, stack, meta);
        }
        self.hotbars[i] = bar;
    }

    /// `handleHotbarLoadOrSave(..., load=true)` : remplace les 9 premiers slots
    /// de l'inventaire par le groupe `i` (`inventory.setItem(i, item.copy())`).
    pub fn apply_to_inventory(&self, i: usize, inv: &mut Inventory) {
        let Some(bar) = self.hotbars.get(i) else {
            return;
        };
        for j in 0..HOTBAR_SLOTS {
            let stack = bar.stacks[j];
            inv.slots[j] = stack;
            let meta = if stack.is_empty() {
                None
            } else {
                bar.metas[j].clone()
            };
            inv.set_meta(j, meta);
        }
    }
}

// ─────────────────────── Messages de l'action bar ───────────────────────────

fn format_two(template: String, a: &str, b: &str) -> String {
    // Les traductions 1.20.1 utilisent `%1$s`/`%2$s` (parfois `%s`).
    template
        .replace("%1$s", a)
        .replace("%2$s", b)
        .replacen("%s", a, 1)
        .replacen("%s", b, 1)
}

fn bind_label(name: &str, fallback: &str) -> String {
    match binds::bind_index(name) {
        Some(i) => {
            let label = binds::key_of(i);
            if label.is_empty() {
                fallback.to_string()
            } else {
                label
            }
        }
        None => fallback.to_string(),
    }
}

fn slot_bind_label(group: usize) -> String {
    let name = format!("key.hotbar.{}", group + 1);
    bind_label(&name, &(group + 1).to_string())
}

/// `inventory.hotbarInfo` : nom de survol du papier verrouillé
/// (`Save hotbar with <save>+<slot>`).
pub fn hotbar_info_message(group: usize) -> String {
    let save = bind_label("key.saveToolbarActivator", "C");
    let slot = slot_bind_label(group);
    let template = lang_or("inventory.hotbarInfo", "Save hotbar with %1$s+%2$s");
    format_two(template, &save, &slot)
}

/// `inventory.hotbarSaved` : action bar affichée après sauvegarde
/// (`Item hotbar saved (restore with <load>+<slot>)`).
pub fn hotbar_saved_message(group: usize) -> String {
    let load = bind_label("key.loadToolbarActivator", "X");
    let slot = slot_bind_label(group);
    let template = lang_or(
        "inventory.hotbarSaved",
        "Item hotbar saved (restore with %1$s+%2$s)",
    );
    format_two(template, &load, &slot)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::minecraft_data::{EnchantmentInstance, ItemMeta};

    fn stack_of(name: &str, count: u8) -> ItemStack {
        let id = crate::minecraft_data::item_id_by_name(name)
            .unwrap_or_else(|| panic!("item `{name}` absent")) as u16;
        let block = crate::minecraft_data::item_block_item_of(id).unwrap_or(0);
        crate::inventory::pickup_stack(id, block, count as u32)
    }

    #[test]
    fn nbt_aller_retour_vanilla() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let mut bar = SavedHotbar::default();
        let mut sword = stack_of("diamond_sword", 1);
        sword.damage = 7;
        let mut meta = ItemMeta::new();
        meta.enchantments = vec![EnchantmentInstance::new("sharpness", 3)];
        meta.custom_name = Some("Lame".to_string());
        meta.damage = 7;
        bar.set_slot(2, sword, Some(meta.clone()));
        bar.set_slot(8, stack_of("cobblestone", 64), None);
        let mut hotbars = std::array::from_fn(|_| SavedHotbar::default());
        hotbars[3] = bar.clone();

        let tag = SavedHotbar::manager_nbt(&hotbars);
        assert_eq!(tag.get("DataVersion"), Some(&Tag::Int(HOTBAR_DATA_VERSION)));
        let list = tag.get("3").and_then(Tag::as_list).expect("liste groupe 3");
        assert_eq!(list.len(), HOTBAR_SLOTS);
        assert_eq!(list[0], Tag::Compound(Vec::new()), "slot vide = compound vide");
        let parsed = SavedHotbar::manager_from_nbt(&tag);
        assert!(parsed[0].is_empty());
        assert_eq!(parsed[3], bar);
        assert_eq!(parsed[3].stacks[2].damage, 7);
        assert_eq!(parsed[3].metas[2], Some(meta));
        assert_eq!(parsed[3].stacks[8].count, 64);
    }

    #[test]
    fn persistance_hotbar_nbt_puis_chargement() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(HOTBAR_FILE);
        let mut mgr = HotbarManager::new();
        mgr.load_from(&path);
        // Fichier absent → 9 groupes vides.
        assert!(mgr.is_loaded());
        assert!(mgr.get(0).is_empty());

        let mut inv = Inventory::new();
        inv.slots[0] = stack_of("stone", 12);
        inv.slots[1] = stack_of("diamond_pickaxe", 1);
        let mut meta = ItemMeta::new();
        meta.custom_name = Some("Pioche".to_string());
        inv.set_meta(1, Some(meta.clone()));
        mgr.store_inventory(4, &inv);
        mgr.save();
        assert!(path.is_file(), "hotbar.nbt écrit");

        let mut mgr2 = HotbarManager::new();
        mgr2.load_from(&path);
        let bar = mgr2.get(4);
        assert_eq!(bar.stacks[0].id, inv.slots[0].id);
        assert_eq!(bar.stacks[0].count, 12);
        assert_eq!(bar.stacks[1].id, inv.slots[1].id);
        assert_eq!(bar.metas[1], Some(meta));
        assert!(mgr2.get(0).is_empty());

        let mut inv2 = Inventory::new();
        inv2.slots[0] = stack_of("dirt", 5);
        mgr2.apply_to_inventory(4, &mut inv2);
        assert_eq!(inv2.slots[0].count, 12);
        assert_eq!(inv2.meta_cloned(1).and_then(|m| m.custom_name), Some("Pioche".to_string()));
    }

    #[test]
    fn messages_action_bar_vanilla() {
        binds::reset_keys();
        let info = hotbar_info_message(0);
        assert!(info.contains('C') && info.contains('1'), "{info}");
        let saved = hotbar_saved_message(2);
        assert!(saved.contains('X') && saved.contains('3'), "{saved}");
    }
}
