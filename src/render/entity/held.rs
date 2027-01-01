// render/entity/held.rs — Couches d'objets portés spécifiques (Java 1.20.1).
//
// Portage des `RenderLayer` qui attachent l'objet en main à une partie précise
// du modèle plutôt qu'au pivot d'un bras humanoïde :
//   · `FoxHeldItemLayer` : objet dans la gueule du renard (tête posée,
//     `getHeadRollAngle`, lacet/tangage de tête, variante endormie et bébé) ;
//   · `PandaHoldsItemLayer` : bambou/gâteau tenu devant le panda assis non
//     effrayé (`sin(age × 0,6)` pendant le repas) ;
//   · `WitchItemLayer` sur `CrossedArmsItemLayer` : potion devant le nez (tête
//     + nez posés) ou objet croisé sur les bras ;
//   · `CrossedArmsItemLayer` des villageois et marchands errants ;
//   · `DolphinCarryingItemLayer` : objet porté devant le dauphin selon le
//     tangage (`getXRot`) ;
//   · `SnowGolemHeadLayer` : citrouille sculptée (`BlockRenderDispatcher.
//     renderSingleBlock` / `ItemDisplayContext.HEAD`) attachée à `head`,
//     masquée quand le golem est tondu (`Mob.variants.snow_golem_pumpkin`) ;
//   · `IronGolemFlowerLayer` : coquelicot dans `right_arm` pendant
//     `offerFlowerTick > 0` (`renderSingleBlock`).
//
// Les objets sont rendus avec le contexte `ItemDisplayContext.GROUND`
// (`display.ground` du modèle d'item, `item_ground_transform`) et la même
// géométrie `item/generated` 3D que le joueur et les mains des mobs
// (`equipment::generated_item_layer`).
//
// Écarts documentés :
//   · un `BlockItem` dont le modèle d'item est 3D (`item/<nom>` avec éléments
//     ou repli modèle de bloc) est rendu par [`super::equipment::block_item_layers`]
//     (une couche par texture, contexte `GROUND`) ; seuls les modèles plats
//     (`builtin/generated`, ex. torche) ou d'entité (`builtin/entity`, ex.
//     coffre) gardent l'icône plate de l'atlas d'objets ;
//   · `DolphinCarryingItemLayer` lit `getMainHandItem()` / `getOffhandItem()`
//     selon `getMainArm()` ; `Mob::render_visuals` croisant déjà les mains
//     d'un gaucher pour `ItemInHandLayer`, la sélection Java coïncide avec
//     `visuals.equipment.main_hand` dans les deux cas ;
//   · pour un dauphin bébé, le renderer Java n'applique pas d'échelle bébé
//     (`DolphinRenderer` n'a pas de `scale`), la couche suit donc `scale = 1`
//     comme la pile de pose Vanilla ;
//   · les blocs des golems passent par `block_state_layers` (modèle de
//     blockstate résolu, `ModelRotation` et `BlockFaceUV` compris) ; une
//     variante de blockstate tournée (`x`/`y` non nuls) n'est pas prise en
//     charge par ce helper, les états par défaut de `carved_pumpkin` et
//     `poppy` étant sans rotation.

use cgmath::{Matrix4, Rad, Transform};

use super::equipment::{
    generated_item_layer, item_ground_transform, layer_part_pivot_units, layer_part_transform,
    HeldItem,
};
use super::{EntityLayer, EntityRenderData, EntityVisualData, ModelKind};
use crate::render::entity::model::UNITS_PER_BLOCK;

fn is_baby(data: &EntityRenderData, visuals: &EntityVisualData) -> bool {
    visuals.animation.is_baby || (data.scale - 0.5).abs() < 1e-6
}

/// Pile de pose d'une couche : transformation `LivingEntityRenderer.render`
/// exacte (échelle globale du renderer, sans les groupes bébé du modèle ;
/// `VillagerRenderer`/`StriderRenderer` bébé appliquent leur 0.5 dans
/// `world_transform`). Conserve le retournement `Dinnerbone`/`Grumm`.
///
/// `_include_baby_scale` est conservé pour compatibilité : l'âge est
/// désormais entièrement porté par `data.scale` et `data.model`.
fn layer_base(
    data: &EntityRenderData,
    visuals: &EntityVisualData,
    _include_baby_scale: bool,
) -> Matrix4<f32> {
    if visuals.upside_down {
        super::model::world_transform_upside_down(data, visuals.upside_down_height)
    } else {
        super::model::world_transform(data)
    }
}

/// Objet de la main principale **d'origine** (`getMainHandItem`) : le rendu
/// des mobs gauchers a déjà croisé `main_hand`/`off_hand` dans
/// `Mob::render_visuals` pour `ItemInHandLayer`.
fn original_main_hand(visuals: &EntityVisualData) -> HeldItem {
    if visuals.animation.main_arm_right {
        visuals.equipment.main_hand
    } else {
        // Gaucher : `Mob::render_visuals` a échangé les mains, la main
        // principale d'origine est donc dans `off_hand`.
        visuals.equipment.off_hand
    }
}

fn ground_layers(transform: Matrix4<f32>, item: HeldItem) -> Vec<EntityLayer> {
    if item.is_empty() {
        return Vec::new();
    }
    let display = item_ground_transform(item.item_id);
    let full = transform * display.matrix(false);
    if let Some(block_id) = crate::minecraft_data::item_block_item_of(item.item_id) {
        if let Some(layers) =
            super::equipment::block_item_layers(block_id, full, [0.0, 15.0])
        {
            return layers;
        }
    }
    let Some((key, tint)) = item.icon() else {
        return Vec::new();
    };
    vec![generated_item_layer(full, key, tint)]
}

fn fox_layer(data: &EntityRenderData, visuals: &EntityVisualData) -> Vec<EntityLayer> {
    let item = original_main_hand(visuals);
    if item.is_empty() {
        return Vec::new();
    }
    let state = &visuals.animation;
    let baby = state.is_baby;
    let mut m = layer_base(data, visuals, false);
    if baby {
        // `FoxHeldItemLayer.render` : `scale(0.75)` puis
        // `translate(0, 0.5, 0.209375)`.
        m = m
            * Matrix4::from_scale(0.75)
            * Matrix4::from_translation(cgmath::vec3(0.0, 0.5, 0.209375));
    }
    let Some(pivot) = layer_part_pivot_units(data, state, "head") else {
        return Vec::new();
    };
    m = m * Matrix4::from_translation(cgmath::vec3(
        pivot[0] / UNITS_PER_BLOCK,
        pivot[1] / UNITS_PER_BLOCK,
        pivot[2] / UNITS_PER_BLOCK,
    ));
    m = m
        * Matrix4::from_angle_z(Rad(state.fox_head_roll_angle))
        * Matrix4::from_angle_y(Rad(data.head_yaw.to_radians()))
        * Matrix4::from_angle_x(Rad(data.head_pitch.to_radians()));
    let sleeping = state.sleeping;
    if baby {
        if sleeping {
            m = m * Matrix4::from_translation(cgmath::vec3(0.4, 0.26, 0.15));
        } else {
            m = m * Matrix4::from_translation(cgmath::vec3(0.06, 0.26, -0.5));
        }
    } else if sleeping {
        m = m * Matrix4::from_translation(cgmath::vec3(0.46, 0.26, 0.22));
    } else {
        m = m * Matrix4::from_translation(cgmath::vec3(0.06, 0.27, -0.5));
    }
    m = m * Matrix4::from_angle_x(Rad(std::f32::consts::FRAC_PI_2));
    if sleeping {
        m = m * Matrix4::from_angle_z(Rad(std::f32::consts::FRAC_PI_2));
    }
    ground_layers(m, item)
}

fn panda_layer(data: &EntityRenderData, visuals: &EntityVisualData) -> Vec<EntityLayer> {
    let state = &visuals.animation;
    if !state.sitting || state.panda_scared {
        return Vec::new();
    }
    let item = original_main_hand(visuals);
    if item.is_empty() {
        return Vec::new();
    }
    let age = state.age_in_ticks;
    let mut f = -0.6f32;
    let mut f1 = 1.4f32;
    if state.eating {
        f -= 0.2 * (age * 0.6).sin() + 0.2;
        f1 -= 0.09 * (age * 0.6).sin();
    }
    let m = layer_base(data, visuals, false)
        * Matrix4::from_translation(cgmath::vec3(0.1, f1, f));
    ground_layers(m, item)
}

fn crossed_arms_layer(
    data: &EntityRenderData,
    visuals: &EntityVisualData,
    item: HeldItem,
) -> Vec<EntityLayer> {
    if item.is_empty() {
        return Vec::new();
    }
    let m = layer_base(data, visuals, true)
        * Matrix4::from_translation(cgmath::vec3(0.0, 0.4, -0.4))
        * Matrix4::from_angle_x(Rad(std::f32::consts::PI));
    ground_layers(m, item)
}

fn witch_layer(data: &EntityRenderData, visuals: &EntityVisualData) -> Vec<EntityLayer> {
    let item = original_main_hand(visuals);
    if item.is_empty() {
        return Vec::new();
    }
    let state = &visuals.animation;
    let base = layer_base(data, visuals, true);
    let crossed = |mut m: Matrix4<f32>| {
        m = m
            * Matrix4::from_translation(cgmath::vec3(0.0, 0.4, -0.4))
            * Matrix4::from_angle_x(Rad(std::f32::consts::PI));
        ground_layers(m, item)
    };
    let is_potion =
        crate::minecraft_data::item_name_by_id(item.item_id as u32) == Some("potion");
    if !is_potion {
        return crossed(base);
    }
    // `WitchItemLayer.render` : `head.translateAndRotate` +
    // `nose.translateAndRotate` (le nez est enfant de la tête, la
    // transformation complète de `nose` inclut donc déjà `head`).
    let Some(nose) = layer_part_transform(base, data, state, "nose")
        .or_else(|| layer_part_transform(base, data, state, "head"))
    else {
        return Vec::new();
    };
    let m = nose
        * Matrix4::from_translation(cgmath::vec3(0.0625, 0.25, 0.0))
        * Matrix4::from_angle_z(Rad(std::f32::consts::PI))
        * Matrix4::from_angle_x(Rad(140.0f32.to_radians()))
        * Matrix4::from_angle_z(Rad(10.0f32.to_radians()))
        * Matrix4::from_translation(cgmath::vec3(0.0, -0.4, 0.4));
    crossed(m)
}

fn dolphin_layer(data: &EntityRenderData, visuals: &EntityVisualData) -> Vec<EntityLayer> {
    // `DolphinCarryingItemLayer` : `flag = getMainArm() == RIGHT` puis
    // `flag ? getMainHandItem() : getOffhandItem()` ; avec les mains croisées
    // de `Mob::render_visuals`, c'est `equipment.main_hand` dans les deux cas.
    let item = visuals.equipment.main_hand;
    if item.is_empty() {
        return Vec::new();
    }
    let x_rot = data.head_pitch;
    let f2 = x_rot.abs() / 60.0;
    let offset = if x_rot < 0.0 {
        cgmath::vec3(0.0, 1.0 - f2 * 0.5, -1.0 + f2 * 0.5)
    } else {
        cgmath::vec3(0.0, 1.0 + f2 * 0.8, -1.0 + f2 * 0.2)
    };
    let m = layer_base(data, visuals, false) * Matrix4::from_translation(offset);
    ground_layers(m, item)
}

/// `SnowGolemHeadLayer` : citrouille sculptée sur la tête du golem de neige
/// (`SnowGolem.hasPumpkin()`), rendue comme bloc (`renderSingleBlock` avec le
/// contexte `ItemDisplayContext.HEAD` : `T(0, -0.34375, 0) · Ry(180°) ·
/// S(0.625, -0.625, -0.625)` après la pose de `head`).
fn snow_golem_head_layer(data: &EntityRenderData, visuals: &EntityVisualData) -> Vec<EntityLayer> {
    if visuals.snow_golem_pumpkin_removed {
        return Vec::new();
    }
    let Some(block_id) = crate::minecraft_data::id_by_name("carved_pumpkin") else {
        return Vec::new();
    };
    let base = layer_base(data, visuals, false);
    let Some(head) = layer_part_transform(base, data, &visuals.animation, "head") else {
        return Vec::new();
    };
    let m = head
        * Matrix4::from_translation(cgmath::vec3(0.0, -0.34375, 0.0))
        * Matrix4::from_angle_y(Rad(std::f32::consts::PI))
        * Matrix4::from_nonuniform_scale(0.625, -0.625, -0.625);
    let state = crate::world::block::default_state(block_id);
    super::equipment::block_state_layers(block_id, state, m, [0.0, 15.0]).unwrap_or_default()
}

/// `IronGolemFlowerLayer` : coquelicot dans la main droite tendue pendant
/// `offerFlowerTick > 0` (`T(-1.1875, 1.0625, -0.9375) · T(0.5, 0.5, 0.5) ·
/// S(0.5) · Rx(-90°)` après la pose de `rightArm`, puis `renderSingleBlock`).
fn iron_golem_flower_layer(
    data: &EntityRenderData,
    visuals: &EntityVisualData,
) -> Vec<EntityLayer> {
    if visuals.animation.iron_golem_offer_flower_tick <= 0.0 {
        return Vec::new();
    }
    let Some(block_id) = crate::minecraft_data::id_by_name("poppy") else {
        return Vec::new();
    };
    let base = layer_base(data, visuals, false);
    let Some(arm) = layer_part_transform(base, data, &visuals.animation, "right_arm") else {
        return Vec::new();
    };
    let m = arm
        * Matrix4::from_translation(cgmath::vec3(-1.1875, 1.0625, -0.9375))
        * Matrix4::from_translation(cgmath::vec3(0.5, 0.5, 0.5))
        * Matrix4::from_scale(0.5)
        * Matrix4::from_angle_x(Rad(-std::f32::consts::FRAC_PI_2));
    let state = crate::world::block::default_state(block_id);
    super::equipment::block_state_layers(block_id, state, m, [0.0, 15.0]).unwrap_or_default()
}

/// Couches tenues spécifiques d'une entité, dans l'ordre d'ajout Vanilla
/// (`RenderLayer` après le modèle de base et l'équipement).
pub fn special_held_layers(
    data: &EntityRenderData,
    visuals: &EntityVisualData,
) -> Vec<EntityLayer> {
    match data.model {
        ModelKind::Fox => fox_layer(data, visuals),
        ModelKind::Panda => panda_layer(data, visuals),
        ModelKind::Witch => witch_layer(data, visuals),
        ModelKind::Villager | ModelKind::WanderingTrader => {
            crossed_arms_layer(data, visuals, original_main_hand(visuals))
        }
        ModelKind::Dolphin => dolphin_layer(data, visuals),
        ModelKind::SnowGolem => snow_golem_head_layer(data, visuals),
        ModelKind::IronGolem => iron_golem_flower_layer(data, visuals),
        _ => Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::entity::equipment::{EquipmentHand, HeldItem};
    use crate::render::entity::EntityEquipment;
    use crate::render::entity::EntityAnimationState;

    fn item(name: &str) -> HeldItem {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let id = crate::minecraft_data::item_id_by_name(name).unwrap() as u16;
        HeldItem::from_stack(crate::inventory::ItemStack::new_item(id, 1))
    }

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

    fn visuals(main: HeldItem) -> EntityVisualData {
        EntityVisualData {
            equipment: EntityEquipment {
                main_hand: main,
                ..EntityEquipment::default()
            },
            ..EntityVisualData::default()
        }
    }

    fn center(layer: &EntityLayer) -> cgmath::Vector3<f32> {
        let mut sum = cgmath::Vector3::new(0.0, 0.0, 0.0);
        for v in &layer.vertices {
            sum += cgmath::vec3(v.position[0], v.position[1], v.position[2]);
        }
        sum / layer.vertices.len() as f32
    }

    #[test]
    fn renard_porte_le_poisson_devant_la_gueule_et_variante_endormie() {
        let d = data(ModelKind::Fox);
        let berry = item("sweet_berries");
        let mut v = visuals(berry);
        let awake = special_held_layers(&d, &v);
        assert_eq!(awake.len(), 1);
        let c = center(&awake[0]);
        // Repère du moteur : yaw 0 regarde +Z (`world_transform` =
        // `Ry(180°) · S(-1,-1,1)`), la tête du renard est à ~0,5 bloc et
        // l'objet est devant la gueule (z > 0).
        assert!(c.z > 0.3, "objet devant la tête : {c:?}");
        assert!(c.y > 0.0 && c.y < 1.0, "objet à hauteur de gueule : {c:?}");

        v.animation.sleeping = true;
        let sleeping = special_held_layers(&d, &v);
        assert_eq!(sleeping.len(), 1);
        let cs = center(&sleeping[0]);
        assert!((cs.x - c.x - 0.4).abs() < 0.1, "décalage endormi : {cs:?} vs {c:?}");
        // Endormi : `Rx(90°)` puis `Rz(90°)` couchent l'objet sur le côté.
        assert!(cs.y < c.y && cs.z < c.z, "orientation endormie : {cs:?} vs {c:?}");
    }

    #[test]
    fn renard_bebe_applique_echelle_et_decalage() {
        let mut d = data(ModelKind::Fox);
        d.scale = 0.5;
        let mut v = visuals(item("sweet_berries"));
        v.animation.is_baby = true;
        let layer = &special_held_layers(&d, &v)[0];
        let c = center(layer);
        // Bébé : échelle 0.75 appliquée à la tête (`scale(0.75)` puis
        // `translate(0, 0.5, 0.209375)`), objet devant la gueule.
        assert!(c.z > 0.15 && c.z < 0.5, "{c:?}");
        assert!(c.y > 0.0 && c.y < 0.6, "{c:?}");
    }

    #[test]
    fn panda_assi_et_effraye() {
        let d = data(ModelKind::Panda);
        let bamboo = item("bamboo");
        let mut v = visuals(bamboo);
        // Debout : aucun objet.
        assert!(special_held_layers(&d, &v).is_empty());
        v.animation.sitting = true;
        let sitting = special_held_layers(&d, &v);
        assert_eq!(sitting.len(), 1);
        let c = center(&sitting[0]);
        // `translate(0.1, 1.4, -0.6)` dans le repère du modèle (y vers le bas,
        // avant −Z → +Z monde) : devant le ventre assis.
        assert!(c.y > 0.0 && c.y < 0.5, "devant le ventre assis : {c:?}");
        assert!(c.z > 0.4, "{c:?}");
        // Effrayé : masqué.
        v.animation.panda_scared = true;
        assert!(special_held_layers(&d, &v).is_empty());
        // Mange : oscillation du repas.
        v.animation.panda_scared = false;
        v.animation.eating = true;
        v.animation.age_in_ticks = 2.0;
        let eating = special_held_layers(&d, &v);
        assert_eq!(eating.len(), 1);
        assert_ne!(center(&eating[0]), c);
    }

    #[test]
    fn sorciere_potion_devant_le_nez_et_objet_croise() {
        let d = data(ModelKind::Witch);
        let potion = item("potion");
        let v = visuals(potion);
        let layers = special_held_layers(&d, &v);
        assert_eq!(layers.len(), 1);
        let c = center(&layers[0]);
        // Devant le nez de la sorcière (tête pivot 0, nez décalé vers −z
        // modèle → +z monde), à hauteur de visage (~1,5 bloc).
        assert!(c.z > 0.0, "potion devant le visage : {c:?}");
        assert!(c.y > 1.0, "{c:?}");

        let sword = item("diamond_sword");
        let v2 = visuals(sword);
        let crossed = special_held_layers(&d, &v2);
        assert_eq!(crossed.len(), 1);
        let cc = center(&crossed[0]);
        // Bras croisés : `translate(0, 0.4, -0.4)` dans le repère du modèle
        // (y vers le bas → monde y ≈ 1.5 − 0.4×0.9375 = 1.1, avant +Z), puis
        // `Rx(180°)`.
        assert!((cc.y - 1.1).abs() < 0.15, "{cc:?}");
        assert!(cc.z > 0.1, "{cc:?}");
        assert!(crossed[0].item_atlas);
        assert_eq!(crossed[0].vertices.len(), 8);
        assert_eq!(crossed[0].indices.len(), 24);
    }

    #[test]
    fn villageois_et_marchand_objets_croises_et_main_gauchère() {
        for kind in [ModelKind::Villager, ModelKind::WanderingTrader] {
            let d = data(kind);
            let emerald = item("emerald");
            let v = visuals(emerald);
            let layers = special_held_layers(&d, &v);
            assert_eq!(layers.len(), 1, "{kind:?}");
            // Bébé villageois : `VillagerRenderer.scale` fait `0.9375 × 0.5`.
            // Bébé marchand errant : `WanderingTraderRenderer.scale` reste
            // `0.9375` (aucun test `isBaby()`), donc même hauteur que l'adulte.
            let mut db = d;
            db.scale = 0.5;
            let mut vb = visuals(emerald);
            vb.animation.is_baby = true;
            let baby = special_held_layers(&db, &vb);
            assert_eq!(baby.len(), 1);
            if kind == ModelKind::Villager {
                assert!(center(&baby[0]).y < center(&layers[0]).y);
            } else {
                assert!(
                    (center(&baby[0]).y - center(&layers[0]).y).abs() < 1e-5,
                    "marchand errant : pas d'échelle bébé globale"
                );
            }
        }
        // Gaucher : `render_visuals` a croisé les mains ; l'objet d'origine en
        // main principale est dans `off_hand`.
        let d = data(ModelKind::Villager);
        let v = EntityVisualData {
            equipment: EntityEquipment {
                main_hand: HeldItem::default(),
                off_hand: item("emerald"),
                ..EntityEquipment::default()
            },
            animation: EntityAnimationState {
                main_arm_right: false,
                ..EntityAnimationState::default()
            },
            ..EntityVisualData::default()
        };
        let layer = &special_held_layers(&d, &v)[0];
        assert_eq!(
            crate::minecraft_data::item_name_by_id(
                // L'icône provient de `off_hand` (main principale réelle).
                item("emerald").item_id as u32
            ),
            Some("emerald")
        );
        assert!(!layer.vertices.is_empty());
    }

    #[test]
    fn dauphin_porte_l_objet_selon_le_tangage() {
        let mut d = data(ModelKind::Dolphin);
        let fish = item("cod");
        let v = visuals(fish);
        let level = special_held_layers(&d, &v);
        assert_eq!(level.len(), 1);
        let c = center(&level[0]);
        // Tangage 0 : translate(0, 1.0, -1.0) dans le modèle → y ≈ 0,5, z ≈ +1.
        assert!((c.y - 0.5).abs() < 0.3, "{c:?}");
        assert!(c.z > 0.7, "{c:?}");
        // Tangage négatif (`getXRot < 0`) : y monte, z recule.
        d.head_pitch = -30.0;
        let up = center(&special_held_layers(&d, &v)[0]);
        assert!(up.y > c.y, "{up:?} vs {c:?}");
        assert!(up.z < c.z, "{up:?} vs {c:?}");
        // Tangage positif : y redescend, z avance.
        d.head_pitch = 30.0;
        let down = center(&special_held_layers(&d, &v)[0]);
        assert!(down.y < up.y, "{down:?} vs {up:?}");
        assert!(down.z > up.z, "{down:?} vs {up:?}");
    }

    #[test]
    fn aucune_couche_pour_les_autres_familles() {
        let d = data(ModelKind::Zombie);
        let v = visuals(item("diamond_sword"));
        assert!(special_held_layers(&d, &v).is_empty());
        // Main vide : rien non plus.
        let empty = visuals(HeldItem::default());
        assert!(special_held_layers(&data(ModelKind::Fox), &empty).is_empty());
    }

    /// `SnowGolemHeadLayer` : citrouille sculptée sur la tête, masquée après
    /// tonte (`snow_golem_pumpkin_removed`) ; `IronGolemFlowerLayer` :
    /// coquelicot dans la main droite seulement si `offerFlowerTick > 0`.
    #[test]
    fn golem_de_neige_citrouille_et_golem_de_fer_fleur() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let snow = data(ModelKind::SnowGolem);
        let layers = special_held_layers(&snow, &EntityVisualData::default());
        assert_eq!(layers.len(), 3, "trois textures de la citrouille");
        let paths: std::collections::BTreeSet<&str> =
            layers.iter().map(|l| l.texture_path.as_str()).collect();
        assert!(paths.contains("minecraft_textures_block_carved_pumpkin"));
        assert!(paths.contains("minecraft_textures_block_pumpkin_side"));
        assert!(paths.contains("minecraft_textures_block_pumpkin_top"));
        assert!(layers.iter().all(|l| l.item_atlas && !l.vertices.is_empty()));
        for layer in &layers {
            let c = center(layer);
            assert!(c.y > 0.5 && c.y < 3.0, "citrouille sur la tête : {c:?}");
            assert!(c.x.abs() < 1.0 && c.z.abs() < 1.0, "{c:?}");
        }
        let mut gone = EntityVisualData::default();
        gone.snow_golem_pumpkin_removed = true;
        assert!(special_held_layers(&snow, &gone).is_empty());

        let iron = data(ModelKind::IronGolem);
        assert!(special_held_layers(&iron, &EntityVisualData::default()).is_empty());
        let mut offer = EntityVisualData::default();
        offer.animation.iron_golem_offer_flower_tick = 12.0;
        let flower = special_held_layers(&iron, &offer);
        assert_eq!(flower.len(), 1);
        assert!(flower[0].item_atlas);
        assert_eq!(flower[0].texture_path, "minecraft_textures_block_poppy");
        assert_eq!(flower[0].vertices.len(), 16, "2 boîtes croisées × 2 faces");
        assert_eq!(flower[0].indices.len(), 24);
        // Le coquelicot suit le bras droit (position proche du golem, pas à
        // l'origine lorsqu'il est placé ailleurs).
        let moved = EntityRenderData {
            position: [10.0, 0.0, 0.0],
            ..data(ModelKind::IronGolem)
        };
        let m = center(&special_held_layers(&moved, &offer)[0]);
        assert!((m.x - 10.0).abs() < 2.0, "fleur attachée au golem : {m:?}");
    }

    /// Un `BlockItem` porté hors main (panda assis) rend son modèle de bloc 3D
    /// (icône d'atlas remplacée par les textures du bloc, 24 sommets).
    #[test]
    fn panda_assis_porte_un_bloc_en_modele_3d() {
        let d = data(ModelKind::Panda);
        let mut v = visuals(item("stone"));
        v.animation.sitting = true;
        let layers = special_held_layers(&d, &v);
        assert_eq!(layers.len(), 1);
        assert!(layers[0].item_atlas);
        assert_eq!(layers[0].texture_path, "minecraft_textures_block_stone");
        assert_eq!(layers[0].vertices.len(), 24);
        assert_eq!(layers[0].indices.len(), 36);
        // L'icône plate reste le repli pour un modèle plat (`builtin/generated`).
        let mut v2 = visuals(item("torch"));
        v2.animation.sitting = true;
        let torch = special_held_layers(&d, &v2);
        assert_eq!(torch.len(), 1);
        assert_eq!(torch[0].vertices.len(), 8);
    }
}
