// render/entity/armor_stand.rs — Modèle et couches d'un armor stand
// (Minecraft Java 1.20.1).
//
// Sources :
//   - `client/model/ArmorStandModel.java` (`createBodyLayer`, `setupAnim`) ;
//   - `client/model/ArmorStandArmorModel.java` (`createBodyLayer`, armure) ;
//   - `client/renderer/entity/ArmorStandRenderer.java` (`setupRotations`,
//     oscillation après un coup, texture `entity/armorstand/wood.png`) ;
//   - `client/renderer/entity/layers/HumanoidArmorLayer.java` /
//     `ItemInHandLayer.java` (équipement).
//
// L'armor stand n'est pas une famille `ModelKind` : il porte ses **6 poses**
// (tête, corps, bras, jambes) et ses flags (`ShowArms`, `NoBasePlate`,
// `Small`), donc il est construit à la demande. Les couches produites sont des
// [`EntityLayer`] standard, dessinées par le chemin entités existant ;
// l'équipement lit la `ItemMeta` de chaque emplacement (ornementation `Trim`
// en couche séparée, reflet `glint_mesh_with_layer`/`glint_item_mesh`, teinte
// cuir). Un bouclier tenu passe par `ShieldModel` (`models::shield::layers`,
// poignée + plaque + motifs sur la plaque), comme `ItemInHandLayer` du joueur
// et des mobs ; les objets sont attachés aux bras même quand `ShowArms` est
// faux (`ItemInHandLayer` rend l'objet, `ArmorStandModel.translateToHand`
// rétablit temporairement la visibilité du bras pour le calcul de pose).

use cgmath::{Matrix4, Point3, Rad, Transform};

use crate::entity::armor_stand::{PosePart, Rotations};
use crate::inventory::ItemStack;
use crate::render::entity::equipment::{
    ArmorPiece, ArmorSlot, EntityEquipment, EquipmentHand, HeldItem,
};
use crate::render::entity::model::{self, Mat4, ModelPart, UNITS_PER_BLOCK};
use crate::render::entity::{EntityLayer, EntityVertex};

/// Texture Vanilla (`ArmorStandRenderer.DEFAULT_SKIN_LOCATION`).
pub const WOOD_TEXTURE: &str = "minecraft/textures/entity/armorstand/wood.png";
/// Taille du `LayerDefinition` (`LayerDefinition.create(mesh, 64, 64)`).
pub const TEX_SIZE: [u32; 2] = [64, 64];

/// Données de rendu d'un armor stand (pures, sans GPU).
#[derive(Clone, Debug, PartialEq)]
pub struct ArmorStandRenderData {
    /// Pieds de l'entité (Y moteur).
    pub position: [f32; 3],
    /// Lacet **moteur** (0 = +X, comme `Mob::render_data`).
    pub yaw: f32,
    /// Animation de l'oscillation (`sin((gameTime - lastHit)/1.5·π)·3°`).
    pub wobble_degrees: f32,
    pub small: bool,
    pub show_arms: bool,
    pub no_base_plate: bool,
    pub invisible: bool,
    pub marker: bool,
    /// Poses des 6 parties (degrés, ordre `PosePart::ALL`).
    pub poses: [Rotations; 6],
    pub equipment: EntityEquipment,
    /// Lumière packée `sky << 4 | block_light` ; `None` = plein ciel.
    pub light: Option<u8>,
}

impl ArmorStandRenderData {
    /// Lacet Java (0 = +Z, `yaw - 90`).
    fn java_yaw(&self) -> f32 {
        self.yaw - 90.0
    }

    fn pose(&self, part: PosePart) -> Rotations {
        self.poses[part as usize]
    }

    fn scale(&self) -> f32 {
        if self.small {
            0.5
        } else {
            1.0
        }
    }
}

/// `ArmorStandModel.createBodyLayer` : géométrie exacte (10 cubes).
pub fn build_model(show_arms: bool, no_base_plate: bool) -> ModelPart {
    // Le modèle est toujours complet ; les flags masquent des parties à la
    // construction (le rendu n'a pas de notion de visibilité).
    let mut root = ModelPart::new([0.0, 0.0, 0.0])
        .child(
            "head",
            ModelPart::new([0.0, 1.0, 0.0]).add_box([0, 0], [-1.0, -7.0, -1.0], [2.0, 7.0, 2.0]),
        )
        .child(
            "body",
            ModelPart::new([0.0, 0.0, 0.0]).add_box([0, 26], [-6.0, 0.0, -1.5], [12.0, 3.0, 3.0]),
        )
        .child(
            "right_leg",
            ModelPart::new([-1.9, 12.0, 0.0]).add_box([8, 0], [-1.0, 0.0, -1.0], [2.0, 11.0, 2.0]),
        )
        .child(
            "left_leg",
            ModelPart::new([1.9, 12.0, 0.0]).add_box_mirrored(
                [40, 16],
                [-1.0, 0.0, -1.0],
                [2.0, 11.0, 2.0],
            ),
        )
        .child(
            "right_body_stick",
            ModelPart::new([0.0, 0.0, 0.0]).add_box([16, 0], [-3.0, 3.0, -1.0], [2.0, 7.0, 2.0]),
        )
        .child(
            "left_body_stick",
            ModelPart::new([0.0, 0.0, 0.0]).add_box([48, 16], [1.0, 3.0, -1.0], [2.0, 7.0, 2.0]),
        )
        .child(
            "shoulder_stick",
            ModelPart::new([0.0, 0.0, 0.0]).add_box([0, 48], [-4.0, 10.0, -1.0], [8.0, 2.0, 2.0]),
        );
    if show_arms {
        root = root
            .child(
                "right_arm",
                ModelPart::new([-5.0, 2.0, 0.0]).add_box(
                    [24, 0],
                    [-2.0, -2.0, -1.0],
                    [2.0, 12.0, 2.0],
                ),
            )
            .child(
                "left_arm",
                ModelPart::new([5.0, 2.0, 0.0]).add_box_mirrored(
                    [32, 16],
                    [0.0, -2.0, -1.0],
                    [2.0, 12.0, 2.0],
                ),
            );
    }
    if !no_base_plate {
        root = root.child(
            "base_plate",
            ModelPart::new([0.0, 12.0, 0.0]).add_box(
                [0, 32],
                [-6.0, 11.0, -6.0],
                [12.0, 1.0, 12.0],
            ),
        );
    }
    root
}

/// `ArmorStandArmorModel.createBodyLayer` : parties couvertes par un slot.
///
/// La tête est décalée de +1 et les jambes de −1 par rapport au
/// `HumanoidModel` standard ; le corps et les bras sont identiques.
fn build_armor_model(slot: ArmorSlot) -> ModelPart {
    let deformation = slot.deformation();
    let mut root = ModelPart::new([0.0, 0.0, 0.0]);
    match slot {
        ArmorSlot::Helmet => {
            root = root
                .child(
                    "head",
                    ModelPart::new([0.0, 1.0, 0.0]).add_box_inflated(
                        [0, 0],
                        [-4.0, -8.0, -4.0],
                        [8.0, 8.0, 8.0],
                        deformation,
                    ),
                )
                .child(
                    "hat",
                    ModelPart::new([0.0, 1.0, 0.0]).add_box_inflated(
                        [32, 0],
                        [-4.0, -8.0, -4.0],
                        [8.0, 8.0, 8.0],
                        deformation + 0.5,
                    ),
                );
        }
        ArmorSlot::Chestplate => {
            root = root
                .child(
                    "body",
                    ModelPart::new([0.0, 0.0, 0.0]).add_box_inflated(
                        [16, 16],
                        [-4.0, 0.0, -2.0],
                        [8.0, 12.0, 4.0],
                        deformation,
                    ),
                )
                .child(
                    "right_arm",
                    ModelPart::new([-5.0, 2.0, 0.0]).add_box_inflated(
                        [40, 16],
                        [-3.0, -2.0, -2.0],
                        [4.0, 12.0, 4.0],
                        deformation,
                    ),
                )
                .child("left_arm", {
                    let mut part = ModelPart::new([5.0, 2.0, 0.0]);
                    part.cubes.push(
                        model::Cube::inflated(
                            [40, 16],
                            [-1.0, -2.0, -2.0],
                            [4.0, 12.0, 4.0],
                            deformation,
                        )
                        .mirrored(),
                    );
                    part
                });
        }
        ArmorSlot::Leggings => {
            root = root
                .child(
                    "body",
                    ModelPart::new([0.0, 0.0, 0.0]).add_box_inflated(
                        [16, 16],
                        [-4.0, 0.0, -2.0],
                        [8.0, 12.0, 4.0],
                        deformation,
                    ),
                )
                .child(
                    "right_leg",
                    ModelPart::new([-1.9, 11.0, 0.0]).add_box_inflated(
                        [0, 16],
                        [-2.0, 0.0, -2.0],
                        [4.0, 12.0, 4.0],
                        deformation - 0.1,
                    ),
                )
                .child(
                    "left_leg",
                    mirrored_armor_leg([1.9, 11.0, 0.0], deformation),
                );
        }
        ArmorSlot::Boots => {
            root = root
                .child(
                    "right_leg",
                    ModelPart::new([-1.9, 11.0, 0.0]).add_box_inflated(
                        [0, 16],
                        [-2.0, 0.0, -2.0],
                        [4.0, 12.0, 4.0],
                        deformation - 0.1,
                    ),
                )
                .child(
                    "left_leg",
                    mirrored_armor_leg([1.9, 11.0, 0.0], deformation),
                );
        }
    }
    root
}

/// Jambe gauche d'armure : `CubeListBuilder.mirror().addBox(...)` avec
/// `CubeDeformation.extend(-0.1)` (`ArmorStandArmorModel`).
fn mirrored_armor_leg(pivot: [f32; 3], deformation: f32) -> ModelPart {
    let mut part = ModelPart::new(pivot);
    part.cubes.push(
        model::Cube::inflated(
            [0, 16],
            [-2.0, 0.0, -2.0],
            [4.0, 12.0, 4.0],
            deformation - 0.1,
        )
        .mirrored(),
    );
    part
}

/// Transformation modèle → monde (même chaîne que
/// `LivingEntityRenderer.render`, avec l'échelle `Small`).
fn world_transform(data: &ArmorStandRenderData) -> Mat4 {
    let s = data.scale();
    let yaw = Rad((180.0 - data.java_yaw() + data.wobble_degrees).to_radians());
    Matrix4::from_translation(cgmath::vec3(
        data.position[0],
        data.position[1],
        data.position[2],
    )) * Matrix4::from_angle_y(yaw)
        * Matrix4::from_nonuniform_scale(-s, -s, s)
        * Matrix4::from_translation(cgmath::vec3(0.0, -24.0 / UNITS_PER_BLOCK, 0.0))
}

/// Rotations `setupAnim` d'une partie. La plaque de base compense le yaw de
/// l'entité (`ArmorStandModel.prepareMobModel`).
fn pose_rotation(data: &ArmorStandRenderData, name: &str, base: [f32; 3]) -> [f32; 3] {
    let part = match name {
        "head" | "hat" => Some(PosePart::Head),
        "body" => Some(PosePart::Body),
        "left_arm" => Some(PosePart::LeftArm),
        "right_arm" => Some(PosePart::RightArm),
        "left_leg" => Some(PosePart::LeftLeg),
        "right_leg" => Some(PosePart::RightLeg),
        _ => None,
    };
    if let Some(part) = part {
        return data.pose(part).radians();
    }
    if name == "base_plate" {
        // `((PI / 180) * -Mth.rotLerp(partial, yRotO, getYRot()))`.
        return [0.0, -data.java_yaw().to_radians(), 0.0];
    }
    // Sticks : `setupAnim` leur applique la pose du corps.
    if matches!(
        name,
        "right_body_stick" | "left_body_stick" | "shoulder_stick"
    ) {
        return data.pose(PosePart::Body).radians();
    }
    let _ = base;
    [0.0, 0.0, 0.0]
}

fn part_local(data: &ArmorStandRenderData, name: &str) -> Option<Mat4> {
    part_local_with_arms(data, name, data.show_arms)
}

fn part_local_with_arms(
    data: &ArmorStandRenderData,
    name: &str,
    show_arms: bool,
) -> Option<Mat4> {
    let model = build_model(show_arms, data.no_base_plate);
    let world = world_transform(data);
    model.get(name).map(|part| {
        let base = part.rotation.map(f32::to_radians);
        part.local_transform_rotation(world, pose_rotation(data, name, base))
    })
}

/// Matrice de la main dans le repère du bras (`ArmorStandModel.translateToHand`
/// rétablit temporairement `visible = true` : la pose du bras est toujours
/// définie, même quand `ShowArms` masque les cubes du bras).
fn held_arm_transform(data: &ArmorStandRenderData, hand: EquipmentHand) -> Option<Mat4> {
    let arm = part_local_with_arms(data, hand.part_name(), true)?;
    let [ox, oy, oz] = hand.hand_offset();
    Some(
        arm * Matrix4::from_translation(cgmath::vec3(
            ox / UNITS_PER_BLOCK,
            oy / UNITS_PER_BLOCK,
            oz / UNITS_PER_BLOCK,
        )),
    )
}

/// Objet tenu d'un stand (`ItemInHandLayer` + `ItemRenderer`) : attache au
/// bras posé (`translateToHand`), rotations de main, puis display
/// `thirdperson_righthand`/`left` du modèle JSON. Un `BlockItem` rend son
/// modèle 3D (une couche par texture) ; les autres objets gardent la géométrie
/// `item/generated` 3D centrée (même chemin que le joueur et les mobs).
fn held_flat_layers(
    data: &ArmorStandRenderData,
    hand: EquipmentHand,
    item: HeldItem,
) -> Vec<EntityLayer> {
    let Some(arm) = held_arm_transform(data, hand) else {
        return Vec::new();
    };
    let left = hand == EquipmentHand::Off;
    let transforms = crate::render::entity::equipment::item_hand_transforms(item.item_id);
    let display = if left { transforms.left } else { transforms.right };
    let transform = crate::render::entity::equipment::item_in_hand_transform(arm, hand)
        * display.matrix(left);
    if let Some(block_id) = crate::minecraft_data::item_block_item_of(item.item_id) {
        if let Some(layers) = crate::render::entity::equipment::block_item_layers(
            block_id,
            transform,
            [0.0, 15.0],
        ) {
            return layers;
        }
    }
    let Some((key, tint)) = item.icon() else {
        return Vec::new();
    };
    vec![crate::render::entity::equipment::generated_item_layer(
        transform, key, tint,
    )]
}

/// Couches d'un objet tenu : modèle 3D `ShieldModel` (poignée + plaque +
/// motifs) pour un bouclier, sinon modèle `item/generated` 3D (icône d'atlas
/// sur deux faces). Le bouclier n'est jamais
/// bloquant sur un armor stand (`ArmPose.BLOCK` absent de son état) : display
/// `item/shield` (troisième personne), comme les mobs.
fn held_layers(
    data: &ArmorStandRenderData,
    hand: EquipmentHand,
    item: HeldItem,
) -> Vec<EntityLayer> {
    if crate::minecraft_data::item_name_by_id(item.item_id as u32) == Some("shield") {
        let Some(arm) = held_arm_transform(data, hand) else {
            return Vec::new();
        };
        let transform =
            crate::render::entity::equipment::shield_item_transform(arm, hand, false);
        return crate::render::entity::models::shield::layers(transform, item.shield.as_ref());
    }
    held_flat_layers(data, hand, item)
}

fn armor_layers(data: &ArmorStandRenderData, piece: ArmorPiece) -> Vec<EntityLayer> {
    let model = build_armor_model(piece.slot);
    if model.children.is_empty() {
        return Vec::new();
    }
    let transform = world_transform(data);
    let (vertices, indices) = model::model_vertices(&model, [64, 32], transform, &|name, base| {
        pose_rotation(data, name, base)
    });
    let base = EntityLayer {
        texture_path: piece.texture_path().to_string(),
        tint: piece.tint(),
        vertices,
        indices,
        item_atlas: false,
        emissive: false,
        energy_swirl: false,
        explosion: false,
        decal: false,
    };
    let mut out = Vec::with_capacity(2);
    // `HumanoidArmorLayer.renderTrim` : couche d'ornementation sur la même
    // géométrie, rendue après la pièce de base (teinte blanche).
    if let Some(trim) = piece.trim {
        let trim_path = trim.texture_path(piece.slot, piece.material);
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
    out
}

/// Reflet d'enchantement des pièces d'armure d'un stand
/// (`HumanoidArmorLayer.renderArmorPiece` → `RenderType.armorEntityGlint`,
/// échelle entité 0.16), sur la même géométrie monde que [`layers`]. Les
/// objets tenus ont leur propre maillage ([`glint_item_mesh`], échelle 8.0).
pub fn glint_mesh_with_layer(
    data: &ArmorStandRenderData,
    layer: u32,
) -> crate::render::entity::glint::GlintMesh {
    let mut mesh = crate::render::entity::glint::GlintMesh::default();
    if data.marker {
        return mesh;
    }
    let transform = world_transform(data);
    for piece in data.equipment.armor_layers() {
        if !piece.foil {
            continue;
        }
        let model = build_armor_model(piece.slot);
        if model.children.is_empty() {
            continue;
        }
        let (vertices, indices) =
            model::model_vertices(&model, [64, 32], transform, &|name, base| {
                pose_rotation(data, name, base)
            });
        mesh.append(&crate::render::entity::glint::mesh_from_entity_vertices(
            &vertices,
            &indices,
            layer,
            crate::render::entity::glint::GLINT_SCALE_ENTITY,
        ));
    }
    mesh
}

/// Reflet des objets tenus d'un stand (`ItemInHandLayer`, `scale = 8.0`).
/// Réutilise les sommets du modèle tenu ou, pour un bouclier, de la poignée,
/// de la plaque et de chaque motif (`BlockEntityWithoutLevelRenderer` passe
/// `hasFoil()` à chaque passe).
pub fn glint_item_mesh(
    data: &ArmorStandRenderData,
    layer: u32,
) -> crate::render::entity::glint::GlintMesh {
    let mut mesh = crate::render::entity::glint::GlintMesh::default();
    if data.marker {
        return mesh;
    }
    for (hand, item) in data.equipment.held_items() {
        if !item.foil {
            continue;
        }
        for layer_item in held_layers(data, hand, item) {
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

/// Toutes les couches d'un armor stand : modèle bois, armures puis items tenus.
///
/// Un stand invisible ne dessine pas le modèle de base mais conserve son
/// équipement (comportement Vanilla des entités invisibles).
pub fn layers(data: &ArmorStandRenderData) -> Vec<EntityLayer> {
    if data.marker {
        return Vec::new();
    }
    let mut out = Vec::new();
    let transform = world_transform(data);
    if !data.invisible {
        let model = build_model(data.show_arms, data.no_base_plate);
        let (vertices, indices) =
            model::model_vertices(&model, TEX_SIZE, transform, &|name, base| {
                pose_rotation(data, name, base)
            });
        out.push(EntityLayer {
            texture_path: WOOD_TEXTURE.to_string(),
            tint: [1.0; 4],
            vertices,
            indices,
            item_atlas: false,
            emissive: false,
            energy_swirl: false,
            explosion: false,
            decal: false,
        });
    }
    for piece in data.equipment.armor_layers() {
        out.extend(armor_layers(
            data,
            ArmorPiece::new(piece.material, piece.slot)
                .with_trim(piece.trim),
        ));
    }
    for (hand, item) in data.equipment.held_items() {
        out.extend(held_layers(data, hand, item));
    }
    if let Some(packed) = data.light {
        let block = crate::world::chunk::light::block_light_of(packed) as f32;
        let sky = crate::world::chunk::light::sky_light_of(packed) as f32;
        for layer in &mut out {
            for v in &mut layer.vertices {
                v.light = [block, sky];
            }
        }
    }
    out
}

/// Couches de toutes les instances, dans l'ordre.
pub fn all_layers(stands: &[ArmorStandRenderData]) -> Vec<EntityLayer> {
    let mut out = Vec::new();
    for stand in stands {
        out.extend(layers(stand));
    }
    out
}

/// Équipement de rendu depuis les piles moteur d'un stand (sans métadonnées).
pub fn equipment_from_stacks(armor: [ItemStack; 4], hands: [ItemStack; 2]) -> EntityEquipment {
    EntityEquipment::from_stacks(
        [
            (!armor[0].is_empty()).then_some(armor[0]),
            (!armor[1].is_empty()).then_some(armor[1]),
            (!armor[2].is_empty()).then_some(armor[2]),
            (!armor[3].is_empty()).then_some(armor[3]),
        ],
        [
            (!hands[0].is_empty()).then_some(hands[0]),
            (!hands[1].is_empty()).then_some(hands[1]),
        ],
    )
}

/// Équipement de rendu depuis l'équipement complet d'un stand : conserve la
/// `ItemMeta` de chaque emplacement (ornementation `Trim`, reflet des pièces
/// et objets enchantés, teinte cuir, bouclier décoré).
pub fn equipment_from_equipped(
    items: &crate::entity::mob::EquippedItems,
) -> EntityEquipment {
    use crate::render::entity::equipment::HeldItem;
    let armor = [
        (!items.feet.is_empty()).then_some(items.feet.stack),
        (!items.legs.is_empty()).then_some(items.legs.stack),
        (!items.chest.is_empty()).then_some(items.chest.stack),
        (!items.head.is_empty()).then_some(items.head.stack),
    ];
    // Même règle d'indexation que `EntityEquipment::from_stacks_with_meta` :
    // `(pieds, jambes, torse, tête)` dans l'ordre `ArmorItems`.
    let armor_meta = [
        (armor[0], items.feet.meta.as_ref()),
        (armor[1], items.legs.meta.as_ref()),
        (armor[2], items.chest.meta.as_ref()),
        (armor[3], items.head.meta.as_ref()),
    ];
    let mut equipment = EntityEquipment::from_stacks_with_meta(
        armor_meta,
        [
            (!items.main_hand.is_empty()).then_some(items.main_hand.stack),
            (!items.off_hand.is_empty()).then_some(items.off_hand.stack),
        ],
    );
    equipment.main_hand = if items.main_hand.is_empty() {
        HeldItem::default()
    } else {
        HeldItem::from_stack_with_meta(items.main_hand.stack, items.main_hand.meta.as_ref())
    };
    equipment.off_hand = if items.off_hand.is_empty() {
        HeldItem::default()
    } else {
        HeldItem::from_stack_with_meta(items.off_hand.stack, items.off_hand.meta.as_ref())
    };
    equipment
}

#[cfg(test)]
mod tests {
    use super::*;

    fn data() -> ArmorStandRenderData {
        ArmorStandRenderData {
            position: [0.0, 64.0, 0.0],
            yaw: 90.0,
            wobble_degrees: 0.0,
            small: false,
            show_arms: true,
            no_base_plate: false,
            invisible: false,
            marker: false,
            poses: [
                Rotations::ZERO,
                Rotations::ZERO,
                Rotations::new(-10.0, 0.0, -10.0),
                Rotations::new(-15.0, 0.0, 10.0),
                Rotations::new(-1.0, 0.0, -1.0),
                Rotations::new(1.0, 0.0, 1.0),
            ],
            equipment: EntityEquipment::default(),
            light: None,
        }
    }

    #[test]
    fn geometrie_modele_vanilla() {
        // 10 cubes : tête, corps, 2 bras, 2 jambes, 2 sticks, épaules, plaque.
        let model = build_model(true, false);
        assert_eq!(model.children.len(), 10);
        let cubes: usize = model
            .children
            .iter()
            .map(|(_, child)| child.cubes.len())
            .sum();
        assert_eq!(cubes, 10);
        // Sans bras ni plaque : 7 cubes.
        let model = build_model(false, true);
        let cubes: usize = model
            .children
            .iter()
            .map(|(_, child)| child.cubes.len())
            .sum();
        assert_eq!(cubes, 7);
    }

    #[test]
    fn sommets_modele_base_et_flags() {
        let base = layers(&data());
        assert_eq!(base.len(), 1);
        assert_eq!(base[0].texture_path, WOOD_TEXTURE);
        // 10 cubes × 6 faces × 4 sommets.
        assert_eq!(base[0].vertices.len(), 10 * 24);
        assert_eq!(base[0].indices.len(), 10 * 36);

        let no_arms = layers(&ArmorStandRenderData {
            show_arms: false,
            ..data()
        });
        assert_eq!(no_arms[0].vertices.len(), 8 * 24);
        let no_plate = layers(&ArmorStandRenderData {
            no_base_plate: true,
            ..data()
        });
        assert_eq!(no_plate[0].vertices.len(), 9 * 24);
    }

    #[test]
    fn marker_invisible_et_echelle() {
        let marker = layers(&ArmorStandRenderData {
            marker: true,
            ..data()
        });
        assert!(marker.is_empty(), "un marker n'est jamais rendu");
        let invisible = layers(&ArmorStandRenderData {
            invisible: true,
            ..data()
        });
        assert!(invisible.is_empty(), "sans équipement, aucune couche");

        let normal = layers(&data());
        let small = layers(&ArmorStandRenderData {
            small: true,
            ..data()
        });
        let (min_y, max_y) = bounds(&normal[0].vertices, 1);
        let (small_min, small_max) = bounds(&small[0].vertices, 1);
        assert!(
            (max_y - 64.0 - 1.875).abs() < 0.05,
            "hauteur {}",
            max_y - 64.0
        );
        assert!((small_max - 64.0 - 1.875 / 2.0).abs() < 0.05);
        assert!((min_y - 64.0).abs() < 0.05);
        assert!((small_min - 64.0).abs() < 0.05);
    }

    #[test]
    fn pose_tete_et_corps() {
        let mut d = data();
        d.poses[0] = Rotations::new(0.0, 90.0, 0.0);
        let l = layers(&d);
        // La géométrie tourne mais le nombre de sommets ne change pas.
        assert_eq!(l[0].vertices.len(), 10 * 24);
    }

    #[test]
    fn equipement_et_item_tenu_ajoutent_des_couches() {
        let helmet = ArmorPiece::new(
            crate::render::entity::equipment::ArmorMaterial::Iron,
            ArmorSlot::Helmet,
        );
        let mut d = data();
        d.equipment.helmet = Some(helmet);
        d.equipment.main_hand = HeldItem { item_id: 1, foil: false, ..HeldItem::default() };
        let l = layers(&d);
        // Base + casque (+ éventuel item si sa texture existe).
        assert!(l.len() >= 2);
        assert!(l
            .iter()
            .any(|layer| layer.texture_path.contains("armor/iron")));
        assert_eq!(l[0].vertices.len(), 10 * 24);
    }

    /// `equipment_from_equipped` propage `ItemMeta` : ornementation (couche de
    /// trim supplémentaire), reflet (maillage glint) et teinte cuir.
    #[test]
    fn equipement_meta_trim_et_reflet() {
        use crate::entity::mob::{EquippedItem, EquippedItems};
        use crate::inventory::ItemStack;
        use crate::minecraft_data::{ArmorTrim, ItemMeta};
        assert!(crate::minecraft_data::init(), "données Prismarine requises");

        let mut d = data();
        let mut equipment = EquippedItems::default();
        let mut helmet_meta = ItemMeta::new();
        assert!(helmet_meta.add("protection", 2));
        helmet_meta.trim = Some(ArmorTrim {
            pattern: "minecraft:coast".into(),
            material: "minecraft:gold".into(),
        });
        equipment.head = EquippedItem {
            stack: ItemStack::new_item(
                crate::minecraft_data::item_id_u16("iron_helmet").unwrap(),
                1,
            ),
            meta: Some(helmet_meta),
            raw: None,
            drop_chance: 0.085,
        };
        let mut boots_meta = ItemMeta::new();
        boots_meta.display_color = Some(0x00FF00);
        equipment.feet = EquippedItem {
            stack: ItemStack::new_item(
                crate::minecraft_data::item_id_u16("leather_boots").unwrap(),
                1,
            ),
            meta: Some(boots_meta),
            raw: None,
            drop_chance: 0.085,
        };
        equipment.main_hand = EquippedItem {
            stack: ItemStack::new_item(
                crate::minecraft_data::item_id_u16("stick").unwrap(),
                1,
            ),
            raw: None,
            ..EquippedItem::default()
        };
        d.equipment = equipment_from_equipped(&equipment);
        let helmet = d.equipment.helmet.expect("casque");
        assert!(helmet.foil, "Protection II → reflet");
        assert!(helmet.trim.is_some(), "trim porté par l'equipment");
        let l = layers(&d);
        assert!(
            l.iter().any(|layer| layer
                .texture_path
                .contains("trims/models/armor/coast_gold.png")),
            "couche de trim sur le casque : {l:?}"
        );
        let boots = d.equipment.boots.expect("bottes");
        assert!(boots.color.is_some(), "teinte cuir");
        // Maillages de reflet : casque + objets tenus foil, vides sans foil.
        let glint = glint_mesh_with_layer(&d, 0);
        assert!(!glint.vertices.is_empty() && !glint.indices.is_empty());
        let items = glint_item_mesh(&d, 1);
        assert!(items.vertices.is_empty(), "bâton non enchanté");
        d.equipment.main_hand.foil = true;
        let items = glint_item_mesh(&d, 1);
        assert!(!items.vertices.is_empty());
        assert_eq!(items.vertices.len(), 8, "objet tenu : modèle 3D deux faces");
        assert!(l.iter().any(|layer| layer.item_atlas && layer.vertices.len() == 8));
    }

    /// Bouclier tenu par un stand : `ShieldModel` 3D (poignée + plaque),
    /// motifs sur la plaque, rendu même sans bras, reflet par couche.
    #[test]
    fn bouclier_tendu_modele_3d_et_reflet() {
        use crate::entity::mob::{EquippedItem, EquippedItems};
        use crate::inventory::ItemStack;
        use crate::minecraft_data::ItemMeta;
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let shield = ItemStack::new_item(
            crate::minecraft_data::item_id_u16("shield").unwrap(),
            1,
        );

        // Bouclier uni : poignée + plaque (`entity/shield_base_nopattern`).
        let mut d = data();
        d.equipment.main_hand = HeldItem::from_stack(shield);
        let l = layers(&d);
        assert_eq!(l.len(), 3, "bois + poignée + plaque : {l:?}");
        let shield_layers: Vec<&EntityLayer> =
            l.iter().filter(|layer| !layer.item_atlas).collect();
        assert_eq!(shield_layers.len(), 3);
        for layer in &l[1..] {
            assert_eq!(
                layer.texture_path,
                crate::render::entity::models::shield::SHIELD_NO_PATTERN_TEXTURE
            );
            assert_eq!(layer.vertices.len(), 24);
            assert_eq!(layer.indices.len(), 36);
        }

        // Sans bras (`ShowArms=false`) : l'objet reste rendu, attaché au bras
        // masqué (`translateToHand` rétablit la pose).
        let mut no_arms = data();
        no_arms.show_arms = false;
        no_arms.equipment.main_hand = HeldItem::from_stack(shield);
        assert_eq!(layers(&no_arms).len(), 3);

        // Bouclier décoré + reflet : base `SHIELD_BASE` + motifs sur la plaque.
        let mut meta = ItemMeta {
            shield_base: Some(14),
            patterns: vec![crate::minecraft_data::BannerPatternInstance::new("cre", 15)],
            ..ItemMeta::default()
        };
        assert!(meta.add("unbreaking", 1));
        let mut equipment = EquippedItems::default();
        equipment.main_hand = EquippedItem {
            stack: shield,
            meta: Some(meta),
            raw: None,
            ..EquippedItem::default()
        };
        let mut d = data();
        d.equipment = equipment_from_equipped(&equipment);
        let l = layers(&d);
        // bois + poignée + plaque + base + motif `cre`.
        assert_eq!(l.len(), 5, "couches : {l:?}");
        assert_eq!(
            l[1].texture_path,
            crate::render::entity::models::shield::SHIELD_BASE_TEXTURE
        );
        assert!(l.iter().any(|layer| layer
            .texture_path
            .ends_with("textures/entity/shield/creeper.png")));
        let glint = glint_item_mesh(&d, 0);
        assert!(
            !glint.vertices.is_empty() && !glint.indices.is_empty(),
            "reflet du bouclier décoré"
        );
    }

    fn bounds(v: &[EntityVertex], axis: usize) -> (f32, f32) {
        let mut min = f32::INFINITY;
        let mut max = f32::NEG_INFINITY;
        for vertex in v {
            min = min.min(vertex.position[axis]);
            max = max.max(vertex.position[axis]);
        }
        (min, max)
    }
}
