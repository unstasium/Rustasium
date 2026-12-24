// world/block_entity/jigsaw.rs — Bloc jigsaw (`JigsawBlock`,
// `JigsawBlockEntity`, Minecraft 1.20.1).
//
// Portage de `net.minecraft.world.level.block.entity.JigsawBlockEntity` :
//   · champs `name`, `target`, `pool` (ResourceLocation/ResourceKey sérialisés
//     en chaînes `namespace:path`), `final_state` (bloc final, défaut
//     `minecraft:air`) et `joint` (`rollable` / `aligned`) ;
//   · `saveAdditional` Anvil : les cinq clés `name`, `target`, `pool`,
//     `final_state`, `joint` (les champs inconnus du compound d'origine sont
//     conservés) ;
//   · `load` Anvil : lecture des cinq clés, `joint` inconnu → repli
//     `rollable` (le repli Vanilla dépend de l'axe de la face avant ;
//     l'orientation du bloc n'est pas fournie ici, écart documenté) ;
//   · block entity créé à la pose (`JigsawBlock.newBlockEntity`), retiré à la
//     casse ; aucun `serverTick`, aucun conteneur pour hopper/distributeur ;
//   · persistance native `block_entities.json` (`extra` : `name`, `target`,
//     `pool`, `final_state`, `joint`), import/export Java
//     (`minecraft:jigsaw`) et templates de structure.
//
// Écran d'édition : `src/ui/screens/jigsaw.rs` (portage de
// `JigsawBlockEditScreen` : `pool`, `name`, `target`, `final_state`, bouton
// `joint` visible si la face avant est verticale, curseur `levels` 0..7,
// `keepJigsaws`, `Generate`, `Done`/`Cancel`, validité `ResourceLocation`).
// `JigsawState` expose les setters de `JigsawBlockEntity` (`set_name`,
// `set_target`, `set_pool`, `set_final_state`, `set_joint`) et
// [`is_valid_resource_location`] (`ResourceLocation.isValidResourceLocation`).
//
// Runtime (`JigsawBlock.use` / `JigsawBlockEntity.generate`) :
//   · clic droit sur un bloc jigsaw en créatif (`canUseGameMasterBlocks`) →
//     `App::open_jigsaw_editor_with_world` / `open_jigsaw_editor` ouvre
//     l'écran (`app/gameplay.rs`, `app/containers.rs`) ;
//   · bouton Generate : l'action `JigsawAction::Generate(levels, keepJigsaws)`
//     est consommée par `App::generate_jigsaw_from_block` →
//     `world/gen/structure/runtime.rs::generate_jigsaw_in_world`
//     (`JigsawPlacement.generateJigsaw` : `max_depth = levels`,
//     `start_jigsaw_name = target`, `start_pool = pool`,
//     `project_start_to_heightmap = None`, `max_distance_from_center = 128`,
//     `keepJigsaws`, blocs/block entities/entités posés dans le monde vivant).
//
// Écarts documentés :
//   · le repli de `joint` sur un NBT invalide utilise toujours `rollable`
//     (Vanilla choisit `aligned` si l'axe de la face avant est horizontal,
//     ce qui exige l'état de bloc absent de `load(CompoundTag)` côté BE) ;
//   · `FeaturePoolElement` (décor `place_feature`) n'est pas posé en
//     génération manuelle (vue vivante sans `WorldGenRegion`), cf.
//     `world/gen/structure/runtime.rs`.

use mc_anvil::nbt::Tag;

/// Type d'articulation d'un bloc jigsaw (`JigsawBlockEntity.JointType`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum JigsawJoint {
    Rollable,
    Aligned,
}

impl JigsawJoint {
    /// `JointType.getSerializedName()`.
    pub fn serialized_name(self) -> &'static str {
        match self {
            JigsawJoint::Rollable => "rollable",
            JigsawJoint::Aligned => "aligned",
        }
    }

    /// `JointType.byName` (insensible à la casse non : noms exacts Vanilla).
    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "rollable" => Some(JigsawJoint::Rollable),
            "aligned" => Some(JigsawJoint::Aligned),
            _ => None,
        }
    }
}

impl Default for JigsawJoint {
    fn default() -> Self {
        JigsawJoint::Rollable
    }
}

/// Valeur par défaut de `ResourceLocation("empty").toString()` et
/// `ResourceKey.create(..., ResourceLocation("empty")).location().toString()`.
pub const EMPTY_RESOURCE: &str = "minecraft:empty";

/// État d'un bloc jigsaw (`JigsawBlockEntity`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JigsawState {
    /// `ResourceLocation name` (défaut `minecraft:empty`).
    pub name: String,
    /// `ResourceLocation target` (défaut `minecraft:empty`).
    pub target: String,
    /// `ResourceKey<StructureTemplatePool> pool` (défaut `minecraft:empty`).
    pub pool: String,
    /// `String finalState` (défaut `minecraft:air`).
    pub final_state: String,
    /// `JointType joint` (défaut `rollable`).
    pub joint: JigsawJoint,
}

impl Default for JigsawState {
    fn default() -> Self {
        Self {
            name: EMPTY_RESOURCE.to_string(),
            target: EMPTY_RESOURCE.to_string(),
            pool: EMPTY_RESOURCE.to_string(),
            final_state: "minecraft:air".to_string(),
            joint: JigsawJoint::Rollable,
        }
    }
}

impl JigsawState {
    pub fn new() -> Self {
        Self::default()
    }

    /// `JigsawBlockEntity.setName`.
    pub fn set_name(&mut self, name: impl Into<String>) {
        self.name = name.into();
    }

    /// `JigsawBlockEntity.setTarget`.
    pub fn set_target(&mut self, target: impl Into<String>) {
        self.target = target.into();
    }

    /// `JigsawBlockEntity.setPool`.
    pub fn set_pool(&mut self, pool: impl Into<String>) {
        self.pool = pool.into();
    }

    /// `JigsawBlockEntity.setFinalState`.
    pub fn set_final_state(&mut self, final_state: impl Into<String>) {
        self.final_state = final_state.into();
    }

    /// `JigsawBlockEntity.setJoint`.
    pub fn set_joint(&mut self, joint: JigsawJoint) {
        self.joint = joint;
    }

    /// Persistance native (`saved.extra`).
    pub fn save_data(
        &self,
        extra: &mut std::collections::HashMap<String, serde_json::Value>,
    ) {
        extra.insert(
            "name".to_string(),
            serde_json::Value::String(self.name.clone()),
        );
        extra.insert(
            "target".to_string(),
            serde_json::Value::String(self.target.clone()),
        );
        extra.insert(
            "pool".to_string(),
            serde_json::Value::String(self.pool.clone()),
        );
        extra.insert(
            "final_state".to_string(),
            serde_json::Value::String(self.final_state.clone()),
        );
        extra.insert(
            "joint".to_string(),
            serde_json::Value::String(self.joint.serialized_name().to_string()),
        );
    }

    /// Relecture native (`saved.extra`) ; champs absents → défauts Vanilla.
    pub fn load_data(
        extra: &std::collections::HashMap<String, serde_json::Value>,
    ) -> Self {
        let mut state = Self::new();
        if let Some(v) = extra.get("name").and_then(|v| v.as_str()) {
            state.name = v.to_string();
        }
        if let Some(v) = extra.get("target").and_then(|v| v.as_str()) {
            state.target = v.to_string();
        }
        if let Some(v) = extra.get("pool").and_then(|v| v.as_str()) {
            state.pool = v.to_string();
        }
        if let Some(v) = extra.get("final_state").and_then(|v| v.as_str()) {
            state.final_state = v.to_string();
        }
        if let Some(v) = extra.get("joint").and_then(|v| v.as_str()) {
            state.joint = JigsawJoint::from_name(v).unwrap_or_default();
        }
        state
    }

    /// `saveAdditional` Anvil : `name`, `target`, `pool`, `final_state`,
    /// `joint` ; les champs inconnus du compound d'origine sont conservés.
    pub fn to_anvil(
        original: Option<&Tag>,
        state: &Self,
        x: i32,
        world_y: i32,
        z: i32,
    ) -> Tag {
        let same_id = original
            .and_then(|t| t.get("id"))
            .and_then(Tag::as_str)
            == Some("minecraft:jigsaw");
        let mut tag = if same_id {
            original
                .cloned()
                .unwrap_or_else(|| Tag::Compound(Vec::new()))
        } else {
            Tag::Compound(Vec::new())
        };
        tag.set("id", Tag::String("minecraft:jigsaw".to_string()));
        tag.set("x", Tag::Int(x));
        tag.set("y", Tag::Int(world_y));
        tag.set("z", Tag::Int(z));
        tag.set("name", Tag::String(state.name.clone()));
        tag.set("target", Tag::String(state.target.clone()));
        tag.set("pool", Tag::String(state.pool.clone()));
        tag.set("final_state", Tag::String(state.final_state.clone()));
        tag.set(
            "joint",
            Tag::String(state.joint.serialized_name().to_string()),
        );
        tag
    }

    /// `load` Anvil : les cinq chaînes (absentes → chaîne vide comme
    /// `CompoundTag.getString` ; `joint` inconnu → `rollable`).
    pub fn from_anvil(tag: &Tag) -> Self {
        let text = |key: &str| {
            tag.get(key)
                .and_then(Tag::as_str)
                .unwrap_or("")
                .to_string()
        };
        Self {
            name: text("name"),
            target: text("target"),
            pool: text("pool"),
            final_state: text("final_state"),
            joint: JigsawJoint::from_name(
                tag.get("joint").and_then(Tag::as_str).unwrap_or(""),
            )
            .unwrap_or_default(),
        }
    }
}

/// Vrai si l'id de bloc est `jigsaw`.
pub fn is_jigsaw_block(block_id: u16) -> bool {
    crate::minecraft_data::block_name(block_id) == "jigsaw"
}

/// `ResourceLocation.isValidNamespace` : `[a-z0-9_.-]`.
fn is_valid_namespace(s: &str) -> bool {
    s.chars()
        .all(|c| c == '_' || c == '-' || c.is_ascii_lowercase() || c.is_ascii_digit() || c == '.')
}

/// `ResourceLocation.isValidPath` : `[a-z0-9/._-]`.
fn is_valid_path(s: &str) -> bool {
    s.chars().all(|c| {
        c == '_'
            || c == '-'
            || c.is_ascii_lowercase()
            || c.is_ascii_digit()
            || c == '/'
            || c == '.'
    })
}

/// `ResourceLocation.isValidResourceLocation` (1.20.1) : décomposition au
/// premier `:` (`decompose`, défaut `minecraft` pour un préfixe vide ou absent)
/// puis validité du namespace et du chemin.
pub fn is_valid_resource_location(location: &str) -> bool {
    let (namespace, path) = match location.find(':') {
        Some(i) => {
            let path = &location[i + 1..];
            let namespace = if i >= 1 { &location[..i] } else { "minecraft" };
            (namespace, path)
        }
        None => ("minecraft", location),
    };
    let namespace = if namespace.is_empty() {
        "minecraft"
    } else {
        namespace
    };
    is_valid_namespace(namespace) && is_valid_path(path)
}

/// `JigsawBlock.getFrontFacing(state).getAxis().isVertical()` depuis la
/// propriété `orientation` (`front_top`, ex. `north_up`, `up_south`,
/// `down_east`).
pub fn orientation_front_vertical(orientation: &str) -> bool {
    orientation.starts_with("up_") || orientation.starts_with("down_")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defauts_et_joint_vanilla() {
        let state = JigsawState::new();
        assert_eq!(state.name, "minecraft:empty");
        assert_eq!(state.target, "minecraft:empty");
        assert_eq!(state.pool, "minecraft:empty");
        assert_eq!(state.final_state, "minecraft:air");
        assert_eq!(state.joint, JigsawJoint::Rollable);
        assert_eq!(JigsawJoint::Rollable.serialized_name(), "rollable");
        assert_eq!(JigsawJoint::Aligned.serialized_name(), "aligned");
        assert_eq!(
            JigsawJoint::from_name("aligned"),
            Some(JigsawJoint::Aligned)
        );
        assert_eq!(JigsawJoint::from_name("unknown"), None);
    }

    #[test]
    fn anvil_et_persistance_native_preservent_les_champs() {
        let mut state = JigsawState::new();
        state.name = "minecraft:village/plains/streets/corner_01".to_string();
        state.target = "minecraft:village/plains/houses".to_string();
        state.pool = "minecraft:village/plains/houses".to_string();
        state.final_state = "minecraft:oak_planks".to_string();
        state.joint = JigsawJoint::Aligned;

        let original = Tag::Compound(vec![
            ("id".to_string(), Tag::String("minecraft:jigsaw".into())),
            ("UnknownKeep".to_string(), Tag::String("ok".into())),
        ]);
        let tag = JigsawState::to_anvil(Some(&original), &state, 1, 2, 3);
        assert_eq!(
            tag.get("name").and_then(Tag::as_str),
            Some("minecraft:village/plains/streets/corner_01")
        );
        assert_eq!(
            tag.get("target").and_then(Tag::as_str),
            Some("minecraft:village/plains/houses")
        );
        assert_eq!(
            tag.get("pool").and_then(Tag::as_str),
            Some("minecraft:village/plains/houses")
        );
        assert_eq!(
            tag.get("final_state").and_then(Tag::as_str),
            Some("minecraft:oak_planks")
        );
        assert_eq!(tag.get("joint").and_then(Tag::as_str), Some("aligned"));
        assert_eq!(
            tag.get("UnknownKeep").and_then(Tag::as_str),
            Some("ok")
        );
        assert_eq!(JigsawState::from_anvil(&tag), state);

        let saved = crate::world::block_entity::BlockEntity::Jigsaw(state.clone())
            .to_saved((4, 70, -3));
        assert_eq!(saved.kind, "jigsaw");
        let (pos, be) =
            crate::world::block_entity::from_saved(&saved).expect("BE native");
        assert_eq!(pos, (4, 70, -3));
        match be {
            crate::world::block_entity::BlockEntity::Jigsaw(restored) => {
                assert_eq!(restored, state);
            }
            other => panic!("jigsaw attendu, obtenu {other:?}"),
        }
    }

    /// Setters de `JigsawBlockEntity` + validité `ResourceLocation` +
    /// verticalité de la face avant (`JigsawBlock.getFrontFacing`).
    #[test]
    fn setters_validite_et_orientation() {
        let mut state = JigsawState::new();
        state.set_name("minecraft:village/plains/streets/corner_01");
        state.set_target("minecraft:village/plains/houses");
        state.set_pool("minecraft:village/plains/houses");
        state.set_final_state("minecraft:oak_planks");
        state.set_joint(JigsawJoint::Aligned);
        assert_eq!(state.name, "minecraft:village/plains/streets/corner_01");
        assert_eq!(state.target, "minecraft:village/plains/houses");
        assert_eq!(state.pool, "minecraft:village/plains/houses");
        assert_eq!(state.final_state, "minecraft:oak_planks");
        assert_eq!(state.joint, JigsawJoint::Aligned);

        assert!(is_valid_resource_location("minecraft:air"));
        assert!(is_valid_resource_location("air")); // namespace défaut
        assert!(is_valid_resource_location(":air")); // préfixe vide → minecraft
        assert!(is_valid_resource_location("a:b/c.d_e-f9"));
        assert!(is_valid_resource_location("")); // chemin vide valide Vanilla
        assert!(!is_valid_resource_location("Minecraft:air"));
        assert!(!is_valid_resource_location("minecraft:AIR"));
        assert!(!is_valid_resource_location("mine craft:air"));
        assert!(!is_valid_resource_location("minecraft:air space"));
        assert!(!is_valid_resource_location("minecraft:é"));
        assert!(!is_valid_resource_location("a:b:c")); // ':' interdit dans path

        assert!(!orientation_front_vertical("north_up"));
        assert!(!orientation_front_vertical("east_up"));
        assert!(orientation_front_vertical("up_north"));
        assert!(orientation_front_vertical("up_west"));
        assert!(orientation_front_vertical("down_south"));
    }
}
