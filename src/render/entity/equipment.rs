// render/entity/equipment.rs - Armures et objets tenus des entités.
//
// Vanilla rend l'équipement en **couches** (`RenderLayer`) par-dessus le modèle
// de base :
//   - `HumanoidArmorLayer` : `armor/<matériau>_layer_1.png` (casque, plastron,
//     bottes) et `_layer_2.png` (jambières), modèle humanoïde gonflé de 1.0 /
//     0.5 ;
//   - `ItemInHandLayer` : l'item est attaché au pivot du bras posé
//     (`right_arm`/`left_arm`, pose étendue `setupAnim`), transformé par
//     `translateToHand` + rotations de main (`item_in_hand_transform`), le
//     display `thirdperson_*` du modèle JSON et la géométrie
//     `item/generated` 3D (deux faces), comme le joueur ; un `BlockItem`
//     utilise son modèle de bloc 3D (`block_item_layers`, une couche par
//     texture) ; les bébés suivent
//     `if (model.young) { translate(0, 0.75, 0); scale(0.5) }` ;
//   - `HorseArmorLayer`, `LlamaDecorLayer`, `SheepFurLayer` : couches de
//     variantes, exposées par `variants.rs` ;
//   - `HumanoidArmorLayer.renderTrim` : ornementation `Trim` de `ItemMeta`
//     (16 motifs, 10 palettes `TrimMaterials`, suffixes `*_darker` sur les
//     armures du même matériau) rendue en couche supplémentaire sur la même
//     géométrie que la pièce (`ArmorTrimSpec::texture_path`). La texture est
//     composée par `texture.rs` (`PalettedPermutations`) depuis le masque du
//     motif et la palette `color_palettes`. Les armatures conservent aussi
//     `ItemMeta` par pièce (`EquippedItem.meta`), propagée au rendu par
//     `armor_stand::equipment_from_equipped` (trim, reflet, teinte cuir) ;
//     leur reflet est dessiné par `armor_stand::glint_mesh_with_layer` /
//     `glint_item_mesh` dans la passe glint.
//
// Les fonctions de ce module sont **pures** (pas de GPU) : elles produisent
// des sommets monde et les clés de texture que l'app devra lier. L'interface
// existante (`EntityRenderData`/`entity_vertices`) n'est pas modifiée ; voir
// `entity_layers_ext` pour le nouveau chemin.
use super::animate;
use super::model::{self, Mat4, ModelPart, UNITS_PER_BLOCK};
use super::models::humanoid;
use super::{EntityRenderData, EntityVertex, ModelKind};
use crate::inventory::ItemStack;
use crate::minecraft_data::ItemMeta;
use crate::render::block_entity::SkullType;
use crate::world::world::ChunkHasher;
use cgmath::{Matrix4, Point3, Transform};
use std::cell::RefCell;
use std::collections::HashMap;
use std::hash::BuildHasherDefault;

/// Emplacement d'armure (`EquipmentSlot`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ArmorSlot {
    Helmet,
    Chestplate,
    Leggings,
    Boots,
}

impl ArmorSlot {
    pub const ALL: [ArmorSlot; 4] = [
        ArmorSlot::Helmet,
        ArmorSlot::Chestplate,
        ArmorSlot::Leggings,
        ArmorSlot::Boots,
    ];

    /// Couche de texture Vanilla (1 = casque/plastron/bottes, 2 = jambières).
    pub fn texture_layer(self) -> u8 {
        match self {
            ArmorSlot::Helmet | ArmorSlot::Chestplate | ArmorSlot::Boots => 1,
            ArmorSlot::Leggings => 2,
        }
    }

    /// Gonflement du modèle d'armure (`HumanoidModel`).
    pub fn deformation(self) -> f32 {
        match self {
            ArmorSlot::Leggings => 0.5,
            _ => 1.0,
        }
    }

    /// Parties du modèle humanoïde couvertes par la pièce.
    pub fn part_names(self) -> &'static [&'static str] {
        match self {
            ArmorSlot::Helmet => &["head"],
            ArmorSlot::Chestplate => &["body", "right_arm", "left_arm"],
            ArmorSlot::Leggings => &["body", "right_leg", "left_leg"],
            ArmorSlot::Boots => &["right_leg", "left_leg"],
        }
    }
}

/// Matériau d'armure (`ArmorMaterial`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ArmorMaterial {
    Leather,
    Chainmail,
    Iron,
    Gold,
    Diamond,
    Netherite,
    Turtle,
}

impl ArmorMaterial {
    pub const ALL: [ArmorMaterial; 7] = [
        ArmorMaterial::Leather,
        ArmorMaterial::Chainmail,
        ArmorMaterial::Iron,
        ArmorMaterial::Gold,
        ArmorMaterial::Diamond,
        ArmorMaterial::Netherite,
        ArmorMaterial::Turtle,
    ];

    pub fn name(self) -> &'static str {
        match self {
            ArmorMaterial::Leather => "leather",
            ArmorMaterial::Chainmail => "chainmail",
            ArmorMaterial::Iron => "iron",
            ArmorMaterial::Gold => "gold",
            ArmorMaterial::Diamond => "diamond",
            ArmorMaterial::Netherite => "netherite",
            ArmorMaterial::Turtle => "turtle",
        }
    }

    /// Chemin de la couche (`models/armor/<matériau>_layer_<1|2>.png`).
    pub fn texture_path(self, layer: u8) -> &'static str {
        match (self, layer) {
            (ArmorMaterial::Leather, 1) => "minecraft/textures/models/armor/leather_layer_1.png",
            (ArmorMaterial::Leather, _) => "minecraft/textures/models/armor/leather_layer_2.png",
            (ArmorMaterial::Chainmail, 1) => {
                "minecraft/textures/models/armor/chainmail_layer_1.png"
            }
            (ArmorMaterial::Chainmail, _) => {
                "minecraft/textures/models/armor/chainmail_layer_2.png"
            }
            (ArmorMaterial::Iron, 1) => "minecraft/textures/models/armor/iron_layer_1.png",
            (ArmorMaterial::Iron, _) => "minecraft/textures/models/armor/iron_layer_2.png",
            (ArmorMaterial::Gold, 1) => "minecraft/textures/models/armor/gold_layer_1.png",
            (ArmorMaterial::Gold, _) => "minecraft/textures/models/armor/gold_layer_2.png",
            (ArmorMaterial::Diamond, 1) => "minecraft/textures/models/armor/diamond_layer_1.png",
            (ArmorMaterial::Diamond, _) => "minecraft/textures/models/armor/diamond_layer_2.png",
            (ArmorMaterial::Netherite, 1) => {
                "minecraft/textures/models/armor/netherite_layer_1.png"
            }
            (ArmorMaterial::Netherite, _) => {
                "minecraft/textures/models/armor/netherite_layer_2.png"
            }
            // La tortue n'a qu'un casque (pas de jambières) : la couche 1 sert
            // de repli documenté pour un éventuel emplacement 2.
            (ArmorMaterial::Turtle, _) => "minecraft/textures/models/armor/turtle_layer_1.png",
        }
    }

    /// Matériau depuis le préfixe d'un item d'armure
    /// (`iron_helmet` → `Iron`). `None` pour un matériau inconnu (mods).
    pub fn from_item_prefix(prefix: &str) -> Option<Self> {
        Some(match prefix {
            "leather" => ArmorMaterial::Leather,
            "chainmail" => ArmorMaterial::Chainmail,
            "iron" => ArmorMaterial::Iron,
            "gold" => ArmorMaterial::Gold,
            "diamond" => ArmorMaterial::Diamond,
            "netherite" => ArmorMaterial::Netherite,
            "turtle" => ArmorMaterial::Turtle,
            _ => return None,
        })
    }

    /// Couche de survêtement du cuir (`leather_layer_1_overlay.png`).
    pub fn overlay_path(self, layer: u8) -> Option<&'static str> {
        match (self, layer) {
            (ArmorMaterial::Leather, 1) => {
                Some("minecraft/textures/models/armor/leather_layer_1_overlay.png")
            }
            (ArmorMaterial::Leather, _) => {
                Some("minecraft/textures/models/armor/leather_layer_2_overlay.png")
            }
            _ => None,
        }
    }

    /// Teinte de base d'un matériau **sans** `display.color`.
    ///
    /// `HumanoidArmorLayer.renderArmorPiece` n'applique une couleur qu'aux
    /// `DyeableArmorItem` (cuir) ; tous les autres matériaux sont rendus avec
    /// `(1, 1, 1)`. La couleur exacte d'une pièce est fournie par
    /// [`ArmorPiece::tint`], qui connaît son `display.color`.
    pub fn tint(self) -> [f32; 4] {
        self.tint_with_color(None)
    }

    /// Teinte d'une pièce : `DyeableLeatherItem.getColor(stack)` pour le cuir
    /// (`display.color`, défaut `10511680` = 0xA06540), blanc pour les autres.
    pub fn tint_with_color(self, color: Option<i32>) -> [f32; 4] {
        if self != ArmorMaterial::Leather {
            return [1.0; 4];
        }
        let color = color.unwrap_or(crate::render::item_tint::DEFAULT_LEATHER_COLOR);
        crate::render::item_tint::argb(color)
    }
}

/// Matériau d'ornementation d'armure (`TrimMaterials`, 1.20.1) : les 10
/// entrées Vanilla et leur palette `trims/color_palettes/<asset>`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TrimMaterial {
    Quartz,
    Iron,
    Netherite,
    Redstone,
    Copper,
    Gold,
    Emerald,
    Diamond,
    Lapis,
    Amethyst,
}

impl TrimMaterial {
    pub const ALL: [TrimMaterial; 10] = [
        TrimMaterial::Quartz,
        TrimMaterial::Iron,
        TrimMaterial::Netherite,
        TrimMaterial::Redstone,
        TrimMaterial::Copper,
        TrimMaterial::Gold,
        TrimMaterial::Emerald,
        TrimMaterial::Diamond,
        TrimMaterial::Lapis,
        TrimMaterial::Amethyst,
    ];

    /// `TrimMaterial.asset_name` (`minecraft:` toléré dans le NBT).
    pub fn from_id(id: &str) -> Option<Self> {
        let id = id.strip_prefix("minecraft:").unwrap_or(id);
        Some(match id {
            "quartz" => TrimMaterial::Quartz,
            "iron" => TrimMaterial::Iron,
            "netherite" => TrimMaterial::Netherite,
            "redstone" => TrimMaterial::Redstone,
            "copper" => TrimMaterial::Copper,
            "gold" => TrimMaterial::Gold,
            "emerald" => TrimMaterial::Emerald,
            "diamond" => TrimMaterial::Diamond,
            "lapis" => TrimMaterial::Lapis,
            "amethyst" => TrimMaterial::Amethyst,
            _ => return None,
        })
    }

    pub const fn asset_name(self) -> &'static str {
        match self {
            TrimMaterial::Quartz => "quartz",
            TrimMaterial::Iron => "iron",
            TrimMaterial::Netherite => "netherite",
            TrimMaterial::Redstone => "redstone",
            TrimMaterial::Copper => "copper",
            TrimMaterial::Gold => "gold",
            TrimMaterial::Emerald => "emerald",
            TrimMaterial::Diamond => "diamond",
            TrimMaterial::Lapis => "lapis",
            TrimMaterial::Amethyst => "amethyst",
        }
    }

    /// `ArmorTrim.getColorPaletteSuffix` : `overrideArmorMaterials` de
    /// `TrimMaterials` (fer sur armure en fer → `iron_darker`, etc.).
    pub const fn color_palette_suffix(self, armor: ArmorMaterial) -> &'static str {
        match (self, armor) {
            (TrimMaterial::Iron, ArmorMaterial::Iron) => "iron_darker",
            (TrimMaterial::Netherite, ArmorMaterial::Netherite) => "netherite_darker",
            (TrimMaterial::Gold, ArmorMaterial::Gold) => "gold_darker",
            (TrimMaterial::Diamond, ArmorMaterial::Diamond) => "diamond_darker",
            _ => self.asset_name(),
        }
    }

    /// Chemin de la palette cible sous `assets/minecraft/textures/`.
    pub fn palette_path(self) -> String {
        format!(
            "minecraft/textures/trims/color_palettes/{}.png",
            self.asset_name()
        )
    }
}

/// Chemins d'assets des 16 motifs (`TrimPatterns`, 1.20.1).
pub const TRIM_PATTERN_ASSETS: [&str; 16] = [
    "sentry", "dune", "coast", "wild", "ward", "eye", "vex", "tide", "snout", "rib",
    "spire", "wayfinder", "shaper", "silence", "raiser", "host",
];

/// Ornementation résolue d'une pièce d'armure (motif + matériau de palette).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ArmorTrimSpec {
    /// Nom court du motif (`coast`, `sentry`…), présent dans
    /// [`TRIM_PATTERN_ASSETS`].
    pub pattern: &'static str,
    pub material: TrimMaterial,
}

impl ArmorTrimSpec {
    /// Résout `ItemMeta::trim` (`minecraft:coast`, `minecraft:gold`).
    /// `None` si le motif ou le matériau n'est pas Vanilla.
    pub fn from_ids(pattern: &str, material: &str) -> Option<Self> {
        let pattern = pattern.strip_prefix("minecraft:").unwrap_or(pattern);
        let pattern = TRIM_PATTERN_ASSETS
            .iter()
            .copied()
            .find(|p| *p == pattern)?;
        let material = TrimMaterial::from_id(material)?;
        Some(Self { pattern, material })
    }

    /// Chemin de la texture d'ornementation synthétique (`PalettedPermutations`
    /// de `armor_trims.json`) : `trims/models/armor/<pattern>[_leggings]_<suffix>.png`.
    /// Le chargeur de textures d'entités compose cette image depuis le masque
    /// du motif et la palette du matériau.
    pub fn texture_path(self, slot: ArmorSlot, armor: ArmorMaterial) -> String {
        let suffix = self.material.color_palette_suffix(armor);
        if slot == ArmorSlot::Leggings {
            format!(
                "minecraft/textures/trims/models/armor/{}_leggings_{}.png",
                self.pattern, suffix
            )
        } else {
            format!(
                "minecraft/textures/trims/models/armor/{}_{}.png",
                self.pattern, suffix
            )
        }
    }
}

/// Une pièce d'armure portée.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ArmorPiece {
    pub material: ArmorMaterial,
    pub slot: ArmorSlot,
    /// `ItemStack.hasFoil()` : la pièce reçoit `RenderType.armorEntityGlint`
    /// (`HumanoidArmorLayer.renderGlint`).
    pub foil: bool,
    /// `display.color` de la pile (`DyeableArmorItem.TAG_COLOR`). `None`
    /// retombe sur `DEFAULT_LEATHER_COLOR` pour le cuir ; ignoré ailleurs.
    pub color: Option<i32>,
    /// `ArmorTrim.getTrim` : ornementation peinte sur le modèle d'armure
    /// (`HumanoidArmorLayer.renderTrim`) après la couche de base.
    pub trim: Option<ArmorTrimSpec>,
}

impl ArmorPiece {
    pub const fn new(material: ArmorMaterial, slot: ArmorSlot) -> Self {
        Self {
            material,
            slot,
            foil: false,
            color: None,
            trim: None,
        }
    }

    /// Marque la pièce avec une ornementation (`ItemMeta.trim`).
    pub const fn with_trim(mut self, trim: Option<ArmorTrimSpec>) -> Self {
        self.trim = trim;
        self
    }

    /// `HumanoidArmorLayer.renderArmorPiece` : teinte de la pièce.
    pub fn tint(&self) -> [f32; 4] {
        self.material.tint_with_color(self.color)
    }

    /// Marque la pièce comme enchantée (`ItemStack.hasFoil`).
    pub const fn with_foil(mut self, foil: bool) -> Self {
        self.foil = foil;
        self
    }

    pub fn texture_path(&self) -> &'static str {
        self.material.texture_path(self.slot.texture_layer())
    }

    /// Résout une pile d'armure Vanilla (`iron_helmet`, `turtle_helmet`…) en
    /// matériau + emplacement. `None` pour une pile vide, un item non-armure
    /// ou un matériau inconnu (item de mod) — l'appelant ignore alors la pièce
    /// sans paniquer, le NBT brut restant préservé à l'export.
    pub fn from_stack(stack: ItemStack) -> Option<Self> {
        let info = crate::inventory::armor_info(stack)?;
        let name = crate::minecraft_data::item_name_by_id(stack.id as u32)?;
        let (suffix, slot) = match info.slot {
            0 => ("_boots", ArmorSlot::Boots),
            1 => ("_leggings", ArmorSlot::Leggings),
            2 => ("_chestplate", ArmorSlot::Chestplate),
            3 => ("_helmet", ArmorSlot::Helmet),
            _ => return None,
        };
        let material = ArmorMaterial::from_item_prefix(name.strip_suffix(suffix)?)?;
        Some(Self::new(material, slot))
    }

    /// Résout une pile d'armure **avec** sa métadonnée : le reflet est actif
    /// si `ItemStack.hasFoil()` (`Enchantments` non vide ou item toujours foil).
    pub fn from_stack_with_meta(stack: ItemStack, meta: Option<&ItemMeta>) -> Option<Self> {
        let mut piece = Self::from_stack(stack)?;
        let name = crate::minecraft_data::item_name_by_id(stack.id as u32);
        piece = piece.with_foil(crate::render::entity::glint::is_foil(name, meta));
        piece.color = meta.and_then(|meta| meta.display_color);
        piece.trim = meta
            .and_then(|meta| meta.trim.as_ref())
            .and_then(|trim| ArmorTrimSpec::from_ids(&trim.pattern, &trim.material));
        Some(piece)
    }
}

/// Résout une pile d'armure en pièce de rendu (raccourci de
/// [`ArmorPiece::from_stack`]).
pub fn armor_piece_from_stack(stack: ItemStack) -> Option<ArmorPiece> {
    ArmorPiece::from_stack(stack)
}

/// Main tenant un objet (`InteractionHand`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum EquipmentHand {
    Main,
    Off,
}

impl EquipmentHand {
    /// Pivot du bras correspondant dans les modèles humanoïdes.
    pub fn part_name(self) -> &'static str {
        match self {
            EquipmentHand::Main => "right_arm",
            EquipmentHand::Off => "left_arm",
        }
    }

    /// Décalage le long du bras (unités modèle, `y` vers le bas) pour placer
    /// l'item dans la main (`ItemInHandLayer` : bas du bras).
    pub fn hand_offset(self) -> [f32; 3] {
        match self {
            EquipmentHand::Main => [-1.0, 10.0, 0.0],
            EquipmentHand::Off => [1.0, 10.0, 0.0],
        }
    }
}

/// Limite de rendu de `BannerRenderer.renderPatterns` : la liste contient la
/// base + les motifs, et la boucle s'arrête à `i < 17` (16 motifs après la
/// base). `BannerBlockEntity.MAX_PATTERNS = 6` est la limite du métier à
/// tisser, pas celle du rendu d'un bouclier déjà décoré.
pub const MAX_SHIELD_PATTERNS: usize = 16;

/// Une couche de motif de bouclier : hashname Vanilla (`cre`, `bo`…) et
/// `DyeColor.getId()`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ShieldLayer {
    /// Hashname `BannerPattern` (`pattern_def(hash)` donne la texture).
    pub hash: &'static str,
    pub color: u8,
}

/// Décoration d'un bouclier (`BlockEntityTag` : `Base` + `Patterns`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ShieldDecoration {
    /// `ShieldItem.getColor` : `DyeColor.getId()` (0 = blanc si absent).
    pub base: u8,
    /// Motifs de l'item, **sans** la base (comme `BannerBlockEntity`
    /// `itemPatterns`).
    pub layers: [Option<ShieldLayer>; MAX_SHIELD_PATTERNS],
    pub count: u8,
}

impl ShieldDecoration {
    /// Construit la décoration depuis `ItemMeta` ; `None` si le bouclier est
    /// uni (pas de `BlockEntityTag`).
    pub fn from_meta(meta: Option<&ItemMeta>) -> Option<Self> {
        let meta = meta?;
        if meta.shield_base.is_none() && meta.patterns.is_empty() {
            return None;
        }
        let mut layers = [None; MAX_SHIELD_PATTERNS];
        let mut count = 0;
        for pattern in meta.patterns.iter().take(MAX_SHIELD_PATTERNS) {
            // `BannerPattern.byHash` : un hashname inconnu est ignoré.
            let Some(def) = crate::container::loom::pattern_def(&pattern.pattern) else {
                continue;
            };
            layers[count] = Some(ShieldLayer {
                hash: def.hash,
                color: pattern.color,
            });
            count += 1;
        }
        Some(Self {
            base: meta.shield_base.unwrap_or(0),
            layers,
            count: count as u8,
        })
    }

    /// Couches Vanilla dans l'ordre de `BannerBlockEntity.createPatterns` :
    /// base teintée puis motifs.
    pub fn all_layers(&self) -> impl Iterator<Item = (&'static str, u8)> + '_ {
        std::iter::once(("b", self.base))
            .chain(self.layers.iter().flatten().map(|l| (l.hash, l.color)))
    }
}

/// Objet tenu en main (id d'item Prismarine ; la texture est résolue par
/// `item_atlas::item_icon_candidates`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct HeldItem {
    /// `0` = main vide.
    pub item_id: u16,
    /// `ItemStack.hasFoil()` de la pile tenue : `ItemInHandLayer` rend une
    /// seconde passe `RenderType.glint` (texture `enchanted_glint_item.png`).
    pub foil: bool,
    /// Bouclier décoré (`ShieldItem` : `BlockEntityTag.Base` + `Patterns`).
    pub shield: Option<ShieldDecoration>,
    /// Teinte `ItemColors` figée depuis les métadonnées de la pile tenue
    /// (`ItemTintContext::from_meta` : cuir `display.color`, potion…), composantes
    /// flottantes en bits (`f32::to_bits`). `None` = teinte par défaut recalculée
    /// depuis l'id (cuir par défaut, œuf de spawn).
    pub tint_override: Option<[u32; 4]>,
}

impl HeldItem {
    pub fn is_empty(&self) -> bool {
        self.item_id == 0
    }

    /// Résout une pile moteur en id d'**item** d'atlas : les piles de bloc
    /// passent par `item_for_block` (l'id de bloc n'est pas un id d'item).
    /// Pile vide ou bloc sans item → item vide (aucune texture, pas de panic).
    pub fn from_stack(stack: ItemStack) -> Self {
        if stack.is_empty() {
            return Self::default();
        }
        let item_id = if stack.item {
            stack.id
        } else {
            crate::minecraft_data::item_for_block(stack.id).unwrap_or(0)
        };
        let name = crate::minecraft_data::item_name_by_id(item_id as u32);
        Self {
            item_id,
            foil: crate::render::entity::glint::is_foil(name, None),
            shield: None,
            tint_override: None,
        }
    }

    /// Variante avec métadonnée (`Enchantments` du tag Java).
    pub fn from_stack_with_meta(stack: ItemStack, meta: Option<&ItemMeta>) -> Self {
        let mut held = Self::from_stack(stack);
        let name = crate::minecraft_data::item_name_by_id(held.item_id as u32);
        held.foil = crate::render::entity::glint::is_foil(name, meta);
        if name == Some("shield") {
            held.shield = ShieldDecoration::from_meta(meta);
        }
        let ctx = crate::render::item_tint::ItemTintContext::from_meta(meta);
        if let Some(tint) = crate::render::item_tint::drawable_icon_tint(
            ItemStack::new_item(held.item_id, 1),
            &ctx,
        ) {
            held.tint_override = Some(tint.map(f32::to_bits));
        }
        held
    }

    /// Clé d'atlas de l'icône (`minecraft_textures_item_*`), si l'item a une
    /// texture propre.
    pub fn icon_key(&self) -> Option<String> {
        self.icon().map(|(key, _)| key)
    }

    /// Icône d'atlas **et** teinte `ItemColors` de la texture dessinée
    /// (`item_tint::drawable_icon_tint` : cuir `display.color`/défaut, œuf de
    /// spawn). La teinte vaut blanc quand Vanilla ne teinte pas la couche.
    pub fn icon(&self) -> Option<(String, [f32; 4])> {
        if self.is_empty() {
            return None;
        }
        let tint = self
            .tint_override
            .map(|bits| bits.map(f32::from_bits))
            .or_else(|| {
                crate::render::item_tint::drawable_icon_tint(
                    ItemStack::new_item(self.item_id, 1),
                    &crate::render::item_tint::ItemTintContext::new(),
                )
            })
            .unwrap_or([1.0; 4]);
        crate::render::item_atlas::item_icon_candidates(self.item_id)
            .into_iter()
            .next()
            .map(|(key, _)| (key, tint))
    }
}

/// `Items.ELYTRA` : la pile est-elle une élytre ? (`ElytraLayer` teste
/// `itemstack.is(Items.ELYTRA)`, indépendamment de l'emplacement.)
pub fn is_elytra(stack: ItemStack) -> bool {
    if stack.is_empty() {
        return false;
    }
    let name = if stack.item {
        crate::minecraft_data::item_name_by_id(stack.id as u32)
    } else {
        Some(crate::minecraft_data::block_name(stack.id))
    };
    name == Some("elytra")
}

/// `CustomHeadLayer` : type de crâne d'une pile d'item/bloc de tête.
///
/// Correspondance Vanilla des `AbstractSkullBlock` :
/// `skeleton_skull`/`skeleton_wall_skull` → Skeleton,
/// `wither_skeleton_skull`, `zombie_head`, `player_head`, `creeper_head`,
/// `dragon_head`, `piglin_head`. `None` pour tout autre item.
pub fn skull_from_stack(stack: ItemStack) -> Option<SkullType> {
    if stack.is_empty() {
        return None;
    }
    let name = if stack.item {
        crate::minecraft_data::item_name_by_id(stack.id as u32)?
    } else {
        crate::minecraft_data::block_name(stack.id)
    };
    Some(match name {
        "skeleton_skull" | "skeleton_wall_skull" => SkullType::Skeleton,
        "wither_skeleton_skull" | "wither_skeleton_wall_skull" => SkullType::WitherSkeleton,
        "zombie_head" | "zombie_wall_head" => SkullType::Zombie,
        "creeper_head" | "creeper_wall_head" => SkullType::Creeper,
        "dragon_head" | "dragon_wall_head" => SkullType::Dragon,
        "piglin_head" | "piglin_wall_head" => SkullType::Piglin,
        "player_head" | "player_wall_head" => SkullType::Player,
        _ => return None,
    })
}

/// `CustomHeadLayer` : objet non-armure et non-crâne porté sur la tête.
///
/// Vanilla rend tout item de l'emplacement `HEAD` qui n'est ni un
/// `ArmorItem` d'armure ni un `AbstractSkullBlock` via
/// `ItemInHandRenderer.renderItem(..., ItemDisplayContext.HEAD, ...)`.
pub fn head_item_from_stack(stack: ItemStack) -> Option<HeldItem> {
    if stack.is_empty() || armor_piece_from_stack(stack).is_some() || skull_from_stack(stack).is_some() {
        return None;
    }
    Some(HeldItem::from_stack(stack))
}

/// Variante de [`head_item_from_stack`] conservant les métadonnées d'item
/// (reflet enchanté, teinte cuir…).
pub fn head_item_from_stack_with_meta(
    stack: ItemStack,
    meta: Option<&ItemMeta>,
) -> Option<HeldItem> {
    if stack.is_empty() || armor_piece_from_stack(stack).is_some() || skull_from_stack(stack).is_some() {
        return None;
    }
    Some(HeldItem::from_stack_with_meta(stack, meta))
}

/// Équipement complet d'une entité (tous les champs ont un `Default`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct EntityEquipment {
    pub helmet: Option<ArmorPiece>,
    pub chestplate: Option<ArmorPiece>,
    pub leggings: Option<ArmorPiece>,
    pub boots: Option<ArmorPiece>,
    pub main_hand: HeldItem,
    pub off_hand: HeldItem,
    /// `ElytraLayer` : le torse porte des élytres (`Items.ELYTRA`). L'item
    /// n'est pas une pièce d'armure (`ArmorPiece` reste `None`) mais déclenche
    /// la couche d'ailes.
    pub elytra: bool,
    /// `CustomHeadLayer` : tête/tête de joueur/crâne porté sur la tête.
    /// `None` pour un casque d'armure classique.
    pub head_skull: Option<SkullType>,
    /// `CustomHeadLayer` : tout autre objet porté sur la tête (citrouille,
    /// bloc, item) rendu par `ItemRenderer` au contexte `HEAD` puis
    /// `translateToHead`.
    pub head_item: Option<HeldItem>,
}

impl EntityEquipment {
    /// Pièce portée dans un emplacement.
    pub fn piece(&self, slot: ArmorSlot) -> Option<ArmorPiece> {
        match slot {
            ArmorSlot::Helmet => self.helmet,
            ArmorSlot::Chestplate => self.chestplate,
            ArmorSlot::Leggings => self.leggings,
            ArmorSlot::Boots => self.boots,
        }
    }

    pub fn has_armor(&self) -> bool {
        self.helmet.is_some()
            || self.chestplate.is_some()
            || self.leggings.is_some()
            || self.boots.is_some()
    }

    pub fn has_items(&self) -> bool {
        !self.main_hand.is_empty() || !self.off_hand.is_empty()
    }

    /// Items tenus, avec leur main.
    pub fn held_items(&self) -> [(EquipmentHand, HeldItem); 2] {
        [
            (EquipmentHand::Main, self.main_hand),
            (EquipmentHand::Off, self.off_hand),
        ]
    }

    /// Construit l'équipement de rendu depuis des piles moteur.
    ///
    /// `armor` suit l'ordre Vanilla `ArmorItems` (pieds, jambes, torse, tête) ;
    /// `hands` suit `HandItems` (main, secondaire). `None`/pile vide ignore
    /// l'emplacement. Les items d'armure inconnus ou non reconnus sont ignorés
    /// (aucune panique) ; les objets tenus inconnus gardent leur id et
    /// retombent sur la texture de repli de l'atlas.
    pub fn from_stacks(armor: [Option<ItemStack>; 4], hands: [Option<ItemStack>; 2]) -> Self {
        const ARMOR_SLOTS: [ArmorSlot; 4] = [
            ArmorSlot::Boots,
            ArmorSlot::Leggings,
            ArmorSlot::Chestplate,
            ArmorSlot::Helmet,
        ];
        let mut equipment = Self::default();
        equipment.elytra = armor[2].is_some_and(is_elytra);
        equipment.head_skull = armor[3].and_then(skull_from_stack);
        equipment.head_item = armor[3].and_then(head_item_from_stack);
        for (stack, slot) in armor.into_iter().zip(ARMOR_SLOTS) {
            let Some(piece) = stack.and_then(armor_piece_from_stack) else {
                continue;
            };
            match slot {
                ArmorSlot::Helmet => equipment.helmet = Some(piece),
                ArmorSlot::Chestplate => equipment.chestplate = Some(piece),
                ArmorSlot::Leggings => equipment.leggings = Some(piece),
                ArmorSlot::Boots => equipment.boots = Some(piece),
            }
        }
        let [main, off] = hands;
        equipment.main_hand = main.map(HeldItem::from_stack).unwrap_or_default();
        equipment.off_hand = off.map(HeldItem::from_stack).unwrap_or_default();
        equipment
    }

    /// Variante de [`EntityEquipment::from_stacks`] qui lit la métadonnée de
    /// chaque pièce (mobs importés, armure enchantée) pour le reflet.
    pub fn from_stacks_with_meta(
        armor: [(Option<ItemStack>, Option<&ItemMeta>); 4],
        hands: [Option<ItemStack>; 2],
    ) -> Self {
        const ARMOR_SLOTS: [ArmorSlot; 4] = [
            ArmorSlot::Boots,
            ArmorSlot::Leggings,
            ArmorSlot::Chestplate,
            ArmorSlot::Helmet,
        ];
        let mut equipment = Self::default();
        equipment.elytra = armor[2].0.is_some_and(is_elytra);
        equipment.head_skull = armor[3].0.and_then(skull_from_stack);
        equipment.head_item = armor[3]
            .0
            .and_then(|stack| head_item_from_stack_with_meta(stack, armor[3].1));
        for ((stack, meta), slot) in armor.into_iter().zip(ARMOR_SLOTS) {
            let Some(piece) = stack.and_then(|s| ArmorPiece::from_stack_with_meta(s, meta)) else {
                continue;
            };
            match slot {
                ArmorSlot::Helmet => equipment.helmet = Some(piece),
                ArmorSlot::Chestplate => equipment.chestplate = Some(piece),
                ArmorSlot::Leggings => equipment.leggings = Some(piece),
                ArmorSlot::Boots => equipment.boots = Some(piece),
            }
        }
        let [main, off] = hands;
        equipment.main_hand = main.map(HeldItem::from_stack).unwrap_or_default();
        equipment.off_hand = off.map(HeldItem::from_stack).unwrap_or_default();
        equipment
    }

    /// Couches d'armure (une par pièce), chemins de texture fournis à l'app.
    /// Ordre de `HumanoidArmorLayer.render` : torse, jambes, pieds, tête.
    pub fn armor_layers(&self) -> Vec<ArmorLayer> {
        const DRAW_ORDER: [ArmorSlot; 4] = [
            ArmorSlot::Chestplate,
            ArmorSlot::Leggings,
            ArmorSlot::Boots,
            ArmorSlot::Helmet,
        ];
        DRAW_ORDER
            .iter()
            .filter_map(|&slot| self.piece(slot))
            .map(|piece| ArmorLayer {
                slot: piece.slot,
                material: piece.material,
                texture_path: piece.texture_path(),
                overlay_path: piece.material.overlay_path(piece.slot.texture_layer()),
                foil: piece.foil,
                tint: piece.tint(),
                trim: piece.trim,
            })
            .collect()
    }
}

/// Description d'une couche d'armure (textures + emplacement).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ArmorLayer {
    pub slot: ArmorSlot,
    pub material: ArmorMaterial,
    pub texture_path: &'static str,
    pub overlay_path: Option<&'static str>,
    /// `HumanoidArmorLayer.renderArmorPiece` : `itemstack.hasFoil()` déclenche
    /// une seconde passe `armorEntityGlint`.
    pub foil: bool,
    /// Teinte ARGB exacte de la couche (cuir `display.color`, blanc sinon).
    pub tint: [f32; 4],
    /// Ornementation portée par la pièce (`HumanoidArmorLayer.renderTrim`).
    pub trim: Option<ArmorTrimSpec>,
}

impl ArmorLayer {
    /// Chemin de texture d'ornementation (couche supplémentaire rendue juste
    /// après la pièce de base, avant le reflet).
    pub fn trim_texture_path(&self) -> Option<String> {
        self.trim.map(|trim| trim.texture_path(self.slot, self.material))
    }
}

/// Géométrie d'une couche (sommets monde + indices).
#[derive(Clone, Debug, PartialEq)]
pub struct EntityLayer {
    /// Clé/chemin de texture à lier.
    pub texture_path: String,
    /// Teinte de la couche (blanc pour les textures déjà colorées).
    pub tint: [f32; 4],
    pub vertices: Vec<EntityVertex>,
    pub indices: Vec<u32>,
    /// `true` si la texture est une clé de l'atlas GUI (objets tenus).
    pub item_atlas: bool,
    /// `true` pour une couche émissive (`WardenEmissiveLayer`,
    /// `RenderType.entityTranslucentEmissive`) : ignorée par la lumière,
    /// fondue par `tint[3]` (alpha) et dessinée avec mélange alpha.
    pub emissive: bool,
    /// `true` pour une couche « énergie swirl » (`EnergySwirlLayer`,
    /// `RenderType.energySwirl`) : pipeline additif, sampler `Repeat`, UV
    /// déjà décalées dans les sommets (`energy_swirl_uv_offset`).
    pub energy_swirl: bool,
    /// `true` pour la passe `RenderType.dragonExplosionAlpha`
    /// (`EnderDragonRenderer.render` pendant `dragonDeathTime > 0`) : shader
    /// `entity_alpha` (`texel.a < tint.a` → `discard`), mélange alpha.
    pub explosion: bool,
    /// `true` pour la passe `RenderType.entityDecal` (`DECAL` du dragon en
    /// mort) : mélange alpha, `depth_compare == Equal`.
    pub decal: bool,
}

/// Familles humanoïdes qui peuvent porter une armure.
pub fn supports_armor(kind: ModelKind) -> bool {
    matches!(
        kind,
        ModelKind::Zombie
            | ModelKind::Husk
            | ModelKind::Drowned
            | ModelKind::Skeleton
            | ModelKind::Stray
            | ModelKind::WitherSkeleton
            | ModelKind::ZombieVillager
            | ModelKind::Villager
            | ModelKind::WanderingTrader
            | ModelKind::Piglin
            | ModelKind::PiglinBrute
            | ModelKind::ZombifiedPiglin
            | ModelKind::Illusioner
            | ModelKind::Evoker
            | ModelKind::Vindicator
            | ModelKind::Pillager
            | ModelKind::Witch
            | ModelKind::Vex
            | ModelKind::Allay
    )
}

/// Familles dont le renderer Vanilla ajoute `CustomHeadLayer` :
/// `HumanoidMobRenderer` (zombies, squelettes, piglins…), `IllagerRenderer`
/// (illusionniste, évocateur, vindicateur, pillage), `VillagerRenderer`,
/// `WanderingTraderRenderer` et `ArmorStandRenderer` (chemin dédié).
/// `WitchRenderer`, `VexRenderer` et `AllayRenderer` n'ajoutent pas cette
/// couche.
pub fn supports_head_layer(kind: ModelKind) -> bool {
    matches!(
        kind,
        ModelKind::Zombie
            | ModelKind::Husk
            | ModelKind::Drowned
            | ModelKind::Skeleton
            | ModelKind::Stray
            | ModelKind::WitherSkeleton
            | ModelKind::ZombieVillager
            | ModelKind::Villager
            | ModelKind::WanderingTrader
            | ModelKind::Piglin
            | ModelKind::PiglinBrute
            | ModelKind::ZombifiedPiglin
            | ModelKind::Illusioner
            | ModelKind::Evoker
            | ModelKind::Vindicator
            | ModelKind::Pillager
    )
}

/// Partie du modèle par nom, récursivement.
pub fn find_part<'a>(model: &'a ModelPart, name: &str) -> Option<&'a ModelPart> {
    if let Some(part) = model.get(name) {
        return Some(part);
    }
    model
        .children
        .iter()
        .find_map(|(_, child)| find_part(child, name))
}

/// Transformation monde d'une partie du modèle (pivots en blocs).
pub fn part_world_transform(data: &EntityRenderData, part_name: &str) -> Option<Mat4> {
    let world = model::world_transform(data);
    let template = super::models::template(data.model);
    let pose = animate::pose(data);
    find_part(template, part_name)
        .map(|part| part.local_transform_rotation(world, pose(part_name, part.rotation)))
}

/// Transformation de l'item dans une main : pivot du bras + décalage main.
pub fn hand_world_transform(data: &EntityRenderData, hand: EquipmentHand) -> Option<Mat4> {
    let part = part_world_transform(data, hand.part_name())?;
    let [x, y, z] = hand.hand_offset();
    Some(
        part * Matrix4::from_translation(cgmath::vec3(
            x / UNITS_PER_BLOCK,
            y / UNITS_PER_BLOCK,
            z / UNITS_PER_BLOCK,
        )),
    )
}

/// `ItemInHandLayer.renderArmWithItem` (1.20.1, l.38-51) : à partir de la
/// transformation du pivot du bras **posé** (`HumanoidModel.translateToHand`),
/// applique `Rx(−90°)`, `Ry(180°)` puis
/// `T((left ? −1 : 1)/16, 0.125, −0.625)`.
///
/// Les valeurs sont celles de Java, en blocs ; aucune échelle arbitraire.
pub fn item_in_hand_transform(arm: Mat4, hand: EquipmentHand) -> Mat4 {
    let left = hand == EquipmentHand::Off;
    let x = if left { -1.0 / 16.0 } else { 1.0 / 16.0 };
    arm * Matrix4::from_angle_x(cgmath::Rad(-std::f32::consts::FRAC_PI_2))
        * Matrix4::from_angle_y(cgmath::Rad(std::f32::consts::PI))
        * Matrix4::from_translation(cgmath::vec3(x, 0.125, -0.625))
}

/// `ItemTransform` (JSON `display.<contexte>`) : rotation en degrés,
/// translation **en blocs** (`ItemTransform.Deserializer` multiplie par 0.0625
/// et borne à ±5), échelle bornée à ±4.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ItemDisplayTransform {
    pub rotation: [f32; 3],
    pub translation: [f32; 3],
    pub scale: [f32; 3],
}

impl ItemDisplayTransform {
    pub const IDENTITY: Self = Self {
        rotation: [0.0; 3],
        translation: [0.0; 3],
        scale: [1.0; 3],
    };

    /// `item/generated` → `display.thirdperson_righthand`.
    pub const GENERATED_THIRD_PERSON: Self = Self {
        rotation: [0.0; 3],
        translation: [0.0, 3.0 / 16.0, 1.0 / 16.0],
        scale: [0.55; 3],
    };

    /// `item/generated` → `display.ground` (translation `[0, 2, 0]` en
    /// 1/16, échelle 0.5) : contexte `ItemDisplayContext.GROUND` utilisé par
    /// `FoxHeldItemLayer`, `PandaHoldsItemLayer`, `WitchItemLayer`/
    /// `CrossedArmsItemLayer` et `DolphinCarryingItemLayer`.
    pub const GENERATED_GROUND: Self = Self {
        rotation: [0.0; 3],
        translation: [0.0, 2.0 / 16.0, 0.0],
        scale: [0.5; 3],
    };

    /// `item/generated` → `display.head` (`rotation [0,180,0]`,
    /// translation `[0,13,7]` en 1/16) : contexte `ItemDisplayContext.HEAD`.
    pub const GENERATED_HEAD: Self = Self {
        rotation: [0.0, 180.0, 0.0],
        translation: [0.0, 13.0 / 16.0, 7.0 / 16.0],
        scale: [1.0; 3],
    };

    /// Matrice `ItemTransform.apply(leftHand)` : `T · Rxyz · S` ; pour la main
    /// gauche, `y`/`z` de rotation et `x` de translation sont niés.
    pub fn matrix(&self, left: bool) -> Mat4 {
        let (mut ry, mut rz) = (self.rotation[1], self.rotation[2]);
        let mut tx = self.translation[0];
        if left {
            ry = -ry;
            rz = -rz;
            tx = -tx;
        }
        let deg = |d: f32| cgmath::Rad(d.to_radians());
        Matrix4::from_translation(cgmath::vec3(
            tx,
            self.translation[1],
            self.translation[2],
        )) * Matrix4::from_angle_x(deg(self.rotation[0]))
            * Matrix4::from_angle_y(deg(ry))
            * Matrix4::from_angle_z(deg(rz))
            * Matrix4::from_nonuniform_scale(self.scale[0], self.scale[1], self.scale[2])
    }
}

/// Transforms `thirdperson_righthand` / `thirdperson_lefthand` d'un item.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ItemHandTransforms {
    pub right: ItemDisplayTransform,
    pub left: ItemDisplayTransform,
}

impl Default for ItemHandTransforms {
    fn default() -> Self {
        // `builtin/generated` n'a pas de `display` → `NO_TRANSFORM` ; le repli
        // explicite est le parent `item/generated`.
        Self {
            right: ItemDisplayTransform::GENERATED_THIRD_PERSON,
            left: ItemDisplayTransform::GENERATED_THIRD_PERSON,
        }
    }
}

/// Résout le modèle d'item (`assets/minecraft/models/item/<nom>.json`), remonte
/// la chaîne `parent` jusqu'au premier bloc `display` (Vanilla : un enfant qui
/// définit `display` remplace **tout** `ItemTransforms`, hérité sinon), et lit
/// `thirdperson_righthand`/`thirdperson_lefthand` (la main gauche retombe sur
/// la droite, cf. `ItemTransforms.Deserializer`).
type HandTransformsMap =
    HashMap<u16, ItemHandTransforms, BuildHasherDefault<ChunkHasher>>;

fn item_hand_transforms_cache() -> &'static std::sync::Mutex<HandTransformsMap> {
    static CACHE: std::sync::OnceLock<std::sync::Mutex<HandTransformsMap>> =
        std::sync::OnceLock::new();
    CACHE.get_or_init(|| std::sync::Mutex::new(HashMap::default()))
}

/// Taille du cache thread-local direct-mapped des transforms de main.
const HAND_TRANSFORMS_TLS_SLOTS: usize = 64;

thread_local! {
    static HAND_TRANSFORMS_TLS: RefCell<Vec<Option<(u16, ItemHandTransforms)>>> =
        const { RefCell::new(Vec::new()) };
}

#[inline]
fn hand_transforms_tls_slot(item_id: u16) -> usize {
    ((item_id as usize).wrapping_mul(0x9E37) >> 4) & (HAND_TRANSFORMS_TLS_SLOTS - 1)
}

/// Transforms `thirdperson_righthand` / `thirdperson_lefthand` d'un item.
/// Chemin chaud (`ItemInHandLayer` par bras et par entité, par frame) : cache
/// thread-local direct-mapped, repli sur le cache global `ChunkHasher`.
pub fn item_hand_transforms(item_id: u16) -> ItemHandTransforms {
    let slot = hand_transforms_tls_slot(item_id);
    let hit = HAND_TRANSFORMS_TLS.with(|cell| {
        let mut slots = cell.borrow_mut();
        if slots.is_empty() {
            slots.resize_with(HAND_TRANSFORMS_TLS_SLOTS, || None);
        }
        match &slots[slot] {
            Some((id, transforms)) if *id == item_id => Some(*transforms),
            _ => None,
        }
    });
    if let Some(found) = hit {
        return found;
    }
    let cached = item_hand_transforms_cache()
        .lock()
        .ok()
        .and_then(|map| map.get(&item_id).copied());
    let parsed = match cached {
        Some(found) => found,
        None => match load_item_hand_transforms(item_id) {
            Some(parsed) => {
                if let Ok(mut map) = item_hand_transforms_cache().lock() {
                    map.insert(item_id, parsed);
                }
                parsed
            }
            None => return ItemHandTransforms::default(),
        },
    };
    HAND_TRANSFORMS_TLS.with(|cell| {
        let mut slots = cell.borrow_mut();
        if slots.is_empty() {
            slots.resize_with(HAND_TRANSFORMS_TLS_SLOTS, || None);
        }
        slots[slot] = Some((item_id, parsed));
    });
    parsed
}

fn load_item_hand_transforms(item_id: u16) -> Option<ItemHandTransforms> {
    let name = crate::minecraft_data::item_name_by_id(item_id as u32)?;
    let mut current = format!("item/{name}");
    for _ in 0..16 {
        let path = std::path::Path::new("./assets/minecraft/models").join(format!("{current}.json"));
        let text = std::fs::read_to_string(path).ok()?;
        let json: serde_json::Value = serde_json::from_str(&text).ok()?;
        if let Some(display) = json.get("display") {
            let parse = |key: &str| -> Option<ItemDisplayTransform> {
                let entry = display.get(key)?;
                let vec3 = |field: &str, default: [f32; 3]| -> [f32; 3] {
                    entry
                        .get(field)
                        .and_then(|v| v.as_array())
                        .and_then(|a| {
                            Some([
                                a.first()?.as_f64()? as f32,
                                a.get(1)?.as_f64()? as f32,
                                a.get(2)?.as_f64()? as f32,
                            ])
                        })
                        .unwrap_or(default)
                };
                let rotation = vec3("rotation", [0.0; 3]);
                let mut translation = vec3("translation", [0.0; 3]);
                for v in &mut translation {
                    *v = (*v * 0.0625).clamp(-5.0, 5.0);
                }
                let mut scale = vec3("scale", [1.0; 3]);
                for v in &mut scale {
                    *v = v.clamp(-4.0, 4.0);
                }
                Some(ItemDisplayTransform {
                    rotation,
                    translation,
                    scale,
                })
            };
            let right = parse("thirdperson_righthand").unwrap_or(ItemDisplayTransform::IDENTITY);
            let left = parse("thirdperson_lefthand").unwrap_or(right);
            return Some(ItemHandTransforms { right, left });
        }
        let parent = json.get("parent")?.as_str()?;
        current = parent
            .strip_prefix("minecraft:")
            .unwrap_or(parent)
            .to_string();
    }
    None
}

/// Résout `display.<contexte>` d'un modèle d'item arbitraire
/// (`item/shield`, `item/shield_blocking`…) en remontant la chaîne `parent`.
///
/// `context` vaut `"thirdperson"`, `"firstperson"` ou `"fixed"` ; `left`
/// applique le repli `ItemTransforms.Deserializer` (la main gauche retombe sur
/// la droite quand elle n'est pas définie ; `fixed` est toujours la droite,
/// comme `ItemDisplayContext.FIXED`). La résolution est mise en cache.
type DisplayTransformKey = (String, u8, bool);

fn item_display_transform_cache(
) -> &'static std::sync::Mutex<HashMap<DisplayTransformKey, Option<ItemDisplayTransform>, BuildHasherDefault<ChunkHasher>>>
{
    static CACHE: std::sync::OnceLock<
        std::sync::Mutex<
            HashMap<DisplayTransformKey, Option<ItemDisplayTransform>, BuildHasherDefault<ChunkHasher>>,
        >,
    > = std::sync::OnceLock::new();
    CACHE.get_or_init(|| std::sync::Mutex::new(HashMap::default()))
}

/// Taille du cache thread-local direct-mapped des transforms `display`.
const ITEM_DISPLAY_TLS_SLOTS: usize = 128;

thread_local! {
    static ITEM_DISPLAY_TLS: RefCell<
        Vec<Option<(String, u8, bool, Option<ItemDisplayTransform>)>>,
    > = const { RefCell::new(Vec::new()) };
}

#[inline]
fn display_context_id(context: &str) -> u8 {
    match context {
        "thirdperson" => 0,
        "firstperson" => 1,
        "fixed" => 2,
        "ground" => 3,
        "head" => 4,
        _ => 255,
    }
}

#[inline]
fn item_display_tls_slot(model: &str, ctx: u8, left: bool) -> usize {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325 ^ u64::from(ctx);
    for &b in model.as_bytes() {
        hash ^= u64::from(b);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    if left {
        hash ^= 0x9E37_79B9_7F4A_7C15;
    }
    ((hash >> 32) as usize ^ hash as usize) & (ITEM_DISPLAY_TLS_SLOTS - 1)
}

/// Résout `display.<contexte>` d'un modèle d'item arbitraire
/// (`item/shield`, `item/shield_blocking`…) en remontant la chaîne `parent`.
///
/// `context` vaut `"thirdperson"`, `"firstperson"` ou `"fixed"` ; `left`
/// applique le repli `ItemTransforms.Deserializer` (la main gauche retombe sur
/// la droite quand elle n'est pas définie ; `fixed` est toujours la droite,
/// comme `ItemDisplayContext.FIXED`). La résolution est mise en cache : chemin
/// chaud thread-local direct-mapped (aucune allocation de clé), repli sur le
/// cache global `ChunkHasher`.
pub fn item_model_display_transform(
    model: &str,
    context: &str,
    left: bool,
) -> Option<ItemDisplayTransform> {
    let ctx = display_context_id(context);
    let slot = item_display_tls_slot(model, ctx, left);
    let hit = ITEM_DISPLAY_TLS.with(|cell| {
        let mut slots = cell.borrow_mut();
        if slots.is_empty() {
            slots.resize_with(ITEM_DISPLAY_TLS_SLOTS, || None);
        }
        match &slots[slot] {
            Some((m, c, l, value)) if m == model && *c == ctx && *l == left => Some(*value),
            _ => None,
        }
    });
    if let Some(found) = hit {
        return found;
    }
    let key = (model.to_string(), ctx, left);
    let cached = item_display_transform_cache()
        .lock()
        .ok()
        .and_then(|map| map.get(&key).cloned());
    let parsed = match cached {
        Some(found) => found,
        None => {
            let parsed = load_item_model_display_transform(model, context, left);
            if let Ok(mut map) = item_display_transform_cache().lock() {
                map.insert(key, parsed);
            }
            parsed
        }
    };
    ITEM_DISPLAY_TLS.with(|cell| {
        let mut slots = cell.borrow_mut();
        if slots.is_empty() {
            slots.resize_with(ITEM_DISPLAY_TLS_SLOTS, || None);
        }
        slots[slot] = Some((model.to_string(), ctx, left, parsed));
    });
    parsed
}

fn load_item_model_display_transform(
    model: &str,
    context: &str,
    left: bool,
) -> Option<ItemDisplayTransform> {
    let (right_key, left_key) = match context {
        "thirdperson" => ("thirdperson_righthand", "thirdperson_lefthand"),
        "firstperson" => ("firstperson_righthand", "firstperson_lefthand"),
        "fixed" => ("fixed", "fixed"),
        "ground" => ("ground", "ground"),
        "head" => ("head", "head"),
        _ => return None,
    };
    let mut current = model.to_string();
    for _ in 0..16 {
        let path = std::path::Path::new("./assets/minecraft/models").join(format!("{current}.json"));
        let text = std::fs::read_to_string(path).ok()?;
        let json: serde_json::Value = serde_json::from_str(&text).ok()?;
        if let Some(display) = json.get("display") {
            let parse = |key: &str| -> Option<ItemDisplayTransform> {
                let entry = display.get(key)?;
                let vec3 = |field: &str, default: [f32; 3]| -> [f32; 3] {
                    entry
                        .get(field)
                        .and_then(|v| v.as_array())
                        .and_then(|a| {
                            Some([
                                a.first()?.as_f64()? as f32,
                                a.get(1)?.as_f64()? as f32,
                                a.get(2)?.as_f64()? as f32,
                            ])
                        })
                        .unwrap_or(default)
                };
                let rotation = vec3("rotation", [0.0; 3]);
                let mut translation = vec3("translation", [0.0; 3]);
                for v in &mut translation {
                    *v = (*v * 0.0625).clamp(-5.0, 5.0);
                }
                let mut scale = vec3("scale", [1.0; 3]);
                for v in &mut scale {
                    *v = v.clamp(-4.0, 4.0);
                }
                Some(ItemDisplayTransform {
                    rotation,
                    translation,
                    scale,
                })
            };
            let right = parse(right_key).unwrap_or(ItemDisplayTransform::IDENTITY);
            if !left || context == "fixed" {
                return Some(right);
            }
            return Some(parse(left_key).unwrap_or(right));
        }
        let parent = json.get("parent")?.as_str()?;
        current = parent
            .strip_prefix("minecraft:")
            .unwrap_or(parent)
            .to_string();
    }
    None
}

/// Matrice `display.fixed` d'une pile (`ItemRenderer.renderStatic` avec
/// `ItemDisplayContext.FIXED`, utilisé par `CampfireRenderer`). Résout le
/// modèle d'item (`item/<nom>`) ou l'item de bloc (`item_for_block`), puis
/// applique `ItemTransform`. Sans asset JSON, identité (repli documenté).
pub fn stack_fixed_display_transform(
    stack: crate::inventory::ItemStack,
) -> ItemDisplayTransform {
    if stack.is_empty() {
        return ItemDisplayTransform::IDENTITY;
    }
    let item_id = if stack.item {
        Some(stack.id)
    } else {
        crate::minecraft_data::item_for_block(stack.id)
    };
    let model = item_id
        .and_then(|id| crate::minecraft_data::item_name_by_id(id as u32))
        .map(|name| format!("item/{name}"));
    model
        .as_deref()
        .and_then(|m| item_model_display_transform(m, "fixed", false))
        .unwrap_or(ItemDisplayTransform::IDENTITY)
}

/// Transformation d'un bouclier tenu dans une main d'entité :
/// `ItemInHandLayer.renderArmWithItem` + display `thirdperson_*` du modèle
/// (`item/shield`, ou `item/shield_blocking` quand `ArmPose.BLOCK`) +
/// `ItemRenderer.translate(-0.5)` + le `scale(1,-1,-1)` de
/// `BlockEntityWithoutLevelRenderer.renderByItem`.
pub fn shield_item_transform(arm: Mat4, hand: EquipmentHand, blocking: bool) -> Mat4 {
    let left = hand == EquipmentHand::Off;
    let model = if blocking {
        "item/shield_blocking"
    } else {
        "item/shield"
    };
    let display = item_model_display_transform(model, "thirdperson", left)
        .unwrap_or(ItemDisplayTransform::IDENTITY);
    item_in_hand_transform(arm, hand)
        * display.matrix(left)
        * Matrix4::from_translation(cgmath::vec3(-0.5, -0.5, -0.5))
        * Matrix4::from_nonuniform_scale(1.0, -1.0, -1.0)
}

/// Modèle d'armure d'une pièce : modèle humanoïde gonflé, limité aux parties
/// couvertes par l'emplacement.
pub fn armor_model(slot: ArmorSlot) -> ModelPart {
    let source = humanoid::create_mesh(slot.deformation(), 0.0);
    let mut root = ModelPart::new([0.0, 0.0, 0.0]);
    for name in slot.part_names() {
        if let Some(part) = source.get(name) {
            root.children.push(((*name).to_string(), part.clone()));
        }
    }
    root
}

/// `ElytraLayer.render` : ailes d'élytre attachées au torse, texture
/// `textures/entity/elytra.png`, `T(0,0,0.125)` puis `ElytraModel.setupAnim`.
///
/// `delta_movement` est `LivingEntity.getDeltaMovement()` (`isFallFlying` pour
/// l'ouverture). L'appelant décide de l'émettre (torse `Items.ELYTRA`).
pub fn elytra_layer(
    data: &EntityRenderData,
    fall_flying: bool,
    delta_movement: [f32; 3],
    crouching: bool,
) -> EntityLayer {
    let world = model::world_transform(data)
        * Matrix4::from_translation(cgmath::vec3(0.0, 0.0, 0.125));
    let pose = super::models::elytra::setup_anim(fall_flying, delta_movement, crouching);
    let model = super::models::elytra::create_mesh();
    // Les rotations de base du builder sont remplacées par celles de
    // `setupAnim` (`render_posed_extended` fournit `base` en radians) et le
    // décalage `leftWing.y = f2` passe par `PartPose.offset`.
    let left = pose.left;
    let right = pose.right;
    // `ElytraModel` étend `AgeableListModel` avec le constructeur par défaut
    // `(false, 5, 2, 2, 2, 24)` : `bodyParts()` = ailes, donc pour un bébé
    // `scale(0.5)` puis `translate(0, 24/16, 0)` s'appliquent aux deux ailes
    // (`ElytraLayer` copie `young` via `copyPropertiesTo`).
    let baby = super::baby::is_baby(data.scale);
    let (wing_scale, wing_offset) = if baby {
        ([0.5; 3], [0.0, 24.0, 0.0])
    } else {
        ([1.0; 3], [0.0; 3])
    };
    let wing_pose = move |name: &str, _base: [f32; 3]| match name {
        "left_wing" => model::PartPose {
            rotation: left.rotation,
            offset: [0.0, left.offset_y, 0.0],
            scale: [1.0; 3],
            pre_scale: wing_scale,
            pre_offset: wing_offset,
            visible: true,
        },
        "right_wing" => model::PartPose {
            rotation: right.rotation,
            offset: [0.0, right.offset_y, 0.0],
            scale: [1.0; 3],
            pre_scale: wing_scale,
            pre_offset: wing_offset,
            visible: true,
        },
        _ => model::PartPose::IDENTITY,
    };
    let (vertices, indices) = model::model_vertices_ext(
        &model,
        super::models::elytra::ELYTRA_TEX_SIZE,
        world,
        &wing_pose,
    );
    EntityLayer {
        texture_path: super::models::elytra::ELYTRA_TEXTURE.to_string(),
        tint: [1.0; 4],
        vertices,
        indices,
        item_atlas: false,
        emissive: false,
        energy_swirl: false,
        explosion: false,
        decal: false,
    }
}

/// Chemin `assets/` du skin d'un crâne (`SkullBlockRenderer.SKIN_BY_TYPE`,
/// `textures/entity/...`), utilisé par `CustomHeadLayer`.
pub fn skull_texture_path(kind: SkullType) -> &'static str {
    match kind {
        SkullType::Skeleton => "minecraft/textures/entity/skeleton/skeleton.png",
        SkullType::WitherSkeleton => "minecraft/textures/entity/skeleton/wither_skeleton.png",
        SkullType::Zombie => "minecraft/textures/entity/zombie/zombie.png",
        SkullType::Creeper => "minecraft/textures/entity/creeper/creeper.png",
        SkullType::Dragon => "minecraft/textures/entity/enderdragon/dragon.png",
        SkullType::Piglin => "minecraft/textures/entity/piglin/piglin.png",
        // `DefaultPlayerSkin.getDefaultSkin` : repli documenté sur Steve.
        SkullType::Player => "minecraft/textures/entity/player/wide/steve.png",
    }
}

/// Taille UV du modèle de crâne (`SkullModel.createHeadModel` 64×32 ;
/// `createHumanoidHeadLayer` 64×64 pour la tête de joueur avec chapeau).
pub fn skull_tex_size(kind: SkullType) -> [u32; 2] {
    if kind == SkullType::Player {
        [64, 64]
    } else {
        [64, 32]
    }
}

/// `CustomHeadLayer.render` : crâne/tête porté sur la tête (état d'animation
/// par défaut, sans rotation de tête propre).
pub fn custom_head_layer(data: &EntityRenderData, kind: SkullType) -> Option<EntityLayer> {
    let head = part_world_transform(data, "head")?;
    Some(custom_head_transform_layer(head, kind))
}

/// Variante animée de [`custom_head_layer`] : utilise la pose réelle de la
/// tête (`layer_part_transform` + `EntityAnimationState`) et les règles bébé
/// de `CustomHeadLayer` (`isBaby() && !(entity instanceof Villager)` :
/// `translate(0, 0.03125, 0); scale(0.7); translate(0, 1, 0)`).
pub fn custom_head_layer_with_animation(
    data: &EntityRenderData,
    animation: &super::EntityAnimationState,
    kind: SkullType,
) -> Option<EntityLayer> {
    if !supports_head_layer(data.model) {
        return None;
    }
    let head = custom_head_pivot(data, animation)?;
    Some(custom_head_transform_layer_animated(
        head,
        kind,
        data.limb_swing,
        is_villager_head(data.model),
    ))
}

fn is_villager_head(model: ModelKind) -> bool {
    matches!(model, ModelKind::Villager | ModelKind::ZombieVillager)
}

/// Transformation monde du pivot `head` pour `CustomHeadLayer` (bébé
/// appliqué avant le pivot, comme Vanilla).
pub(crate) fn custom_head_pivot(
    data: &EntityRenderData,
    animation: &super::EntityAnimationState,
) -> Option<Mat4> {
    let mut base = layer_world_transform(data, animation, false);
    let baby = animation.is_baby || (data.scale - 0.5).abs() < 1e-6;
    if baby && data.model != ModelKind::Villager {
        base = base
            * Matrix4::from_translation(cgmath::vec3(0.0, 0.03125, 0.0))
            * Matrix4::from_scale(0.7)
            * Matrix4::from_translation(cgmath::vec3(0.0, 1.0, 0.0));
    }
    layer_part_transform(base, data, animation, "head")
}

/// [`custom_head_transform_layer`] avec animation de modèle (`walkAnimation`
/// pour la mâchoire du dragon / les oreilles du piglin) et décalage
/// villageois (`translate(0, 0.0625, 0)` avant `renderSkull`).
pub fn custom_head_transform_layer_animated(
    head: Mat4,
    kind: SkullType,
    limb_swing: f32,
    villager: bool,
) -> EntityLayer {
    // Chaîne Java exacte : `head.translateAndRotate` ·
    // `scale(1.1875, -1.1875, -1.1875)` · [villageois `T(0,0.0625,0)`] ·
    // `T(-0.5,0,-0.5)` · `renderSkull` (`T(0.5,0,0.5)` · `S(-1,-1,1)` ·
    // `setupAnim(animation=walkAnimation.position, yRot=180°, xRot=0)`).
    let mut transform = head
        * Matrix4::from_nonuniform_scale(1.1875, -1.1875, -1.1875);
    if villager {
        transform = transform * Matrix4::from_translation(cgmath::vec3(0.0, 0.0625, 0.0));
    }
    transform = transform * Matrix4::from_nonuniform_scale(-1.0, -1.0, 1.0);

    let (vertices, indices) = match kind {
        SkullType::Dragon => {
            // `DragonHeadModel.createHeadLayer` (256×256) : tête + mâchoire,
            // `renderToBuffer` : `T(0, -0.374375, 0) · S(0.75)`.
            let model = ModelPart::new([0.0, 0.0, 0.0]).child(
                "head",
                ModelPart::new([0.0, 0.0, 0.0])
                    .add_box([176, 44], [-6.0, -1.0, -24.0], [12.0, 5.0, 16.0])
                    .add_box([112, 30], [-8.0, -8.0, -10.0], [16.0, 16.0, 16.0])
                    .add_box_mirrored([0, 0], [-5.0, -12.0, -4.0], [2.0, 4.0, 6.0])
                    .add_box([112, 0], [-5.0, -3.0, -22.0], [2.0, 2.0, 4.0])
                    .add_box([0, 0], [3.0, -12.0, -4.0], [2.0, 4.0, 6.0])
                    .add_box([112, 0], [3.0, -3.0, -22.0], [2.0, 2.0, 4.0])
                    .child(
                        "jaw",
                        ModelPart::new([0.0, 4.0, -8.0]).add_box(
                            [176, 65],
                            [-6.0, 0.0, -16.0],
                            [12.0, 4.0, 16.0],
                        ),
                    ),
            );
            let m = transform
                * Matrix4::from_translation(cgmath::vec3(0.0, -0.374375, 0.0))
                * Matrix4::from_nonuniform_scale(0.75, 0.75, 0.75);
            let jaw_angle =
                crate::world::block_entity::skull::dragon_jaw_angle(limb_swing);
            let pose = |name: &str, _base: [f32; 3]| -> model::PartPose {
                let rotation = match name {
                    "head" => [0.0, std::f32::consts::PI, 0.0],
                    "jaw" => [jaw_angle, 0.0, 0.0],
                    _ => [0.0; 3],
                };
                model::PartPose {
                    rotation,
                    ..model::PartPose::IDENTITY
                }
            };
            model::model_vertices_ext(&model, [256, 256], m, &pose)
        }
        SkullType::Piglin => {
            // `PiglinHeadModel.createHeadModel` (64×64) : `PiglinModel.addHead`
            // + oreilles (`piglin_ear_rotations`).
            let (left_rot, right_rot) =
                crate::world::block_entity::skull::piglin_ear_rotations(limb_swing);
            let model = ModelPart::new([0.0, 0.0, 0.0]).child(
                "head",
                ModelPart::new([0.0, 0.0, 0.0])
                    .add_box([0, 0], [-5.0, -8.0, -4.0], [10.0, 8.0, 8.0])
                    .add_box([31, 1], [-2.0, -4.0, -5.0], [4.0, 4.0, 1.0])
                    .add_box([2, 4], [2.0, -2.0, -5.0], [1.0, 2.0, 1.0])
                    .add_box([2, 0], [-3.0, -2.0, -5.0], [1.0, 2.0, 1.0])
                    .child(
                        "left_ear",
                        ModelPart::new([4.5, -6.0, 0.0])
                            .add_box([51, 6], [0.0, 0.0, -2.0], [1.0, 5.0, 4.0]),
                    )
                    .child(
                        "right_ear",
                        ModelPart::new([-4.5, -6.0, 0.0])
                            .add_box([39, 6], [-1.0, 0.0, -2.0], [1.0, 5.0, 4.0]),
                    ),
            );
            let pose = |name: &str, _base: [f32; 3]| -> model::PartPose {
                let rotation = match name {
                    "head" => [0.0, std::f32::consts::PI, 0.0],
                    "left_ear" => [0.0, 0.0, left_rot],
                    "right_ear" => [0.0, 0.0, right_rot],
                    _ => [0.0; 3],
                };
                model::PartPose {
                    rotation,
                    ..model::PartPose::IDENTITY
                }
            };
            model::model_vertices_ext(&model, [64, 64], transform, &pose)
        }
        _ => {
            let mut model = ModelPart::new([0.0, 0.0, 0.0])
                .add_box([0, 0], [-4.0, -8.0, -4.0], [8.0, 8.0, 8.0]);
            if kind == SkullType::Player {
                // `createHumanoidHeadLayer` : chapeau gonflé de 0.25.
                model = model.add_box_inflated(
                    [32, 0],
                    [-4.0, -8.0, -4.0],
                    [8.0, 8.0, 8.0],
                    0.25,
                );
            }
            let pose = |_: &str, _base: [f32; 3]| -> model::PartPose {
                model::PartPose {
                    rotation: [0.0, std::f32::consts::PI, 0.0],
                    ..model::PartPose::IDENTITY
                }
            };
            model::model_vertices_ext(&model, skull_tex_size(kind), transform, &pose)
        }
    };
    EntityLayer {
        texture_path: skull_texture_path(kind).to_string(),
        tint: [1.0; 4],
        vertices,
        indices,
        item_atlas: false,
        emissive: false,
        energy_swirl: false,
        explosion: false,
        decal: false,
    }
}

/// Ancienne API (état neutre) : voir [`custom_head_transform_layer_animated`].
pub fn custom_head_transform_layer(head: Mat4, kind: SkullType) -> EntityLayer {
    custom_head_transform_layer_animated(head, kind, 0.0, false)
}

/// `ItemDisplayContext.HEAD` : `display.head` du modèle d'item, repli
/// `GENERATED_HEAD` (comme `item/generated`) si les assets manquent.
pub fn item_head_transform(item_id: u16) -> ItemDisplayTransform {
    crate::minecraft_data::item_name_by_id(item_id as u32)
        .and_then(|name| {
            item_model_display_transform(&format!("item/{name}"), "head", false)
        })
        .or_else(|| item_model_display_transform("item/generated", "head", false))
        .unwrap_or(ItemDisplayTransform::GENERATED_HEAD)
}

/// `CustomHeadLayer` : objet non-crâne/non-armure porté sur la tête
/// (`translateToHead` + `ItemInHandRenderer.renderItem(..., HEAD, ...)`).
///
/// Écart documenté : un bouclier posé sur la tête par `/item` est rendu par
/// l'icône `item/generated` (pas de `ShieldModel` en contexte `HEAD`, cas
/// hors survie Vanilla).
pub fn head_item_layers_from_pivot(
    head: Mat4,
    villager: bool,
    item: HeldItem,
) -> Vec<EntityLayer> {
    if item.is_empty() {
        return Vec::new();
    }
    let mut transform = head
        * Matrix4::from_translation(cgmath::vec3(0.0, -0.25, 0.0))
        * Matrix4::from_angle_y(cgmath::Rad(std::f32::consts::PI))
        * Matrix4::from_nonuniform_scale(0.625, -0.625, -0.625);
    if villager {
        transform = transform * Matrix4::from_translation(cgmath::vec3(0.0, 0.1875, 0.0));
    }
    transform = transform * item_head_transform(item.item_id).matrix(false);
    if let Some(block_id) = crate::minecraft_data::item_block_item_of(item.item_id) {
        if let Some(layers) = block_item_layers(block_id, transform, [0.0, 15.0]) {
            return layers;
        }
    }
    let Some((key, tint)) = item.icon() else {
        return Vec::new();
    };
    vec![generated_item_layer(transform, key, tint)]
}

/// Couche `CustomHeadLayer` d'un objet porté sur la tête d'une entité.
pub fn head_item_layer_with_animation(
    data: &EntityRenderData,
    animation: &super::EntityAnimationState,
    item: HeldItem,
) -> Vec<EntityLayer> {
    if !supports_head_layer(data.model) {
        return Vec::new();
    }
    let Some(head) = custom_head_pivot(data, animation) else {
        return Vec::new();
    };
    head_item_layers_from_pivot(head, is_villager_head(data.model), item)
}

/// Couches d'armure rendues (une par pièce), sommets monde.
pub fn armor_layers(data: &EntityRenderData, equipment: &EntityEquipment) -> Vec<EntityLayer> {
    if !supports_armor(data.model) {
        return Vec::new();
    }
    let world = model::world_transform(data);
    // `LivingEntityRenderer` copie `young` sur le modèle d'armure : les
    // proportions bébé du `HumanoidModel` s'appliquent aussi aux pièces.
    let state = super::EntityAnimationState::default();
    let pose = super::animation::pose_ext(data, &state);
    equipment
        .armor_layers()
        .into_iter()
        .filter_map(|layer| {
            let model = armor_model(layer.slot);
            if model.children.is_empty() {
                return None;
            }
            let (vertices, indices) =
                model::model_vertices_ext(&model, [64, 32], world, &pose);
            let base = EntityLayer {
                texture_path: layer.texture_path.to_string(),
                tint: layer.tint,
                vertices,
                indices,
                item_atlas: false,
                emissive: false,
                energy_swirl: false,
                explosion: false,
                decal: false,
            };
            let mut out = Vec::with_capacity(2);
            if let Some(trim_path) = layer.trim_texture_path() {
                out.push(EntityLayer {
                    texture_path: trim_path,
                    tint: [1.0; 4],
                    vertices: base.vertices.clone(),
                    indices: base.indices.clone(),
                    item_atlas: false,
                    emissive: false,
                    energy_swirl: false,
                    explosion: false,
                    decal: false,
                });
            }
            out.insert(0, base);
            Some(out)
        })
        .flatten()
        .collect()
}

/// Géométrie de reflet des pièces d'armure enchantées
/// (`HumanoidArmorLayer.renderGlint` → `RenderType.armorEntityGlint`).
///
/// Réutilise exactement les sommets monde de [`armor_layers`] pour les pièces
/// `foil`, avec leur UV de texture modèle et l'échelle 0.16 ; `layer` est la
/// couche d'atlas de `misc/enchanted_glint_entity.png`.
pub fn armor_glint_mesh(
    data: &EntityRenderData,
    equipment: &EntityEquipment,
    layer: u32,
) -> crate::render::entity::glint::GlintMesh {
    let mut mesh = crate::render::entity::glint::GlintMesh::default();
    if !supports_armor(data.model) {
        return mesh;
    }
    let world = model::world_transform(data);
    let state = super::EntityAnimationState::default();
    let pose = super::animation::pose_ext(data, &state);
    for piece in equipment.armor_layers() {
        if !piece.foil {
            continue;
        }
        let model = armor_model(piece.slot);
        if model.children.is_empty() {
            continue;
        }
        let (vertices, indices) =
            model::model_vertices_ext(&model, [64, 32], world, &pose);
        mesh.append(&crate::render::entity::glint::mesh_from_entity_vertices(
            &vertices,
            &indices,
            layer,
            crate::render::entity::glint::GLINT_SCALE_ENTITY,
        ));
    }
    mesh
}

/// Pile de pose de base d'une couche (`RenderLayer`) Java :
/// `LivingEntityRenderer.render` applique `scale(-1,-1,1) ·
/// XxxRenderer.scale · translate(0, -1.501, 0)`, **sans** les transformations
/// de groupe bébé des `AgeableListModel.renderToBuffer` (celles-ci sont
/// appliquées par le modèle de base seulement). `world_transform` calcule
/// désormais exactement cette échelle globale (0.5 uniquement pour
/// `VillagerRenderer`/`StriderRenderer` bébé via `baby::renderer_baby_scale`),
/// donc aucune normalisation par `0.5` n'est nécessaire ici.
///
/// Les paramètres `_animation` et `_include_baby_scale` sont conservés pour
/// compatibilité des appelants : l'âge est déjà porté par `data.scale` et le
/// renderer par `data.model`.
pub fn layer_world_transform(
    data: &EntityRenderData,
    _animation: &super::EntityAnimationState,
    _include_baby_scale: bool,
) -> Mat4 {
    model::world_transform(data)
}

/// Transformation d'une partie de modèle dans le repère d'une **couche**
/// (`RenderLayer`) : pivot + rotation animés uniquement (`ModelPart.
/// translateAndRotate`), sans l'échelle/décalage de groupe bébé
/// (`AgeableListModel.renderToBuffer`) qui n'est pas porté par `PoseStack` au
/// moment où Vanilla appelle les `RenderLayer`.
pub fn layer_part_transform(
    base: Mat4,
    data: &EntityRenderData,
    animation: &super::EntityAnimationState,
    part_name: &str,
) -> Option<Mat4> {
    let template = super::models::template(data.model);
    let pose = super::animation::pose_ext(data, animation);
    find_part_layer_transform(template, base, &pose, part_name, "")
}

fn find_part_layer_transform(
    part: &ModelPart,
    parent: Mat4,
    pose: &dyn Fn(&str, [f32; 3]) -> super::model::PartPose,
    target: &str,
    name: &str,
) -> Option<Mat4> {
    let base = part.rotation.map(f32::to_radians);
    let p = pose(name, base);
    let local = Matrix4::from_translation(cgmath::vec3(
        (part.origin[0] + p.offset[0]) / UNITS_PER_BLOCK,
        (part.origin[1] + p.offset[1]) / UNITS_PER_BLOCK,
        (part.origin[2] + p.offset[2]) / UNITS_PER_BLOCK,
    )) * Matrix4::from_angle_z(cgmath::Rad(p.rotation[2]))
        * Matrix4::from_angle_y(cgmath::Rad(p.rotation[1]))
        * Matrix4::from_angle_x(cgmath::Rad(p.rotation[0]));
    let transform = parent * local;
    if name == target {
        return Some(transform);
    }
    for (child_name, child) in &part.children {
        if let Some(found) =
            find_part_layer_transform(child, transform, pose, target, child_name)
        {
            return Some(found);
        }
    }
    None
}

/// Pivot d'une partie en unités modèle, sans rotation (`head.x/y/z` de
/// `FoxHeldItemLayer`) : somme des pivots le long du chemin racine → partie.
pub fn layer_part_pivot_units(
    data: &EntityRenderData,
    animation: &super::EntityAnimationState,
    part_name: &str,
) -> Option<[f32; 3]> {
    let template = super::models::template(data.model);
    let pose = super::animation::pose_ext(data, animation);
    fn walk(
        part: &ModelPart,
        pose: &dyn Fn(&str, [f32; 3]) -> super::model::PartPose,
        target: &str,
        name: &str,
    ) -> Option<[f32; 3]> {
        let base = part.rotation.map(f32::to_radians);
        let p = pose(name, base);
        let origin = [
            part.origin[0] + p.offset[0],
            part.origin[1] + p.offset[1],
            part.origin[2] + p.offset[2],
        ];
        if name == target {
            return Some(origin);
        }
        for (child_name, child) in &part.children {
            if let Some(found) = walk(child, pose, target, child_name) {
                return Some([
                    origin[0] + found[0],
                    origin[1] + found[1],
                    origin[2] + found[2],
                ]);
            }
        }
        None
    }
    walk(&template, &pose, part_name, "")
}

/// Modèle `item/generated` 3D centré (`-0.5..0.5`, épaisseur 1/16) dans le
/// repère de la main, texture d'atlas GUI (`item_atlas`). Même géométrie que
/// `render/models.rs::generated_item_layer` (le joueur) : deux faces opposées
/// pour rester visible des deux côtés.
pub(crate) fn generated_item_layer(
    transform: Mat4,
    key: String,
    tint: [f32; 4],
) -> EntityLayer {
    use cgmath::Transform;
    let thickness = 1.0 / 32.0;
    let corners = [
        [-0.5_f32, -0.5],
        [0.5, -0.5],
        [0.5, 0.5],
        [-0.5, 0.5],
    ];
    let uvs = [[0.0_f32, 1.0], [1.0, 1.0], [1.0, 0.0], [0.0, 0.0]];
    let mut vertices = Vec::with_capacity(16);
    let mut indices = Vec::with_capacity(24);
    for z in [-thickness, thickness] {
        let start = vertices.len() as u32;
        for (corner, uv) in corners.iter().zip(uvs) {
            let p = transform.transform_point(Point3::new(corner[0], corner[1], z));
            vertices.push(EntityVertex {
                position: [p.x, p.y, p.z],
                uv,
                tint,
                light: [0.0, 15.0],
            });
        }
        indices.extend_from_slice(&[start, start + 1, start + 2, start, start + 2, start + 3]);
        indices.extend_from_slice(&[start, start + 2, start + 1, start, start + 3, start + 2]);
    }
    EntityLayer {
        texture_path: key,
        tint,
        vertices,
        indices,
        item_atlas: true,
        emissive: false,
        energy_swirl: false,
        explosion: false,
        decal: false,
    }
}

/// Couches 3D du modèle d'item d'un **bloc** tenu en main (`BlockItem` :
/// `ItemRenderer.getModel` → `item/<nom>` + `block/<nom>`), une couche par
/// texture (cube de pierre : une ; herbe/bois : plusieurs). `transform` est la
/// matrice de main déjà multipliée par le `display` JSON (`thirdperson_*` /
/// `ground`) ; les coins modèle `0..1` reçoivent le `translate(-0.5)` de
/// `ItemRenderer.render` avant transformation.
///
/// `light` = `[block_light, sky_light]` 0..15 (comme `EntityVertex`).
pub(crate) fn block_item_layers(
    block_id: u16,
    transform: Mat4,
    light: [f32; 2],
) -> Option<Vec<EntityLayer>> {
    let faces = crate::render::item_atlas::block_item_faces(block_id)?;
    faces_to_layers(faces, transform, light)
}

/// Transforme des faces de modèle de bloc (`0..1`, centrées par
/// `translate(-0.5)`) en couches `item_atlas` groupées par texture.
pub(crate) fn faces_to_layers(
    faces: Vec<crate::render::item_atlas::BlockItemFace>,
    transform: Mat4,
    light: [f32; 2],
) -> Option<Vec<EntityLayer>> {
    let mut layers: Vec<EntityLayer> = Vec::new();
    for face in faces {
        let mut corners = [[0.0f32; 3]; 4];
        for (k, corner) in face.corners.iter().enumerate() {
            let p = transform.transform_point(Point3::new(
                corner[0] - 0.5,
                corner[1] - 0.5,
                corner[2] - 0.5,
            ));
            corners[k] = [p.x, p.y, p.z];
        }
        let index = match layers.iter().position(|l| l.texture_path == face.texture) {
            Some(index) => index,
            None => {
                layers.push(EntityLayer {
                    texture_path: face.texture.clone(),
                    tint: [1.0, 1.0, 1.0, 1.0],
                    vertices: Vec::new(),
                    indices: Vec::new(),
                    item_atlas: true,
                    emissive: false,
                    energy_swirl: false,
                    explosion: false,
                    decal: false,
                });
                layers.len() - 1
            }
        };
        let layer = &mut layers[index];
        let base = layer.vertices.len() as u32;
        let tint = [face.tint[0], face.tint[1], face.tint[2], 1.0];
        for k in 0..4 {
            layer.vertices.push(EntityVertex {
                position: corners[k],
                uv: face.uv[k],
                tint,
                light,
            });
        }
        layer
            .indices
            .extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
    }
    if layers.is_empty() {
        None
    } else {
        Some(layers)
    }
}

/// Couches 3D du **modèle de blockstate** d'un état (`BlockRenderDispatcher.
/// renderSingleBlock` : `SnowGolemHeadLayer`, `IronGolemFlowerLayer`), une
/// couche par texture (`item_atlas`), avec `translate(-0.5)` comme
/// `block_item_layers`.
///
/// Les faces proviennent du modèle résolu par `world::mesher::state_variant`
/// (rotation d'élément `ModelRotation` et rotation UV `BlockFaceUV`
/// comprises). `None` si l'état/modèle est absent ou tourné par la variante
/// (rotation `x`/`y` non nulle, non utilisée par les couches appelantes).
pub(crate) fn block_state_layers(
    block_id: u16,
    state: u16,
    transform: Mat4,
    light: [f32; 2],
) -> Option<Vec<EntityLayer>> {
    let variant = crate::world::mesher::state_variant(block_id, state)?;
    if variant.rot_x != 0.0 || variant.rot_y != 0.0 {
        return None;
    }
    let mut faces = Vec::new();
    for b in &variant.model.boxes {
        for face in &b.faces {
            use crate::world::chunk::Face;
            let dir = match face.dir {
                0 => Face::North,
                1 => Face::South,
                2 => Face::West,
                3 => Face::East,
                4 => Face::Down,
                _ => Face::Up,
            };
            let mut corners = block_box_face_corners(b.from, b.to, dir);
            if let Some(rot) = &b.rotation {
                for c in corners.iter_mut() {
                    *c = crate::render::item_atlas::apply_model_rotation(*c, rot);
                }
            }
            let corners = corners.map(|c| {
                [c[0] / 16.0, c[1] / 16.0, c[2] / 16.0]
            });
            let [u1, v1, u2, v2] = face.uv;
            let base_uv = [
                [u1 / 16.0, v2 / 16.0],
                [u2 / 16.0, v2 / 16.0],
                [u2 / 16.0, v1 / 16.0],
                [u1 / 16.0, v1 / 16.0],
            ];
            let r = (face.rotation & 3) as usize;
            let uv = [
                base_uv[r % 4],
                base_uv[(1 + r) % 4],
                base_uv[(2 + r) % 4],
                base_uv[(3 + r) % 4],
            ];
            let tint_idx = match dir {
                Face::Up => 0,
                Face::Down => 2,
                _ => 1,
            };
            let tint = crate::registry::tint(block_id, tint_idx);
            faces.push(crate::render::item_atlas::BlockItemFace {
                texture: face.texture.clone(),
                corners,
                uv,
                tint,
            });
        }
    }
    faces_to_layers(faces, transform, light)
}

/// Coins CCW d'une face de boîte `from`/`to` (unités 0..16), même ordre que le
/// mesher de blocs.
fn block_box_face_corners(from: [f32; 3], to: [f32; 3], face: crate::world::chunk::Face) -> [[f32; 3]; 4] {
    use crate::world::chunk::Face;
    let (fx, fy, fz) = (from[0], from[1], from[2]);
    let (tx, ty, tz) = (to[0], to[1], to[2]);
    match face {
        Face::Up => [[fx, ty, tz], [tx, ty, tz], [tx, ty, fz], [fx, ty, fz]],
        Face::Down => [[fx, fy, fz], [tx, fy, fz], [tx, fy, tz], [fx, fy, tz]],
        Face::North => [[tx, fy, fz], [fx, fy, fz], [fx, ty, fz], [tx, ty, fz]],
        Face::South => [[fx, fy, tz], [tx, fy, tz], [tx, ty, tz], [fx, ty, tz]],
        Face::West => [[fx, fy, fz], [fx, fy, tz], [fx, ty, tz], [fx, ty, fz]],
        Face::East => [[tx, fy, tz], [tx, fy, fz], [tx, ty, fz], [tx, ty, tz]],
    }
}

/// `display.ground` d'un modèle d'item (`ItemDisplayContext.GROUND`,
/// utilisé par les couches d'objets portés hors main : renard, panda,
/// sorcière, villageois, dauphin). Repli `item/generated` puis constante
/// `GENERATED_GROUND` si les assets ne sont pas disponibles.
pub fn item_ground_transform(item_id: u16) -> ItemDisplayTransform {
    crate::minecraft_data::item_name_by_id(item_id as u32)
        .and_then(|name| {
            item_model_display_transform(&format!("item/{name}"), "ground", false)
        })
        .or_else(|| item_model_display_transform("item/generated", "ground", false))
        .unwrap_or(ItemDisplayTransform::GENERATED_GROUND)
}

/// Couches d'un objet tenu dans une main d'entité (`ItemInHandLayer`),
/// transformées par la pose **étendue** du bras (`setupAnim`) et le display
/// `thirdperson_*` du modèle d'item, exactement comme le joueur.
///
/// Un `BlockItem` rend son modèle de bloc 3D (une couche par texture) ; un
/// autre objet garde la géométrie `item/generated` à deux faces.
pub fn held_item_layers_with_animation(
    data: &EntityRenderData,
    animation: &super::EntityAnimationState,
    hand: EquipmentHand,
    item: HeldItem,
) -> Vec<EntityLayer> {
    if crate::minecraft_data::item_name_by_id(item.item_id as u32) == Some("shield") {
        return Vec::new();
    }
    let mut base = layer_world_transform(data, animation, false);
    let baby = animation.is_baby || (data.scale - 0.5).abs() < 1e-6;
    if baby {
        // `ItemInHandLayer.render` : `if (model.young) { translate(0, 0.75, 0);
        // scale(0.5) }` avant `translateToHand` (= `S(0.5)·T(0, 1.5)` du groupe
        // corps `AgeableListModel`).
        base = base
            * Matrix4::from_translation(cgmath::vec3(0.0, 0.75, 0.0))
            * Matrix4::from_scale(0.5);
    }
    let Some(arm) = layer_part_transform(base, data, animation, hand.part_name()) else {
        return Vec::new();
    };
    let left = hand == EquipmentHand::Off;
    let transforms = item_hand_transforms(item.item_id);
    let display = if left { transforms.left } else { transforms.right };
    let transform = item_in_hand_transform(arm, hand) * display.matrix(left);
    if let Some(block_id) = crate::minecraft_data::item_block_item_of(item.item_id) {
        if let Some(layers) = block_item_layers(block_id, transform, [0.0, 15.0]) {
            return layers;
        }
    }
    let Some((key, tint)) = item.icon() else {
        return Vec::new();
    };
    vec![generated_item_layer(transform, key, tint)]
}

/// Première couche d'un objet tenu (`held_item_layers_with_animation`), pour
/// les appelants historiques qui ne rendent qu'une couche.
pub fn held_item_layer_with_animation(
    data: &EntityRenderData,
    animation: &super::EntityAnimationState,
    hand: EquipmentHand,
    item: HeldItem,
) -> Option<EntityLayer> {
    held_item_layers_with_animation(data, animation, hand, item)
        .into_iter()
        .next()
}

/// Reflet des objets tenus en 3ᵉ personne (`ItemInHandLayer` :
/// `ItemRenderer.getFoilBufferDirect` → `RenderType.glintDirect`, texture
/// `enchanted_glint_item.png`, échelle 8.0), pour chaque main `foil`.
pub fn held_items_glint_mesh(
    data: &EntityRenderData,
    equipment: &EntityEquipment,
    layer: u32,
) -> crate::render::entity::glint::GlintMesh {
    let animation = super::EntityAnimationState::default();
    let mut mesh = crate::render::entity::glint::GlintMesh::default();
    for (hand, item) in equipment.held_items() {
        if !item.foil {
            continue;
        }
        if crate::minecraft_data::item_name_by_id(item.item_id as u32) == Some("shield") {
            for layer_item in held_shield_layers_animated(data, &animation, hand, item) {
                mesh.append(&crate::render::entity::glint::mesh_from_entity_vertices(
                    &layer_item.vertices,
                    &layer_item.indices,
                    layer,
                    crate::render::entity::glint::GLINT_SCALE_ITEM,
                ));
            }
            continue;
        }
        for layer_item in held_item_layers_with_animation(data, &animation, hand, item) {
            mesh.append(&crate::render::entity::glint::mesh_from_entity_vertices(
                &layer_item.vertices,
                &layer_item.indices,
                layer,
                crate::render::entity::glint::GLINT_SCALE_ITEM,
            ));
        }
    }
    mesh
}

/// Objet tenu par un bras (`ItemInHandLayer`), état d'animation par défaut.
/// `None` si la main est vide, sans icône ou si le modèle n'a pas de bras.
pub fn held_item_layer(
    data: &EntityRenderData,
    hand: EquipmentHand,
    item: HeldItem,
) -> Option<EntityLayer> {
    held_item_layer_with_animation(data, &super::EntityAnimationState::default(), hand, item)
}

/// Couches 3D d'un bouclier tenu en 3ᵉ personne (`ItemInHandLayer` +
/// `ShieldModel`). `ArmPose.BLOCK` n'existe pas dans l'état d'équipement des
/// mobs : le display non bloquant est utilisé.
fn held_shield_layers_animated(
    data: &EntityRenderData,
    animation: &super::EntityAnimationState,
    hand: EquipmentHand,
    item: HeldItem,
) -> Vec<EntityLayer> {
    if crate::minecraft_data::item_name_by_id(item.item_id as u32) != Some("shield") {
        return Vec::new();
    }
    let mut base = layer_world_transform(data, animation, false);
    let baby = animation.is_baby || (data.scale - 0.5).abs() < 1e-6;
    if baby {
        base = base
            * Matrix4::from_translation(cgmath::vec3(0.0, 0.75, 0.0))
            * Matrix4::from_scale(0.5);
    }
    let Some(arm) = layer_part_transform(base, data, animation, hand.part_name()) else {
        return Vec::new();
    };
    let transform = shield_item_transform(arm, hand, false);
    super::models::shield::layers(transform, item.shield.as_ref())
}

/// Toutes les couches de l'équipement (armures, élytre, tête, objets tenus).
///
/// Ordre par couche Vanilla (les géométries ne se recouvrent pas sauf tête) :
/// `HumanoidArmorLayer` (torse → jambes → pieds → tête), `ElytraLayer`,
/// `CustomHeadLayer`, puis `ItemInHandLayer`.
pub fn equipment_layers(data: &EntityRenderData, equipment: &EntityEquipment) -> Vec<EntityLayer> {
    equipment_layers_with_animation(data, equipment, &super::EntityAnimationState::default())
}

/// Variante de [`equipment_layers`] qui anime l'élytre (`isFallFlying`,
/// `getDeltaMovement`) et les bras (`ItemInHandLayer` : poses `setupAnim`)
/// via l'état d'animation de l'entité.
pub fn equipment_layers_with_animation(
    data: &EntityRenderData,
    equipment: &EntityEquipment,
    animation: &super::EntityAnimationState,
) -> Vec<EntityLayer> {
    let mut layers = armor_layers(data, equipment);
    if equipment.elytra {
        layers.push(elytra_layer(
            data,
            animation.elytra_flying,
            animation.delta_movement,
            false,
        ));
    }
    if supports_head_layer(data.model) {
        if let Some(kind) = equipment.head_skull {
            if let Some(layer) = custom_head_layer_with_animation(data, animation, kind) {
                layers.push(layer);
            }
        } else if let Some(item) = equipment.head_item {
            layers.extend(head_item_layer_with_animation(data, animation, item));
        }
    }
    for (hand, item) in equipment.held_items() {
        layers.extend(held_item_layers_with_animation(data, animation, hand, item));
        layers.extend(held_shield_layers_animated(data, animation, hand, item));
    }
    layers
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::entity::ModelKind;

    fn data(kind: ModelKind) -> EntityRenderData {
        EntityRenderData {
            renderer_scale: [1.0; 3],
            model: kind,
            position: [0.0; 3],
            yaw: 0.0,
            head_yaw: 0.0,
            head_pitch: 0.0,
            limb_swing: 0.0,
            limb_swing_amount: 0.0,
            scale: 1.0,
        }
    }

    /// Les 4 emplacements, 7 matériaux et leurs textures/overlays existent.
    #[test]
    fn chemins_armures_vanilla() {
        assert_eq!(ArmorSlot::ALL.len(), 4);
        assert_eq!(ArmorMaterial::ALL.len(), 7);
        for material in ArmorMaterial::ALL {
            for layer in [1, 2] {
                let path = std::path::Path::new("./assets").join(material.texture_path(layer));
                assert!(path.is_file(), "armure manquante : {}", path.display());
            }
            if let Some(overlay) = material.overlay_path(1) {
                let path = std::path::Path::new("./assets").join(overlay);
                assert!(path.is_file(), "overlay manquant : {}", path.display());
            }
        }
        // Les jambières utilisent la couche 2, les autres la couche 1.
        assert_eq!(ArmorSlot::Leggings.texture_layer(), 2);
        assert_eq!(ArmorSlot::Helmet.texture_layer(), 1);
        assert_eq!(ArmorSlot::Leggings.deformation(), 0.5);
    }

    /// L'équipement par défaut est vide ; les pièces sont résolues par slot.
    #[test]
    fn equipement_par_defaut_vide() {
        let eq = EntityEquipment::default();
        assert!(!eq.has_armor());
        assert!(!eq.has_items());
        assert!(eq.armor_layers().is_empty());
        assert!(eq.held_items()[0].1.is_empty());

        let eq = EntityEquipment {
            helmet: Some(ArmorPiece::new(ArmorMaterial::Diamond, ArmorSlot::Helmet)),
            leggings: Some(ArmorPiece::new(ArmorMaterial::Iron, ArmorSlot::Leggings)),
            main_hand: HeldItem { item_id: 42, foil: false, ..HeldItem::default() },
            ..EntityEquipment::default()
        };
        assert!(eq.has_armor());
        assert!(eq.has_items());
        let layers = eq.armor_layers();
        assert_eq!(layers.len(), 2);
        // `HumanoidArmorLayer` : CHEST, LEGS, FEET, HEAD.
        assert_eq!(
            layers[0].texture_path,
            "minecraft/textures/models/armor/iron_layer_2.png"
        );
        assert_eq!(
            layers[1].texture_path,
            "minecraft/textures/models/armor/diamond_layer_1.png"
        );
        assert_eq!(
            eq.piece(ArmorSlot::Helmet).unwrap().texture_path(),
            "minecraft/textures/models/armor/diamond_layer_1.png"
        );
    }

    /// `ItemInHandLayer` : objet tenu 3D (deux faces, 8 sommets) attaché au
    /// bras posé ; un bébé reçoit `translate(0, 0.75, 0); scale(0.5)`.
    #[test]
    fn objet_tenu_modele_3d_et_bebe() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let sword = crate::minecraft_data::item_id_by_name("diamond_sword").unwrap() as u16;
        let eq = EntityEquipment {
            main_hand: HeldItem { item_id: sword, foil: false, ..HeldItem::default() },
            ..EntityEquipment::default()
        };
        let adult = equipment_layers(&data(ModelKind::Zombie), &eq);
        assert_eq!(adult.len(), 1);
        assert_eq!(adult[0].vertices.len(), 8);
        assert_eq!(adult[0].indices.len(), 24);
        assert!(adult[0].item_atlas);

        let mut baby = data(ModelKind::Zombie);
        baby.scale = 0.5;
        let state = crate::render::entity::animation::EntityAnimationState {
            is_baby: true,
            ..Default::default()
        };
        let rendered = equipment_layers_with_animation(&baby, &eq, &state);
        assert_eq!(rendered.len(), 1);
        // La main bébé est plus basse et plus proche du corps (échelle 0.5 +
        // décalage `T(0, 0.75)`).
        let avg_y = |layer: &EntityLayer| {
            layer
                .vertices
                .iter()
                .map(|v| v.position[1])
                .sum::<f32>()
                / layer.vertices.len() as f32
        };
        assert!(avg_y(&rendered[0]) < avg_y(&adult[0]));

        // Une pose de bras (`setupAnim`) déplace l'objet tenu : un squelette
        // qui vise (bras levés) n'a pas le même centre que bras baissés.
        let bow = crate::minecraft_data::item_id_by_name("bow").unwrap() as u16;
        let eq_bow = EntityEquipment {
            main_hand: HeldItem { item_id: bow, foil: false, ..HeldItem::default() },
            ..EntityEquipment::default()
        };
        let rest = equipment_layers(&data(ModelKind::Skeleton), &eq_bow);
        let charging = crate::render::entity::animation::EntityAnimationState {
            aggressive: true,
            using_item: true,
            main_hand_bow: true,
            use_item_ticks: 10.0,
            use_item_duration: 20.0,
            ..Default::default()
        };
        let drawn = equipment_layers_with_animation(
            &data(ModelKind::Skeleton),
            &eq_bow,
            &charging,
        );
        assert_eq!(rest.len(), 1);
        assert_eq!(drawn.len(), 1);
        let c = |layer: &EntityLayer| {
            let mut s = cgmath::Vector3::new(0.0, 0.0, 0.0);
            for v in &layer.vertices {
                s += cgmath::vec3(v.position[0], v.position[1], v.position[2]);
            }
            s / layer.vertices.len() as f32
        };
        let delta = c(&rest[0]) - c(&drawn[0]);
        assert!(delta.x * delta.x + delta.y * delta.y + delta.z * delta.z > 0.0025);
    }

    /// `ItemInHandLayer` + `ItemRenderer` : l'attachement main droite applique
    /// `Rx(−90°) · Ry(180°) · T(1/16, 0.125, −0.625)` (l.44-48), puis le
    /// display `thirdperson_righthand` du modèle JSON. Pour `wooden_sword`
    /// (`item/handheld`) : rotation (0,−90,55), translation (0,4,0.5)/16,
    /// échelle 0.85 — valeurs du JSON, pas d'approximation.
    #[test]
    fn transformation_objet_tenu_vanilla() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        use cgmath::Transform;
        let arm = item_in_hand_transform(Matrix4::from_scale(1.0), EquipmentHand::Main);
        let p = arm.transform_point(Point3::new(0.0, 0.0, 0.0));
        // Le repère de la main est décalé de (1/16, 0.125, −0.625) puis tourné.
        let expected = Matrix4::from_angle_x(cgmath::Rad(-std::f32::consts::FRAC_PI_2))
            * Matrix4::from_angle_y(cgmath::Rad(std::f32::consts::PI))
            * Matrix4::from_translation(cgmath::vec3(1.0 / 16.0, 0.125, -0.625));
        let e = expected.transform_point(Point3::new(0.0, 0.0, 0.0));
        assert!((p.x - e.x).abs() < 1e-6 && (p.y - e.y).abs() < 1e-6);
        assert!((p.z - e.z).abs() < 1e-6);

        let sword = crate::minecraft_data::item_id_by_name("wooden_sword").unwrap() as u16;
        let t = item_hand_transforms(sword);
        assert_eq!(t.right.rotation, [0.0, -90.0, 55.0]);
        assert_eq!(t.right.translation, [0.0, 4.0 / 16.0, 0.5 / 16.0]);
        assert_eq!(t.right.scale, [0.85; 3]);
        // `item/handheld` définit explicitement la main gauche (miroir).
        assert_eq!(t.left.rotation, [0.0, 90.0, -55.0]);

        let apple = crate::minecraft_data::item_id_by_name("apple").unwrap() as u16;
        let g = item_hand_transforms(apple);
        assert_eq!(g.right.rotation, [0.0, 0.0, 0.0]);
        assert_eq!(g.right.translation, [0.0, 3.0 / 16.0, 1.0 / 16.0]);
        assert_eq!(g.right.scale, [0.55; 3]);
        // `item/generated` n'a pas de `thirdperson_lefthand` : la gauche
        // retombe sur la droite (`ItemTransforms.Deserializer`).
        assert_eq!(g.left, g.right);

        // La main gauche miroir : rotation y/z et translation x niées.
        let m = t.right.matrix(true);
        let mr = t.right.matrix(false);
        assert_ne!(m, mr);
    }

    /// Displays `shield.json` / `shield_blocking.json` lus depuis les assets :
    /// 1ʳᵉ et 3ᵉ personne, avec les valeurs exactes des JSON.
    #[test]
    fn display_bouclier_vanilla() {
        let first = item_model_display_transform("item/shield", "firstperson", false)
            .expect("firstperson_righthand de shield");
        assert_eq!(first.rotation, [0.0, 180.0, 5.0]);
        assert_eq!(
            first.translation,
            [-10.0 / 16.0, 2.0 / 16.0, -10.0 / 16.0]
        );
        assert_eq!(first.scale, [1.25; 3]);

        let blocking =
            item_model_display_transform("item/shield_blocking", "firstperson", false)
                .expect("firstperson_righthand de shield_blocking");
        assert_eq!(blocking.rotation, [0.0, 180.0, -5.0]);
        assert_eq!(
            blocking.translation,
            [-15.0 / 16.0, 5.0 / 16.0, -11.0 / 16.0]
        );
        assert_eq!(blocking.scale, [1.25; 3]);

        let third = item_model_display_transform("item/shield", "thirdperson", false)
            .expect("thirdperson_righthand de shield");
        assert_eq!(third.rotation, [0.0, 90.0, 0.0]);
        assert_eq!(
            third.translation,
            [10.0 / 16.0, 6.0 / 16.0, -4.0 / 16.0]
        );
        assert_eq!(third.scale, [1.0; 3]);

        // Main gauche : `shield_blocking` définit explicitement
        // `firstperson_lefthand` (translation x opposée).
        let left = item_model_display_transform("item/shield_blocking", "firstperson", true)
            .expect("firstperson_lefthand de shield_blocking");
        assert_eq!(left.rotation, [0.0, 180.0, -5.0]);
        assert_eq!(
            left.translation,
            [5.0 / 16.0, 5.0 / 16.0, -11.0 / 16.0]
        );
    }

    #[test]
    fn transformation_attachement_main() {
        let base = data(ModelKind::Zombie);
        let right = hand_world_transform(&base, EquipmentHand::Main).unwrap();
        let left = hand_world_transform(&base, EquipmentHand::Off).unwrap();
        let pr = right.transform_point(Point3::new(0.0, 0.0, 0.0));
        let pl = left.transform_point(Point3::new(0.0, 0.0, 0.0));
        assert!(pr.x < pl.x, "main droite {} < main gauche {}", pr.x, pl.x);
        assert!((pr.y - pl.y).abs() < 1e-6);
        assert!(pr.y > 0.0 && pr.y < 2.0, "y main = {}", pr.y);
        // Lacet 90° : la main droite suit la rotation du modèle.
        let turned = EntityRenderData { yaw: 90.0, ..base };
        let turned_p = hand_world_transform(&turned, EquipmentHand::Main)
            .unwrap()
            .transform_point(Point3::new(0.0, 0.0, 0.0));
        assert!((turned_p.x - pr.x).abs() > 1e-3);
        assert!((turned_p.z - pr.z).abs() > 1e-3);
        // Une famille sans bras n'a pas d'attachement.
        assert!(hand_world_transform(&data(ModelKind::Cow), EquipmentHand::Main).is_none());
    }

    /// `EntityEquipment::from_stacks` résout armures et objets tenus depuis
    /// des piles moteur (ordre `ArmorItems`, `HandItems`).
    #[test]
    fn equipement_depuis_piles_moteur() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let item = |name: &str| {
            ItemStack::new_item(
                crate::minecraft_data::item_id_by_name(name).unwrap() as u16,
                1,
            )
        };
        let eq = EntityEquipment::from_stacks(
            [
                Some(item("iron_boots")),
                None,
                Some(item("diamond_chestplate")),
                Some(item("turtle_helmet")),
            ],
            [Some(item("diamond_sword")), Some(item("shield"))],
        );
        assert_eq!(
            eq.boots,
            Some(ArmorPiece::new(ArmorMaterial::Iron, ArmorSlot::Boots))
        );
        assert_eq!(eq.leggings, None);
        assert_eq!(
            eq.chestplate,
            Some(ArmorPiece::new(
                ArmorMaterial::Diamond,
                ArmorSlot::Chestplate
            ))
        );
        assert_eq!(
            eq.helmet,
            Some(ArmorPiece::new(ArmorMaterial::Turtle, ArmorSlot::Helmet))
        );
        assert_eq!(
            eq.main_hand.item_id,
            crate::minecraft_data::item_id_by_name("diamond_sword").unwrap() as u16
        );
        assert_eq!(
            eq.off_hand.item_id,
            crate::minecraft_data::item_id_by_name("shield").unwrap() as u16
        );
        // 3 pièces + épée + bouclier (poignée + plaque) = 6 couches.
        let layers = equipment_layers(&data(ModelKind::Zombie), &eq);
        assert_eq!(layers.len(), 6);
        // Ordre Vanilla : torse (diamant), bottes (fer), tête (tortue).
        assert_eq!(
            layers[0].texture_path,
            "minecraft/textures/models/armor/diamond_layer_1.png"
        );
        assert_eq!(
            layers[1].texture_path,
            "minecraft/textures/models/armor/iron_layer_1.png"
        );
        assert_eq!(
            layers[2].texture_path,
            "minecraft/textures/models/armor/turtle_layer_1.png"
        );
        assert!(layers[3].item_atlas, "épée : icône d'atlas");
        assert!(!layers[4].item_atlas && !layers[5].item_atlas, "bouclier : modèle 3D");
        // Les UV d'armure couvrent la texture 64×32 (pas de NaN).
        for vertex in &layers[0].vertices {
            assert!(vertex.uv[0].is_finite() && vertex.uv[1].is_finite());
        }
    }

    /// Piles vides, blocs et items inconnus : pas de panic ; les blocs passent
    /// par l'id d'item de l'atlas, les inconnus par la texture de repli.
    #[test]
    fn equipement_piles_vides_et_inconnues() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let empty = EntityEquipment::from_stacks([None; 4], [None; 2]);
        assert_eq!(empty, EntityEquipment::default());
        assert!(equipment_layers(&data(ModelKind::Zombie), &empty).is_empty());

        let stone_block = crate::minecraft_data::id_by_name("stone").unwrap();
        let stone_item = crate::minecraft_data::item_for_block(stone_block).unwrap();
        let eq = EntityEquipment::from_stacks(
            [Some(ItemStack::new_item(9999, 1)); 4],
            [
                Some(ItemStack::new(stone_block, 1)),
                Some(ItemStack::new_item(9999, 1)),
            ],
        );
        assert!(!eq.has_armor(), "armures inconnues ignorées");
        assert_eq!(eq.main_hand.item_id, stone_item);
        assert_eq!(eq.off_hand.item_id, 9999);
        assert!(eq.off_hand.icon_key().is_some(), "repli d'atlas");
        let layers = equipment_layers(&data(ModelKind::Zombie), &eq);
        // Le bloc de pierre de l'emplacement tête est rendu par
        // `CustomHeadLayer` (contexte HEAD), en plus des deux mains.
        assert_eq!(layers.len(), 3, "deux objets tenus + bloc sur la tête");
        assert!(layers.iter().all(|layer| layer.item_atlas));
        assert!(equipment_layers(&data(ModelKind::Cow), &eq).is_empty());
    }

    /// Les couches d'armure n'existent que pour les familles humanoïdes, avec
    /// 24 sommets par cube et des indices valides.
    #[test]
    fn couches_armures_humanoides() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let sword = crate::minecraft_data::item_id_by_name("diamond_sword").unwrap() as u16;
        let eq = EntityEquipment {
            helmet: Some(ArmorPiece::new(ArmorMaterial::Gold, ArmorSlot::Helmet)),
            chestplate: Some(ArmorPiece::new(ArmorMaterial::Iron, ArmorSlot::Chestplate)),
            main_hand: HeldItem { item_id: sword, foil: false, ..HeldItem::default() },
            ..EntityEquipment::default()
        };
        assert!(supports_armor(ModelKind::Zombie));
        assert!(!supports_armor(ModelKind::Cow));
        let layers = equipment_layers(&data(ModelKind::Zombie), &eq);
        assert_eq!(layers.len(), 3, "2 armures + 1 objet tenu");
        for layer in &layers[..2] {
            assert!(!layer.vertices.is_empty());
            assert_eq!(layer.vertices.len() % 24, 0);
            assert_eq!(layer.indices.len(), layer.vertices.len() * 6 / 4);
            assert!(layer
                .indices
                .iter()
                .all(|&i| (i as usize) < layer.vertices.len()));
        }
        assert!(layers[2].item_atlas);
        // Modèle `item/generated` 3D : deux faces (avant/arrière), 8 sommets
        // et 12 indices.
        assert_eq!(layers[2].vertices.len(), 8);
        assert_eq!(layers[2].indices.len(), 24);
        assert!(equipment_layers(&data(ModelKind::Cow), &eq).is_empty());
    }

    /// `ItemInHandLayer` d'un mob avec un `BlockItem` : modèle de bloc 3D
    /// (`block_item_layers`), une couche par texture (herbe : 4 couches) et
    /// 24 sommets / 36 indices par cube de pierre.
    #[test]
    fn objet_bloc_tendu_modele_3d_et_textures_multiples() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let stone_item = crate::minecraft_data::item_id_by_name("stone").unwrap() as u16;
        let grass_item = crate::minecraft_data::item_id_by_name("grass_block").unwrap() as u16;
        let eq = EntityEquipment {
            main_hand: HeldItem::from_stack(ItemStack::new_item(stone_item, 1)),
            ..EntityEquipment::default()
        };
        let layers = equipment_layers(&data(ModelKind::Zombie), &eq);
        assert_eq!(layers.len(), 1);
        assert!(layers[0].item_atlas);
        assert_eq!(layers[0].texture_path, "minecraft_textures_block_stone");
        assert_eq!(layers[0].vertices.len(), 24);
        assert_eq!(layers[0].indices.len(), 36);
        assert!(layers[0]
            .indices
            .iter()
            .all(|&i| (i as usize) < layers[0].vertices.len()));

        let eq_grass = EntityEquipment {
            main_hand: HeldItem::from_stack(ItemStack::new_item(grass_item, 1)),
            ..EntityEquipment::default()
        };
        let grass_layers = equipment_layers(&data(ModelKind::Zombie), &eq_grass);
        assert_eq!(grass_layers.len(), 4, "terre, côté, dessus, surcouche");
        assert_eq!(
            grass_layers.iter().map(|l| l.vertices.len()).sum::<usize>(),
            40,
            "10 faces × 4 sommets"
        );
        assert_eq!(
            grass_layers.iter().map(|l| l.indices.len()).sum::<usize>(),
            60,
            "10 faces × 6 indices"
        );
        assert!(grass_layers.iter().all(|l| l.item_atlas));
        // Le modèle plat (torche) reste l'icône à deux faces.
        let torch_item = crate::minecraft_data::item_id_by_name("torch").unwrap() as u16;
        let eq_torch = EntityEquipment {
            main_hand: HeldItem::from_stack(ItemStack::new_item(torch_item, 1)),
            ..EntityEquipment::default()
        };
        let torch_layers = equipment_layers(&data(ModelKind::Zombie), &eq_torch);
        assert_eq!(torch_layers.len(), 1);
        assert_eq!(torch_layers[0].vertices.len(), 8);
        assert_eq!(torch_layers[0].indices.len(), 24);
    }

    /// `HumanoidArmorLayer` : le cuir est teinté par `display.color`
    /// (`DyeableLeatherItem.getColor`), les autres matériaux restent blancs.
    #[test]
    fn cuir_teinte_display_color() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        use crate::render::item_tint::{argb, DEFAULT_LEATHER_COLOR};
        let leather = ItemStack::new_item(
            crate::minecraft_data::item_id_by_name("leather_chestplate").unwrap() as u16,
            1,
        );
        let meta = ItemMeta {
            display_color: Some(0xFF0000),
            ..ItemMeta::default()
        };
        let dyed = ArmorPiece::from_stack_with_meta(leather, Some(&meta)).unwrap();
        assert_eq!(dyed.color, Some(0xFF0000));
        assert_eq!(dyed.tint(), [1.0, 0.0, 0.0, 1.0]);

        // Sans `display.color` : défaut Vanilla 10511680 (0xA06540).
        let plain = ArmorPiece::from_stack(leather).unwrap();
        assert_eq!(plain.color, None);
        assert_eq!(plain.tint(), argb(DEFAULT_LEATHER_COLOR));
        assert_eq!(DEFAULT_LEATHER_COLOR, 10511680);

        // La couche d'armure propage la teinte exacte (ARGB).
        let eq = EntityEquipment {
            chestplate: Some(dyed),
            ..EntityEquipment::default()
        };
        let layers = eq.armor_layers();
        assert_eq!(layers[0].tint, [1.0, 0.0, 0.0, 1.0]);
        let rendered = equipment_layers(&data(ModelKind::Zombie), &eq);
        assert_eq!(rendered[0].tint, [1.0, 0.0, 0.0, 1.0]);

        // Un matériau non teignable ignore `display.color`.
        let iron = ArmorPiece::new(ArmorMaterial::Iron, ArmorSlot::Chestplate);
        let mut iron_colored = iron;
        iron_colored.color = Some(0x00FF00);
        assert_eq!(iron_colored.tint(), [1.0; 4]);
        assert_eq!(iron.tint(), [1.0; 4]);
    }

    /// Seules les pièces `foil` (`ItemStack.hasFoil`) émettent la passe de
    /// reflet `armorEntityGlint` ; l'échelle est 0.16 et la couche d'atlas est
    /// celle d'`enchanted_glint_entity.png`.
    #[test]
    fn armure_enchantee_emet_le_reflet() {
        let plain = EntityEquipment {
            helmet: Some(ArmorPiece::new(ArmorMaterial::Diamond, ArmorSlot::Helmet)),
            ..EntityEquipment::default()
        };
        let glow = EntityEquipment {
            helmet: Some(
                ArmorPiece::new(ArmorMaterial::Diamond, ArmorSlot::Helmet).with_foil(true),
            ),
            ..EntityEquipment::default()
        };
        assert!(armor_glint_mesh(&data(ModelKind::Zombie), &plain, 9).is_empty());
        let mesh = armor_glint_mesh(&data(ModelKind::Zombie), &glow, 9);
        assert!(!mesh.is_empty(), "casque enchanté → reflet");
        assert_eq!(mesh.vertices.len() % 24, 0);
        assert!(mesh.vertices.iter().all(|v| v.layer == 9));
        assert!(mesh
            .vertices
            .iter()
            .all(|v| (v.scale - crate::render::entity::glint::GLINT_SCALE_ENTITY).abs() < 1e-6));
    }

    /// Objets tenus 3ᵉ personne : `ItemInHandLayer` produit un reflet
    /// `RenderType.glint` (texture d'objet, échelle 8) seulement si `foil`.
    #[test]
    fn objet_tenu_enchante_emet_le_reflet() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let sword = crate::minecraft_data::item_id_by_name("diamond_sword").unwrap() as u16;
        let plain = EntityEquipment {
            main_hand: HeldItem {
                item_id: sword,
                foil: false,
                ..HeldItem::default()
            },
            ..EntityEquipment::default()
        };
        let glow = EntityEquipment {
            main_hand: HeldItem {
                item_id: sword,
                foil: true,
                ..HeldItem::default()
            },
            ..EntityEquipment::default()
        };
        assert!(held_items_glint_mesh(&data(ModelKind::Zombie), &plain, 11).is_empty());
        let mesh = held_items_glint_mesh(&data(ModelKind::Zombie), &glow, 11);
        assert_eq!(mesh.vertices.len(), 8);
        assert_eq!(mesh.indices.len(), 24);
        assert!(mesh.vertices.iter().all(|v| v.layer == 11));
        assert!(mesh
            .vertices
            .iter()
            .all(|v| (v.scale - crate::render::entity::glint::GLINT_SCALE_ITEM).abs() < 1e-6));
    }

    /// Bébé humanoïde : l'armure copie `young` (`HumanoidArmorLayer` →
    /// `copyPropertiesTo`) et le modèle d'armure `HumanoidModel` applique les
    /// groupes bébé (`S(0.75)·T(16/16)` tête, `S(0.5)·T(24/16)` corps) sous le
    /// `S(-1,-1,1)·T(0,-1.5,0)` global du renderer. Le casque bébé reste donc
    /// sur la tête (~0.70..1.17 bloc au-dessus des pieds) et non 0.75 bloc
    /// plus bas ; l'élytre bébé (`ElytraModel` `AgeableListModel` par défaut)
    /// est réduite d'autant.
    #[test]
    fn armure_et_elytre_bebe_au_niveau_du_modele() {
        let mut baby = data(ModelKind::Zombie);
        baby.scale = 0.5;
        let eq = EntityEquipment {
            helmet: Some(ArmorPiece::new(ArmorMaterial::Diamond, ArmorSlot::Helmet)),
            ..EntityEquipment::default()
        };
        let layers = equipment_layers(&baby, &eq);
        assert_eq!(layers.len(), 1);
        let (min_y, max_y) = layers[0].vertices.iter().fold(
            (f32::INFINITY, f32::NEG_INFINITY),
            |(mn, mx), v| (mn.min(v.position[1]), mx.max(v.position[1])),
        );
        assert!(min_y > 0.5 && min_y < 0.8, "casque bébé bas {min_y}");
        assert!(max_y > 1.0 && max_y < 1.3, "casque bébé haut {max_y}");

        let adult = elytra_layer(&data(ModelKind::Zombie), false, [0.0; 3], false);
        let baby_elytra = elytra_layer(&baby, false, [0.0; 3], false);
        let bounds = |layer: &EntityLayer| {
            layer.vertices.iter().fold(
                (f32::INFINITY, f32::NEG_INFINITY),
                |(mn, mx), v| (mn.min(v.position[1]), mx.max(v.position[1])),
            )
        };
        let (amin, amax) = bounds(&adult);
        let (bmin, bmax) = bounds(&baby_elytra);
        assert!(bmin > 0.0, "élytre bébé au-dessus des pieds : {bmin}");
        assert!(bmax < amax, "élytre bébé plus petite ({bmax} < {amax})");
        assert!(bmin < amin, "élytre bébé plus basse ({bmin} < {amin})");
    }

    /// `ElytraLayer` : deux ailes (48 sommets, 72 indices), texture Vanilla et
    /// translation `T(0,0,0.125)` ; les ailes sont symétriques sans vol.
    #[test]
    fn couche_elytre() {
        let base = data(ModelKind::Zombie);
        let layer = elytra_layer(&base, false, [0.0; 3], false);
        assert_eq!(layer.texture_path, "minecraft/textures/entity/elytra.png");
        assert!(!layer.item_atlas);
        assert_eq!(layer.vertices.len(), 48, "2 ailes × 24 sommets");
        assert_eq!(layer.indices.len(), 72);
        assert!(layer
            .indices
            .iter()
            .all(|&i| (i as usize) < layer.vertices.len()));
        // Sans vol, les deux ailes ont la même hauteur ; l'aile gauche est à
        // +X (pivot +5) et la droite à −X (pivot −5) dans l'espace modèle.
        let xs: Vec<f32> = layer.vertices.iter().map(|v| v.position[0]).collect();
        let min = xs.iter().cloned().fold(f32::INFINITY, f32::min);
        let max = xs.iter().cloned().fold(f32::NEG_INFINITY, f32::max);
        assert!(max - min > 0.5, "envergure {}", max - min);
        // Accroupi : pivot `y = 3` unités (0.1875 bloc) vers le bas.
        let crouched = elytra_layer(&base, false, [0.0; 3], true);
        let y_rest = layer.vertices[0].position[1];
        let y_crouch = crouched.vertices[0].position[1];
        assert!(y_crouch < y_rest, "accroupi plus bas");
        // La texture existe.
        let path = std::path::Path::new("./assets").join(&layer.texture_path);
        assert!(path.is_file());
    }

    /// `CustomHeadLayer` : cube 8×8×8 attaché à la tête, texture du type de
    /// crâne ; la tête de joueur ajoute le chapeau gonflé (48 sommets).
    #[test]
    fn couche_tete_personnalisee() {
        let base = data(ModelKind::Zombie);
        let skeleton = custom_head_layer(&base, SkullType::Skeleton).unwrap();
        assert_eq!(
            skeleton.texture_path,
            "minecraft/textures/entity/skeleton/skeleton.png"
        );
        assert_eq!(skeleton.vertices.len(), 24);
        assert_eq!(skeleton.indices.len(), 36);
        // Attaché au-dessus de la taille (tête).
        let y: f32 = skeleton
            .vertices
            .iter()
            .map(|v| v.position[1])
            .fold(f32::NEG_INFINITY, f32::max);
        assert!(y > 1.0, "crâne au-dessus du torse : {y}");
        // Joueur : `createHumanoidHeadLayer` (chapeau 64×64).
        let player = custom_head_layer(&base, SkullType::Player).unwrap();
        assert_eq!(player.vertices.len(), 48);
        assert_eq!(
            player.texture_path,
            "minecraft/textures/entity/player/wide/steve.png"
        );
        // Une famille sans tête n'a pas de couche.
        assert!(custom_head_layer(&data(ModelKind::Slime), SkullType::Zombie).is_none());
    }

    /// Objet tenu : l'icône d'atlas porte la teinte `ItemColors` (cuir par
    /// défaut), et la couche/les sommets la reprennent.
    #[test]
    fn objet_tenu_teinte() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        use crate::render::item_tint::{argb, DEFAULT_LEATHER_COLOR};
        let boots = crate::minecraft_data::item_id_by_name("leather_boots").unwrap() as u16;
        let item = HeldItem { item_id: boots, foil: false, ..HeldItem::default() };
        let (key, tint) = item.icon().unwrap();
        assert_eq!(key, "minecraft_textures_item_leather_boots");
        assert_eq!(tint, argb(DEFAULT_LEATHER_COLOR));
        let layer = held_item_layer(
            &data(ModelKind::Zombie),
            EquipmentHand::Main,
            item,
        )
        .unwrap();
        assert_eq!(layer.tint, tint);
        assert!(layer.vertices.iter().all(|v| v.tint == tint));
        // Un item non teinté garde le blanc.
        let diamond = crate::minecraft_data::item_id_by_name("diamond").unwrap() as u16;
        let (_, white) = (HeldItem { item_id: diamond, foil: false, ..HeldItem::default() }).icon().unwrap();
        assert_eq!(white, [1.0; 4]);
    }

    /// Cuir teinté par `display.color` : la couche tenue reflète la couleur
    /// persistée dans `ItemMeta`, pas seulement le cuir par défaut.
    #[test]
    fn objet_tenu_cuir_teinte_depuis_meta() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        use crate::minecraft_data::ItemMeta;
        use crate::render::item_tint::argb;
        let boots = crate::minecraft_data::item_id_by_name("leather_boots").unwrap() as u16;
        let mut meta = ItemMeta::default();
        meta.display_color = Some(0x12_3456);
        let item = HeldItem::from_stack_with_meta(
            crate::inventory::ItemStack::new_item(boots, 1),
            Some(&meta),
        );
        let (_, tint) = item.icon().unwrap();
        assert_eq!(tint, argb(0x12_3456));
        let layer = held_item_layer(&data(ModelKind::Zombie), EquipmentHand::Main, item)
            .unwrap();
        assert_eq!(layer.tint, argb(0x12_3456));
    }

    /// Détection `Items.ELYTRA` / crânes depuis les piles `ArmorItems`, et
    /// couches ajoutées par `equipment_layers_with_animation`.
    #[test]
    fn detection_elytre_et_crane() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let item = |name: &str| {
            ItemStack::new_item(
                crate::minecraft_data::item_id_by_name(name).unwrap() as u16,
                1,
            )
        };
        assert!(is_elytra(item("elytra")));
        assert!(!is_elytra(item("diamond_chestplate")));
        assert_eq!(
            skull_from_stack(item("player_head")),
            Some(SkullType::Player)
        );
        assert_eq!(
            skull_from_stack(item("creeper_head")),
            Some(SkullType::Creeper)
        );
        assert_eq!(skull_from_stack(item("diamond")), None);

        let eq = EntityEquipment::from_stacks(
            [None, None, Some(item("elytra")), Some(item("zombie_head"))],
            [None, None],
        );
        assert!(eq.elytra);
        assert_eq!(eq.head_skull, Some(SkullType::Zombie));
        assert_eq!(eq.chestplate, None, "l'élytre n'est pas une armure");
        let layers = equipment_layers(&data(ModelKind::Zombie), &eq);
        assert_eq!(layers.len(), 2, "élytre + tête");
        assert_eq!(
            layers[0].texture_path,
            "minecraft/textures/entity/elytra.png"
        );
        assert_eq!(
            layers[1].texture_path,
            "minecraft/textures/entity/zombie/zombie.png"
        );

        // En vol, les ailes s'ouvrent : la hauteur du décalage de pivot change.
        let state = crate::render::entity::EntityAnimationState {
            elytra_flying: true,
            delta_movement: [0.0, 0.0, 0.0],
            ..crate::render::entity::EntityAnimationState::default()
        };
        let flying = equipment_layers_with_animation(&data(ModelKind::Zombie), &eq, &state);
        assert_eq!(flying.len(), 2);
        assert_ne!(flying[0].vertices, layers[0].vertices);
    }

    /// Bouclier décoré : `Base` + `Patterns` → couches de motif sur le quad
    /// tenu, une par couche Vanilla (base incluse).
    #[test]
    fn bouclier_decore_ajoute_les_couches_de_motif() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let shield = ItemStack::new_item(
            crate::minecraft_data::item_id_by_name("shield").unwrap() as u16,
            1,
        );
        let meta = ItemMeta {
            shield_base: Some(14),
            patterns: vec![
                crate::minecraft_data::BannerPatternInstance::new("cre", 15),
                crate::minecraft_data::BannerPatternInstance::new("bo", 4),
            ],
            ..ItemMeta::default()
        };
        let held = HeldItem::from_stack_with_meta(shield, Some(&meta));
        let decoration = held.shield.expect("bouclier décoré");
        assert_eq!(decoration.base, 14);
        assert_eq!(decoration.count, 2);
        assert_eq!(
            decoration.all_layers().collect::<Vec<_>>(),
            vec![("b", 14), ("cre", 15), ("bo", 4)]
        );

        // Clés d'atlas des textures réelles (`entity/shield/<motif>.png`).
        assert_eq!(
            crate::container::loom::shield_texture("cre").as_deref(),
            Some("minecraft_textures_entity_shield_pattern_creeper")
        );
        for hash in ["b", "cre", "bo"] {
            let key = crate::container::loom::shield_texture(hash).unwrap();
            assert!(key.starts_with("minecraft_textures_entity_shield_pattern_"));
        }
        assert!(std::path::Path::new(
            "./assets/minecraft/textures/entity/shield/creeper.png"
        )
        .is_file());

        let eq = EntityEquipment {
            off_hand: held,
            ..EntityEquipment::default()
        };
        let layers = equipment_layers(&data(ModelKind::Zombie), &eq);
        // Poignée + plaque + base + 2 motifs (chacun sur la plaque 3D).
        assert_eq!(layers.len(), 5);
        assert_eq!(
            layers[0].texture_path,
            "minecraft/textures/entity/shield_base.png"
        );
        assert_eq!(
            layers[1].texture_path,
            "minecraft/textures/entity/shield_base.png"
        );
        assert_eq!(
            layers[2].texture_path,
            "minecraft/textures/entity/shield/base.png"
        );
        assert_eq!(
            layers[3].texture_path,
            "minecraft/textures/entity/shield/creeper.png"
        );
        assert_eq!(layers[3].tint, crate::container::loom::dye_rgb(15));
        assert_eq!(layers[4].tint, crate::container::loom::dye_rgb(4));
        // Les motifs reprennent exactement la géométrie de la plaque.
        assert_eq!(layers[2].vertices, layers[1].vertices);
        assert_eq!(layers[3].vertices, layers[1].vertices);
        assert!(!layers[1].item_atlas, "texture d'entité dédiée, pas l'icône");

        // Non-régression : bouclier uni → poignée + plaque `nopattern`.
        let plain = EntityEquipment {
            off_hand: HeldItem::from_stack(shield),
            ..EntityEquipment::default()
        };
        let plain_layers = equipment_layers(&data(ModelKind::Zombie), &plain);
        assert_eq!(plain_layers.len(), 2);
        assert_eq!(
            plain_layers[0].texture_path,
            "minecraft/textures/entity/shield_base_nopattern.png"
        );
        assert_eq!(
            plain_layers[1].texture_path,
            "minecraft/textures/entity/shield_base_nopattern.png"
        );
    }
    /// Ornementation : résolution Vanilla, suffixe `*_darker` sur armure du
    /// même matériau, couche de trim émise après la pièce (mêmes sommets,
    /// teinte blanche) et propagation depuis `ItemMeta.trim`.
    #[test]
    fn ornementation_armure_couche_et_palette() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let spec = ArmorTrimSpec::from_ids("minecraft:coast", "minecraft:gold").unwrap();
        assert_eq!(spec.pattern, "coast");
        assert_eq!(spec.material, TrimMaterial::Gold);
        assert!(ArmorTrimSpec::from_ids("minecraft:inconnu", "gold").is_none());
        assert!(ArmorTrimSpec::from_ids("coast", "inconnu").is_none());
        // `TrimMaterials` : or sur armure en or → palette gold_darker.
        assert_eq!(spec.material.color_palette_suffix(ArmorMaterial::Gold), "gold_darker");
        assert_eq!(spec.material.color_palette_suffix(ArmorMaterial::Iron), "gold");
        assert_eq!(
            spec.texture_path(ArmorSlot::Chestplate, ArmorMaterial::Iron),
            "minecraft/textures/trims/models/armor/coast_gold.png"
        );
        assert_eq!(
            spec.texture_path(ArmorSlot::Leggings, ArmorMaterial::Gold),
            "minecraft/textures/trims/models/armor/coast_leggings_gold_darker.png"
        );
        // Palette de chaque matériau présente dans le corpus local.
        for material in TrimMaterial::ALL {
            let path = std::path::Path::new("./assets").join(material.palette_path());
            if std::path::Path::new("./assets/minecraft").is_dir() {
                assert!(path.is_file(), "palette manquante : {}", path.display());
            }
        }
        // `ArmorPiece::from_stack_with_meta` lit `ItemMeta.trim`.
        let chest = ItemStack::new_item(
            crate::minecraft_data::item_id_by_name("diamond_chestplate").unwrap() as u16,
            1,
        );
        let meta = ItemMeta {
            trim: Some(crate::minecraft_data::ArmorTrim {
                pattern: "minecraft:coast".to_string(),
                material: "minecraft:gold".to_string(),
            }),
            ..ItemMeta::default()
        };
        let piece = ArmorPiece::from_stack_with_meta(chest, Some(&meta)).unwrap();
        assert_eq!(piece.trim, Some(spec));
        let eq = EntityEquipment {
            chestplate: Some(piece),
            ..EntityEquipment::default()
        };
        let layers = eq.armor_layers();
        assert_eq!(layers.len(), 1);
        assert_eq!(
            layers[0].trim_texture_path().as_deref(),
            Some("minecraft/textures/trims/models/armor/coast_gold.png")
        );
        let rendered = equipment_layers(&data(ModelKind::Zombie), &eq);
        assert_eq!(rendered.len(), 2, "base + ornementation");
        assert_eq!(
            rendered[0].texture_path,
            "minecraft/textures/models/armor/diamond_layer_1.png"
        );
        assert_eq!(
            rendered[1].texture_path,
            "minecraft/textures/trims/models/armor/coast_gold.png"
        );
        assert_eq!(rendered[1].tint, [1.0; 4]);
        assert_eq!(rendered[1].vertices, rendered[0].vertices);
        assert_eq!(rendered[1].indices, rendered[0].indices);
    }

    /// Caches TLS des transforms d'items : mêmes résultats que le cache
    /// global, succès et échecs distincts, évictions sans confusion.
    #[test]
    fn caches_tls_transforms_items_et_mains() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let sword = crate::minecraft_data::item_id_by_name("diamond_sword").unwrap() as u16;
        let apple = crate::minecraft_data::item_id_by_name("apple").unwrap() as u16;
        let a = item_hand_transforms(sword);
        let b = item_hand_transforms(sword);
        assert_eq!(a, b);
        let c = item_hand_transforms(apple);
        assert_eq!(c, item_hand_transforms(apple));
        assert_eq!(a, item_hand_transforms(sword));

        let shield = item_model_display_transform("item/shield", "firstperson", false);
        assert!(shield.is_some(), "display firstperson du bouclier");
        assert_eq!(
            shield,
            item_model_display_transform("item/shield", "firstperson", false)
        );
        // Main gauche et contexte distincts ne se confondent pas dans le TLS.
        let left = item_model_display_transform("item/shield", "firstperson", true);
        assert_eq!(
            left,
            item_model_display_transform("item/shield", "firstperson", true)
        );
        let blocking_left =
            item_model_display_transform("item/shield_blocking", "firstperson", true);
        let _ = blocking_left;
        let third = item_model_display_transform("item/shield", "thirdperson", false);
        assert!(third.is_some());
        // Modèle inexistant : cache négatif stable.
        assert!(item_model_display_transform("item/inexistant_test", "fixed", false).is_none());
        assert!(item_model_display_transform("item/inexistant_test", "fixed", false).is_none());
    }

    /// **Mesure reproductible** (`#[ignore]`) : 200 000 résolutions de
    /// transforms de main (u16) et `display` (clé chaîne allouée + verrou +
    /// SipHash contre cache TLS direct-mapped).
    #[test]
    #[ignore]
    fn bench_caches_transforms_items_tls() {
        use std::time::Instant;
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let item_names = [
            "diamond_sword",
            "diamond_pickaxe",
            "diamond_axe",
            "diamond_shovel",
            "iron_sword",
            "iron_pickaxe",
            "apple",
            "bread",
            "bow",
            "crossbow",
            "trident",
            "shield",
            "potion",
            "bucket",
            "stick",
            "coal",
        ];
        let ids: Vec<u16> = item_names
            .iter()
            .filter_map(|n| crate::minecraft_data::item_id_by_name(n).map(|v| v as u16))
            .collect();
        assert!(ids.len() >= 8);
        for &id in &ids {
            let _ = item_hand_transforms(id);
        }
        let old_map: std::sync::Mutex<HashMap<u16, ItemHandTransforms>> = std::sync::Mutex::new(
            ids.iter().map(|&id| (id, item_hand_transforms(id))).collect(),
        );
        let models = [
            ("item/shield", "thirdperson", false),
            ("item/shield", "firstperson", false),
            ("item/shield", "thirdperson", true),
            ("item/shield_blocking", "thirdperson", false),
            ("item/shield_blocking", "firstperson", false),
            ("item/generated", "firstperson", false),
            ("item/generated", "thirdperson", false),
            ("item/generated", "fixed", false),
        ];
        for &(m, c, l) in &models {
            let _ = item_model_display_transform(m, c, l);
        }
        let old_display: std::sync::Mutex<HashMap<(String, String, bool), Option<ItemDisplayTransform>>> =
            std::sync::Mutex::new(
                models
                    .iter()
                    .map(|&(m, c, l)| {
                        (
                            (m.to_string(), c.to_string(), l),
                            item_model_display_transform(m, c, l),
                        )
                    })
                    .collect(),
            );
        const N: usize = 200_000;
        let mut best_old_hand = f64::MAX;
        let mut best_new_hand = f64::MAX;
        let mut best_old_disp = f64::MAX;
        let mut best_new_disp = f64::MAX;
        for _ in 0..3 {
            let t = Instant::now();
            for i in 0..N {
                let id = ids[i % ids.len()];
                let v = *old_map.lock().unwrap().get(&id).unwrap();
                std::hint::black_box(v);
            }
            best_old_hand = best_old_hand.min(t.elapsed().as_secs_f64() * 1000.0);

            let t = Instant::now();
            for i in 0..N {
                let id = ids[i % ids.len()];
                std::hint::black_box(item_hand_transforms(id));
            }
            best_new_hand = best_new_hand.min(t.elapsed().as_secs_f64() * 1000.0);

            let t = Instant::now();
            for i in 0..N {
                let (m, c, l) = models[i % models.len()];
                let key = (m.to_string(), c.to_string(), l);
                let v = *old_display.lock().unwrap().get(&key).unwrap();
                std::hint::black_box(v);
            }
            best_old_disp = best_old_disp.min(t.elapsed().as_secs_f64() * 1000.0);

            let t = Instant::now();
            for i in 0..N {
                let (m, c, l) = models[i % models.len()];
                std::hint::black_box(item_model_display_transform(m, c, l));
            }
            best_new_disp = best_new_disp.min(t.elapsed().as_secs_f64() * 1000.0);
        }
        eprintln!(
            "[bench caches transforms items TLS] {N} recherches main : verrou global + SipHash {best_old_hand:.3} ms → TLS {best_new_hand:.3} ms (×{:.2}) ; display (allocation de clé) : {best_old_disp:.3} ms → {best_new_disp:.3} ms (×{:.2})",
            best_old_hand / best_new_hand.max(1e-9),
            best_old_disp / best_new_disp.max(1e-9),
        );
        assert!(best_new_hand < best_old_hand);
        assert!(best_new_disp < best_old_disp);
    }

    /// `CustomHeadLayer` : têtes dragon/piglin avec leurs modèles dédiés
    /// (`DragonHeadModel` 256×256, `PiglinHeadModel` 64×64) et animation
    /// (`walkAnimation.position` : mâchoire / oreilles).
    #[test]
    fn tetes_dragon_et_piglin_modeles_et_animation() {
        let mut d = data(ModelKind::Zombie);
        let state = crate::render::entity::EntityAnimationState::default();
        let dragon = custom_head_layer_with_animation(&d, &state, SkullType::Dragon).unwrap();
        assert_eq!(
            dragon.texture_path,
            "minecraft/textures/entity/enderdragon/dragon.png"
        );
        assert_eq!(dragon.vertices.len(), 7 * 24, "7 boîtes (dont mâchoire)");
        assert_eq!(dragon.indices.len(), 7 * 36);
        let piglin = custom_head_layer_with_animation(&d, &state, SkullType::Piglin).unwrap();
        assert_eq!(
            piglin.texture_path,
            "minecraft/textures/entity/piglin/piglin.png"
        );
        assert_eq!(piglin.vertices.len(), 6 * 24, "6 boîtes (dont 2 oreilles)");
        // Animation non nulle : la mâchoire / les oreilles bougent.
        d.limb_swing = 2.5;
        let dragon_a = custom_head_layer_with_animation(&d, &state, SkullType::Dragon).unwrap();
        let piglin_a = custom_head_layer_with_animation(&d, &state, SkullType::Piglin).unwrap();
        assert_ne!(dragon.vertices, dragon_a.vertices);
        assert_ne!(piglin.vertices, piglin_a.vertices);
        // Le crâne squelette reste le modèle humanoïde 8×8×8 (1 boîte).
        let skeleton = custom_head_layer_with_animation(&d, &state, SkullType::Skeleton).unwrap();
        assert_eq!(skeleton.vertices.len(), 24);
    }

    /// `CustomHeadLayer` : un objet non-crâne/non-armure posé sur la tête
    /// (citrouille sculptée) est rendu au contexte `HEAD` sur le pivot `head`.
    #[test]
    fn objet_tete_non_crane_rendu_translate_to_head() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let pumpkin = crate::minecraft_data::id_by_name("carved_pumpkin").unwrap();
        let stack = ItemStack::new(pumpkin, 1);
        let eq = EntityEquipment::from_stacks([None, None, None, Some(stack)], [None, None]);
        assert_eq!(eq.head_skull, None);
        assert!(eq.head_item.is_some());
        let layers = equipment_layers(&data(ModelKind::Zombie), &eq);
        assert!(!layers.is_empty());
        assert!(layers.iter().any(|l| l.item_atlas), "modèle d'item/bloc");
        // Au-dessus du torse (pivot tête).
        let max_y: f32 = layers
            .iter()
            .flat_map(|l| l.vertices.iter())
            .map(|v| v.position[1])
            .fold(f32::NEG_INFINITY, f32::max);
        assert!(max_y > 1.0, "objet sur la tête : max_y={max_y}");
        // Un bébé applique `T(0,0.03125,0)·S(0.7)·T(0,1,0)` avant le pivot.
        let baby = EntityRenderData {
            scale: 0.5,
            ..data(ModelKind::Zombie)
        };
        let baby_layers = equipment_layers(&baby, &eq);
        assert!(!baby_layers.is_empty());
        assert_ne!(layers, baby_layers);
        // Un crâne n'est jamais rendu par `head_item`, une armure non plus.
        let skull = ItemStack::new(
            crate::minecraft_data::id_by_name("zombie_head").unwrap(),
            1,
        );
        let eq_skull =
            EntityEquipment::from_stacks([None, None, None, Some(skull)], [None, None]);
        assert_eq!(eq_skull.head_skull, Some(SkullType::Zombie));
        assert!(eq_skull.head_item.is_none());
        let diamond = ItemStack::new_item(
            crate::minecraft_data::item_id_by_name("diamond_helmet").unwrap() as u16,
            1,
        );
        let eq_helm =
            EntityEquipment::from_stacks([None, None, None, Some(diamond)], [None, None]);
        assert!(eq_helm.helmet.is_some());
        assert!(eq_helm.head_item.is_none());
        let _ = item_head_transform(
            crate::minecraft_data::item_id_by_name("diamond").unwrap() as u16,
        );
    }
}
