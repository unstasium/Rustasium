// world/block_entity/banner.rs - Bannière (`BannerBlockEntity`, 1.20.1).
//
// Portage fidèle de `net.minecraft.world.level.block.entity.BannerBlockEntity` :
//   · `Patterns` : liste de `{Pattern:<hashname>, Color:<DyeColor id>}` ;
//   · `getPatterns` ajoute **la base** (`BannerPatterns.BASE`, couleur du bloc)
//     avant les motifs de l'item ;
//   · `fromItem` copie `BlockEntityTag.Patterns` **et** le nom personnalisé
//     (`hasCustomHoverName` → `name`, posé sur le block entity) ;
//   · `getItem` reconstruit la pile avec ces mêmes motifs et ce nom
//     (`setHoverName`) ;
//   · `saveAdditional`/`load` : `Patterns` et `CustomName` (composant JSON) ;
//   · `MAX_PATTERNS = 6`.
//
// Les motifs sont portés par [`ItemMeta::patterns`] (format NBT Java exact) :
// un item bannière conservé dans l'inventaire garde ses couches, et la pose
// (`App::place_block`) les recopie dans le block entity. Le rendu
// (`render::block_entity`) reçoit la base teintée + une couche par motif.

use std::collections::HashMap;

use crate::minecraft_data::{BannerPatternInstance, ItemMeta};

/// `BannerBlockEntity.MAX_PATTERNS`.
pub const MAX_PATTERNS: usize = 6;

/// État d'une bannière posée.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct BannerState {
    /// `DyeColor.getId()` de la couleur de base (celle du bloc/item).
    pub base_color: u8,
    /// Motifs de l'item, **sans** la base (comme `itemPatterns`).
    pub patterns: Vec<BannerPatternInstance>,
    /// `BannerBlockEntity.name` : nom personnalisé (`CustomName`, texte brut
    /// décodé du composant JSON comme les autres noms de block entities).
    pub custom_name: Option<String>,
}

impl BannerState {
    pub fn new(base_color: u8) -> Self {
        Self {
            base_color,
            patterns: Vec::new(),
            custom_name: None,
        }
    }

    /// `BannerBlockEntity.fromItem` : reprend les motifs de l'item (la couleur
    /// de base vient du bloc posé).
    pub fn from_item(base_color: u8, meta: Option<&ItemMeta>) -> Self {
        Self {
            base_color,
            patterns: meta.map(|m| m.patterns.clone()).unwrap_or_default(),
            custom_name: meta.and_then(|m| m.custom_name.clone()),
        }
    }

    /// `BannerBlockEntity.getItem` : métadonnées de la pile correspondante.
    pub fn item_meta(&self) -> ItemMeta {
        ItemMeta {
            patterns: self.patterns.clone(),
            custom_name: self.custom_name.clone(),
            ..ItemMeta::default()
        }
    }

    /// `createPatterns` : base en premier, puis les motifs de l'item. Utilisé
    /// par le rendu et les aperçus.
    pub fn layers(&self) -> Vec<(String, u8)> {
        let mut out = Vec::with_capacity(self.patterns.len() + 1);
        out.push((BASE_HASH.to_string(), self.base_color));
        out.extend(
            self.patterns
                .iter()
                .map(|p| (p.pattern.clone(), p.color)),
        );
        out
    }

    /// Sérialisation `block_entities.json` : couleur de base dans `data`,
    /// motifs dans `extra` (JSON, pour ne pas écraser les autres champs).
    pub fn save_data(&self, data: &mut HashMap<String, i64>, extra: &mut HashMap<String, serde_json::Value>) {
        data.insert("base_color".to_string(), self.base_color as i64);
        if !self.patterns.is_empty() {
            let list: Vec<serde_json::Value> = self
                .patterns
                .iter()
                .map(|p| serde_json::json!({ "pattern": p.pattern, "color": p.color }))
                .collect();
            extra.insert("patterns".to_string(), serde_json::Value::Array(list));
        }
        if let Some(name) = &self.custom_name {
            extra.insert(
                "custom_name".to_string(),
                serde_json::Value::String(name.clone()),
            );
        }
    }

    /// Relit l'état persisté (champs absents = bannière unie).
    pub fn load_data(
        data: &HashMap<String, i64>,
        extra: &HashMap<String, serde_json::Value>,
    ) -> Self {
        let base_color = data
            .get("base_color")
            .copied()
            .and_then(|v| u8::try_from(v).ok())
            .unwrap_or(0);
        let patterns = extra
            .get("patterns")
            .and_then(serde_json::Value::as_array)
            .map(|list| {
                list.iter()
                    .filter_map(|v| {
                        let pattern = v.get("pattern")?.as_str()?;
                        if pattern.is_empty() {
                            return None;
                        }
                        // `DyeColor.byId` : hors 0..15 → blanc (0).
                        let color = v
                            .get("color")
                            .and_then(|c| c.as_u64())
                            .filter(|c| *c < 16)
                            .unwrap_or(0) as u8;
                        Some(BannerPatternInstance::new(pattern, color.min(15)))
                    })
                    .collect()
            })
            .unwrap_or_default();
        let custom_name = extra
            .get("custom_name")
            .and_then(serde_json::Value::as_str)
            .map(str::to_string);
        Self {
            base_color,
            patterns,
            custom_name,
        }
    }
}

/// Hashname de `BannerPatterns.BASE` (`BannerPatterns.bootstrap`).
pub const BASE_HASH: &str = "b";

/// Vrai si l'id de bloc est une bannière (debout ou murale).
pub fn is_banner_block(id: u16) -> bool {
    crate::minecraft_data::block_name(id).ends_with("_banner")
}

/// `DyeColor.getId()` d'un bloc bannière (`white_banner`, `red_wall_banner`…).
pub fn base_color_of_block(id: u16) -> Option<u8> {
    crate::container::loom::banner_color(crate::minecraft_data::block_name(id))
}

/// Écrit la bannière d'une position (couleur de base + motifs de l'item).
pub fn place_at(pos: super::Pos, block_id: u16, meta: Option<&ItemMeta>) {
    let Some(base_color) = base_color_of_block(block_id) else {
        return;
    };
    super::store(pos, super::BlockEntity::Banner(BannerState::from_item(base_color, meta)));
}

/// Copie l'état de la bannière à `pos` (`None` si le block entity est absent).
pub fn state_at(pos: super::Pos) -> Option<BannerState> {
    match super::get(pos) {
        Some(super::BlockEntity::Banner(b)) => Some(b),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn data() {
        assert!(
            crate::minecraft_data::init(),
            "données Prismarine requises"
        );
    }

    #[test]
    fn est_une_banniere_et_couleur_de_base() {
        data();
        for name in ["white_banner", "red_wall_banner", "black_banner"] {
            let id = crate::minecraft_data::id_by_name(name)
                .unwrap_or_else(|| panic!("bloc `{name}` absent"));
            assert!(is_banner_block(id), "{name}");
        }
        assert!(!is_banner_block(
            crate::minecraft_data::id_by_name("white_wool").unwrap()
        ));
        let red = crate::minecraft_data::id_by_name("red_banner").unwrap();
        assert_eq!(base_color_of_block(red), Some(14));
        let black_wall = crate::minecraft_data::id_by_name("black_wall_banner").unwrap();
        assert_eq!(base_color_of_block(black_wall), Some(15));
    }

    #[test]
    fn item_vers_etat_et_retour() {
        let meta = ItemMeta {
            patterns: vec![
                BannerPatternInstance::new("cre", 14),
                BannerPatternInstance::new("bo", 1),
            ],
            ..ItemMeta::default()
        };
        let meta = ItemMeta {
            custom_name: Some("Étendard".into()),
            ..meta
        };
        let state = BannerState::from_item(0, Some(&meta));
        assert_eq!(state.patterns, meta.patterns);
        assert_eq!(state.custom_name.as_deref(), Some("Étendard"));
        assert_eq!(state.item_meta().patterns, meta.patterns);
        assert_eq!(state.item_meta().custom_name.as_deref(), Some("Étendard"));
        // `createPatterns` : base (hash `b`) en tête, puis l'item.
        assert_eq!(
            state.layers(),
            vec![
                ("b".to_string(), 0),
                ("cre".to_string(), 14),
                ("bo".to_string(), 1),
            ]
        );
    }

    #[test]
    fn persistance_json_conserve_les_motifs() {
        let state = BannerState {
            base_color: 11,
            patterns: vec![BannerPatternInstance::new("flo", 4)],
            custom_name: Some("Bannière du port".into()),
        };
        let mut data = HashMap::new();
        let mut extra = HashMap::new();
        state.save_data(&mut data, &mut extra);
        let back = BannerState::load_data(&data, &extra);
        assert_eq!(back, state);
        // Une bannière unie ne crée pas de clé `patterns`.
        let plain = BannerState::new(3);
        let mut data = HashMap::new();
        let mut extra = HashMap::new();
        plain.save_data(&mut data, &mut extra);
        assert!(!extra.contains_key("patterns"));
        assert!(!extra.contains_key("custom_name"));
        assert_eq!(BannerState::load_data(&data, &extra), plain);
    }
}
