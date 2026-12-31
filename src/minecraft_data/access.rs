// minecraft_data/access.rs - Accesseurs publics sur les registres chargés.

use super::load::{
    BLOCK_NAME_DENSE, BY_ID, BY_NAME, DROPS, ID_BOXES, ITEM_ID, ITEM_NAME, ITEM_NAME_DENSE, LANG,
    RECIPES, REQUIRES_TOOL,
};
use super::types::{BlockInfo, DropEntry, Recipe};
use crate::world::block::block_of_state;
use std::sync::OnceLock;

/// Traduction de la langue active, avec repli `en_us` (`language.json`), ou ""
/// si absente. L'overlay (`fr_fr`…) ne remplace que les clés qu'il contient.
pub fn lang(key: &str) -> &'static str {
    if let Some(s) = super::load::locale_lang(key) {
        return s;
    }
    if let Some(map) = LANG.get() {
        if let Some(s) = map.get(key) {
            return s.as_str();
        }
    }
    ""
}

/// Vrai si la clé existe dans la langue active **ou** en `en_us`.
pub fn lang_exists(key: &str) -> bool {
    super::load::locale_lang(key).is_some()
        || LANG.get().map(|m| m.contains_key(key)).unwrap_or(false)
}

pub fn block_by_id(id: u16) -> Option<&'static BlockInfo> {
    BY_ID.get()?.get(id as usize)
}
pub fn id_by_name(name: &str) -> Option<u16> {
    BY_NAME.get()?.get(name).copied()
}
pub fn item_name_by_id(id: u32) -> Option<&'static str> {
    if let Some(table) = ITEM_NAME_DENSE.get() {
        if let Some(slot) = table.get(id as usize) {
            return *slot;
        }
        return None;
    }
    ITEM_NAME.get()?.get(&id).map(|s| s.as_str())
}
pub fn item_id_by_name(name: &str) -> Option<u32> {
    ITEM_ID.get()?.get(name).copied()
}
/// Id d'item Prismarine en `u16` (tous les ids d'items.json tiennent sur 16
/// bits) — utilisé par les drops pour accepter un id d'item (`ItemEntity`).
pub fn item_id_u16(name: &str) -> Option<u16> {
    item_id_by_name(name).and_then(|id| u16::try_from(id).ok())
}
pub fn block_info(name: &str) -> Option<&'static BlockInfo> {
    let id = id_by_name(name)?;
    block_by_id(id)
}
pub fn block_count() -> usize {
    BY_ID.get().map(|v| v.len()).unwrap_or(0)
}
pub fn item_count() -> usize {
    ITEM_NAME.get().map(|m| m.len()).unwrap_or(0)
}
pub fn recipe_count() -> usize {
    RECIPES
        .get()
        .map(|m| m.values().map(|v| v.len()).sum())
        .unwrap_or(0)
}

/// Boîtes de collision d'un ID de bloc (données officielles).
pub fn collision_boxes(id: u16) -> Option<&'static [[f32; 6]]> {
    ID_BOXES.get()?.get(id as usize).map(|v| v.as_slice())
}

// ── Formes de collision **par état** (blockCollisionShapes.json) ─────────────
//
// Prismarine stocke, pour chaque bloc, soit un id de forme unique (appliqué à
// tous ses états), soit un **tableau indexé par l'index d'état dans le bloc**
// (`state - minStateId`). `load.rs` a déjà résolu ces tableaux dans
// `BlockInfo::shapes` (une entrée par état du bloc, dans l'ordre Prismarine).
// Il ne manque que l'index : la table ci-dessous le déduit du registre
// `world::block` (les plages d'états d'un bloc sont contiguës : un changement
// de `block_of_state` marque le `minStateId` suivant).

/// Table `état → index dans son bloc` (`état - minStateId`), construite une
/// fois depuis le registre d'états. Vide si les données d'états sont absentes.
static STATE_INDEX: OnceLock<Vec<u16>> = OnceLock::new();

/// Index d'état dans son bloc, `None` sans registre d'états installé.
///
/// La table n'est construite qu'**après** installation du registre : un appel
/// précoce (avant `minecraft_data::init`) ne fige pas une table vide dans le
/// `OnceLock`.
fn state_index_in_block(state: u16) -> Option<usize> {
    let count = crate::world::block::state_count();
    if count == 0 {
        return None;
    }
    let table = STATE_INDEX.get_or_init(|| {
        let mut table = vec![0u16; count];
        let mut min = 0u16;
        let mut prev = u16::MAX;
        for s in 0..count as u32 {
            let s = s as u16;
            let block = crate::world::block::block_of_state(s);
            if block != prev {
                min = s;
                prev = block;
            }
            table[s as usize] = s - min;
        }
        table
    });
    table.get(state as usize).map(|&i| i as usize)
}

/// Boîtes de collision locales d'un **état** de bloc (unités 0..1), sans
/// allocation : tranche `'static` vers les données chargées.
///
/// - `Some(&[])` : l'état est traversable (air, eau, plante…) ;
/// - `Some(boxes)` : forme exacte de l'état ;
/// - `None` : pas de données de collision pour ce bloc (repli au niveau bloc
///   via [`collision_boxes`]).
///
/// L'état doit appartenir à `self` (cf. [`collision_boxes_for_state`]).
pub fn state_boxes_of(state: u16) -> Option<&'static [[f32; 6]]> {
    let info = block_by_id(block_of_state(state))?;
    info.state_boxes(state)
}

/// Boîtes de collision d'un **état** de bloc (copie allouée).
///
/// Repli documenté : si les données par état manquent (bloc absent de
/// `blockCollisionShapes.json`), la forme **représentative du bloc** est
/// utilisée (`collision_boxes(block_of_state(state))`) ; à défaut, vide.
pub fn collision_boxes_for_state(state: u16) -> Vec<[f32; 6]> {
    let block = block_of_state(state);
    if let Some(boxes) = state_boxes_of(state) {
        return boxes.to_vec();
    }
    collision_boxes(block)
        .map(|b| b.to_vec())
        .unwrap_or_default()
}

pub fn hardness(id: u16) -> f32 {
    block_by_id(id).map(|b| b.hardness).unwrap_or(1.0)
}
pub fn diggable(id: u16) -> bool {
    block_by_id(id).map(|b| b.diggable).unwrap_or(false)
}
pub fn material(id: u16) -> &'static str {
    block_by_id(id).map(|b| b.material.as_str()).unwrap_or("")
}
pub fn block_name(id: u16) -> &'static str {
    if let Some(table) = BLOCK_NAME_DENSE.get() {
        if let Some(name) = table.get(id as usize) {
            return name;
        }
        return "unknown";
    }
    block_by_id(id)
        .map(|b| b.name.as_str())
        .unwrap_or("unknown")
}
pub fn display_name(id: u16) -> &'static str {
    block_by_id(id)
        .map(|b| b.display_name.as_str())
        .unwrap_or("Unknown")
}
pub fn stack_size(id: u16) -> u32 {
    block_by_id(id).map(|b| b.stack_size).unwrap_or(64)
}

/// Drops d'un bloc.
pub fn drops(id: u16) -> &'static [DropEntry] {
    DROPS
        .get()
        .and_then(|m| m.get(&id))
        .map(|v| v.as_slice())
        .unwrap_or(&[])
}

/// Recettes produisant un item (par id d'item).
pub fn recipes_for(item_id: u32) -> Option<&'static Vec<Recipe>> {
    RECIPES.get()?.get(&item_id)
}

/// Recherche des recettes dont le résultat correspond à un bloc (par nom).
pub fn recipes_for_block(block_id: u16) -> Option<&'static Vec<Recipe>> {
    let name = block_name(block_id);
    let item = item_id_by_name(name)?;
    recipes_for(item)
}

/// Nombre total de recettes indexées.
pub fn all_recipe_results() -> Vec<u32> {
    RECIPES
        .get()
        .map(|m| m.keys().copied().collect())
        .unwrap_or_default()
}

/// Indique si le bloc est de l'eau/lave (passe transparente).
pub fn is_fluid(id: u16) -> bool {
    matches!(block_name(id), "water" | "lava")
}

/// Le bloc exige-t-il un outil correct pour être récolté ? Équivalent Vanilla
/// `BlockState.requiresCorrectToolForDrops()` : `harvestTools` non vide dans
/// blocks.json (pierre, minerais, neige…). Faux si les données sont absentes.
pub fn requires_tool(id: u16) -> bool {
    REQUIRES_TOOL
        .get()
        .and_then(|v| v.get(id as usize).copied())
        .unwrap_or(false)
}

/// Le bloc peut-il être **remplacé** par une pose ? Équivalent Vanilla
/// `BlockTags.REPLACEABLE` (1.20.1) : air, fluides, herbes hautes, neige…
/// Liste documentée (noms Prismarine) — utilisée par `place_block`.
pub fn is_replaceable(id: u16) -> bool {
    matches!(
        block_name(id),
        // Air (les 3 variantes)
        "air" | "cave_air" | "void_air"
        // Fluides
        | "water" | "lava" | "bubble_column"
        // Végétation sans collision
        | "grass" | "fern" | "dead_bush" | "tall_grass" | "seagrass"
        | "vine" | "glow_lichen" | "hanging_roots" | "moss_carpet"
        | "mangrove_roots"
        // Divers remplaçables
        | "snow" | "fire" | "soul_fire" | "light" | "structure_void" | "sculk_vein"
    )
}

// Note : `minecraft_data/mod.rs` n'est pas dans le périmètre d'écriture et ne
// re-exporte que la liste de fonctions existante ; ces méthodes publiques sur
// `BlockInfo` (type déjà re-exporté) rendent `requires_tool`/`is_replaceable`
// accessibles au reste du crate sans toucher à mod.rs.
impl BlockInfo {
    /// Voir [`requires_tool`].
    pub fn requires_tool(&self) -> bool {
        requires_tool(self.id)
    }

    /// Voir [`is_replaceable`].
    pub fn is_replaceable(&self) -> bool {
        is_replaceable(self.id)
    }

    /// Boîtes de collision d'un état de ce bloc, **sans allocation** (tranche
    /// `'static` vers les données chargées). `None` si le bloc n'a pas de
    /// données par état. `Some(&[])` = état traversable.
    pub fn state_boxes(&self, state: u16) -> Option<&[[f32; 6]]> {
        if self.shapes.is_empty() {
            return None;
        }
        // Forme unique (`ShapeIndex::One`) : valable pour tous les états.
        if self.shapes.len() == 1 {
            return Some(self.shapes[0].as_slice());
        }
        let idx = state_index_in_block(state)?;
        self.shapes.get(idx).map(|v| v.as_slice())
    }

    /// Variante méthode de [`collision_boxes_for_state`] (alloue) : utile au
    /// reste du crate, qui ne peut pas nommer le module privé `access`.
    /// L'état doit appartenir à ce bloc, sinon repli sur sa forme représentative.
    pub fn collision_boxes_for_state(&self, state: u16) -> Vec<[f32; 6]> {
        if block_of_state(state) == self.id {
            collision_boxes_for_state(state)
        } else {
            self.state_boxes(state)
                .map(|b| b.to_vec())
                .unwrap_or_else(|| {
                    collision_boxes(self.id)
                        .map(|b| b.to_vec())
                        .unwrap_or_default()
                })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::chunk::{
        BLOCK_AIR, BLOCK_DIRT, BLOCK_GRASS_PLANT, BLOCK_OAK_LOG, BLOCK_STONE, BLOCK_WATER,
    };

    fn data() {
        // Charge les JSON Prismarine (idempotent) — requis par ces tests.
        assert!(
            crate::minecraft_data::init(),
            "minecraft_data_json/data/pc/1.20 absent"
        );
    }

    #[test]
    fn requires_tool_matches_vanilla() {
        data();
        // Pierre / minerais : pickaxe requise (harvestTools présent).
        assert!(requires_tool(BLOCK_STONE));
        assert!(requires_tool(43)); // coal_ore
        assert!(requires_tool(179)); // diamond_ore
                                     // Terre / sable / gravier / bûche : aucun outil requis.
        assert!(!requires_tool(BLOCK_DIRT));
        assert!(!requires_tool(34)); // sand
        assert!(!requires_tool(37)); // gravel
        assert!(!requires_tool(BLOCK_OAK_LOG));
        assert!(!requires_tool(BLOCK_AIR));
    }

    #[test]
    fn block_info_methods_delegate() {
        data();
        let stone = block_by_id(BLOCK_STONE).expect("stone");
        assert!(stone.requires_tool());
        assert!(!stone.is_replaceable());
        let air = block_by_id(BLOCK_AIR).expect("air");
        assert!(air.is_replaceable());
    }

    #[test]
    fn is_replaceable_lists_vanilla_tag() {
        data();
        // Remplaçables (BlockTags.REPLACEABLE) : air, eau, herbe haute, neige.
        assert!(is_replaceable(BLOCK_AIR));
        assert!(is_replaceable(BLOCK_WATER));
        assert!(is_replaceable(BLOCK_GRASS_PLANT));
        assert!(is_replaceable(501)); // tall_grass
        assert!(is_replaceable(247)); // snow (couche)
                                      // Non remplaçables : pierre, bûche.
        assert!(!is_replaceable(BLOCK_STONE));
        assert!(!is_replaceable(BLOCK_OAK_LOG));
    }

    #[test]
    fn item_ids_resolve_for_drops() {
        data();
        // Les items « purs » des drops (registre items.json, distinct des blocs).
        assert_eq!(item_id_by_name("coal"), Some(762));
        assert_eq!(item_id_by_name("diamond"), Some(764));
        assert_eq!(item_id_by_name("flint"), Some(840));
        assert_eq!(item_id_by_name("stick"), Some(807));
        assert_eq!(item_id_by_name("apple"), Some(759));
        assert_eq!(item_id_u16("coal"), Some(762));
        assert_eq!(item_id_u16("inconnu_xyz"), None);
        // `coal` n'est pas un bloc : la résolution bloc échoue (id d'item gardé).
        assert_eq!(id_by_name("coal"), None);
        assert_eq!(id_by_name("coal_ore"), Some(43));
    }

    // ── Formes de collision par état ─────────────────────────────────────────

    const FULL: [f32; 6] = [0.0, 0.0, 0.0, 1.0, 1.0, 1.0];
    const SLAB_BOTTOM: [f32; 6] = [0.0, 0.0, 0.0, 1.0, 0.5, 1.0];
    const SLAB_TOP: [f32; 6] = [0.0, 0.5, 0.0, 1.0, 1.0, 1.0];

    /// L'escalier en chêne a **2 boîtes par état**, orientées selon `facing` :
    /// facing=north → marche au nord (z 0..0.5) ; facing=east → marche à l'est.
    #[test]
    fn formes_escalier_par_orientation() {
        data();
        use crate::world::block::state_with;

        let north = state_with(
            crate::world::chunk::BLOCK_OAK_STAIRS,
            &[("facing", "north")],
        )
        .unwrap();
        let east =
            state_with(crate::world::chunk::BLOCK_OAK_STAIRS, &[("facing", "east")]).unwrap();
        let boxes_n = collision_boxes_for_state(north);
        let boxes_e = collision_boxes_for_state(east);
        assert_eq!(boxes_n.len(), 2, "escalier droit = base + marche");
        assert_eq!(boxes_e.len(), 2);
        assert_eq!(boxes_n[0], SLAB_BOTTOM, "base pleine 0..0.5");
        assert_eq!(boxes_e[0], SLAB_BOTTOM);
        // Marche north : z ∈ [0.5, 1] ; marche east : x ∈ [0.5, 1].
        assert_eq!(boxes_n[1], [0.0, 0.5, 0.0, 1.0, 1.0, 0.5]);
        assert_eq!(boxes_e[1], [0.5, 0.5, 0.0, 1.0, 1.0, 1.0]);
        assert_ne!(boxes_n, boxes_e, "deux orientations = deux formes");

        // half=top : la marche passe dans la moitié supérieure.
        let north_top = state_with(
            crate::world::chunk::BLOCK_OAK_STAIRS,
            &[("facing", "north"), ("half", "top")],
        )
        .unwrap();
        let boxes_nt = collision_boxes_for_state(north_top);
        assert_eq!(boxes_nt.len(), 2);
        assert_eq!(boxes_nt[0], [0.0, 0.0, 0.0, 1.0, 1.0, 0.5]);
        assert_eq!(boxes_nt[1], [0.0, 0.5, 0.5, 1.0, 1.0, 1.0]);
    }

    /// Dalle : 1 seule boîte, `0..0.5` (bottom), `0.5..1` (top), cube plein
    /// pour `type=double`.
    #[test]
    fn formes_dalle_par_type() {
        data();
        use crate::world::block::state_with;

        let bottom =
            state_with(crate::world::chunk::BLOCK_OAK_SLAB, &[("type", "bottom")]).unwrap();
        let top = state_with(crate::world::chunk::BLOCK_OAK_SLAB, &[("type", "top")]).unwrap();
        let double =
            state_with(crate::world::chunk::BLOCK_OAK_SLAB, &[("type", "double")]).unwrap();
        assert_eq!(collision_boxes_for_state(bottom), vec![SLAB_BOTTOM]);
        assert_eq!(collision_boxes_for_state(top), vec![SLAB_TOP]);
        assert_eq!(collision_boxes_for_state(double), vec![FULL]);
    }

    /// Forme **unique** (bûche, pierre) : identique pour tous les états ;
    /// eau/plante : forme vide ; état inconnu : repli vide (jamais de panic).
    #[test]
    fn formes_uniques_et_etats_vides() {
        data();
        let log_y = crate::world::block::default_state(crate::world::chunk::BLOCK_OAK_LOG);
        let log_x =
            crate::world::block::state_with(crate::world::chunk::BLOCK_OAK_LOG, &[("axis", "x")])
                .unwrap();
        assert_eq!(
            collision_boxes_for_state(log_y),
            vec![FULL],
            "bûche = cube plein"
        );
        assert_eq!(
            collision_boxes_for_state(log_x),
            vec![FULL],
            "axis ne change pas la collision"
        );

        let stone = crate::world::block::default_state(crate::world::chunk::BLOCK_STONE);
        assert_eq!(collision_boxes_for_state(stone), vec![FULL]);

        let water = crate::world::block::default_state(crate::world::chunk::BLOCK_WATER);
        assert!(
            collision_boxes_for_state(water).is_empty(),
            "eau = traversable"
        );
        assert!(collision_boxes_for_state(0).is_empty(), "air = traversable");

        // Méthode `BlockInfo` (sans allocation) : mêmes formes que la fonction.
        let info = block_by_id(crate::world::chunk::BLOCK_OAK_STAIRS).expect("oak_stairs");
        let state = crate::world::block::state_with(
            crate::world::chunk::BLOCK_OAK_STAIRS,
            &[("facing", "east")],
        )
        .unwrap();
        assert_eq!(
            info.state_boxes(state),
            Some(collision_boxes_for_state(state).as_slice())
        );
        assert_eq!(
            info.collision_boxes_for_state(state),
            collision_boxes_for_state(state)
        );
    }

    /// Tables `nom → id` à hachage rapide : égalité stricte avec l'ancien
    /// `HashMap` SipHash pour tous les noms de blocs et d'items, et `None`
    /// pour un nom inconnu.
    #[test]
    fn tables_nom_vers_id_hachage_rapide_equivalentes() {
        data();
        let blocks = crate::minecraft_data::load::BY_NAME.get().expect("blocks");
        let items = crate::minecraft_data::load::ITEM_ID.get().expect("items");
        for (name, &id) in blocks.iter() {
            assert_eq!(id_by_name(name), Some(id), "bloc {name}");
        }
        for (name, &id) in items.iter() {
            assert_eq!(item_id_by_name(name), Some(id), "item {name}");
        }
        assert_eq!(id_by_name("bloc_inexistant"), None);
        assert_eq!(item_id_by_name("item_inexistant"), None);
        assert_eq!(id_by_name(""), None);
    }

    /// **Mesure reproductible** (`#[ignore]`) : 2 000 000 de recherches
    /// `id_by_name` — ancien `HashMap` SipHash contre `FastStrHasher`.
    /// `cargo test --bin minecraft_rs --profile test bench_id_by_name_fast_hasher -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn bench_id_by_name_fast_hasher() {
        data();
        let fast = crate::minecraft_data::load::BY_NAME.get().expect("blocks");
        let slow: std::collections::HashMap<String, u16> =
            fast.iter().map(|(k, v)| (k.clone(), *v)).collect();
        let names: Vec<&str> = fast.keys().map(|s| s.as_str()).collect();
        let n = 2_000_000usize;
        let mut acc_slow = 0u64;
        let mut acc_fast = 0u64;
        let mut best_slow = f64::MAX;
        let mut best_fast = f64::MAX;
        for _ in 0..5 {
            let t = std::time::Instant::now();
            for i in 0..n {
                let name = names[(i * 7919) % names.len()];
                acc_slow += slow.get(name).copied().unwrap_or(0) as u64;
            }
            best_slow = best_slow.min(t.elapsed().as_secs_f64() * 1000.0);
            let t = std::time::Instant::now();
            for i in 0..n {
                let name = names[(i * 7919) % names.len()];
                acc_fast += id_by_name(name).unwrap_or(0) as u64;
            }
            best_fast = best_fast.min(t.elapsed().as_secs_f64() * 1000.0);
        }
        assert_eq!(acc_slow, acc_fast);
        println!(
            "[ID-BY-NAME-FAST] {n} recherches ({} noms) : SipHash {best_slow:.3} ms → Fx-like {best_fast:.3} ms (×{:.2})",
            names.len(),
            best_slow / best_fast.max(1e-9)
        );
    }

    /// Table dense `id d'item → nom` : égalité stricte avec le `HashMap`
    /// historique pour tous les ids (y compris trous et ids hors bornes).
    #[test]
    fn item_name_dense_equivalent_au_hashmap() {
        data();
        let raw = crate::minecraft_data::load::ITEM_NAME.get().expect("items.json");
        let max_id = raw.keys().copied().max().unwrap_or(0);
        for id in 0..=max_id.saturating_add(64) {
            let expected = raw.get(&id).map(|s| s.as_str());
            assert_eq!(item_name_by_id(id), expected, "item {id}");
        }
        assert_eq!(item_name_by_id(u32::MAX), None);
        assert!(item_count() > 100);
    }

    /// **Mesure reproductible** (`#[ignore]`) : 2 000 000 de lectures
    /// `item_name_by_id` (équipement/rendu/IA) — `HashMap` vs table dense.
    /// `cargo test --bin minecraft_rs --profile test bench_item_name_dense -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn bench_item_name_dense() {
        data();
        let raw = crate::minecraft_data::load::ITEM_NAME.get().expect("items.json");
        let max_id = raw.keys().copied().max().unwrap_or(0);
        let ids: Vec<u32> = (0..=max_id).collect();
        let n = 2_000_000usize;
        let mut acc_slow = 0u64;
        let mut acc_fast = 0u64;
        let mut best_slow = f64::MAX;
        let mut best_fast = f64::MAX;
        for _ in 0..5 {
            let t = std::time::Instant::now();
            for i in 0..n {
                let id = ids[(i * 7919) % ids.len()];
                acc_slow += raw.get(&id).map_or(0, |s| s.len() as u64);
            }
            best_slow = best_slow.min(t.elapsed().as_secs_f64() * 1000.0);
            let t = std::time::Instant::now();
            for i in 0..n {
                let id = ids[(i * 7919) % ids.len()];
                acc_fast += item_name_by_id(id).map_or(0, |s| s.len() as u64);
            }
            best_fast = best_fast.min(t.elapsed().as_secs_f64() * 1000.0);
        }
        assert_eq!(acc_slow, acc_fast);
        println!(
            "[ITEM-NAME-DENSE] {n} lectures ({} ids) : hashmap {best_slow:.3} ms → dense {best_fast:.3} ms (×{:.2})",
            ids.len(),
            best_slow / best_fast.max(1e-9)
        );
    }

    /// Table dense `id de bloc → nom` : égalité stricte avec l'ancien chemin
    /// (`block_by_id` + `BlockInfo::name`) pour tous les ids, trous et
    /// ids hors bornes compris.
    #[test]
    fn block_name_dense_equivalent_a_block_by_id() {
        data();
        let count = block_count();
        assert!(count > 100);
        for id in 0..=(count as u16).saturating_add(64) {
            let expected = block_by_id(id)
                .map(|b| b.name.as_str())
                .unwrap_or("unknown");
            assert_eq!(block_name(id), expected, "bloc {id}");
        }
        assert_eq!(block_name(u16::MAX), "unknown");
    }

    /// **Mesure reproductible** (`#[ignore]`) : 2 000 000 de lectures
    /// `block_name` (IA/physique/mesher/rendu) — ancien chemin `block_by_id`
    /// + `String` contre la table dense.
    /// `cargo test --bin minecraft_rs --profile test bench_block_name_dense -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn bench_block_name_dense() {
        data();
        let count = block_count();
        let ids: Vec<u16> = (0..count as u16).collect();
        let n = 2_000_000usize;
        let mut acc_slow = 0u64;
        let mut acc_fast = 0u64;
        let mut best_slow = f64::MAX;
        let mut best_fast = f64::MAX;
        for _ in 0..5 {
            let t = std::time::Instant::now();
            for i in 0..n {
                let id = ids[(i * 7919) % ids.len()];
                acc_slow += super::block_by_id(id)
                    .map(|b| b.name.as_str())
                    .unwrap_or("unknown")
                    .len() as u64;
            }
            best_slow = best_slow.min(t.elapsed().as_secs_f64() * 1000.0);
            let t = std::time::Instant::now();
            for i in 0..n {
                let id = ids[(i * 7919) % ids.len()];
                acc_fast += block_name(id).len() as u64;
            }
            best_fast = best_fast.min(t.elapsed().as_secs_f64() * 1000.0);
        }
        assert_eq!(acc_slow, acc_fast);
        println!(
            "[BLOCK-NAME-DENSE] {n} lectures ({} ids) : block_by_id {best_slow:.3} ms → dense {best_fast:.3} ms (×{:.2})",
            ids.len(),
            best_slow / best_fast.max(1e-9)
        );
    }
}
