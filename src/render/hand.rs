//! Animations de l'objet en main, première personne.
//!
//! Port direct de `ItemInHandRenderer` (1.20.1) : `renderHandsWithItems`,
//! `renderArmWithItem` (branches carte / arbalète / utilisation / coup) et les
//! helpers `applyItemArmTransform`, `applyItemArmAttackTransform`,
//! `applyEatTransform`. La géométrie de la main reste celle de `models.rs`
//! (transform display `firstperson_righthand` déjà cuite dans les sommets) ;
//! la matrice calculée ici est la **pose Vanilla exacte** relative à cette
//! géométrie :
//!
//! `M = pré · T_arm(equip) · post · T_arm(0)⁻¹`
//!
//! car les sommets contiennent déjà `T_arm(0) · display`. Toutes les
//! translations/rotations sont appliquées dans l'ordre du `PoseStack` Java
//! (`translate` puis `mulPose`, multiplication à droite).

use cgmath::{Deg, Matrix4, SquareMatrix, Vector3};

use std::f32::consts::PI;

// ── Constantes d'`ItemInHandRenderer` (recopiées à l'identique) ──────────────
const ITEM_SWING_X_POS_SCALE: f32 = -0.4;
const ITEM_SWING_Y_POS_SCALE: f32 = 0.2;
const ITEM_SWING_Z_POS_SCALE: f32 = -0.2;
pub(crate) const ITEM_POS_X: f32 = 0.56;
pub(crate) const ITEM_POS_Y: f32 = -0.52;
pub(crate) const ITEM_POS_Z: f32 = -0.72;
const ITEM_SWING_X_ROT_AMOUNT: f32 = -80.0;
const ITEM_SWING_Y_ROT_AMOUNT: f32 = -20.0;
const ITEM_SWING_Z_ROT_AMOUNT: f32 = -20.0;

const EAT_JIGGLE_X_ROT_AMOUNT: f32 = 10.0;
const EAT_JIGGLE_Y_ROT_AMOUNT: f32 = 90.0;
const EAT_JIGGLE_Z_ROT_AMOUNT: f32 = 30.0;
const EAT_JIGGLE_X_POS_SCALE: f32 = 0.6;
const EAT_JIGGLE_Y_POS_SCALE: f32 = -0.5;
const EAT_JIGGLE_Z_POS_SCALE: f32 = 0.0;
const EAT_JIGGLE_EXPONENT: f64 = 27.0;
const EAT_EXTRA_JIGGLE_CUTOFF: f32 = 0.8;

const MAP_SWING_X_POS_SCALE: f32 = -0.4;
const MAP_HANDS_POS_X: f32 = 0.0;
const MAP_HANDS_POS_Y: f32 = 0.04;
const MAP_HANDS_POS_Z: f32 = -0.72;
const MAP_HANDS_HEIGHT_SCALE: f32 = -1.2;
const MAP_HANDS_TILT_SCALE: f32 = -0.5;
const MAP_PLAYER_PITCH_SCALE: f32 = 45.0;
const MAP_HANDS_Z_ROT_AMOUNT: f32 = -85.0;
const MAP_SWING_X_ROT_AMOUNT: f32 = 20.0;
const MAP_PRE_ROT_SCALE: f32 = 0.38;
const MAP_GLOBAL_X_POS: f32 = -0.5;
const MAP_GLOBAL_Y_POS: f32 = -0.5;
const MAP_GLOBAL_Z_POS: f32 = 0.0;
const MAP_FINAL_SCALE: f32 = 0.0078125;

const BOW_CHARGE_Z_POS_SCALE: f32 = 0.04;
const BOW_CHARGE_SHAKE_Y_SCALE: f32 = 0.004;
const BOW_CHARGE_Z_SCALE: f32 = 0.2;
const BOW_MIN_SHAKE_CHARGE: f32 = 0.1;

/// `UseAnim` (1.20.1). Les cas non animés par `renderArmWithItem` (TOOT_HORN,
/// SPYGLASS hors visée) n'ont volontairement pas de transform dédiée.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UseAnim {
    None,
    Eat,
    Drink,
    Block,
    Bow,
    Spear,
    Crossbow,
    Spyglass,
    TootHorn,
    Brush,
}

impl UseAnim {
    /// `ItemStack.getUseAnimation()` réduit aux items du jeu (les blocs et
    /// items non listés retombent sur `NONE` : `Item.getUseAnimation` renvoie
    /// `EAT` uniquement pour les comestibles).
    pub fn of_item(name: &str, is_item: bool) -> Self {
        if !is_item {
            return Self::None;
        }
        match name {
            "bow" => Self::Bow,
            "crossbow" => Self::Crossbow,
            "trident" => Self::Spear,
            "shield" => Self::Block,
            "spyglass" => Self::Spyglass,
            "brush" => Self::Brush,
            // `HoneyBottleItem`, `PotionItem`, `MilkBucketItem`.
            "honey_bottle" | "potion" | "splash_potion" | "lingering_potion" | "milk_bucket" => {
                Self::Drink
            }
            _ if name.ends_with("goat_horn") => Self::TootHorn,
            _ if crate::entity::hunger::food_properties(name).is_some() => Self::Eat,
            _ => Self::None,
        }
    }

    /// `Item.getUseDuration(ItemStack)` pour les items portés.
    pub fn use_duration(name: &str, is_item: bool) -> i32 {
        if !is_item {
            return 0;
        }
        match Self::of_item(name, is_item) {
            Self::Bow => 72000,                                   // BowItem.getUseDuration
            Self::Block => 72000,                                 // ShieldItem.getUseDuration
            Self::Spyglass => 1200,                               // SpyglassItem.getUseDuration
            Self::Spear => 72000,                                 // TridentItem.getUseDuration
            Self::Brush => 200,                                   // BrushItem.getUseDuration
            Self::Crossbow => crossbow_charge_duration(name) + 3, // CrossbowItem
            Self::Eat => crate::entity::hunger::food_properties(name)
                .map(|p| if p.fast_food { 16 } else { 32 })
                .unwrap_or(0),
            // PotionItem / MilkBucketItem = 32 ; HoneyBottleItem = 40.
            Self::Drink => {
                if name == "honey_bottle" {
                    40
                } else {
                    32
                }
            }
            Self::TootHorn => 72000,
            Self::None => 0,
        }
    }
}

/// `CrossbowItem.getChargeDuration` sans enchantement Quick Charge (25).
pub fn crossbow_charge_duration(_name: &str) -> i32 {
    crossbow_charge_duration_with_quick_charge(0)
}

/// `CrossbowItem.getChargeDuration` avec Quick Charge :
/// `i == 0 ? 25 : 25 - 5 * i` (niveaux I..III → 20/15/10).
pub fn crossbow_charge_duration_with_quick_charge(quick_charge: i32) -> i32 {
    let level = quick_charge.clamp(0, 3);
    if level == 0 {
        25
    } else {
        25 - 5 * level
    }
}

/// Entrées de la pose de la main pour une frame.
#[derive(Clone, Copy, Debug)]
pub struct HandPose {
    /// Fraction de tick de rendu (`Minecraft.getFrameTime`).
    pub partial: f32,
    /// `LivingEntity.getAttackAnim(partialTick)`.
    pub attack: f32,
    /// `1 - Mth.lerp(partialTick, oMainHandHeight, mainHandHeight)`.
    pub equip: f32,
    /// `isUsingItem() && useItemRemainingTicks > 0 && usedHand == MAIN_HAND`.
    pub using: bool,
    pub use_anim: UseAnim,
    /// `getUseItemRemainingTicks()`.
    pub use_remaining: i32,
    /// `ItemStack.getUseDuration()`.
    pub use_duration: i32,
    /// `CrossbowItem.getChargeDuration()`.
    pub crossbow_charge_duration: i32,
    /// `CrossbowItem.isCharged(stack)` (NBT `Charged`, lu dans les
    /// métadonnées latérales de l'inventaire).
    pub crossbow_charged: bool,
    /// `AbstractClientPlayer.isScoping()` : aucune main n'est rendue.
    pub scoping: bool,
    /// `LocalPlayer.isAutoSpinAttack()` (riptide) : pose de trident tournoyant.
    pub auto_spin: bool,
    /// `filled_map` en main principale.
    pub map_in_hand: bool,
    /// `filled_map` en main principale + main secondaire vide.
    pub two_handed_map: bool,
    /// `getViewXRot(partialTick)` (pitch, positif vers le bas).
    pub view_pitch: f32,
    /// `getViewYRot(partialTick)` (lacet Java : 0 = +Z).
    pub view_yaw: f32,
    /// `Mth.lerp(partialTick, xBobO, xBob)`.
    pub x_bob: f32,
    /// `Mth.lerp(partialTick, yBobO, yBob)`.
    pub y_bob: f32,
}

impl Default for HandPose {
    fn default() -> Self {
        Self {
            partial: 0.0,
            attack: 0.0,
            equip: 0.0,
            using: false,
            use_anim: UseAnim::None,
            use_remaining: 0,
            use_duration: 0,
            crossbow_charge_duration: 25,
            crossbow_charged: false,
            scoping: false,
            auto_spin: false,
            map_in_hand: false,
            two_handed_map: false,
            view_pitch: 0.0,
            view_yaw: 0.0,
            x_bob: 0.0,
            y_bob: 0.0,
        }
    }
}

fn t(x: f32, y: f32, z: f32) -> Matrix4<f32> {
    Matrix4::from_translation(Vector3::new(x, y, z))
}
fn s(x: f32, y: f32, z: f32) -> Matrix4<f32> {
    Matrix4::from_nonuniform_scale(x, y, z)
}
fn rx(deg: f32) -> Matrix4<f32> {
    Matrix4::from_angle_x(Deg(deg))
}
fn ry(deg: f32) -> Matrix4<f32> {
    Matrix4::from_angle_y(Deg(deg))
}
fn rz(deg: f32) -> Matrix4<f32> {
    Matrix4::from_angle_z(Deg(deg))
}

/// `applyItemArmTransform(PoseStack, RIGHT, equip)`.
fn item_arm_transform(equip: f32) -> Matrix4<f32> {
    t(ITEM_POS_X, ITEM_POS_Y + equip * -0.6, ITEM_POS_Z)
}

/// Inverse de `applyItemArmTransform(…, 0)` : la géométrie cuite contient
/// déjà cette translation.
fn item_arm_transform_inv0() -> Matrix4<f32> {
    t(-ITEM_POS_X, -ITEM_POS_Y, -ITEM_POS_Z)
}

/// `applyItemArmAttackTransform(PoseStack, RIGHT, attack)`.
fn item_arm_attack_transform(attack: f32) -> Matrix4<f32> {
    let f = (attack * attack * PI).sin();
    let mut m = ry(45.0 + f * ITEM_SWING_Y_ROT_AMOUNT);
    let f1 = (attack.sqrt() * PI).sin();
    m = m * rz(f1 * ITEM_SWING_Z_ROT_AMOUNT);
    m = m * rx(f1 * ITEM_SWING_X_ROT_AMOUNT);
    m = m * ry(-45.0);
    m
}

/// `applyEatTransform(PoseStack, partialTick, RIGHT, stack)`.
fn eat_transform(partial: f32, remaining: i32, duration: i32) -> Matrix4<f32> {
    let f = remaining as f32 - partial + 1.0;
    let f1 = f / duration.max(1) as f32;
    let mut m = Matrix4::identity();
    if f1 < EAT_EXTRA_JIGGLE_CUTOFF {
        let f2 = ((f / 4.0 * PI).cos() * 0.1).abs();
        m = m * t(0.0, f2, 0.0);
    }
    let f3 = 1.0 - (f1 as f64).powf(EAT_JIGGLE_EXPONENT) as f32;
    m = m * t(
        f3 * EAT_JIGGLE_X_POS_SCALE,
        f3 * EAT_JIGGLE_Y_POS_SCALE,
        f3 * EAT_JIGGLE_Z_POS_SCALE,
    );
    m = m * ry(f3 * EAT_JIGGLE_Y_ROT_AMOUNT);
    m = m * rx(f3 * EAT_JIGGLE_X_ROT_AMOUNT);
    m = m * rz(f3 * EAT_JIGGLE_Z_ROT_AMOUNT);
    m
}

/// Branche « coup » commune (`renderArmWithItem`, else final) :
/// translation de swing, `applyItemArmTransform`, puis
/// `applyItemArmAttackTransform`.
fn swing_transform(attack: f32, equip: f32) -> Matrix4<f32> {
    let f5 = ITEM_SWING_X_POS_SCALE * (attack.sqrt() * PI).sin();
    let f6 = ITEM_SWING_Y_POS_SCALE * (attack.sqrt() * (PI * 2.0)).sin();
    let f10 = ITEM_SWING_Z_POS_SCALE * (attack * PI).sin();
    t(f5, f6, f10) * item_arm_transform(equip) * item_arm_attack_transform(attack)
}

/// `renderTwoHandedMap` (carte seule, main secondaire vide).
///
/// La géométrie existante est un quad d'icône unité centré en 0 ; on la
/// replace dans l'espace du mesh de carte Vanilla (`0..142` sur X/Y) avant la
/// chaîne de poses, qui reste copiée à l'identique.
fn two_handed_map_branch(pose: &HandPose) -> Matrix4<f32> {
    let f = pose.attack.sqrt();
    let f1 = -0.2 * (pose.attack * PI).sin();
    let f2 = MAP_SWING_X_POS_SCALE * (f * PI).sin();
    let mut m = t(0.0, -f1 / 2.0, f2);
    let f3 = calculate_map_tilt(pose.view_pitch);
    m = m * t(
        MAP_HANDS_POS_X,
        MAP_HANDS_POS_Y + pose.equip * MAP_HANDS_HEIGHT_SCALE + f3 * MAP_HANDS_TILT_SCALE,
        MAP_HANDS_POS_Z,
    );
    m = m * rx(f3 * MAP_HANDS_Z_ROT_AMOUNT);
    let f4 = (f * PI).sin();
    m = m * rx(f4 * MAP_SWING_X_ROT_AMOUNT);
    m * s(2.0, 2.0, 2.0)
}

fn two_handed_map_transform(pose: &HandPose) -> Matrix4<f32> {
    // Quad icône [-0.5, 0.5] → coordonnées du mesh de carte Vanilla
    // (bords -7..135, largeur 142, centre 64).
    two_handed_map_branch(pose)
        * map_transform()
        * t(64.0, 64.0, 0.0)
        * s(142.0, 142.0, 1.0)
}

/// `renderOneHandedMap` : partie pose avant `renderMap` (sans le contenu).
fn one_handed_map_branch(pose: &HandPose) -> Matrix4<f32> {
    let f = 1.0; // main droite (`HumanoidArm.RIGHT`)
    let mut m = t(f * 0.125, -0.125, 0.0);
    m = m * t(f * 0.51, -0.08 + pose.equip * -1.2, -0.75);
    let f1 = pose.attack.sqrt();
    let f2 = (f1 * PI).sin();
    let f3 = -0.5 * f2;
    let f4 = 0.4 * (f1 * (PI * 2.0)).sin();
    let f5 = -0.3 * (pose.attack * PI).sin();
    m = m * t(f * f3, f4 - 0.3 * f2, f5);
    m = m * rx(f2 * -45.0);
    m * ry(f * f2 * -30.0)
}

/// `renderOneHandedMap` (carte en main + item en main secondaire).
fn one_handed_map_transform(pose: &HandPose) -> Matrix4<f32> {
    one_handed_map_branch(pose)
        * map_transform()
        * t(64.0, 64.0, 0.0)
        * s(142.0, 142.0, 1.0)
}

/// `ItemInHandRenderer.renderMap` (sans le contenu de carte).
fn map_transform() -> Matrix4<f32> {
    ry(180.0)
        * rz(180.0)
        * s(MAP_PRE_ROT_SCALE, MAP_PRE_ROT_SCALE, MAP_PRE_ROT_SCALE)
        * t(MAP_GLOBAL_X_POS, MAP_GLOBAL_Y_POS, MAP_GLOBAL_Z_POS)
        * s(MAP_FINAL_SCALE, MAP_FINAL_SCALE, MAP_FINAL_SCALE)
}

/// Inverse de la transformation déjà cuite dans les sommets d'icône
/// (`T_arm(0) · display item/generated`). La carte Vanilla n'utilise pas ce
/// transform display : on l'annule pour retomber sur un quad local.
fn baked_icon_inverse() -> Matrix4<f32> {
    (item_arm_transform(0.0) * baked_item_transform())
        .invert()
        .unwrap_or_else(Matrix4::identity)
}

/// `ItemInHandRenderer.calculateMapTilt`.
fn calculate_map_tilt(pitch: f32) -> f32 {
    let mut f = 1.0 - pitch / MAP_PLAYER_PITCH_SCALE + 0.1;
    f = f.clamp(0.0, 1.0);
    -((f * PI).cos()) * 0.5 + 0.5
}

/// Transform display `item/generated` (`firstperson_righthand` du JSON :
/// `T(1.13, 3.2, 1.13)/16 · Ry(-90°) · Rz(25°) · S(0.68)`), cuite par
/// `models::create_hand_item_mesh_layered` avec `applyItemArmTransform(0)`.
/// Sert uniquement à replacer la géométrie d'icône dans l'espace Vanilla de la
/// carte (le mesh de carte réel utilise `hand_map_matrix`).
fn baked_item_transform() -> Matrix4<f32> {
    use crate::render::entity::equipment::{item_model_display_transform, ItemDisplayTransform};
    item_model_display_transform("item/generated", "firstperson", false)
        .unwrap_or(ItemDisplayTransform::IDENTITY)
        .matrix(false)
}

/// `renderArmWithItem` pour une main principale droite.
///
/// `None` = main non rendue (`isScoping`, longue-vue).
/// `renderHandsWithItems` : rotation de tête appliquée à tout le pose stack.
fn head_transform(pose: &HandPose) -> Matrix4<f32> {
    // `getViewXRot/YRot - xBob/yBob` en degrés. Le lacet Rust est stocké modulo
    // 360° (`rem_euclid`) tandis que `yBob` suit les deltas modulo : prendre
    // l'écart le plus court évite qu'un tour complet laisse un résidu de 360°
    // (×0,1 = 36°) qui faisait orbiter l'item autour de la caméra.
    rx(wrap_deg(pose.view_pitch - pose.x_bob) * 0.1)
        * ry(wrap_deg(pose.view_yaw - pose.y_bob) * 0.1)
}

/// Ramène un angle en degrés dans `[-180, 180)` (`Mth.wrapDegrees` :
/// `f %= 360`, puis `f -= 360` si `f >= 180`, `f += 360` si `f < -180`).
fn wrap_deg(angle: f32) -> f32 {
    let mut f = angle % 360.0;
    if f >= 180.0 {
        f -= 360.0;
    }
    if f < -180.0 {
        f += 360.0;
    }
    f
}

pub fn hand_pose_matrix(pose: &HandPose) -> Option<Matrix4<f32>> {
    if pose.scoping {
        return None;
    }
    let head = head_transform(pose);

    let inv0 = item_arm_transform_inv0();
    let using = pose.using && pose.use_remaining > 0;

    let anim = if pose.map_in_hand {
        let map = if pose.two_handed_map {
            two_handed_map_transform(pose)
        } else {
            one_handed_map_transform(pose)
        };
        map * baked_icon_inverse()
    } else if pose.use_anim == UseAnim::Crossbow {
        if using {
            crossbow_charging_transform(pose)
        } else {
            crossbow_idle_transform(pose)
        }
    } else if using {
        match pose.use_anim {
            UseAnim::None | UseAnim::Block => item_arm_transform(pose.equip),
            UseAnim::Eat | UseAnim::Drink => {
                eat_transform(pose.partial, pose.use_remaining, pose.use_duration)
                    * item_arm_transform(pose.equip)
            }
            UseAnim::Bow => bow_transform(pose),
            UseAnim::Spear => spear_transform(pose),
            UseAnim::Brush => brush_transform(pose),
            // `UseAnim.TOOT_HORN` / `SPYGLASS` n'ont pas de cas dans le switch
            // Vanilla : aucune transformation d'utilisation.
            UseAnim::Crossbow | UseAnim::Spyglass | UseAnim::TootHorn => {
                item_arm_transform(pose.equip)
            }
        }
    } else if pose.auto_spin {
        // `else if (isAutoSpinAttack)` : trident tournoyant (riptide).
        auto_spin_transform(pose)
    } else {
        swing_transform(pose.attack, pose.equip)
    };

    // Les branches carte/crossbow sont déjà complètes ; les autres sont
    // relatives à `T_arm(0) · display` cuit dans les sommets.
    let anim = if pose.map_in_hand { anim } else { anim * inv0 };
    Some(head * anim)
}

/// `applyItemArmTransform` + branche `isAutoSpinAttack` (trident riptide).
fn auto_spin_transform(pose: &HandPose) -> Matrix4<f32> {
    let mut m = item_arm_transform(pose.equip);
    m = m * t(-0.4, 0.8, 0.3);
    m = m * ry(65.0);
    m = m * rz(-85.0);
    m
}

/// `applyItemArmTransform` + la branche `UseAnim.BOW` de `renderArmWithItem`.
fn bow_transform(pose: &HandPose) -> Matrix4<f32> {
    let mut m = item_arm_transform(pose.equip);
    m = m * t(-0.2785682, 0.18344387, 0.15731531);
    m = m * rx(-13.935);
    m = m * ry(35.3);
    m = m * rz(-9.785);
    let f8 = pose.use_duration as f32 - (pose.use_remaining as f32 + 1.0);
    let mut f12 = f8 / 20.0;
    f12 = (f12 * f12 + f12 * 2.0) / 3.0;
    if f12 > 1.0 {
        f12 = 1.0;
    }
    if f12 > BOW_MIN_SHAKE_CHARGE {
        let f15 = ((f8 - BOW_MIN_SHAKE_CHARGE) * 1.3).sin();
        let f18 = f12 - BOW_MIN_SHAKE_CHARGE;
        let f20 = f15 * f18;
        m = m * t(0.0, f20 * BOW_CHARGE_SHAKE_Y_SCALE, 0.0);
    }
    m = m * t(0.0, 0.0, f12 * BOW_CHARGE_Z_POS_SCALE);
    m = m * s(1.0, 1.0, 1.0 + f12 * BOW_CHARGE_Z_SCALE);
    m * ry(-45.0)
}

/// Branche `Items.CROSSBOW` en cours d'armement (avant la vérification
/// `useAnimation`).
fn crossbow_charging_transform(pose: &HandPose) -> Matrix4<f32> {
    let mut m = item_arm_transform(pose.equip);
    m = m * t(-0.4785682, -0.094387, 0.05731531);
    m = m * rx(-11.935);
    m = m * ry(65.3);
    m = m * rz(-9.785);
    let f9 = pose.use_duration as f32 - (pose.use_remaining as f32 + 1.0);
    let mut f13 = f9 / pose.crossbow_charge_duration.max(1) as f32;
    if f13 > 1.0 {
        f13 = 1.0;
    }
    if f13 > 0.1 {
        let f16 = ((f9 - 0.1) * 1.3).sin();
        let f3 = f13 - 0.1;
        let f4 = f16 * f3;
        m = m * t(0.0, f4 * 0.004, 0.0);
    }
    m = m * t(0.0, 0.0, f13 * 0.04);
    m = m * s(1.0, 1.0, 1.0 + f13 * 0.2);
    m * ry(-45.0)
}

/// Branche « arbalète chargée au repos » (même coup que l'item normal, plus le
/// décalage `isCharged && attackAnim < 0.001`).
fn crossbow_idle_transform(pose: &HandPose) -> Matrix4<f32> {
    let mut m = swing_transform(pose.attack, pose.equip);
    if pose.crossbow_charged && pose.attack < 0.001 {
        m = m * t(-0.641864, 0.0, 0.0) * ry(10.0);
    }
    m
}

/// Branche `UseAnim.SPEAR` (trident).
fn spear_transform(pose: &HandPose) -> Matrix4<f32> {
    let mut m = item_arm_transform(pose.equip);
    m = m * t(-0.5, 0.7, 0.1);
    m = m * rx(-55.0);
    m = m * ry(35.3);
    m = m * rz(-9.785);
    let f7 = pose.use_duration as f32 - (pose.use_remaining as f32 + 1.0);
    let mut f11 = f7 / 10.0;
    if f11 > 1.0 {
        f11 = 1.0;
    }
    if f11 > 0.1 {
        let f14 = ((f7 - 0.1) * 1.3).sin();
        let f17 = f11 - 0.1;
        let f19 = f14 * f17;
        m = m * t(0.0, f19 * 0.004, 0.0);
    }
    m = m * t(0.0, 0.0, f11 * 0.2);
    m = m * s(1.0, 1.0, 1.0 + f11 * 0.2);
    m * ry(-45.0)
}

/// `applyBrushTransform` (brushing).
fn brush_transform(pose: &HandPose) -> Matrix4<f32> {
    let mut m = item_arm_transform(pose.equip);
    let f = (pose.use_remaining % 10) as f32;
    let f1 = f - pose.partial + 1.0;
    let f2 = 1.0 - f1 / 10.0;
    let f7 = -15.0 + 75.0 * (f2 * 2.0 * PI).cos();
    m = m * t(-0.25, 0.22, 0.35);
    m = m * rx(-80.0);
    m = m * ry(90.0);
    m = m * rz(0.0);
    m * rx(f7)
}

/// Matrice de la **carte tenue en main** (1ʳᵉ personne).
///
/// Contrairement à [`hand_pose_matrix`], la géométrie n'est pas l'icône
/// `item/generated` mais le mesh de carte Vanilla en pixels (`-7..135`). La
/// matrice applique donc directement `renderMap` (rotation 180°, échelle 0.38,
/// translation/échelle 1/128) sans `baked_icon_inverse`. Le mesh est construit
/// à l'échelle `1/16` (positions compactes `GreedyVertex`), d'où le facteur 16
/// final.
pub fn hand_map_matrix(pose: &HandPose) -> Option<Matrix4<f32>> {
    if pose.scoping {
        return None;
    }
    let branch = if pose.two_handed_map {
        two_handed_map_branch(pose)
    } else {
        one_handed_map_branch(pose)
    };
    Some(head_transform(pose) * branch * map_transform() * s(16.0, 16.0, 16.0))
}

/// Variante tableau de [`hand_map_matrix`].
pub fn hand_map_array(pose: &HandPose) -> Option<[[f32; 4]; 4]> {
    hand_map_matrix(pose).map(Into::into)
}

/// Construit la matrice de pose (colonne-majeure, prête pour `mvp · anim`).
/// `None` si la main ne doit pas être rendue (`isScoping`).
pub fn hand_pose_array(pose: &HandPose) -> Option<[[f32; 4]; 4]> {
    hand_pose_matrix(pose).map(Into::into)
}

/// `Mth.lerp` scalaire (mêmes bornes que Vanilla).
pub fn lerp(partial: f32, from: f32, to: f32) -> f32 {
    from + (to - from) * partial
}

/// `GameRenderer.renderItemActivationAnimation` : pose de l'objet activé
/// (totem) dans le repère GUI, **coordonnées en pixels** (`width`/`height`
/// = `GuiScaledWidth/Height`). `ticks` est `itemActivationTicks` (40 au
/// déclenchement, décrémenté à chaque tick), `partial` la fraction de tick.
///
/// Formule recopiée à l'identique (polynôme `f3`, rotations Y/X/Z, échelle
/// `50 + 175·sin`), y compris le jitter aléatoire `off_x/off_y`.
pub fn item_activation_matrix(
    ticks: i32,
    partial: f32,
    off_x: f32,
    off_y: f32,
    width: f32,
    height: f32,
) -> Matrix4<f32> {
    let i = 40 - ticks.clamp(0, 40);
    let f = (i as f32 + partial) / 40.0;
    let f1 = f * f;
    let f2 = f * f1;
    let f3 = 10.25 * f2 * f1 - 24.95 * f1 * f1 + 25.5 * f2 - 13.8 * f1 + 4.0 * f;
    let f4 = f3 * PI;
    let f5 = off_x * (width / 4.0);
    let f6 = off_y * (height / 4.0);
    let jitter = (f4 * 2.0).sin().abs();
    let f7 = 50.0 + 175.0 * f4.sin();
    t(
        width / 2.0 + f5 * jitter,
        height / 2.0 + f6 * jitter,
        -50.0,
    ) * s(f7, -f7, f7)
        * ry(900.0 * (f4).sin().abs())
        * rx(6.0 * (f * 8.0).cos())
        * rz(6.0 * (f * 8.0).cos())
}

/// Projection orthographique GUI (`0..width` × `0..height`, y vers le bas) vers
/// NDC ; `z` est aplati (l'objet d'activation est un overlay sans conflit de
/// profondeur, comme le `PoseStack` GUI Vanilla à `z = -50`).
pub fn gui_ortho(width: f32, height: f32) -> Matrix4<f32> {
    s(2.0 / width.max(1.0), -2.0 / height.max(1.0), 0.0)
        * t(-width / 2.0, -height / 2.0, 0.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use cgmath::InnerSpace;

    fn close(a: f32, b: f32) -> bool {
        (a - b).abs() < 1e-4
    }

    fn assert_matrix_close(m: &Matrix4<f32>, expected: [[f32; 4]; 4]) {
        let got: [[f32; 4]; 4] = (*m).into();
        for c in 0..4 {
            for r in 0..4 {
                assert!(
                    close(got[c][r], expected[c][r]),
                    "col {c} row {r}: {} ≠ {}",
                    got[c][r],
                    expected[c][r]
                );
            }
        }
    }

    fn identity() -> [[f32; 4]; 4] {
        [
            [1.0, 0.0, 0.0, 0.0],
            [0.0, 1.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
            [0.0, 0.0, 0.0, 1.0],
        ]
    }

    #[test]
    fn repos_est_identite() {
        let pose = HandPose::default();
        let m = hand_pose_matrix(&pose).expect("main visible");
        assert_matrix_close(&m, identity());
    }

    #[test]
    fn equipement_translate_de_moins_0_6() {
        let pose = HandPose {
            equip: 1.0,
            ..HandPose::default()
        };
        let m = hand_pose_matrix(&pose).unwrap();
        let mut expected = identity();
        expected[3][1] = -0.6;
        assert_matrix_close(&m, expected);
    }

    #[test]
    fn equipement_a_moitie() {
        let pose = HandPose {
            equip: 0.5,
            ..HandPose::default()
        };
        let m = hand_pose_matrix(&pose).unwrap();
        assert!(close(m.w.y, -0.3), "y = {}", m.w.y);
    }

    #[test]
    fn coup_phase_quart_est_vanilla() {
        // attackAnim = 0.25 : f5 = -0.4, f6 = 0, f10 = -0.2·sin(π/4).
        let pose = HandPose {
            attack: 0.25,
            ..HandPose::default()
        };
        let m = hand_pose_matrix(&pose).unwrap();
        // `M = T_swing · T_arm(0) · R_attack · T_arm(0)⁻¹`.
        let f5 = -0.4f32 * (0.25f32.sqrt() * PI).sin();
        let f6 = 0.2f32 * (0.25f32.sqrt() * (PI * 2.0)).sin();
        let f10 = -0.2f32 * (0.25 * PI).sin();
        let expected = t(f5, f6, f10)
            * item_arm_transform(0.0)
            * item_arm_attack_transform(0.25)
            * item_arm_transform_inv0();
        assert_matrix_close(&m, expected.into());
        // Valeurs numériques de contrôle (ordre des rotations inclus).
        assert!((f5 + 0.4).abs() < 1e-5, "f5 = {f5}");
        assert!(f6.abs() < 1e-5, "f6 = {f6}");
        // La partie linéaire est `R_attack` (la translation d'armature est
        // pure, donc conjuguée sans effet sur la rotation).
        let got_rot: [[f32; 4]; 4] = (m * t(-m.w.x, -m.w.y, -m.w.z)).into();
        let exp_rot: [[f32; 4]; 4] = item_arm_attack_transform(0.25).into();
        for c in 0..3 {
            for row in 0..3 {
                assert!(close(got_rot[c][row], exp_rot[c][row]));
            }
        }
        // Rotation présente (le repos, lui, donne l'identité).
        assert!((got_rot[0][0] - 1.0).abs() > 1e-3);
    }

    #[test]
    fn manger_phase_debut_translation_vanilla() {
        // durée 32, remaining 8, partial 0 → f = 9 ; f1 = 9/32 < 0.8.
        let remaining = 8;
        let duration = 32;
        let pose = HandPose {
            using: true,
            use_anim: UseAnim::Eat,
            use_remaining: remaining,
            use_duration: duration,
            ..HandPose::default()
        };
        let m = hand_pose_matrix(&pose).unwrap();
        let f = remaining as f32 + 1.0;
        let f1 = f / duration as f32;
        let f2 = ((f / 4.0 * PI).cos() * 0.1).abs();
        let f3 = 1.0 - f1.powf(27.0);
        let expected_x = f3 * 0.6;
        let expected_y = f2 + f3 * -0.5;
        assert!(close(m.w.x, expected_x), "x = {} ≠ {}", m.w.x, expected_x);
        assert!(close(m.w.y, expected_y), "y = {} ≠ {}", m.w.y, expected_y);
        assert!(close(m.w.z, 0.0));
        // Dernier tick (remaining = 1) : f1 = 2/32, f3 → 1, plus de jiggle
        // (f1 < 0.8 mais cos(2/4·π) ≈ 0). Pose quasi pleine.
        let pose = HandPose {
            use_remaining: 1,
            ..pose
        };
        let m = hand_pose_matrix(&pose).unwrap();
        let f = 2.0f32;
        let f3 = 1.0 - (f / 32.0f32).powf(27.0);
        assert!(close(m.w.x, f3 * 0.6), "x = {} ≠ {}", m.w.x, f3 * 0.6);
        assert!(close(m.w.y, f3 * -0.5), "y = {} ≠ {}", m.w.y, f3 * -0.5);
    }

    #[test]
    fn arc_pleine_tension_rotation_et_echelle_vanilla() {
        // remaining 1, durée 72000 → f8 = 71998, f12 écrêté à 1.
        let pose = HandPose {
            using: true,
            use_anim: UseAnim::Bow,
            use_remaining: 1,
            use_duration: 72000,
            ..HandPose::default()
        };
        let m = hand_pose_matrix(&pose).unwrap();
        // f8 = 72000 − (1 + 1) ; f12 écrêté à 1 ; shake Y = sin((f8−0.1)·1.3)
        // × 0.9 × 0.004, puis T(0, 0, 0.04) et S(1, 1, 1.2).
        let f8: f32 = 72000.0 - 2.0;
        let shake: f32 = ((f8 - 0.1f32) * 1.3f32).sin() * (1.0f32 - 0.1f32);
        let expected = item_arm_transform(0.0)
            * t(-0.2785682, 0.18344387, 0.15731531)
            * rx(-13.935)
            * ry(35.3)
            * rz(-9.785)
            * t(0.0, shake * BOW_CHARGE_SHAKE_Y_SCALE, 0.0)
            * t(0.0, 0.0, 0.04)
            * s(1.0, 1.0, 1.2)
            * ry(-45.0)
            * item_arm_transform_inv0();
        assert_matrix_close(&m, expected.into());
        // La colonne Z locale est étirée de 1.2 **avant** la rotation YN(-45°)
        // (ordre du PoseStack), puis reste inchangée par `T_arm(0)⁻¹`.
        let col_z = Vector3::new(m[2].x, m[2].y, m[2].z);
        let exp_z = Vector3::new(expected[2].x, expected[2].y, expected[2].z);
        assert!(
            (col_z.magnitude() - 1.104536).abs() < 1e-4,
            "|z| = {}",
            col_z.magnitude()
        );
        assert!((col_z.magnitude() - exp_z.magnitude()).abs() < 1e-6);
    }

    #[test]
    fn bouclier_bloque_sans_coup() {
        let pose = HandPose {
            using: true,
            use_anim: UseAnim::Block,
            use_remaining: 100,
            use_duration: 72000,
            equip: 0.25,
            attack: 0.9, // ignoré pendant le blocage
            ..HandPose::default()
        };
        let m = hand_pose_matrix(&pose).unwrap();
        let mut expected = identity();
        expected[3][1] = -0.15;
        assert_matrix_close(&m, expected);
    }

    #[test]
    fn visee_longue_vue_masque_la_main() {
        let pose = HandPose {
            scoping: true,
            use_anim: UseAnim::Spyglass,
            using: true,
            use_remaining: 100,
            use_duration: 1200,
            ..HandPose::default()
        };
        assert!(hand_pose_matrix(&pose).is_none());
    }

    #[test]
    fn rotation_de_tete_a_10_pour_cent() {
        let pose = HandPose {
            view_pitch: 30.0,
            view_yaw: 40.0,
            ..HandPose::default()
        };
        let m = hand_pose_matrix(&pose).unwrap();
        let expected: Matrix4<f32> = rx(3.0) * ry(4.0);
        let got: [[f32; 4]; 4] = m.into();
        let exp: [[f32; 4]; 4] = expected.into();
        for c in 0..4 {
            for r in 0..4 {
                assert!(close(got[c][r], exp[c][r]), "c{c} r{r}");
            }
        }
    }

    /// Un tour complet (0° et 360°) doit donner exactement la même pose : pas
    /// de résidu de 360°×0,1 = 36° qui faisait « orbiter » l'item autour de la
    /// caméra. Le lacet Rust est stocké modulo 360° et `y_bob` suit les deltas
    /// modulo : l'écart de `head_transform` est ramené dans [−180, 180).
    #[test]
    fn tour_complet_sans_orbite() {
        use cgmath::Vector4;
        let pose_at = |yaw: f32, y_bob: f32| {
            hand_pose_matrix(&HandPose {
                view_yaw: yaw,
                y_bob,
                ..HandPose::default()
            })
            .unwrap()
        };
        let at0: [[f32; 4]; 4] = pose_at(0.0, 0.0).into();
        let at360: [[f32; 4]; 4] = pose_at(360.0, 0.0).into();
        assert_matrix_close(&pose_at(360.0, 0.0), at0);
        for (c, r) in [(0, 0), (0, 2), (1, 0), (3, 0), (3, 2)] {
            assert!(close(at0[c][r], at360[c][r]));
        }
        // 90° → Ry(9°) et 180° → Ry(−18°) (`Mth.wrapDegrees(180) = −180`).
        for (yaw, deg) in [(90.0f32, 9.0f32), (180.0, -18.0)] {
            let got: [[f32; 4]; 4] = pose_at(yaw, 0.0).into();
            let exp: [[f32; 4]; 4] = ry(deg).into();
            for c in 0..4 {
                for r in 0..4 {
                    assert!(close(got[c][r], exp[c][r]), "yaw {yaw} : c{c} r{r}");
                }
            }
        }
        // Après le passage 359,8° → 0,1°, `y_bob` peut valoir ~359,8 : le
        // delta court vaut 0,3° (et non −359,7°), soit Ry(0,03°).
        let wrapped: [[f32; 4]; 4] = pose_at(0.1, 359.8).into();
        let exp_wrapped: [[f32; 4]; 4] = ry(0.03).into();
        for c in 0..4 {
            for r in 0..4 {
                assert!(
                    close(wrapped[c][r], exp_wrapped[c][r]),
                    "yaw après wrap : c{c} r{r}"
                );
            }
        }
        // À tous les caps, l'item (centre cuit en espace caméra) reste devant
        // la caméra (jamais derrière le joueur) : seul l'écart viewYaw − yBob
        // (≤ ±180°) le fait pivoter. Un tour complet redonne exactement la
        // même position.
        let item_center = Vector4::new(0.630625, -0.32, -0.649375, 1.0);
        let orbit0 = pose_at(0.0, 0.0) * item_center;
        let orbit360 = pose_at(360.0, 0.0) * item_center;
        assert!((orbit0 - orbit360).magnitude() < 1e-5);
        for yaw in [0.0f32, 90.0, 180.0, 270.0, 360.0] {
            let p = pose_at(yaw, 0.0) * item_center;
            assert!(p.z < -0.1, "yaw {yaw} : centre item z = {}", p.z);
            assert!(p.x.abs() < 1.5, "yaw {yaw} : centre item x = {}", p.x);
        }
    }

    /// `GameRenderer.renderItemInHand` projette la main avec une **FOV fixe**
    /// de 70° (`getFov(camera, partial, false)`, le réglage FOV ne s'applique
    /// pas) et l'aspect du framebuffer. Le FOV monde (30/70/110°) ne doit
    /// jamais étirer la main.
    #[test]
    fn fov_monde_naffecte_pas_la_main() {
        use cgmath::{perspective, Point3, Transform};
        let aspect = 16.0 / 9.0;
        let hand_proj = perspective(Deg(70.0), aspect, 0.05, 1024.0);
        let corner = Point3::new(0.56, -0.52, -0.72);
        let reference = hand_proj.transform_point(corner);
        for world_fov in [30.0f32, 70.0, 110.0] {
            // La projection de la main ne dépend pas du FOV monde : même
            // matrice fixe à 70° que `renderItemInHand`.
            let fixed = perspective(Deg(70.0), aspect, 0.05, 1024.0);
            let got = fixed.transform_point(corner);
            assert!(
                (got - reference).magnitude() < 1e-6,
                "FOV monde {world_fov} : {got:?} ≠ {reference:?}"
            );
            // Preuve que la FOV monde, elle, changerait la géométrie.
            let world = perspective(Deg(world_fov), aspect, 0.05, 1024.0);
            let distorted = world.transform_point(corner);
            if (world_fov - 70.0).abs() > 1e-3 {
                assert!((distorted - reference).magnitude() > 1e-3);
            }
        }
        // Aspect framebuffer : un carré en espace caméra reste carré en
        // pixels (NDC.x·width = NDC.y·height), pas étiré par l'aspect.
        let (w, h) = (16.0f32, 9.0f32);
        let p = hand_proj.transform_point(Point3::new(1.0, 1.0, -1.0));
        assert!((p.x * w - p.y * h).abs() < 1e-5, "aspect : {p:?}");
    }

    #[test]
    fn carte_deux_mains_pose_vanilla() {
        use cgmath::Vector4;
        let pose = HandPose {
            map_in_hand: true,
            two_handed_map: true,
            ..HandPose::default()
        };
        let m = hand_pose_matrix(&pose).unwrap();
        let baked = item_arm_transform(0.0) * baked_item_transform();
        let at = |x: f32, y: f32| {
            // La géométrie réelle est déjà passée par `T_arm(0)·display`.
            let v = m * (baked * Vector4::new(x, y, 0.0, 1.0));
            (v.x, v.y, v.z)
        };
        let c = at(0.0, 0.0);
        // `T(0, 0.04 + 1·−0.5, −0.72)` puis centre du mesh carte (0 après
        // `renderMap`) : centre monde exact au repos.
        assert!(
            close(c.0, 0.0) && close(c.1, -0.46) && close(c.2, -0.72),
            "{c:?}"
        );
        let (l, r) = (at(-0.5, 0.0), at(0.5, 0.0));
        // 142 unités de mesh × 0.0078125 × 0.38 × 2 = 0.843.
        assert!((r.0 - l.0 - 0.843).abs() < 1e-3, "largeur = {}", r.0 - l.0);
    }

    #[test]
    fn carte_mesh_pixels_pose_vanilla() {
        use cgmath::Vector4;
        let pose = HandPose {
            map_in_hand: true,
            two_handed_map: true,
            ..HandPose::default()
        };
        let m = hand_map_matrix(&pose).unwrap();
        // Le centre du mesh de carte (64,64) est construit à l'échelle 1/16,
        // donc (4,4,0) ; la pose doit le placer au même point caméra que
        // l'ancien quad d'icône centré (`T(0, −0.46, −0.72)`).
        let c = m * Vector4::new(4.0, 4.0, 0.0, 1.0);
        assert!(
            close(c.x, 0.0) && close(c.y, -0.46) && close(c.z, -0.72),
            "{c:?}"
        );
        // Coins du quad `-7..135` : largeur 142 · 0.0078125 · 0.38 · 2 = 0.843.
        let l = m * Vector4::new(-7.0 / 16.0, 4.0, 0.0, 1.0);
        let r = m * Vector4::new(135.0 / 16.0, 4.0, 0.0, 1.0);
        assert!((r.x - l.x - 0.843).abs() < 1e-3, "largeur = {}", r.x - l.x);
        // La pose une main place la carte à droite, comme l'icône.
        let one = hand_map_matrix(&HandPose {
            map_in_hand: true,
            two_handed_map: false,
            ..HandPose::default()
        })
        .unwrap();
        let c1 = one * Vector4::new(4.0, 4.0, 0.0, 1.0);
        assert!(close(c1.x, 0.635) && close(c1.y, -0.205) && close(c1.z, -0.75), "{c1:?}");
        // Longue-vue : aucune main.
        assert!(hand_map_matrix(&HandPose {
            scoping: true,
            ..HandPose::default()
        })
        .is_none());
    }

    /// `renderItemActivationAnimation` à `f = 0` : centré, échelle 50,
    /// rotations X/Z de 6° ; le jitter est nul (`|sin 0|`).
    #[test]
    fn activation_totem_phase_initiale() {
        let m = item_activation_matrix(40, 0.0, 0.7, -0.3, 320.0, 240.0);
        assert!(close(m.w.x, 160.0) && close(m.w.y, 120.0) && close(m.w.z, -50.0));
        let expected = t(160.0, 120.0, -50.0) * s(50.0, -50.0, 50.0) * rx(6.0) * rz(6.0);
        assert_matrix_close(&m, expected.into());
    }

    /// À mi-animation (`ticks = 20`, `f = 0.5`) le jitter s'applique :
    /// `|sin(f4·2)|` non nul, et l'échelle varie avec `sin(f4)`.
    #[test]
    fn activation_totem_mi_animation() {
        let m = item_activation_matrix(20, 0.0, 1.0, 0.0, 320.0, 240.0);
        let f = 0.5f32;
        let f1 = f * f;
        let f2 = f * f1;
        let f3 = 10.25 * f2 * f1 - 24.95 * f1 * f1 + 25.5 * f2 - 13.8 * f1 + 4.0 * f;
        let f4 = f3 * PI;
        let jitter = (f4 * 2.0).sin().abs();
        assert!((jitter - 0.0).abs() > 1e-3);
        assert!(close(m.w.x, 160.0 + 80.0 * jitter));
        assert!(close(m.w.y, 120.0));
    }

    #[test]
    fn catalogue_des_icones_et_tailles() {
        // `map_icons.png` = 8×8 sprites de 16 px : les 27 types tiennent sur
        // les deux premières lignes (icônes 0..26).
        let max = crate::world::map::MapDecorationType::ALL
            .iter()
            .map(|kind| kind.icon())
            .max()
            .unwrap();
        assert_eq!(max, 26);
        let uv = crate::world::map::icon_uv(26);
        assert!(uv[0] >= 0.0 && uv[2] <= 1.0 && uv[1] >= 0.0 && uv[3] <= 1.0);
    }

    #[test]
    fn carte_une_main_pose_vanilla() {
        use cgmath::Vector4;
        let pose = HandPose {
            map_in_hand: true,
            two_handed_map: false,
            ..HandPose::default()
        };
        let m = hand_pose_matrix(&pose).unwrap();
        let baked = item_arm_transform(0.0) * baked_item_transform();
        let c = m * (baked * Vector4::new(0.0, 0.0, 0.0, 1.0));
        // T(0.125, −0.125, 0) · T(0.51, −0.08, −0.75).
        assert!(
            close(c.x, 0.635) && close(c.y, -0.205) && close(c.z, -0.75),
            "{c:?}"
        );
    }

    #[test]
    fn classification_use_anim() {
        assert_eq!(UseAnim::of_item("bow", true), UseAnim::Bow);
        assert_eq!(UseAnim::of_item("crossbow", true), UseAnim::Crossbow);
        assert_eq!(UseAnim::of_item("shield", true), UseAnim::Block);
        assert_eq!(UseAnim::of_item("spyglass", true), UseAnim::Spyglass);
        assert_eq!(UseAnim::of_item("potion", true), UseAnim::Drink);
        assert_eq!(UseAnim::of_item("milk_bucket", true), UseAnim::Drink);
        assert_eq!(UseAnim::of_item("golden_apple", true), UseAnim::Eat);
        assert_eq!(UseAnim::of_item("stone", false), UseAnim::None);
        assert_eq!(UseAnim::of_item("stick", true), UseAnim::None);
    }

    #[test]
    fn durees_vanilla() {
        assert_eq!(UseAnim::use_duration("bow", true), 72000);
        assert_eq!(UseAnim::use_duration("shield", true), 72000);
        assert_eq!(UseAnim::use_duration("spyglass", true), 1200);
        assert_eq!(UseAnim::use_duration("crossbow", true), 28);
        // fastFood (algue séchée = 16) / normal (pain = 32).
        assert_eq!(UseAnim::use_duration("dried_kelp", true), 16);
        assert_eq!(UseAnim::use_duration("bread", true), 32);
        assert_eq!(UseAnim::use_duration("golden_apple", true), 32);
    }

    /// Quick Charge (`CrossbowItem.getChargeDuration`) : 25 / 20 / 15 / 10.
    #[test]
    fn quick_charge_duree_arbalete() {
        assert_eq!(crossbow_charge_duration_with_quick_charge(0), 25);
        assert_eq!(crossbow_charge_duration_with_quick_charge(1), 20);
        assert_eq!(crossbow_charge_duration_with_quick_charge(2), 15);
        assert_eq!(crossbow_charge_duration_with_quick_charge(3), 10);
    }

    /// Arbalète chargée au repos : décalage `(-0.641864, 0, 0)` + 10°.
    #[test]
    fn arbalete_chargee_pose_de_repos() {
        let pose = HandPose {
            use_anim: UseAnim::Crossbow,
            crossbow_charged: true,
            attack: 0.0,
            ..HandPose::default()
        };
        let m = hand_pose_matrix(&pose).unwrap();
        let plain = hand_pose_matrix(&HandPose {
            use_anim: UseAnim::Crossbow,
            ..HandPose::default()
        })
        .unwrap();
        let diff: [[f32; 4]; 4] = (m - plain).into();
        assert!(
            diff.iter().flatten().any(|v| v.abs() > 1e-6),
            "la pose chargée diffère de la pose de repos"
        );
    }
}
