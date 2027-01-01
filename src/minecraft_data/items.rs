// minecraft_data/items.rs - Registre d'items **complet** (1 255 entrées).
//
// `items.json` (Prismarine, extrait du client 1.20.1) donne pour chaque item :
//   · `id`          — id d'item (espace **distinct** des ids de bloc) ;
//   · `name`        — nom registry (`minecraft:diamond` → `diamond`) ;
//   · `displayName` — nom anglais (repli si `language.json` manque) ;
//   · `stackSize`   — taille de pile Vanilla (64 / 16 / 1).
//
// Ce module complète le registre de `access.rs` (`item_name_by_id`) avec, pour
// chaque item, ce qui manque au moteur :
//   · le **nom d'affichage** résolu (`item.minecraft.<nom>` via `lang`) ;
//   · la **texture d'icône** de l'atlas (`textures/item/<nom>.png`, première
//     frame des textures animées, alias documentés) ;
//   · la **taille de pile** (1 pour les outils/armures, 16 pour les œufs… ) ;
//   · le **bloc posable équivalent** (`item_block_of`) et la correspondance
//     inverse (`item_for_block`) pour `/give` et la pose.
//
// Résolution d'icône (ordre documenté), `resolve_icon` :
//   1. `textures/item/<nom>.png`                        → `…_item_<nom>` ;
//   2. `<nom>_00.png` (1re frame : horloge, boussole…)  → `…_item_<nom>_00` ;
//   3. `<nom>_standby.png` (arbalète)                   → `…_item_<nom>_standby` ;
//   4. `*_spawn_egg` → `item/spawn_egg.png` (base Vanilla, l'overlay de couleur
//      n'est pas composé — sprites non extraits) ;
//   5. alias explicites : `shield` → `entity/shield_base`, `tipped_arrow` →
//      `item/tipped_arrow_base`, `enchanted_golden_apple` → `item/golden_apple`,
//      `debug_stick` → `item/stick` (le modèle Vanilla pointe sur ces textures) ;
//   6. repli : icône du **bloc homonyme** (registre de rendu, résolue à
//      l'appel) puis [`ITEM_ICON_FALLBACK`].
//
// Build : les `assets` locaux sont une extraction partielle du client (582 PNG
// d'items) ; chaque fichier manquant est couvert par les règles 2-5, le repli
// n'est donc atteint que sans registre de rendu (tests unitaires) ou pour un id
// inconnu.

use serde::Deserialize;
use std::collections::HashMap;
use std::path::Path;
use std::sync::OnceLock;

/// Dossier des données Prismarine (aligné sur `load.rs`).
const DATA_DIR: &str = "./minecraft_data_json/data/pc/1.20";
/// Dossier des textures d'items (clé d'atlas = nom de fichier sans extension).
const ITEM_TEXTURE_DIR: &str = "./assets/minecraft/textures/item";

/// Icône de repli quand aucune texture n'est disponible. Vanilla utilise
/// `textures/misc/unknown.png`, absent de l'extraction locale ; on prend
/// `misc/unknown_server.png` (carré gris neutre), présent dans l'atlas.
pub const ITEM_ICON_FALLBACK: &str = "minecraft_textures_misc_unknown_server";

/// Noms d'items qui ont un **bloc homonyme** mais ne le posent pas :
/// `wheat` est la récolte (le bloc `wheat` est la culture), l'air n'est pas un
/// item posable.
const NON_PLACEABLE: &[&str] = &["air", "wheat", "nether_wart"];

/// Item du registre `items.json` (champs utiles conservés).
#[derive(Debug, Clone)]
pub struct ItemInfo {
    pub id: u16,
    /// Nom registry (`diamond`).
    pub name: String,
    /// Nom d'affichage (`Diamond`, via `item.minecraft.diamond`).
    pub display_name: String,
    /// Texture d'atlas de l'icône d'item (règles 1-5), `None` → icône du bloc.
    pub icon: Option<String>,
    /// Taille de pile Vanilla (1..=64).
    pub max_stack: u8,
    /// Bloc posable équivalent (`/give`, pose), `None` pour un item pur.
    pub block: Option<u16>,
}

#[derive(Deserialize)]
struct RawItem {
    id: u32,
    name: String,
    #[serde(rename = "displayName", default)]
    display_name: String,
    #[serde(rename = "stackSize", default = "default_stack")]
    stack_size: u32,
}

fn default_stack() -> u32 {
    64
}

static ITEMS: OnceLock<Vec<ItemInfo>> = OnceLock::new();
/// Bloc → item qui le pose (`item_for_block`).
static BY_BLOCK: OnceLock<HashMap<u16, u16>> = OnceLock::new();
/// Tous les ids d'items (ordre croissant), partagé par l'inventaire créatif.
static ALL_IDS: OnceLock<Vec<u16>> = OnceLock::new();

fn texture_exists(stem: &str) -> bool {
    Path::new(ITEM_TEXTURE_DIR)
        .join(format!("{stem}.png"))
        .exists()
}

/// Texture d'icône d'un item par son nom (règles documentées en tête de
/// module) ; `None` si l'item doit retomber sur l'icône de son bloc.
fn resolve_icon(name: &str) -> Option<String> {
    if name.is_empty() {
        return None;
    }
    if texture_exists(name) {
        return Some(format!("minecraft_textures_item_{name}"));
    }
    if texture_exists(&format!("{name}_00")) {
        return Some(format!("minecraft_textures_item_{name}_00"));
    }
    if texture_exists(&format!("{name}_standby")) {
        return Some(format!("minecraft_textures_item_{name}_standby"));
    }
    if name.ends_with("_spawn_egg") && texture_exists("spawn_egg") {
        return Some("minecraft_textures_item_spawn_egg".to_string());
    }
    let alias = match name {
        "shield" => "minecraft_textures_entity_shield_base",
        "tipped_arrow" => "minecraft_textures_item_tipped_arrow_base",
        "enchanted_golden_apple" => "minecraft_textures_item_golden_apple",
        "debug_stick" => "minecraft_textures_item_stick",
        _ => return None,
    };
    Some(alias.to_string())
}

/// Bloc posable équivalent : bloc homonyme (hors [`NON_PLACEABLE`]).
fn resolve_block(name: &str) -> Option<u16> {
    if NON_PLACEABLE.contains(&name) {
        return None;
    }
    crate::minecraft_data::id_by_name(name)
}

fn pretty_name(name: &str) -> String {
    name.split('_')
        .filter(|w| !w.is_empty())
        .map(|w| {
            let mut chars = w.chars();
            match chars.next() {
                Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
                None => String::new(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// Charge le registre (idempotent). Appelé par `load::init` après les blocs et
/// `language.json` (les blocs homonymes et les noms localisés doivent exister).
pub(super) fn init() {
    if ITEMS.get().is_some() {
        return;
    }
    let path = Path::new(DATA_DIR).join("items.json");
    let Ok(text) = std::fs::read_to_string(&path) else {
        return;
    };
    let Ok(raw) = serde_json::from_str::<Vec<RawItem>>(&text) else {
        return;
    };

    let len = raw.iter().map(|r| r.id as usize + 1).max().unwrap_or(0);
    let mut items: Vec<ItemInfo> = (0..len as u16)
        .map(|id| ItemInfo {
            id,
            name: String::new(),
            display_name: String::new(),
            icon: None,
            max_stack: 64,
            block: None,
        })
        .collect();

    for r in raw {
        let Ok(id) = u16::try_from(r.id) else {
            continue;
        };
        let index = id as usize;
        if index >= items.len() {
            continue;
        }
        let key = format!("item.minecraft.{}", r.name);
        let translated = crate::minecraft_data::lang(&key);
        let display_name = if !translated.is_empty() {
            translated.to_string()
        } else if !r.display_name.is_empty() {
            r.display_name.clone()
        } else {
            pretty_name(&r.name)
        };
        items[index] = ItemInfo {
            id,
            icon: resolve_icon(&r.name),
            display_name,
            max_stack: r.stack_size.clamp(1, 64) as u8,
            block: resolve_block(&r.name),
            name: r.name,
        };
    }

    let mut by_block: HashMap<u16, u16> = HashMap::new();
    let mut all_ids: Vec<u16> = Vec::with_capacity(items.len());
    for item in &items {
        if !item.name.is_empty() {
            all_ids.push(item.id);
        }
        if let Some(block) = item.block {
            by_block.entry(block).or_insert(item.id);
        }
    }
    let _ = BY_BLOCK.set(by_block);
    let _ = ALL_IDS.set(all_ids);
    let _ = ITEMS.set(items);
}

/// Le registre d'items est-il chargé ?
pub fn loaded() -> bool {
    ITEMS.get().is_some()
}

/// Nombre d'items du registre (1 255 pour 1.20.1) — 0 avant `init`.
pub fn item_registry_len() -> usize {
    ITEMS.get().map(|v| v.len()).unwrap_or(0)
}

/// Tous les ids d'items chargés, en ordre croissant (vide avant `init`).
pub fn all_item_ids() -> &'static [u16] {
    ALL_IDS.get().map(|v| v.as_slice()).unwrap_or(&[])
}

/// Fiche d'un item (`None` si l'id est hors registre).
pub fn item_info(id: u16) -> Option<&'static ItemInfo> {
    ITEMS.get()?.get(id as usize).filter(|i| !i.name.is_empty())
}

/// Nom registry d'un item (`diamond`), `None` si inconnu.
pub fn item_registry_name(id: u16) -> Option<&'static str> {
    item_info(id).map(|i| i.name.as_str())
}

/// Nom d'affichage (`Diamond`) — repli générique pour un id inconnu.
pub fn item_display_name(id: u16) -> String {
    match item_info(id) {
        Some(info) => info.display_name.clone(),
        None => format!("Item {id}"),
    }
}

/// Taille de pile Vanilla (outils/armures 1, œufs 16, blocs 64).
pub fn item_max_stack(id: u16) -> u8 {
    item_info(id).map(|i| i.max_stack).unwrap_or(64)
}

/// Bloc d'un **BlockItem** Vanilla (item qui représente directement un bloc et
/// se dessine comme un cube dans l'inventaire). `None` pour les items purs et
/// les `ItemNameBlockItem` (graines, poudre de redstone, nether wart…), qui
/// gardent leur icône/nom d'item et ne posent un bloc que via
/// [`item_block_of`].
pub fn item_block_item_of(id: u16) -> Option<u16> {
    item_info(id).and_then(|i| i.block)
}

/// Bloc posable équivalent d'un item (item pur → `None`). Inclut les
/// `ItemNameBlockItem` (graines → culture, poudre de redstone → wire).
pub fn item_block_of(id: u16) -> Option<u16> {
    if let Some(block) = item_info(id).and_then(|i| i.block) {
        return Some(block);
    }
    // `ItemNameBlockItem` (Vanilla) : Prismarine ne porte pas le bloc pour ces
    // items, mais ils posent bien une culture/redstone.
    let name = crate::minecraft_data::item_name_by_id(id as u32)?;
    let block = match name {
        "redstone" => "redstone_wire",
        "wheat_seeds" => "wheat",
        "beetroot_seeds" => "beetroots",
        "carrot" => "carrots",
        "potato" => "potatoes",
        "melon_seeds" => "melon_stem",
        "pumpkin_seeds" => "pumpkin_stem",
        "torchflower_seeds" => "torchflower_crop",
        "pitcher_pod" => "pitcher_crop",
        "cocoa_beans" => "cocoa",
        "nether_wart" => "nether_wart",
        _ => return None,
    };
    crate::minecraft_data::id_by_name(block)
}

/// Item qui pose un bloc (`coal_ore` → item `coal_ore`) ; `None` pour un bloc
/// sans item (eau, air, cultures…).
pub fn item_for_block(block_id: u16) -> Option<u16> {
    BY_BLOCK.get()?.get(&block_id).copied()
}

/// Texture d'atlas propre à l'item (règles 1-5), sans repli de bloc.
pub fn item_icon_texture(id: u16) -> Option<&'static str> {
    item_info(id).and_then(|i| i.icon.as_deref())
}

/// Vrai si l'item a une vraie texture d'icône d'item (pas un repli).
pub fn item_has_icon_texture(id: u16) -> bool {
    item_icon_texture(id).is_some()
}

/// Texture d'atlas de l'icône d'un item : texture d'item, sinon icône du bloc
/// homonyme (registre de rendu), sinon [`ITEM_ICON_FALLBACK`]. Une icône de
/// bloc vide (registre de test partiel) est ignorée.
pub fn item_icon(id: u16) -> String {
    if let Some(tex) = item_icon_texture(id) {
        return tex.to_string();
    }
    if let Some(block) = item_block_item_of(id) {
        if let Some(tex) = crate::registry::icon(block).filter(|t| !t.is_empty()) {
            return tex.to_string();
        }
    }
    ITEM_ICON_FALLBACK.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn data() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
    }

    #[test]
    fn registry_loads_all_items() {
        data();
        assert_eq!(item_registry_len(), 1255, "items.json 1.20.1");
        assert_eq!(all_item_ids().len(), 1255);
        assert_eq!(item_registry_name(0).as_deref(), Some("air"));
        // Chaque id du registre existe aussi dans l'index Prismarine.
        for &id in all_item_ids() {
            assert_eq!(
                item_registry_name(id),
                crate::minecraft_data::item_name_by_id(id as u32),
                "nom de l'item {id}"
            );
        }
    }

    #[test]
    fn stack_sizes_match_vanilla() {
        data();
        let id = |name: &str| crate::minecraft_data::item_id_by_name(name).unwrap() as u16;
        // Outils et armures : 1.
        assert_eq!(item_max_stack(id("diamond_sword")), 1);
        assert_eq!(item_max_stack(id("wooden_pickaxe")), 1);
        assert_eq!(item_max_stack(id("iron_helmet")), 1);
        assert_eq!(item_max_stack(id("elytra")), 1);
        // Œufs, perles, boules de neige, seaux : 16.
        assert_eq!(item_max_stack(id("egg")), 16);
        assert_eq!(item_max_stack(id("snowball")), 16);
        assert_eq!(item_max_stack(id("ender_pearl")), 16);
        assert_eq!(item_max_stack(id("bucket")), 16);
        // Blocs et matériaux : 64.
        assert_eq!(item_max_stack(id("stone")), 64);
        assert_eq!(item_max_stack(id("diamond")), 64);
        assert_eq!(item_max_stack(id("oak_planks")), 64);
        // Panneaux : 16 (Vanilla 1.20.1).
        assert_eq!(item_max_stack(id("oak_sign")), 16);
    }

    #[test]
    fn display_names_resolved_from_lang() {
        data();
        let id = |name: &str| crate::minecraft_data::item_id_by_name(name).unwrap() as u16;
        assert_eq!(item_display_name(id("diamond")), "Diamond");
        assert_eq!(item_display_name(id("iron_ingot")), "Iron Ingot");
        assert_eq!(item_display_name(id("oak_planks")), "Oak Planks");
        assert_eq!(item_display_name(id("grass_block")), "Grass Block");
        assert_eq!(item_display_name(id("music_disc_13")), "Music Disc");
        // Jamais vide, même pour un id inconnu.
        assert!(!item_display_name(30_000).is_empty());
    }

    #[test]
    fn block_of_and_for_block() {
        data();
        let item = |name: &str| crate::minecraft_data::item_id_by_name(name).unwrap() as u16;
        let block = |name: &str| crate::minecraft_data::id_by_name(name).unwrap();
        // Blocs posables : item ↔ bloc.
        assert_eq!(item_block_of(item("stone")), Some(block("stone")));
        assert_eq!(item_block_of(item("oak_planks")), Some(block("oak_planks")));
        assert_eq!(item_block_of(item("furnace")), Some(block("furnace")));
        assert_eq!(item_for_block(block("stone")), Some(item("stone")));
        assert_eq!(
            item_for_block(block("oak_planks")),
            Some(item("oak_planks"))
        );
        assert_eq!(item_for_block(block("water")), None, "l'eau n'a pas d'item");
        // Items purs : pas de bloc.
        assert_eq!(item_block_of(item("diamond")), None);
        assert_eq!(item_block_of(item("coal")), None);
        assert_eq!(
            item_block_of(item("redstone")),
            crate::minecraft_data::id_by_name("redstone_wire"),
            "redstone pose `redstone_wire` (ItemNameBlockItem)"
        );
        assert_eq!(item_block_of(item("stick")), None);
        // La récolte de blé ne pose pas la culture (`wheat`).
        assert_eq!(item_block_of(item("wheat")), None);
        assert_eq!(item_block_of(0), None, "air");
    }

    /// Chaque item du jeu résout une icône : texture d'item, bloc homonyme,
    /// ou (jamais atteint en pratique) le repli documenté.
    #[test]
    fn every_item_resolves_an_icon() {
        data();
        let mut with_texture = 0usize;
        let mut with_block = 0usize;
        let mut placeholder = 0usize;
        for &id in all_item_ids() {
            let icon = item_icon(id);
            assert!(!icon.is_empty(), "icône vide pour l'item {id}");
            if id == 0 {
                // `air` n'est pas un item affichable : repli neutre assumé.
                placeholder += 1;
                assert_eq!(icon, ITEM_ICON_FALLBACK);
                continue;
            }
            if item_has_icon_texture(id) {
                with_texture += 1;
                assert!(icon.starts_with("minecraft_textures_"), "{icon}");
            } else if item_block_of(id).is_some() {
                with_block += 1;
                // L'icône vient du registre de rendu ; sans registre (ou avec
                // un registre de test sans icônes), c'est le repli neutre.
                let block = item_block_of(id).unwrap();
                match crate::registry::icon(block).filter(|t| !t.is_empty()) {
                    Some(tex) => assert_eq!(icon, tex, "icône du bloc {block} (item {id})"),
                    None => assert_eq!(icon, ITEM_ICON_FALLBACK),
                }
            } else {
                placeholder += 1;
                assert_eq!(icon, ITEM_ICON_FALLBACK);
            }
        }
        // Aucun item réel n'est sans texture **et** sans bloc : le repli n'est
        // jamais atteint hors `air` (les 582 PNG + règles 2-5 couvrent les 399
        // items purs, les blocs viennent du registre de rendu).
        assert_eq!(placeholder, 1, "seul air tombe sur le repli");
        assert_eq!(with_texture + with_block, 1254);
        assert!(
            with_texture >= 399,
            "399 items purs au moins ({with_texture})"
        );
    }

    /// Règles 2-5 : première frame d'animation, arbalète, œufs, alias.
    #[test]
    fn icon_fallback_rules() {
        data();
        let item = |name: &str| crate::minecraft_data::item_id_by_name(name).unwrap() as u16;
        assert_eq!(
            item_icon_texture(item("diamond")).unwrap(),
            "minecraft_textures_item_diamond"
        );
        assert_eq!(
            item_icon_texture(item("wooden_sword")).unwrap(),
            "minecraft_textures_item_wooden_sword"
        );
        // 1re frame des textures animées.
        assert_eq!(
            item_icon_texture(item("clock")).unwrap(),
            "minecraft_textures_item_clock_00"
        );
        assert_eq!(
            item_icon_texture(item("compass")).unwrap(),
            "minecraft_textures_item_compass_00"
        );
        assert_eq!(
            item_icon_texture(item("recovery_compass")).unwrap(),
            "minecraft_textures_item_recovery_compass_00"
        );
        assert_eq!(
            item_icon_texture(item("crossbow")).unwrap(),
            "minecraft_textures_item_crossbow_standby"
        );
        // Œufs d'apparition : base Vanilla (overlay non composé).
        assert_eq!(
            item_icon_texture(item("cow_spawn_egg")).unwrap(),
            "minecraft_textures_item_spawn_egg"
        );
        // Alias explicites.
        assert_eq!(
            item_icon_texture(item("shield")).unwrap(),
            "minecraft_textures_entity_shield_base"
        );
        assert_eq!(
            item_icon_texture(item("tipped_arrow")).unwrap(),
            "minecraft_textures_item_tipped_arrow_base"
        );
        assert_eq!(
            item_icon_texture(item("enchanted_golden_apple")).unwrap(),
            "minecraft_textures_item_golden_apple"
        );
        assert_eq!(
            item_icon_texture(item("debug_stick")).unwrap(),
            "minecraft_textures_item_stick"
        );
        // Un bloc sans texture d'item retombe sur le registre de rendu.
        assert!(item_icon_texture(item("stone")).is_none());
        assert!(item_block_of(item("stone")).is_some());
    }

    #[test]
    fn loaded_flag_and_unknown_ids() {
        data();
        assert!(loaded());
        assert!(item_info(20_000).is_none());
        assert_eq!(item_max_stack(20_000), 64, "repli 64");
        assert_eq!(item_icon(20_000), ITEM_ICON_FALLBACK);
        assert!(all_item_ids().contains(&0));
    }
    /// **Kelp** (id 222) : l'icône de l'item est sa texture dédiée
    /// `textures/item/kelp.png` (modèle `item/kelp` → `item/generated`,
    /// `layer0 = minecraft:item/kelp`), jamais la texture animée du bloc
    /// `textures/block/kelp.png` (16×320). `dried_kelp` suit la même règle.
    #[test]
    fn kelp_item_icon_is_item_texture() {
        data();
        assert_eq!(item_registry_name(222), Some("kelp"));
        assert_eq!(
            item_icon_texture(222),
            Some("minecraft_textures_item_kelp")
        );
        assert_eq!(item_icon(222), "minecraft_textures_item_kelp");
        assert_ne!(item_icon(222), "minecraft_textures_block_kelp");
        assert_eq!(
            item_icon(944),
            "minecraft_textures_item_dried_kelp",
            "dried_kelp : texture d'item dédiée"
        );
    }

}
