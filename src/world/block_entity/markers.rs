// world/block_entity/markers.rs — Block entities sans champ NBT :
// détecteur de lumière du jour (`DaylightDetectorBlockEntity`) et portail de
// l'End (`TheEndPortalBlockEntity`).
//
// En 1.20.1 ces deux classes n'ont **aucun** champ sauvegardé :
//   · `DaylightDetectorBlockEntity` est un marqueur vide (le signal est
//     calculé par `DaylightDetectorBlock.getSignal` depuis l'état de bloc et
//     l'heure du monde) ;
//   · `TheEndPortalBlockEntity` expose `shouldRenderFace` (faces d'axe Y
//     seulement) — le rendu du portail est déjà porté par
//     `render::block_entity::BlockEntityKind::EndPortal`.
//
// Les enregistrer dans le registre moteur permet à l'import/export Java et
// aux templates de structure de conserver leur compound (`id`/`x`/`y`/`z`)
// au lieu de les compter comme ignorés.

use mc_anvil::nbt::Tag;

/// Vrai si l'id de bloc est un détecteur de lumière du jour
/// (`daylight_detector`, variante inversée comprise : même bloc, propriété
/// `inverted`).
pub fn is_daylight_detector_block(id: u16) -> bool {
    crate::minecraft_data::block_name(id) == "daylight_detector"
}

/// Vrai si l'id de bloc est le portail de l'End (`end_portal`).
pub fn is_end_portal_block(id: u16) -> bool {
    crate::minecraft_data::block_name(id) == "end_portal"
}

/// `DaylightDetectorBlockEntity` : état vide (aucun champ persistant).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct DaylightDetectorState;

impl DaylightDetectorState {
    pub fn new() -> Self {
        Self
    }

    /// `BlockEntity.saveWithFullMetadata` : `id`/`x`/`y`/`z` uniquement.
    pub fn to_anvil(
        original: Option<&Tag>,
        x: i32,
        world_y: i32,
        z: i32,
    ) -> Tag {
        merged_base("minecraft:daylight_detector", original, x, world_y, z)
    }

    pub fn from_anvil(_tag: &Tag) -> Self {
        Self
    }
}

/// `TheEndPortalBlockEntity` : état vide (aucun champ persistant).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct EndPortalState;

impl EndPortalState {
    pub fn new() -> Self {
        Self
    }

    /// `TheEndPortalBlockEntity.shouldRenderFace` : seules les faces d'axe Y.
    pub fn should_render_face(axis_y: bool) -> bool {
        axis_y
    }

    /// `BlockEntity.saveWithFullMetadata` : `id`/`x`/`y`/`z` uniquement.
    pub fn to_anvil(
        original: Option<&Tag>,
        x: i32,
        world_y: i32,
        z: i32,
    ) -> Tag {
        merged_base("minecraft:end_portal", original, x, world_y, z)
    }

    pub fn from_anvil(_tag: &Tag) -> Self {
        Self
    }
}

fn merged_base(id: &str, original: Option<&Tag>, x: i32, world_y: i32, z: i32) -> Tag {
    if original.and_then(|t| t.get("id")).and_then(Tag::as_str) == Some(id) {
        let mut tag = original
            .cloned()
            .unwrap_or_else(|| Tag::Compound(Vec::new()));
        tag.set("x", Tag::Int(x));
        tag.set("y", Tag::Int(world_y));
        tag.set("z", Tag::Int(z));
        return tag;
    }
    Tag::Compound(vec![
        ("id".to_string(), Tag::String(id.to_string())),
        ("x".to_string(), Tag::Int(x)),
        ("y".to_string(), Tag::Int(world_y)),
        ("z".to_string(), Tag::Int(z)),
    ])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn marqueurs_anvil_et_identifiants() {
        assert!(is_daylight_detector_block(
            crate::minecraft_data::id_by_name("daylight_detector").unwrap()
        ));
        assert!(is_end_portal_block(
            crate::minecraft_data::id_by_name("end_portal").unwrap()
        ));
        let tag = DaylightDetectorState::to_anvil(None, 1, 64, 2);
        assert_eq!(
            tag.get("id").and_then(Tag::as_str),
            Some("minecraft:daylight_detector")
        );
        let tag = EndPortalState::to_anvil(None, 1, 64, 2);
        assert_eq!(
            tag.get("id").and_then(Tag::as_str),
            Some("minecraft:end_portal")
        );
        assert!(EndPortalState::should_render_face(true));
        assert!(!EndPortalState::should_render_face(false));
    }
}
