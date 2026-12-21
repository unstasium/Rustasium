// world/block_entity/skull.rs — Crânes et têtes (`SkullBlock`,
// `WallSkullBlock`, `AbstractSkullBlock`, `SkullBlockEntity`, Minecraft 1.20.1).
//
// Portage de :
//   · `AbstractSkullBlock` : 7 types (`SkullBlock.Types`), portés par la
//     variante sol (`*_skull` / `*_head`) ou murale (`*_wall_skull` /
//     `*_wall_head`) ;
//   · `SkullBlock.getStateForPlacement` : `rotation` 0..15 calculée par
//     `RotationSegment.convertToSegment(player.getYRot())` ;
//   · `WallSkullBlock.getStateForPlacement` : `facing` vers l'extérieur, la
//     première direction horizontale dont le voisin n'est pas remplaçable ;
//   · `StandingAndWallBlockItem` (attachmentDirection `DOWN`) : la pose sur
//     une face horizontale/verticale choisit la variante murale ou sol ;
//   · `SkullBlockEntity` : `SkullOwner` (GameProfile NBT, ou legacy
//     `ExtraType`) et `note_block_sound`, avec conservation des champs
//     inconnus au round-trip Anvil ;
//   · `PlayerHeadBlock.setPlacedBy` / `PlayerWallHeadBlock` : le profil
//     (`SkullOwner` compound à la racine de l'item) est recopié à la pose ;
//   · `WitherSkullBlock.setPlacedBy` / `checkSpawn` : le motif complet déclenche
//     le Wither (partagé avec le distributeur, cf. `dispenser.rs`).
//
// Écarts documentés :
//   · animation cliente `SkullBlockEntity.animation` (ticker client
//     `AbstractSkullBlock.getTicker` pour `dragon_head`/`piglin_head` et
//     variantes murales) : `isAnimating = hasNeighborSignal(pos)` et
//     `animationTickCount++` à chaque tick client, `getAnimation(partial) =
//     animationTickCount (+ partial si animating)`. Le moteur la porte dans
//     un registre client non persisté ([`ANIMATIONS`], clé = position),
//     avancé à 20 Hz par [`tick_animations`] et lu par le rendu
//     (`render/block_entity.rs` : mâchoire du dragon, oreilles du piglin) ;
//   · une tête de joueur utilise le skin par défaut Steve
//     (`SkullBlockRenderer.getRenderType` → `DefaultPlayerSkin`) : le
//     chargement d'un skin personnalisé par `SkullOwner.Properties` exige le
//     `SkinManager`/service de session Minecraft (réseau + cache de textures)
//     absent du moteur headless ; `SkullOwner` reste persisté et exporté ;
//   · le modèle de bloc statique du chunk (`world/block_model.rs`) continue
//     de dessiner la tête à la pose par défaut en plus du rendu block entity
//     animé (même glitch connu que les coffres, documenté dans
//     `render/block_entity.rs`) ;
//   · `NoteBlock.getCustomSoundId` est porté pour l'instrument `custom_head`
//     (tête de joueur au-dessus) via `note_block_sound` ; les autres têtes
//     utilisent leurs instruments Vanilla (`zombie`, `skeleton`, …). En
//     1.20.1, `SkullBlockRenderer` ne joue ni son ni particule `note` (seul
//     `NoteBlock` lit `note_block_sound`) ;
//   · `SkullBlockEntity.updateOwnerProfile` (résolution asynchrone du profil
//     via cache de session) n'est pas porté : le NBT `SkullOwner` est conservé
//     tel quel.

use mc_anvil::nbt::Tag;

use crate::minecraft_data::ItemMeta;

/// Les 7 types de `SkullBlock.Types`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SkullKind {
    Skeleton,
    WitherSkeleton,
    Zombie,
    Player,
    Creeper,
    Dragon,
    Piglin,
}

impl SkullKind {
    /// Ordre Vanilla (`SkullBlock.Types.values()`).
    pub const ALL: [SkullKind; 7] = [
        SkullKind::Skeleton,
        SkullKind::WitherSkeleton,
        SkullKind::Zombie,
        SkullKind::Player,
        SkullKind::Creeper,
        SkullKind::Dragon,
        SkullKind::Piglin,
    ];

    /// Nom de bloc de la variante posée au sol.
    pub fn floor_name(self) -> &'static str {
        match self {
            SkullKind::Skeleton => "skeleton_skull",
            SkullKind::WitherSkeleton => "wither_skeleton_skull",
            SkullKind::Zombie => "zombie_head",
            SkullKind::Player => "player_head",
            SkullKind::Creeper => "creeper_head",
            SkullKind::Dragon => "dragon_head",
            SkullKind::Piglin => "piglin_head",
        }
    }

    /// Nom de bloc de la variante murale (`WallSkullBlock`).
    pub fn wall_name(self) -> &'static str {
        match self {
            SkullKind::Skeleton => "skeleton_wall_skull",
            SkullKind::WitherSkeleton => "wither_skeleton_wall_skull",
            SkullKind::Zombie => "zombie_wall_head",
            SkullKind::Player => "player_wall_head",
            SkullKind::Creeper => "creeper_wall_head",
            SkullKind::Dragon => "dragon_wall_head",
            SkullKind::Piglin => "piglin_wall_head",
        }
    }

    /// `NoteBlockInstrument` d'une tête posée (propriété `.instrument()` de
    /// `Blocks` ; les variantes murales gardent `HARP`, comportement Vanilla).
    pub fn note_instrument(self) -> &'static str {
        match self {
            SkullKind::Skeleton => "skeleton",
            SkullKind::WitherSkeleton => "wither_skeleton",
            SkullKind::Zombie => "zombie",
            SkullKind::Player => "custom_head",
            SkullKind::Creeper => "creeper",
            SkullKind::Dragon => "dragon",
            SkullKind::Piglin => "piglin",
        }
    }

    /// Type d'après un nom de bloc Java (variante sol ou murale).
    pub fn from_block_name(name: &str) -> Option<Self> {
        match name {
            "skeleton_skull" | "skeleton_wall_skull" => Some(SkullKind::Skeleton),
            "wither_skeleton_skull" | "wither_skeleton_wall_skull" => {
                Some(SkullKind::WitherSkeleton)
            }
            "zombie_head" | "zombie_wall_head" => Some(SkullKind::Zombie),
            "player_head" | "player_wall_head" => Some(SkullKind::Player),
            "creeper_head" | "creeper_wall_head" => Some(SkullKind::Creeper),
            "dragon_head" | "dragon_wall_head" => Some(SkullKind::Dragon),
            "piglin_head" | "piglin_wall_head" => Some(SkullKind::Piglin),
            _ => None,
        }
    }
}

/// Type d'une tête à partir de son id de bloc moteur.
pub fn kind_of_block(block_id: u16) -> Option<SkullKind> {
    SkullKind::from_block_name(crate::minecraft_data::block_name(block_id))
}

/// Vrai pour un crâne ou une tête (sol ou mural, tous types).
pub fn is_skull_block(block_id: u16) -> bool {
    kind_of_block(block_id).is_some()
}

/// Vrai pour une variante murale (`*_wall_skull` / `*_wall_head`).
pub fn is_wall_skull_block(block_id: u16) -> bool {
    let name = crate::minecraft_data::block_name(block_id);
    name.ends_with("_wall_skull") || name.ends_with("_wall_head")
}

/// Variante murale correspondant à un bloc sol/mural (`None` si non-crâne).
pub fn wall_skull_for(block_id: u16) -> Option<u16> {
    let kind = kind_of_block(block_id)?;
    crate::minecraft_data::id_by_name(kind.wall_name())
}

/// Variante sol correspondant à un bloc sol/mural (`None` si non-crâne).
pub fn floor_skull_for(block_id: u16) -> Option<u16> {
    let kind = kind_of_block(block_id)?;
    crate::minecraft_data::id_by_name(kind.floor_name())
}

/// Tête de joueur (`player_head` / `player_wall_head`) : `PlayerHeadBlock`.
pub fn is_player_head_block(block_id: u16) -> bool {
    kind_of_block(block_id) == Some(SkullKind::Player)
}

/// Crâne de wither (`wither_skeleton_*`) : `WitherSkullBlock`.
pub fn is_wither_skull_block(block_id: u16) -> bool {
    kind_of_block(block_id) == Some(SkullKind::WitherSkeleton)
}

/// `RotationSegment.convertToSegment(float)` (précision 4 bits, 22,5°) :
/// `Mth.floor(yaw * 16 / 360 + 0.5) & 15`.
pub fn rotation_for_java_yaw(java_yaw: f32) -> u8 {
    (java_yaw * (16.0 / 360.0) + 0.5).floor() as i32 as u8 & 15
}

/// État posé d'un crâne au sol : `rotation` calculée depuis le yaw **Java**
/// (`Entity.getYRot`). Retourne `None` si `block_id` n'est pas un crâne sol.
pub fn floor_placement_state(block_id: u16, java_yaw: f32) -> Option<u16> {
    if is_skull_block(block_id) && !is_wall_skull_block(block_id) {
        let rotation = rotation_for_java_yaw(java_yaw).to_string();
        crate::world::block::state_with(block_id, &[("rotation", rotation.as_str())])
    } else {
        None
    }
}

/// État posé d'un crâne mural avec son `facing`.
pub fn wall_placement_state(block_id: u16, facing: &str) -> Option<u16> {
    if is_wall_skull_block(block_id) {
        crate::world::block::state_with(block_id, &[("facing", facing)])
    } else {
        None
    }
}

/// `ResourceLocation.tryParse` : namespace `[a-z0-9_.-]`, chemin
/// `[a-z0-9/._-]` (namespace par défaut `minecraft`).
pub fn valid_resource_location(value: &str) -> bool {
    let (namespace, path) = match value.split_once(':') {
        Some((namespace, path)) => (namespace, path),
        None => ("minecraft", value),
    };
    !namespace.is_empty()
        && !path.is_empty()
        && namespace
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'_' | b'.' | b'-'))
        && path.bytes().all(|b| {
            b.is_ascii_lowercase()
                || b.is_ascii_digit()
                || matches!(b, b'/' | b'.' | b'_' | b'-')
        })
}

/// `SkullBlockEntity.animationTickCount` / `isAnimating` (état client, non
/// persisté). `AbstractSkullBlock.getTicker` ne l'expose que pour `dragon_head`
/// / `piglin_head` (sol et mural).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SkullAnimation {
    pub animation_tick_count: i32,
    pub is_animating: bool,
}

impl SkullAnimation {
    /// `SkullBlockEntity.animation(level, pos, state, be)` :
    /// `hasNeighborSignal(pos)` → `isAnimating = true; ++animationTickCount`,
    /// sinon `isAnimating = false` (le compteur est conservé).
    pub fn tick(&mut self, powered: bool) {
        if powered {
            self.is_animating = true;
            self.animation_tick_count = self.animation_tick_count.wrapping_add(1);
        } else {
            self.is_animating = false;
        }
    }

    /// `SkullBlockEntity.getAnimation(partialTick)`.
    pub fn get_animation(&self, partial: f32) -> f32 {
        if self.is_animating {
            self.animation_tick_count as f32 + partial
        } else {
            self.animation_tick_count as f32
        }
    }
}

type Pos = (i32, i32, i32);

fn animations() -> &'static std::sync::Mutex<std::collections::HashMap<Pos, SkullAnimation>> {
    static MAP: std::sync::OnceLock<
        std::sync::Mutex<std::collections::HashMap<Pos, SkullAnimation>>,
    > = std::sync::OnceLock::new();
    MAP.get_or_init(|| std::sync::Mutex::new(std::collections::HashMap::new()))
}

/// Adaptateur lecture seule pour `hasNeighborSignal(pos)` (le noyau redstone
/// n'écrit rien pendant une requête de puissance).
struct SignalView<'a>(&'a crate::world::world::World);

impl crate::redstone::RedstoneWorld for SignalView<'_> {
    fn get_state(&self, pos: (i32, i32, i32)) -> u16 {
        self.0.get_state_world(pos.0, pos.1, pos.2)
    }
    fn set_state(&mut self, _pos: (i32, i32, i32), _state: u16) -> bool {
        false
    }
    fn block_id(&self, state: u16) -> u16 {
        crate::world::block::block_of_state(state)
    }
    fn schedule_tick(&mut self, _pos: (i32, i32, i32), _delay: u8) {}
}

/// Vrai si la tête reçoit un signal de redstone voisin
/// (`Level.hasNeighborSignal` → `SignalGetter.hasNeighborSignal`).
pub fn has_neighbor_signal(world: &crate::world::world::World, pos: Pos) -> bool {
    crate::redstone::power_at(&SignalView(world), pos) > 0
}

/// `AbstractSkullBlock.getTicker` client : vrai pour le dragon et le piglin
/// (têtes au sol ou murales) uniquement.
pub fn has_animation_ticker(kind: SkullKind) -> bool {
    matches!(kind, SkullKind::Dragon | SkullKind::Piglin)
}

/// Un tick client (20 Hz) de `SkullBlockEntity.animation` pour les têtes
/// dragon/piglin enregistrées. Les positions disparues ou d'un autre type sont
/// oubliées.
pub fn tick_animations(world: &crate::world::world::World) {
    let positions =
        crate::world::block_entity::positions_of(crate::world::block_entity::BlockEntityKind::Skull);
    let mut active: Vec<Pos> = Vec::new();
    let mut updates: Vec<(Pos, bool)> = Vec::new();
    for pos in positions {
        let state = world.get_state_world(pos.0, pos.1, pos.2);
        let id = crate::world::block::block_of_state(state);
        let Some(kind) = kind_of_block(id) else {
            continue;
        };
        if !has_animation_ticker(kind) {
            continue;
        }
        active.push(pos);
        updates.push((pos, has_neighbor_signal(world, pos)));
    }
    if let Ok(mut map) = animations().lock() {
        for (pos, powered) in updates {
            map.entry(pos).or_default().tick(powered);
        }
        map.retain(|pos, _| active.contains(pos));
    }
}

/// `SkullBlockEntity.getAnimation(partialTick)` d'une tête (0 pour une tête
/// sans ticker ou jamais animée).
pub fn animation_at(pos: Pos, partial: f32) -> f32 {
    animations()
        .lock()
        .ok()
        .and_then(|map| map.get(&pos).map(|a| a.get_animation(partial)))
        .unwrap_or(0.0)
}

/// État d'animation enregistré (tests / diagnostic).
pub fn animation_state(pos: Pos) -> Option<SkullAnimation> {
    animations().lock().ok().and_then(|map| map.get(&pos).copied())
}

/// Vide le registre client des animations (tests / changement de monde).
pub fn clear_animations() {
    if let Ok(mut map) = animations().lock() {
        map.clear();
    }
}

/// `DragonHeadModel.setupAnim` : `jaw.xRot = (sin(animation · π · 0.2) + 1) ·
/// 0.2` (radians).
pub fn dragon_jaw_angle(animation: f32) -> f32 {
    ((animation * std::f32::consts::PI * 0.2).sin() + 1.0) * 0.2
}

/// `PiglinHeadModel.setupAnim` : `(leftEar.zRot, rightEar.zRot)` en radians :
/// `left = -(cos(animation · π · 0.2 · 1.2) + 2.5) · 0.2`,
/// `right = (cos(animation · π · 0.2) + 2.5) · 0.2`.
pub fn piglin_ear_rotations(animation: f32) -> (f32, f32) {
    let pi = std::f32::consts::PI;
    let left = -((animation * pi * 0.2 * 1.2).cos() + 2.5) * 0.2;
    let right = ((animation * pi * 0.2).cos() + 2.5) * 0.2;
    (left, right)
}

/// `SkullBlockEntity` : propriétaire (`SkullOwner` / legacy `ExtraType`) et
/// son personnalisé de bloc de note (`note_block_sound`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SkullState {
    /// Compound `SkullOwner` (`GameProfile` : `Name`, `Id` IntArray,
    /// `Properties`) tel que sérialisé par `NbtUtils.writeGameProfile` ; les
    /// champs inconnus du profil sont conservés.
    pub owner: Option<Tag>,
    /// `note_block_sound` : ResourceLocation valide (ex.
    /// `minecraft:entity.piglin.ambient`).
    pub note_block_sound: Option<String>,
}

impl SkullState {
    pub fn new() -> Self {
        Self::default()
    }

    /// Profil `GameProfile` minimal à partir d'un nom (pour `ExtraType` ou un
    /// item `SkullOwner` chaîne legacy).
    pub fn owner_named(name: &str) -> Tag {
        Tag::Compound(vec![("Name".to_string(), Tag::String(name.to_string()))])
    }

    /// Nom du propriétaire (`SkullOwner.Name`), si présent.
    pub fn owner_name(&self) -> Option<&str> {
        match &self.owner {
            Some(Tag::Compound(_)) => self
                .owner
                .as_ref()
                .and_then(|tag| tag.get("Name"))
                .and_then(Tag::as_str),
            _ => None,
        }
    }

    /// `SkullBlockEntity.load` : `SkullOwner` compound prioritaire, sinon
    /// `ExtraType` chaîne non vide converti en `GameProfile` sans UUID.
    pub fn from_nbt(tag: &Tag) -> Self {
        let owner = match tag.get("SkullOwner") {
            Some(owner @ Tag::Compound(_)) => Some(owner.clone()),
            _ => tag
                .get("ExtraType")
                .and_then(Tag::as_str)
                .filter(|name| !name.is_empty())
                .map(Self::owner_named),
        };
        let note_block_sound = tag
            .get("note_block_sound")
            .and_then(Tag::as_str)
            .filter(|value| valid_resource_location(value))
            .map(str::to_string);
        Self {
            owner,
            note_block_sound,
        }
    }

    /// `SkullBlockEntity.saveAdditional` : écrit `SkullOwner` compound et
    /// `note_block_sound` seulement s'ils sont présents ; retire le legacy
    /// `ExtraType` une fois normalisé.
    pub fn write_nbt(&self, tag: &mut Tag) {
        if !matches!(tag, Tag::Compound(_)) {
            *tag = Tag::Compound(Vec::new());
        }
        match &self.owner {
            Some(owner @ Tag::Compound(_)) => tag.set("SkullOwner", owner.clone()),
            _ => {
                tag.remove("SkullOwner");
            }
        }
        tag.remove("ExtraType");
        match &self.note_block_sound {
            Some(value) if valid_resource_location(value) => {
                tag.set("note_block_sound", Tag::String(value.clone()));
            }
            _ => {
                tag.remove("note_block_sound");
            }
        }
    }

    /// `PlayerHeadBlock.setPlacedBy` : `SkullOwner` compound à la racine de
    /// l'item (une chaîne `SkullOwner` n'est pas lue par le Vanilla 1.20.1).
    /// `BlockItem.updateCustomBlockEntityTag` recopie `note_block_sound` de
    /// `BlockEntityTag` pour tous les crânes.
    pub fn from_placed_item(meta: Option<&ItemMeta>, block_id: u16) -> Self {
        let mut state = Self::new();
        if let Some(meta) = meta {
            state.note_block_sound = meta
                .note_block_sound
                .as_deref()
                .filter(|value| valid_resource_location(value))
                .map(str::to_string);
            if is_player_head_block(block_id) {
                state.owner = meta
                    .skull_owner_nbt
                    .as_deref()
                    .and_then(crate::minecraft_data::hex_to_tag)
                    .filter(|owner| matches!(owner, Tag::Compound(_)));
            }
        }
        state
    }

    /// `SkullBlock.getDrops` / `PlayerHeadBlock` : l'item `player_head` rend
    /// `SkullOwner` à la racine et `note_block_sound` dans
    /// `BlockEntityTag` ; les autres crânes n'ont pas de métadonnées d'item.
    pub fn item_meta(&self, block_id: u16) -> Option<ItemMeta> {
        if !is_player_head_block(block_id) {
            return None;
        }
        let mut meta = ItemMeta::new();
        meta.skull_owner_nbt = self
            .owner
            .as_ref()
            .filter(|owner| matches!(owner, Tag::Compound(_)))
            .map(crate::minecraft_data::tag_to_hex);
        meta.note_block_sound = self.note_block_sound.clone();
        (!meta.is_empty()).then_some(meta)
    }

    /// `BlockEntity.saveWithId` d'un crâne (pour templates et export Java) :
    /// repart du compound d'origine (champs inconnus conservés) et réécrit
    /// `id`, coordonnées, `SkullOwner` et `note_block_sound`.
    pub fn to_anvil(
        original: Option<&Tag>,
        state: &SkullState,
        x: i32,
        world_y: i32,
        z: i32,
    ) -> Tag {
        let same_id = original
            .and_then(|tag| tag.get("id"))
            .and_then(Tag::as_str)
            == Some("minecraft:skull");
        let mut tag = if same_id {
            original.cloned().unwrap_or_else(|| Tag::Compound(Vec::new()))
        } else {
            Tag::Compound(Vec::new())
        };
        tag.set("id", Tag::String("minecraft:skull".to_string()));
        tag.set("x", Tag::Int(x));
        tag.set("y", Tag::Int(world_y));
        tag.set("z", Tag::Int(z));
        state.write_nbt(&mut tag);
        tag
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn data() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
    }

    #[test]
    fn types_et_variantes_reconnues() {
        data();
        for kind in SkullKind::ALL {
            let floor = crate::minecraft_data::id_by_name(kind.floor_name())
                .unwrap_or_else(|| panic!("bloc sol {}", kind.floor_name()));
            let wall = crate::minecraft_data::id_by_name(kind.wall_name())
                .unwrap_or_else(|| panic!("bloc mural {}", kind.wall_name()));
            assert_eq!(kind_of_block(floor), Some(kind));
            assert_eq!(kind_of_block(wall), Some(kind));
            assert!(is_skull_block(floor) && is_skull_block(wall));
            assert!(!is_wall_skull_block(floor) && is_wall_skull_block(wall));
            assert_eq!(floor_skull_for(wall), Some(floor));
            assert_eq!(wall_skull_for(floor), Some(wall));
        }
        assert!(is_player_head_block(
            crate::minecraft_data::id_by_name("player_head").unwrap()
        ));
        assert!(is_player_head_block(
            crate::minecraft_data::id_by_name("player_wall_head").unwrap()
        ));
        assert!(is_wither_skull_block(
            crate::minecraft_data::id_by_name("wither_skeleton_wall_skull").unwrap()
        ));
        assert!(!is_skull_block(crate::world::chunk::BLOCK_STONE));
        assert_eq!(
            SkullKind::Skeleton.note_instrument(),
            "skeleton"
        );
        assert_eq!(SkullKind::Player.note_instrument(), "custom_head");
    }

    #[test]
    fn rotation_et_etats_sol_mur() {
        data();
        // `RotationSegment.convertToSegment` : nord=0, est=4, sud=8, ouest=12.
        assert_eq!(rotation_for_java_yaw(0.0), 0);
        assert_eq!(rotation_for_java_yaw(90.0), 4);
        assert_eq!(rotation_for_java_yaw(180.0), 8);
        assert_eq!(rotation_for_java_yaw(270.0), 12);
        assert_eq!(rotation_for_java_yaw(359.9), 0);
        assert_eq!(rotation_for_java_yaw(45.0), 2);

        let skull = crate::minecraft_data::id_by_name("skeleton_skull").unwrap();
        let state = floor_placement_state(skull, 90.0).expect("état sol");
        assert_eq!(
            crate::world::block::property(state, "rotation"),
            Some("4")
        );
        assert!(floor_placement_state(
            crate::minecraft_data::id_by_name("skeleton_wall_skull").unwrap(),
            0.0
        )
        .is_none());
        let wall = crate::minecraft_data::id_by_name("zombie_wall_head").unwrap();
        let state = wall_placement_state(wall, "east").expect("état mural");
        assert_eq!(
            crate::world::block::property(state, "facing"),
            Some("east")
        );
        assert!(wall_placement_state(skull, "east").is_none());
    }

    #[test]
    fn state_nbt_owner_note_sound_et_anvil() {
        let owner = Tag::Compound(vec![
            ("Name".to_string(), Tag::String("Steve".to_string())),
            (
                "Id".to_string(),
                Tag::IntArray(vec![1, 2, 3, 4]),
            ),
        ]);
        let state = SkullState {
            owner: Some(owner.clone()),
            note_block_sound: Some("minecraft:entity.piglin.ambient".to_string()),
        };
        assert_eq!(state.owner_name(), Some("Steve"));
        let mut tag = Tag::Compound(vec![(
            "Unknown".to_string(),
            Tag::String("keep".to_string()),
        )]);
        state.write_nbt(&mut tag);
        assert_eq!(tag.get("SkullOwner"), Some(&owner));
        assert_eq!(
            tag.get("note_block_sound").and_then(Tag::as_str),
            Some("minecraft:entity.piglin.ambient")
        );
        assert_eq!(SkullState::from_nbt(&tag), state);

        // Legacy `ExtraType` : normalisé en `SkullOwner.Name`, puis retiré.
        let legacy = Tag::Compound(vec![
            ("ExtraType".to_string(), Tag::String("Alex".to_string())),
            (
                "note_block_sound".to_string(),
                Tag::String("bad namespace!".to_string()),
            ),
        ]);
        let parsed = SkullState::from_nbt(&legacy);
        assert_eq!(parsed.owner_name(), Some("Alex"));
        assert_eq!(parsed.note_block_sound, None);
        let mut migrated = legacy.clone();
        parsed.write_nbt(&mut migrated);
        assert!(migrated.get("ExtraType").is_none());
        assert_eq!(
            migrated.get("SkullOwner").and_then(|t| t.get("Name")).and_then(Tag::as_str),
            Some("Alex")
        );

        // Export Anvil : champs inconnus conservés, id/coordonnées réécrits.
        let original = Tag::Compound(vec![
            ("id".to_string(), Tag::String("minecraft:skull".to_string())),
            ("x".to_string(), Tag::Int(1)),
            ("y".to_string(), Tag::Int(2)),
            ("z".to_string(), Tag::Int(3)),
            ("CustomKeep".to_string(), Tag::Int(42)),
            ("ExtraType".to_string(), Tag::String("Old".to_string())),
        ]);
        let out = SkullState::to_anvil(Some(&original), &state, 10, 20, 30);
        assert_eq!(out.get("x").and_then(|t| t.as_i32()), Some(10));
        assert_eq!(out.get("y").and_then(|t| t.as_i32()), Some(20));
        assert_eq!(out.get("z").and_then(|t| t.as_i32()), Some(30));
        assert_eq!(out.get("CustomKeep").and_then(|t| t.as_i32()), Some(42));
        assert!(out.get("ExtraType").is_none());
        assert_eq!(out.get("SkullOwner"), Some(&owner));
    }

    #[test]
    fn animation_tete_dragon_et_piglin() {
        data();
        let _guard = crate::world::block_entity::test_lock();
        crate::world::block_entity::clear_registry();
        clear_animations();
        let mut anim = SkullAnimation::default();
        assert_eq!(anim.get_animation(0.5), 0.0);
        anim.tick(true);
        assert_eq!(anim.animation_tick_count, 1);
        assert!(anim.is_animating);
        assert!((anim.get_animation(0.5) - 1.5).abs() < 1e-6);
        anim.tick(false);
        assert!(!anim.is_animating);
        assert_eq!(anim.get_animation(0.5), 1.0, "compteur conservé à l'arrêt");
        anim.tick(false);
        assert_eq!(anim.animation_tick_count, 1);
        assert_eq!(dragon_jaw_angle(0.0), 0.2);
        assert!((dragon_jaw_angle(2.5) - 0.4).abs() < 1e-5);
        let (left, right) = piglin_ear_rotations(0.0);
        assert!((left + 0.7).abs() < 1e-6);
        assert!((right - 0.7).abs() < 1e-6);

        // Seules les têtes dragon/piglin ont un ticker (le chemin « alimenté »
        // est validé ci-dessus sur `SkullAnimation::tick(true)` ; le signal
        // voisin dépend du registre redstone global, câblé par `main`).
        let dragon = crate::minecraft_data::id_by_name("dragon_head").unwrap();
        let skull = crate::minecraft_data::id_by_name("skeleton_skull").unwrap();
        let mut world = crate::world::world::World::with_seed(5);
        world.get_or_create_chunk(0, 0);
        let pos = (4, 70, 4);
        let plain = (6, 70, 4);
        world.set_block_world(pos.0, pos.1, pos.2, dragon);
        world.set_block_world(plain.0, plain.1, plain.2, skull);
        crate::world::block_entity::store(
            pos,
            crate::world::block_entity::BlockEntity::Skull(SkullState::new()),
        );
        crate::world::block_entity::store(
            plain,
            crate::world::block_entity::BlockEntity::Skull(SkullState::new()),
        );
        tick_animations(&world);
        assert_eq!(
            animation_state(pos),
            Some(SkullAnimation {
                animation_tick_count: 0,
                is_animating: false,
            })
        );
        assert!(animation_state(plain).is_none(), "pas de ticker squelette");
        assert_eq!(animation_at(pos, 0.0), 0.0);
        tick_animations(&world);
        assert_eq!(animation_state(pos).unwrap().animation_tick_count, 0);
        // Bloc retiré : l'entrée est oubliée.
        world.set_block_world(pos.0, pos.1, pos.2, crate::world::chunk::BLOCK_AIR);
        tick_animations(&world);
        assert!(animation_state(pos).is_none());
        crate::world::block_entity::forget(pos);
        crate::world::block_entity::forget(plain);
        clear_animations();
    }

    #[test]
    fn item_meta_pose_et_drop_tete_de_joueur() {
        data();
        let skull = crate::minecraft_data::id_by_name("skeleton_skull").unwrap();
        let head = crate::minecraft_data::id_by_name("player_head").unwrap();
        let owner = Tag::Compound(vec![("Name".to_string(), Tag::String("Steve".to_string()))]);
        let mut meta = ItemMeta::new();
        meta.skull_owner_nbt = Some(crate::minecraft_data::tag_to_hex(&owner));
        meta.note_block_sound = Some("minecraft:block.note_block.harp".to_string());

        // Une tête de joueur reprend SkullOwner + note_block_sound.
        let placed = SkullState::from_placed_item(Some(&meta), head);
        assert_eq!(placed.owner, Some(owner.clone()));
        assert_eq!(
            placed.note_block_sound.as_deref(),
            Some("minecraft:block.note_block.harp")
        );
        // Un crâne squelette ne reprend que note_block_sound depuis l'item.
        let skeleton = SkullState::from_placed_item(Some(&meta), skull);
        assert_eq!(skeleton.owner, None);
        assert_eq!(
            skeleton.note_block_sound.as_deref(),
            Some("minecraft:block.note_block.harp")
        );
        // Drop d'une tête de joueur : SkullOwner racine + note sound.
        let dropped = placed.item_meta(head).expect("métadonnées de drop");
        assert_eq!(
            dropped
                .skull_owner_nbt
                .as_deref()
                .and_then(crate::minecraft_data::hex_to_tag),
            Some(owner)
        );
        assert_eq!(
            dropped.note_block_sound.as_deref(),
            Some("minecraft:block.note_block.harp")
        );
        assert!(placed.item_meta(skull).is_none());
    }
}
