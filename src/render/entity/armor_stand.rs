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
// [`EntityLayer`] standard, dessinées par le chemin entités existant.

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
    let model = build_model(data.show_arms, data.no_base_plate);
    let world = world_transform(data);
    model.get(name).map(|part| {
        let base = part.rotation.map(f32::to_radians);
        part.local_transform_rotation(world, pose_rotation(data, name, base))
    })
}

/// Couche d'un objet tenu (`ItemInHandLayer`), attachée au bras posé.
fn held_layer(
    data: &ArmorStandRenderData,
    hand: EquipmentHand,
    item: HeldItem,
) -> Option<EntityLayer> {
    if !data.show_arms {
        return None;
    }
    let key = item.icon_key()?;
    let part_name = hand.part_name();
    let arm = part_local(data, part_name)?;
    let [ox, oy, oz] = hand.hand_offset();
    let arm = arm
        * Matrix4::from_translation(cgmath::vec3(
            ox / UNITS_PER_BLOCK,
            oy / UNITS_PER_BLOCK,
            oz / UNITS_PER_BLOCK,
        ));
    let transform = crate::render::entity::equipment::item_in_hand_transform(arm, hand);
    let half = 0.18_f32;
    let length = 0.42_f32;
    let corners = [
        [-half, 0.0, 0.0],
        [half, 0.0, 0.0],
        [half, length, 0.0],
        [-half, length, 0.0],
    ];
    let uvs = [[0.0, 1.0], [1.0, 1.0], [1.0, 0.0], [0.0, 0.0]];
    let mut vertices = Vec::with_capacity(4);
    for (corner, uv) in corners.iter().zip(uvs) {
        let p = transform.transform_point(Point3::new(corner[0], corner[1], corner[2]));
        vertices.push(EntityVertex {
            position: [p.x, p.y, p.z],
            uv,
            tint: [1.0; 4],
            light: [0.0, 15.0],
        });
    }
    Some(EntityLayer {
        texture_path: key,
        tint: [1.0; 4],
        vertices,
        indices: vec![0, 1, 2, 0, 2, 3],
        item_atlas: true,
    })
}

fn armor_layer(data: &ArmorStandRenderData, piece: ArmorPiece) -> Option<EntityLayer> {
    let model = build_armor_model(piece.slot);
    if model.children.is_empty() {
        return None;
    }
    let transform = world_transform(data);
    let (vertices, indices) = model::model_vertices(&model, [64, 32], transform, &|name, base| {
        pose_rotation(data, name, base)
    });
    Some(EntityLayer {
        texture_path: piece.texture_path().to_string(),
        tint: piece.tint(),
        vertices,
        indices,
        item_atlas: false,
    })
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
        });
    }
    for piece in data.equipment.armor_layers() {
        if let Some(layer) = armor_layer(data, ArmorPiece::new(piece.material, piece.slot)) {
            out.push(layer);
        }
    }
    for (hand, item) in data.equipment.held_items() {
        if let Some(layer) = held_layer(data, hand, item) {
            out.push(layer);
        }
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

/// Équipement de rendu depuis les piles moteur d'un stand.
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
