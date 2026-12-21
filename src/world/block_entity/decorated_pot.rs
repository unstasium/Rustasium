// world/block_entity/decorated_pot.rs - Pot décoré (`DecoratedPotBlockEntity`,
// Minecraft 1.20.1).
//
// Portage de `mcp_reborn/.../block/entity/DecoratedPotBlockEntity.java`,
// `DecoratedPotPatterns.java` et `DecoratedPotBlock.java` :
//   · **quatre faces** `back`/`left`/`right`/`front` (`Decorations`), chacune un
//     item (`Items.BRICK` par défaut) ; NBT `sherds` = liste de **4 chaînes**
//     dans l'ordre `back, left, right, front` (record `Decorations.sorted()`) ;
//   · aucun inventaire, aucun `serverTick`, **aucune animation de casse**
//     (`wobble`) en 1.20.1 : le renderer officiel ne fait que le modèle de base
//     + une texture de motif par face (`DecoratedPotRenderer`) ; l'état `cracked`
//     ne change que le `SoundType` (`DECORATED_POT_CRACKED`) ;
//   · `playerWillDestroy` : un outil du tag `breaks_decorated_pots` sans
//     `silk_touch` fait tomber les **quatre** items de `sherds` (brick inclus) ;
//     sinon le pot tombe (le NBT d'item `BlockEntityTag.sherds`, copié par la
//     table Vanilla, n'est pas représenté par `ItemMeta` — écart documenté) ;
//   · le crafting (`crafting_decorated_pot`) n'est pas modélisé par le moteur :
//     les items décorés viennent d'un monde Java importé ou du créatif.
//
// Les commentaires « 1.20.1 » sont volontaires : l'inventaire de pot, le
// `wobble` et la comparaison/hopper appartiennent à des versions ultérieures
// (1.20.4+) et ne doivent pas être inventés ici.

use std::collections::HashMap;

use mc_anvil::nbt::Tag;

/// Clé NBT (`DecoratedPotBlockEntity.TAG_SHERDS`).
pub const TAG_SHERDS: &str = "sherds";
/// Item par défaut d'une face (`Decorations.EMPTY`).
pub const DEFAULT_SHERD: &str = "brick";
/// Ordre du record `Decorations` / de la liste NBT.
pub const SIDES: [&str; 4] = ["back", "left", "right", "front"];

/// Vrai si l'id de bloc est un pot décoré.
pub fn is_block(id: u16) -> bool {
    crate::minecraft_data::block_name(id) == "decorated_pot"
}

/// `DecoratedPotPatterns.ITEM_TO_POT_TEXTURE` : item → suffixe de texture sous
/// `entity/decorated_pot/`. `decorated_pot_side` est la brique.
pub fn pattern_texture(item: &str) -> &'static str {
    let item = item.strip_prefix("minecraft:").unwrap_or(item);
    match item {
        "angler_pottery_sherd" => "angler_pottery_pattern",
        "archer_pottery_sherd" => "archer_pottery_pattern",
        "arms_up_pottery_sherd" => "arms_up_pottery_pattern",
        "blade_pottery_sherd" => "blade_pottery_pattern",
        "brewer_pottery_sherd" => "brewer_pottery_pattern",
        "burn_pottery_sherd" => "burn_pottery_pattern",
        "danger_pottery_sherd" => "danger_pottery_pattern",
        "explorer_pottery_sherd" => "explorer_pottery_pattern",
        "friend_pottery_sherd" => "friend_pottery_pattern",
        "heart_pottery_sherd" => "heart_pottery_pattern",
        "heartbreak_pottery_sherd" => "heartbreak_pottery_pattern",
        "howl_pottery_sherd" => "howl_pottery_pattern",
        "miner_pottery_sherd" => "miner_pottery_pattern",
        "mourner_pottery_sherd" => "mourner_pottery_pattern",
        "plenty_pottery_sherd" => "plenty_pottery_pattern",
        "prize_pottery_sherd" => "prize_pottery_pattern",
        "sheaf_pottery_sherd" => "sheaf_pottery_pattern",
        "shelter_pottery_sherd" => "shelter_pottery_pattern",
        "skull_pottery_sherd" => "skull_pottery_pattern",
        "snort_pottery_sherd" => "snort_pottery_pattern",
        // `Items.BRICK` et tout item inconnu : `getMaterial` retombe sur la
        // texture `decorated_pot_side`.
        _ => "decorated_pot_side",
    }
}

/// Les 20 sherds de 1.20.1 (`VanillaItemTagsProvider.DECORATED_POT_SHERDS`).
pub const POTTERY_SHERDS: [&str; 20] = [
    "angler_pottery_sherd",
    "archer_pottery_sherd",
    "arms_up_pottery_sherd",
    "blade_pottery_sherd",
    "brewer_pottery_sherd",
    "burn_pottery_sherd",
    "danger_pottery_sherd",
    "explorer_pottery_sherd",
    "friend_pottery_sherd",
    "heart_pottery_sherd",
    "heartbreak_pottery_sherd",
    "howl_pottery_sherd",
    "miner_pottery_sherd",
    "mourner_pottery_sherd",
    "plenty_pottery_sherd",
    "prize_pottery_sherd",
    "sheaf_pottery_sherd",
    "shelter_pottery_sherd",
    "skull_pottery_sherd",
    "snort_pottery_sherd",
];

/// Vrai si l'item est un pot décoré (`ItemTags.BREAKS_DECORATED_POTS` =
/// `#tools` : épées, haches, pioches, pelles, houes + trident).
pub fn breaks_decorated_pots(item: Option<&str>) -> bool {
    let Some(item) = item else {
        return false;
    };
    let item = item.strip_prefix("minecraft:").unwrap_or(item);
    item == "trident"
        || item.ends_with("_sword")
        || item.ends_with("_axe")
        || item.ends_with("_pickaxe")
        || item.ends_with("_shovel")
        || item.ends_with("_hoe")
}

/// Décoration d'un pot : un item par face (`Decorations`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Decorations {
    pub back: String,
    pub left: String,
    pub right: String,
    pub front: String,
}

impl Default for Decorations {
    fn default() -> Self {
        Self::bricks()
    }
}

impl Decorations {
    /// `Decorations.EMPTY` : quatre briques.
    pub fn bricks() -> Self {
        Self {
            back: DEFAULT_SHERD.to_string(),
            left: DEFAULT_SHERD.to_string(),
            right: DEFAULT_SHERD.to_string(),
            front: DEFAULT_SHERD.to_string(),
        }
    }

    /// Construit depuis la liste NBT (index 0..3 = back, left, right, front).
    /// Les éléments manquants retombent sur `brick` (`itemFromTag`).
    pub fn from_list(items: &[String]) -> Self {
        let get = |i: usize| -> String {
            items
                .get(i)
                .map(|s| normalize_item(s))
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| DEFAULT_SHERD.to_string())
        };
        Self {
            back: get(0),
            left: get(1),
            right: get(2),
            front: get(3),
        }
    }

    /// `Decorations.load(tag)` : `None`/sans `sherds` → `EMPTY` (briques).
    pub fn from_nbt(tag: Option<&Tag>) -> Self {
        let Some(tag) = tag else {
            return Self::bricks();
        };
        let Some(Tag::List { items, .. }) = tag.get(TAG_SHERDS) else {
            return Self::bricks();
        };
        let list: Vec<String> = items
            .iter()
            .filter_map(|t| t.as_str().map(normalize_item))
            .collect();
        Self::from_list(&list)
    }

    /// `Decorations.save(tag)` : liste de 4 chaînes, toujours écrite.
    pub fn to_nbt(&self) -> Tag {
        let items = self
            .to_list()
            .iter()
            .map(|item| Tag::String(format!("minecraft:{item}")))
            .collect();
        Tag::List {
            elem_type: 8, // String
            items,
        }
    }

    /// Ordre `sorted()` de Vanilla : back, left, right, front.
    pub fn to_list(&self) -> [String; 4] {
        [
            normalize_item(&self.back),
            normalize_item(&self.left),
            normalize_item(&self.right),
            normalize_item(&self.front),
        ]
    }

    /// Drops dynamiques (`DynamicLoot` `minecraft:sherds`) : les quatre items,
    /// dans l'ordre du record.
    pub fn sherd_items(&self) -> [String; 4] {
        self.to_list()
    }

    /// Faces dans l'ordre de rendu du renderer : front, back, left, right
    /// (`DecoratedPotRenderer.render`).
    pub fn render_faces(&self) -> [(&'static str, &str); 4] {
        [
            ("front", &self.front),
            ("back", &self.back),
            ("left", &self.left),
            ("right", &self.right),
        ]
    }

    /// Décoration sérialisée pour `block_entities.json` (table `extra`).
    pub fn to_saved_extra(&self) -> serde_json::Value {
        serde_json::Value::Array(
            self.to_list()
                .iter()
                .map(|s| serde_json::Value::String(s.clone()))
                .collect(),
        )
    }

    /// Relit la table `extra` (`None`/invalide → briques).
    pub fn from_saved_extra(extra: &HashMap<String, serde_json::Value>) -> Self {
        let Some(serde_json::Value::Array(items)) = extra.get(TAG_SHERDS) else {
            return Self::bricks();
        };
        let list: Vec<String> = items
            .iter()
            .filter_map(|v| v.as_str().map(str::to_string))
            .collect();
        Self::from_list(&list)
    }
}

/// `ResourceLocation` courte : retire `minecraft:` (les autres namespaces sont
/// conservés tels quels, comme la clé de registre Java).
fn normalize_item(item: &str) -> String {
    item.strip_prefix("minecraft:").unwrap_or(item).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn data() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
    }

    #[test]
    fn quatre_faces_brick_par_defaut() {
        let d = Decorations::bricks();
        assert_eq!(d.to_list(), ["brick"; 4]);
        assert_eq!(Decorations::default().to_list(), ["brick"; 4]);
        assert_eq!(Decorations::from_list(&[]).to_list(), ["brick"; 4]);
        // Liste courte : les faces absentes sont des briques.
        let short = Decorations::from_list(&["heart_pottery_sherd".to_string()]);
        assert_eq!(short.back, "heart_pottery_sherd");
        assert_eq!(short.left, "brick");
        assert_eq!(short.right, "brick");
        assert_eq!(short.front, "brick");
    }

    #[test]
    fn nbt_sherds_aller_retour_ordre_back_left_right_front() {
        data();
        let decorations = Decorations {
            back: "angler_pottery_sherd".into(),
            left: "archer_pottery_sherd".into(),
            right: "brick".into(),
            front: "heart_pottery_sherd".into(),
        };
        let tag = decorations.to_nbt();
        let Tag::List { elem_type, items } = &tag else {
            panic!("liste attendue");
        };
        assert_eq!(*elem_type, 8, "ListTag<StringTag>");
        assert_eq!(items.len(), 4);
        assert_eq!(
            items
                .iter()
                .map(|t| t.as_str().unwrap())
                .collect::<Vec<_>>(),
            [
                "minecraft:angler_pottery_sherd",
                "minecraft:archer_pottery_sherd",
                "minecraft:brick",
                "minecraft:heart_pottery_sherd"
            ]
        );
        let dek = Tag::Compound(vec![(TAG_SHERDS.to_string(), tag)]);
        assert_eq!(Decorations::from_nbt(Some(&dek)), decorations);
        // NBT absent / mauvais type : briques (`Decorations.EMPTY`).
        assert_eq!(Decorations::from_nbt(None).to_list(), ["brick"; 4]);
        assert_eq!(
            Decorations::from_nbt(Some(&Tag::Compound(vec![]))).to_list(),
            ["brick"; 4]
        );
    }

    #[test]
    fn pattern_textures_1_20_1() {
        assert_eq!(pattern_texture("brick"), "decorated_pot_side");
        assert_eq!(
            pattern_texture("minecraft:heart_pottery_sherd"),
            "heart_pottery_pattern"
        );
        for sherd in POTTERY_SHERDS {
            let stem = sherd.trim_end_matches("_sherd");
            assert_eq!(
                pattern_texture(sherd),
                format!("{stem}_pattern"),
                "{sherd}"
            );
        }
        assert_eq!(pattern_texture("unknown_item"), "decorated_pot_side");
    }

    #[test]
    fn breaks_decorated_pots_tag_tools() {
        for tool in [
            "diamond_pickaxe",
            "netherite_axe",
            "iron_shovel",
            "golden_hoe",
            "wooden_sword",
            "trident",
        ] {
            assert!(breaks_decorated_pots(Some(tool)), "{tool}");
        }
        for item in ["stick", "shears", "brick", "bow"] {
            assert!(!breaks_decorated_pots(Some(item)), "{item}");
        }
        assert!(!breaks_decorated_pots(None));
    }

    #[test]
    fn saved_extra_aller_retour() {
        let d = Decorations {
            back: "brick".into(),
            left: "skull_pottery_sherd".into(),
            right: "brick".into(),
            front: "snort_pottery_sherd".into(),
        };
        let mut extra = HashMap::new();
        extra.insert(TAG_SHERDS.to_string(), d.to_saved_extra());
        assert_eq!(Decorations::from_saved_extra(&extra), d);
        assert_eq!(
            Decorations::from_saved_extra(&HashMap::new()).to_list(),
            ["brick"; 4]
        );
    }
}
