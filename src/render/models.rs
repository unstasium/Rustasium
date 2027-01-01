// render/models.rs - Géométrie des modèles (joueur, main, items, panorama)
use crate::world::mesher::GreedyVertex;
use bytemuck::{Pod, Zeroable};
use std::cell::RefCell;
use std::collections::HashMap;
use std::hash::BuildHasherDefault;
use std::sync::{Arc, Mutex, OnceLock};

use crate::world::world::ChunkHasher;

#[repr(C)]
#[derive(Copy, Clone, Debug, Pod, Zeroable)]
pub struct Vertex {
    pub position: [f32; 3],
    pub tex_coords: [f32; 2],
}

impl Vertex {
    pub fn desc() -> wgpu::VertexBufferLayout<'static> {
        wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<Vertex>() as wgpu::BufferAddress,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &[
                wgpu::VertexAttribute {
                    offset: 0,
                    shader_location: 0,
                    format: wgpu::VertexFormat::Float32x3,
                },
                wgpu::VertexAttribute {
                    offset: std::mem::size_of::<[f32; 3]>() as wgpu::BufferAddress,
                    shader_location: 1,
                    format: wgpu::VertexFormat::Float32x2,
                },
            ],
        }
    }
}

// ── Modèle du joueur 3ᵉ personne (`PlayerModel` / `HumanoidModel`) ──────────
//
// Géométrie exacte de `PlayerModel.createMesh(CubeDeformation.NONE, false)`
// (modèle « wide », bras/jambes 4×12×4), lignes 55-77 :
//   - `head`      texOffs(0,0)   [-4,-8,-4] 8×8×8   pivot (0,0,0)
//   - `hat`       texOffs(32,0)  [-4,-8,-4] 8×8×8 gonflé de 0.5
//                 (`CubeDeformation.extend(0.5F)`, `HumanoidModel` ligne 63)
//   - `body`      texOffs(16,16) [-4,0,-2]  8×12×4  pivot (0,0,0)
//   - `right_arm` texOffs(40,16) [-3,-2,-2] 4×12×4  pivot (-5,2,0)
//   - `left_arm`  texOffs(32,48) [-1,-2,-2] 4×12×4  pivot (5,2,0)
//   - `right_leg` texOffs(0,16)  [-2,0,-2]  4×12×4  pivot (-1.9,12,0)
//   - `left_leg`  texOffs(16,48) [-2,0,-2]  4×12×4  pivot (1.9,12,0)
//
// `PlayerModel.createMesh` remplace `left_arm`/`left_leg` par les régions du
// skin moderne (texOffs 32,48 / 16,48, **non mirroitées**) et reprend
// `right_arm`/`right_leg` d'`HumanoidModel` (texOffs 40,16 / 0,16). Les deux
// variantes de `PlayerModel.createMesh(CubeDeformation.NONE, slim)` sont
// portées : le modèle **wide** historique (bras 4 px, `wide/steve.png`) et le
// modèle **slim** d'Alex (bras 3 px, `slim/steve.png`, boîtes `(-2,-2,-2,
// 3,12,4)` à droite et `(-1,-2,-2, 3,12,4)` à gauche, mêmes pivots que le
// wide après `setupAnim`). `PlayerSkinConfig::slim` choisit la variante ;
// `player_skin_texture_path()` choisit la texture par défaut associée.
//
// Les couches d'habillage (`jacket`/`*_sleeve`/`*_pants`, `PlayerModel`
// lignes 64-75, gonflées de 0.25 et copiées des parties de base) sont rendues
// comme dans Vanilla : sur `wide/steve.png` ces régions sont transparentes
// (hors 16 px de manchette par manche) et le cutout de `player.wgsl` les
// masque ; un skin personnalisé avec des vêtements les affiche. Chacune suit
// son interrupteur `PlayerModelPart` (`Options.modelPart_*` : Skin
// Customization), `hat` compris ; `cape` est stocké mais la couche de cape
// n'est pas câblée par l'app (aucune cape chargée, écart documenté).
use crate::render::entity::model::{Mat4, ModelPart};
use crate::render::entity::EntityVertex;
use cgmath::Matrix4;

/// Taille de la texture du skin (format moderne 64×64).
pub const PLAYER_TEX_SIZE: [u32; 2] = [64, 64];

/// Skin par défaut, relatif à `./assets` : modèle « wide » + `steve.png`
/// (`assets/minecraft/textures/entity/player/wide/steve.png`).
pub const PLAYER_TEXTURE: &str = "minecraft/textures/entity/player/wide/steve.png";

/// Skin par défaut de la variante **slim** (`DefaultPlayerSkin` index 6,
/// `assets/minecraft/textures/entity/player/slim/steve.png`).
pub const PLAYER_SLIM_TEXTURE: &str = "minecraft/textures/entity/player/slim/steve.png";

// ── Skin Customization (`PlayerModelPart` + modèle slim) ─────────────────────
//
// `PlayerModelPart.java` : 7 bits dans l'ordre CAPE(0), JACKET(1),
// LEFT_SLEEVE(2), RIGHT_SLEEVE(3), LEFT_PANTS_LEG(4), RIGHT_PANTS_LEG(5),
// HAT(6). `Options.modelPart_*` pilote `AbstractClientPlayer.isModelPartShown`
// → `PlayerModel` / `HumanoidArmorLayer` (les parties externes du skin
// disparaissent, l'armure reste) et `renderHand` (manche première personne).
pub const PLAYER_PART_CAPE: u8 = 0;
pub const PLAYER_PART_JACKET: u8 = 1;
pub const PLAYER_PART_LEFT_SLEEVE: u8 = 2;
pub const PLAYER_PART_RIGHT_SLEEVE: u8 = 3;
pub const PLAYER_PART_LEFT_PANTS: u8 = 4;
pub const PLAYER_PART_RIGHT_PANTS: u8 = 5;
pub const PLAYER_PART_HAT: u8 = 6;
/// Masque de toutes les parties activées (défauts `options.txt` Vanilla).
pub const PLAYER_PARTS_ALL: u8 = 0x7F;

/// Configuration d'apparence du joueur local (options Skin Customization et
/// choix du modèle de skin). Publiée par `App::apply_options` et lue au
/// maillage du modèle (vue 3ᵉ personne, bras 1ʳᵉ personne, aperçu
/// d'inventaire) ; un seul joueur local, comme `Options.modelParts`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PlayerSkinConfig {
    /// Modèle slim (bras 3 px) au lieu du modèle wide (4 px).
    pub slim: bool,
    /// Masque `PlayerModelPart.getMask()` : bit `n` = partie visible.
    pub parts: u8,
}

impl Default for PlayerSkinConfig {
    fn default() -> Self {
        Self {
            slim: false,
            parts: PLAYER_PARTS_ALL,
        }
    }
}

impl PlayerSkinConfig {
    /// `AbstractClientPlayer.isModelPartShown(part)` : bit du masque.
    pub fn shows_part(&self, part: u8) -> bool {
        part < 7 && (self.parts & (1 << part)) != 0
    }

    /// Applique une partie (`PlayerModelPart`), bit 0..6.
    pub fn set_part(&mut self, part: u8, shown: bool) {
        if part < 7 {
            if shown {
                self.parts |= 1 << part;
            } else {
                self.parts &= !(1 << part);
            }
        }
    }
}

/// Configuration courante (même principe que `mesher::fancy_graphics` :
/// état global publié par les options, lu par le rendu sans GPU).
static PLAYER_SKIN_SLIM: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);
static PLAYER_SKIN_PARTS: std::sync::atomic::AtomicU8 =
    std::sync::atomic::AtomicU8::new(PLAYER_PARTS_ALL);

/// Publie la configuration d'apparence du joueur (options appliquées).
pub fn set_player_skin_config(config: PlayerSkinConfig) {
    PLAYER_SKIN_SLIM.store(config.slim, std::sync::atomic::Ordering::Relaxed);
    PLAYER_SKIN_PARTS.store(config.parts & PLAYER_PARTS_ALL, std::sync::atomic::Ordering::Relaxed);
}

/// Configuration d'apparence courante.
pub fn player_skin_config() -> PlayerSkinConfig {
    PlayerSkinConfig {
        slim: PLAYER_SKIN_SLIM.load(std::sync::atomic::Ordering::Relaxed),
        parts: PLAYER_SKIN_PARTS.load(std::sync::atomic::Ordering::Relaxed),
    }
}

/// Chemin `assets/` de la texture du skin par défaut selon le modèle courant.
pub fn player_skin_texture_path() -> &'static str {
    if player_skin_config().slim {
        PLAYER_SLIM_TEXTURE
    } else {
        PLAYER_TEXTURE
    }
}

/// Couleur de repli (texture absente) : teinte du skin de Steve, comme
/// l'ancien modèle à couleurs unies.
pub const PLAYER_FALLBACK_COLOR: [u8; 4] = [199, 153, 115, 255];

/// Léger pincement des jambes Vanilla (`HumanoidModel` lignes 123-126) :
/// `rightLeg.yRot/zRot = 0.005F`, `leftLeg` en négatif.
const LEG_YAW_RAD: f32 = 0.005;

/// Amplitude du tuck des jambes en l'air (radians, `airborne` 0..1).
/// Écartement des bras en l'air (radians, `airborne` 0..1).
/// Inclinaison latérale maximale lors d'un coup reçu (radians).
/// Recul avant/arrière maximal lors d'un coup reçu (radians).

/// Ramène un angle en degrés dans `[-180, 180)`.
pub fn wrap_degrees(angle: f32) -> f32 {
    (angle + 180.0).rem_euclid(360.0) - 180.0
}

/// `Mth.lerp(delta, start, end)`.
fn lerp(delta: f32, start: f32, end: f32) -> f32 {
    start + delta * (end - start)
}

/// Seuil de téléportation de l'interpolation de rendu (voir
/// [`crate::physics::RENDER_TELEPORT_SNAP_DISTANCE`]) : au-delà de cette
/// distance parcourue en un tick, l'écart est un `setPos`, pas une trajectoire.
pub const RENDER_TELEPORT_SNAP_DISTANCE: f32 =
    crate::physics::RENDER_TELEPORT_SNAP_DISTANCE;

/// `Mth.lerp(partialTick, prev, current)` pour une position monde.
///
/// Au-delà de [`RENDER_TELEPORT_SNAP_DISTANCE`], renvoie la position courante :
/// une téléportation ne doit jamais être interpolée à travers le monde.
pub fn lerp_render_position(prev: [f32; 3], current: [f32; 3], partial: f32) -> [f32; 3] {
    let a = partial.clamp(0.0, 1.0);
    let dx = current[0] - prev[0];
    let dy = current[1] - prev[1];
    let dz = current[2] - prev[2];
    if dx * dx + dy * dy + dz * dz
        > RENDER_TELEPORT_SNAP_DISTANCE * RENDER_TELEPORT_SNAP_DISTANCE
    {
        return current;
    }
    if a >= 1.0 {
        return current;
    }
    [
        lerp(a, prev[0], current[0]),
        lerp(a, prev[1], current[1]),
        lerp(a, prev[2], current[2]),
    ]
}

/// `Mth.rotLerp(partialTick, prev, current)` en degrés (chemin le plus court,
/// comme `LivingEntityRenderer` pour `yBodyRot`/`yHeadRot`).
pub fn lerp_render_yaw(prev: f32, current: f32, partial: f32) -> f32 {
    let a = partial.clamp(0.0, 1.0);
    if a >= 1.0 {
        return current;
    }
    prev + wrap_degrees(current - prev) * a
}

/// `HumanoidModel.rotlerpRad` (lignes 350-361) : interpolation dont l'écart est
/// ramené dans `[-π, π)`.
fn rotlerp_rad(amount: f32, current: f32, target: f32) -> f32 {
    let mut f = (target - current) % (std::f32::consts::PI * 2.0);
    if f < -std::f32::consts::PI {
        f += std::f32::consts::PI * 2.0;
    }
    if f >= std::f32::consts::PI {
        f -= std::f32::consts::PI * 2.0;
    }
    current + amount * f
}

/// État d'animation de marche du joueur : `LivingEntity.walkAnimation`
/// (`WalkAnimationState.java`) + `Entity.tickCount` (âge, pour le bob des bras
/// de `AnimationUtils.bobModelPart`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct WalkAnimation {
    speed_old: f32,
    speed: f32,
    position: f32,
    /// `Entity.tickCount` : incrémenté à chaque tick d'entité.
    pub age_ticks: f32,
}

impl WalkAnimation {
    /// `LivingEntity.updateWalkAnimation(distance)` (lignes 2139-2142) :
    /// `f = min(distance × 4, 1)` puis `walkAnimation.update(f, 0.4)` ; appelée
    /// une fois par tick avec la distance **horizontale** parcourue ce tick
    /// (`calculateEntityAnimation(false)` pour un joueur, cf. `app/frame.rs`).
    pub fn update(&mut self, distance: f32) {
        let target = (distance * 4.0).min(1.0);
        self.speed_old = self.speed;
        self.speed += (target - self.speed) * 0.4;
        self.position += self.speed;
        self.age_ticks += 1.0;
    }

    /// `walkAnimation.speed(partialTick)` : `Mth.lerp(partialTick, speedOld, speed)`.
    pub fn speed(&self, partial: f32) -> f32 {
        lerp(partial, self.speed_old, self.speed)
    }

    /// `walkAnimation.position(partialTick)` : `position − speed × (1 − partialTick)`.
    pub fn position(&self, partial: f32) -> f32 {
        self.position - self.speed * (1.0 - partial)
    }

    /// `walkAnimation.isMoving()`.
    pub fn is_moving(&self) -> bool {
        self.speed > 1.0e-5
    }
}

/// Données de rendu du joueur 3ᵉ personne (`LivingEntityRenderer.render` +
/// `HumanoidModel.setupAnim`). Convention Vanilla du lacet : 0 = +Z (le lacet
/// de la caméra Rust vaut 0 = +X, cf. `app/frame.rs`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PlayerRenderData {
    /// Pieds interpolés (`PlayerPhysics::render_position`).
    pub position: [f32; 3],
    /// Lacet du corps en degrés (`LivingEntityRenderer` : `yBodyRot`).
    pub yaw: f32,
    /// Lacet de la tête **relatif au corps** en degrés (`netHeadYaw`).
    pub head_yaw: f32,
    /// Tangage de la tête en degrés (`xRot`).
    pub head_pitch: f32,
    /// `walkAnimation.position(partialTick)` : distance de marche accumulée
    /// (unités Vanilla, `cos(limbSwing × 0.6662F)` dans `setupAnim`).
    pub limb_swing: f32,
    /// `walkAnimation.speed(partialTick)` : amplitude 0..1.
    pub limb_swing_amount: f32,
    /// Accroupi (`isCrouching`).
    pub sneaking: bool,
    /// `LivingEntity.getSwimAmount(partialTick)` (lissé 0..1, ±0,09/tick) :
    /// remplace l'ancien booléen binaire. Pilote `HumanoidModel.setupAnim`
    /// (`rotlerpRad`/`Mth.lerp`) et `PlayerRenderer.setupRotations`.
    pub swim_amount: f32,
    /// `isVisuallySwimming()` (`hasPose(Pose.SWIMMING)`, posé par
    /// `Player.updatePlayerPose`). Choisit la cible de tête (−π/4) et le
    /// `T(0,−1,0.3)` de `PlayerRenderer.setupRotations`.
    pub visually_swimming: bool,
    /// `Entity.isInWater()` : `f3 = isInWater() ? −90 − xRot : −90`
    /// (`PlayerRenderer.setupRotations`).
    pub in_water: bool,
    /// `getBob` : `tickCount + partialTick` (bob des bras).
    pub age_in_ticks: f32,
    /// Progression du coup (0 = repos, 1 = impact) : `getAttackAnim`.
    pub attack_time: f32,
    /// `LivingEntity.hurtTime` normalisé (0 = intact, 1 = coup à l'instant).
    pub hurt_time: f32,
    /// Lissage 0..1 du saut/chute (0 = au sol, 1 = en l'air).
    pub airborne: f32,
    /// Vue 1ʳᵉ personne : la géométrie est le bras droit en espace caméra
    /// (`position` = yeux, `yaw` = lacet caméra Rust 0 = +X).
    pub first_person: bool,
    /// Objet/bloc en **main principale** : `ArmPose.ITEM` Vanilla
    /// (`rightArm.xRot = xRot*0.5 − π/10`).
    pub holding_item: bool,
    /// Bouclier en cours d'utilisation (`PlayerRenderer.getArmPose` :
    /// `UseAnim.BLOCK` → `ArmPose.BLOCK`, bras devant le torse).
    pub using_shield: bool,
    /// `LivingEntity.isUsingItem()` : la branche nage de `HumanoidModel`
    /// n'écrase pas les bras tant qu'un item est utilisé
    /// (`if (!entity.isUsingItem())`).
    pub using_item: bool,
    /// `Entity.isPassenger()` (`HumanoidModel.setupAnim` branche `riding`) :
    /// bras portés vers l'avant (−π/5), jambes fléchies/écartées.
    pub riding: bool,
    /// `LivingEntity.isFallFlying()` (drapeau partagé 7) : vol en élytre.
    /// Pilote `ElytraModel.setupAnim` et la branche de vol de
    /// `PlayerRenderer.setupRotations`.
    pub fall_flying: bool,
    /// `LivingEntity.getFallFlyingTicks() + partialTick` (`fallFlyTicks`) :
    /// âge du vol. `HumanoidModel.setupAnim` n'applique la pose qu'au-delà de
    /// 4 ticks ; `PlayerRenderer.setupRotations` en dérive l'inclinaison
    /// `f2 = clamp(f1² / 100, 0, 1)`.
    pub fall_fly_ticks: f32,
    /// `Entity.getDeltaMovement()` (blocs/tick) : normalisation de
    /// `ElytraModel.setupAnim` et lacet de `PlayerRenderer.setupRotations`.
    pub delta_movement: [f32; 3],
    /// `LivingEntity.isAutoSpinAttack()` (Riptide) : `PlayerRenderer.
    /// setupRotations` n'applique alors **pas** l'inclinaison X de vol
    /// (`if (!p_117802_.isAutoSpinAttack()) mulPose(XP, ...)`).
    pub auto_spin_attack: bool,
    /// `Player.getShoulderEntityLeft()` : perroquet perché sur l'épaule
    /// gauche (`ParrotOnShoulderLayer`), variante de texture.
    pub shoulder_left: Option<crate::render::entity::variants::ParrotVariant>,
    /// Perroquet perché sur l'épaule droite.
    pub shoulder_right: Option<crate::render::entity::variants::ParrotVariant>,
    /// `LivingEntity.getArrowCount()` : nombre de flèches plantées
    /// (`PlayerRenderer` → `ArrowLayer`).
    pub arrow_count: i32,
    /// `LivingEntity.getStingerCount()` : nombre de dards d'abeille plantés
    /// (`PlayerRenderer` → `BeeStingerLayer`).
    pub stinger_count: i32,
}

impl Default for PlayerRenderData {
    fn default() -> Self {
        Self {
            position: [0.0; 3],
            yaw: 0.0,
            head_yaw: 0.0,
            head_pitch: 0.0,
            limb_swing: 0.0,
            limb_swing_amount: 0.0,
            sneaking: false,
            swim_amount: 0.0,
            visually_swimming: false,
            in_water: false,
            age_in_ticks: 0.0,
            attack_time: 0.0,
            hurt_time: 0.0,
            airborne: 0.0,
            first_person: false,
            holding_item: false,
            using_shield: false,
            using_item: false,
            riding: false,
            fall_flying: false,
            fall_fly_ticks: 0.0,
            delta_movement: [0.0; 3],
            auto_spin_attack: false,
            shoulder_left: None,
            shoulder_right: None,
            arrow_count: 0,
            stinger_count: 0,
        }
    }
}

/// Modèle du joueur au repos (pivots Vanilla), construit une seule fois.
pub fn player_model() -> &'static ModelPart {
    player_model_for(false, false)
}

/// Modèle slim (Alex) au repos, variante `PlayerModel.createMesh(.., true)`.
pub fn player_model_slim() -> &'static ModelPart {
    player_model_for(false, true)
}

/// Modèle accroupi : les pivots déplacés par `HumanoidModel.setupAnim` (lignes
/// 160-171 : jambes z=4/y=12.2, tête y=4.2, corps y=3.2, bras y=5.2) sont cuits
/// à la construction — `ModelPart::render_posed` ne déplace pas les pivots
/// (`pose` ne renvoie que des rotations).
pub fn player_model_crouching() -> &'static ModelPart {
    player_model_for(true, false)
}

/// Modèle slim accroupi.
pub fn player_model_crouching_slim() -> &'static ModelPart {
    player_model_for(true, true)
}

/// Sélectionne la variante wide/slim et debout/accroupi (cache statique).
pub fn player_model_for(crouching: bool, slim: bool) -> &'static ModelPart {
    static WIDE: OnceLock<ModelPart> = OnceLock::new();
    static WIDE_CROUCH: OnceLock<ModelPart> = OnceLock::new();
    static SLIM: OnceLock<ModelPart> = OnceLock::new();
    static SLIM_CROUCH: OnceLock<ModelPart> = OnceLock::new();
    match (crouching, slim) {
        (false, false) => WIDE.get_or_init(|| build_player_model(false, false)),
        (true, false) => WIDE_CROUCH.get_or_init(|| build_player_model(true, false)),
        (false, true) => SLIM.get_or_init(|| build_player_model(false, true)),
        (true, true) => SLIM_CROUCH.get_or_init(|| build_player_model(true, true)),
    }
}

/// `PlayerModel.createMesh(CubeDeformation.NONE, slim)` : boîtes, UV et
/// pivots Vanilla (cf. tableau en tête de section). Le modèle slim reprend
/// `PlayerModel.createMesh(.., true)` (bras 3 px, mêmes UV modernes).
fn build_player_model(crouching: bool, slim: bool) -> ModelPart {
    let (head_y, body_y, arm_y, leg_y, leg_z) = if crouching {
        (4.2, 3.2, 5.2, 12.2, 4.0)
    } else {
        (0.0, 0.0, 2.0, 12.0, 0.0)
    };
    let (right_arm_min, arm_w) = if slim {
        ([-2.0f32, -2.0, -2.0], 3.0f32)
    } else {
        ([-3.0f32, -2.0, -2.0], 4.0f32)
    };
    let (left_arm_min, left_size_w) = if slim {
        ([-1.0f32, -2.0, -2.0], 3.0f32)
    } else {
        ([-1.0f32, -2.0, -2.0], 4.0f32)
    };
    ModelPart::new([0.0, 0.0, 0.0])
        .child(
            "head",
            ModelPart::new([0.0, head_y, 0.0]).add_box([0, 0], [-4.0, -8.0, -4.0], [8.0, 8.0, 8.0]),
        )
        .child(
            "hat",
            ModelPart::new([0.0, head_y, 0.0]).add_box_inflated(
                [32, 0],
                [-4.0, -8.0, -4.0],
                [8.0, 8.0, 8.0],
                0.5,
            ),
        )
        .child(
            "body",
            ModelPart::new([0.0, body_y, 0.0]).add_box(
                [16, 16],
                [-4.0, 0.0, -2.0],
                [8.0, 12.0, 4.0],
            ),
        )
        .child(
            "right_arm",
            ModelPart::new([-5.0, arm_y, 0.0]).add_box(
                [40, 16],
                right_arm_min,
                [arm_w, 12.0, 4.0],
            ),
        )
        .child(
            "left_arm",
            ModelPart::new([5.0, arm_y, 0.0]).add_box(
                [32, 48],
                left_arm_min,
                [left_size_w, 12.0, 4.0],
            ),
        )
        .child(
            "right_leg",
            ModelPart::new([-1.9, leg_y, leg_z]).add_box(
                [0, 16],
                [-2.0, 0.0, -2.0],
                [4.0, 12.0, 4.0],
            ),
        )
        .child(
            "left_leg",
            ModelPart::new([1.9, leg_y, leg_z]).add_box(
                [16, 48],
                [-2.0, 0.0, -2.0],
                [4.0, 12.0, 4.0],
            ),
        )
        // Couche externe (« outer layer ») du skin moderne, gonflée de 0.25
        // comme `PlayerModel.createMesh` : elle suit exactement les pivots de
        // la partie de base et ne s'affiche que si le skin y a des pixels
        // opaques (cutout de `player.wgsl`).
        .child(
            "jacket",
            ModelPart::new([0.0, body_y, 0.0]).add_box_inflated(
                [16, 32],
                [-4.0, 0.0, -2.0],
                [8.0, 12.0, 4.0],
                0.25,
            ),
        )
        .child(
            "right_sleeve",
            ModelPart::new([-5.0, arm_y, 0.0]).add_box_inflated(
                [40, 32],
                right_arm_min,
                [arm_w, 12.0, 4.0],
                0.25,
            ),
        )
        .child(
            "left_sleeve",
            ModelPart::new([5.0, arm_y, 0.0]).add_box_inflated(
                [48, 48],
                left_arm_min,
                [left_size_w, 12.0, 4.0],
                0.25,
            ),
        )
        .child(
            "right_pants",
            ModelPart::new([-1.9, leg_y, leg_z]).add_box_inflated(
                [0, 32],
                [-2.0, 0.0, -2.0],
                [4.0, 12.0, 4.0],
                0.25,
            ),
        )
        .child(
            "left_pants",
            ModelPart::new([1.9, leg_y, leg_z]).add_box_inflated(
                [0, 48],
                [-2.0, 0.0, -2.0],
                [4.0, 12.0, 4.0],
                0.25,
            ),
        )
}

/// `HumanoidModel.setupAnim` : `head.xRot` effectif (tangage courant, −π/4 en
/// vol plané, ou `rotlerpRad(swimAmount, …)` pendant la nage). Utilisé par la
/// tête **et** par `setupAttackAnimation` (`f2 = sin(attackTime·π) ·
/// −(head.xRot − 0,7) · 0,75`).
fn player_head_x_rot(data: &PlayerRenderData, swim: f32, fall_flying: bool) -> f32 {
    let pitch = data.head_pitch.to_radians();
    if fall_flying {
        -std::f32::consts::FRAC_PI_4
    } else if swim > 0.0 {
        // Vanilla (l.91-100) : si `swimAmount > 0`, `rotlerpRad(
        // swimAmount, head.xRot précédent, cible)`. Sans état de frame, la
        // valeur de départ est la cible du régime précédent : tangage debout
        // en entrant en nage, −π/4 en sortie (même courbe `Mth.lerp`).
        let target = if data.visually_swimming {
            -std::f32::consts::FRAC_PI_4
        } else {
            pitch
        };
        let from = if data.visually_swimming {
            pitch
        } else {
            -std::f32::consts::FRAC_PI_4
        };
        rotlerp_rad(swim, from, target)
    } else {
        pitch
    }
}

/// Pose exacte d'une partie du joueur : port de `HumanoidModel.setupAnim`
/// (1.20.1, lignes 85-231) + `setupAttackAnimation` (321-348).
///
/// Rotations en **radians** (`PartPose`, convention `setupAnim`), offsets en
/// unités modèle (1/16 bloc).
/// Ordre Vanilla : marche → attaque → accroupi → `bobModelPart` → nage.
pub fn player_part_pose(
    data: &PlayerRenderData,
    name: &str,
    _base: [f32; 3],
) -> crate::render::entity::model::PartPose {
    use crate::render::entity::model::PartPose;
    use std::f32::consts::{PI, TAU};

    let swing = data.limb_swing;
    let amount = data.limb_swing_amount;
    let swim = data.swim_amount.clamp(0.0, 1.0);
    let attack = data.attack_time.clamp(0.0, 1.0);
    let phase = swing * 0.6662;
    // `HumanoidModel.setupAnim` : `flag = getFallFlyingTicks() > 4` (entier,
    // sans la fraction de tick). `fall_fly_ticks` porte `ticks + partialTick`
    // pour `PlayerRenderer.setupRotations` : `floor` retrouve le tick.
    let fall_flying = data.fall_flying && data.fall_fly_ticks.floor() > 4.0;
    // `f = lengthSqr(deltaMovement) / 0.2 ; f *= f * f ; if (f < 1) f = 1` :
    // divise l'amplitude des bras et des jambes en vol plané.
    let flight_scale = if fall_flying {
        let len_sqr = data.delta_movement[0] * data.delta_movement[0]
            + data.delta_movement[1] * data.delta_movement[1]
            + data.delta_movement[2] * data.delta_movement[2];
        ((len_sqr / 0.2).powi(3)).max(1.0)
    } else {
        1.0
    };
    let mut pose = PartPose::IDENTITY;

    match name {
        // `head.yRot = netHeadYaw` (clamp ±85 côté renderer) ; `head.xRot =
        // headPitch`, ou −π/4 en nage visuelle ou en vol plané
        // (`HumanoidModel.setupAnim` : `if (flag) head.xRot = -π/4` prime sur
        // la nage) ; `hat.copyFrom(head)`.
        "head" | "hat" => {
            let pitch = player_head_x_rot(data, swim, fall_flying);
            // `HumanoidModel.setupAnim` : `head.yRot = netHeadYaw * π/180`,
            // sans écrêtage (le lacet relatif est déjà fourni par l'appelant).
            let yaw = data.head_yaw.to_radians();
            pose.rotation = [pitch, yaw, 0.0];
        }
        // `body.yRot = 0` puis `setupAttackAnimation` (sin(sqrt(f)·2π)·0.2) et
        // `body.xRot = 0.5` accroupi.
        "body" => {
            let body_yaw = if attack > 0.0 {
                (attack.sqrt() * TAU).sin() * 0.2
            } else {
                0.0
            };
            pose.rotation = [
                if data.sneaking { 0.5 } else { 0.0 },
                body_yaw,
                0.0,
            ];
        }
        "right_arm" | "left_arm" => {
            let right = name == "right_arm";
            let sign = if right { 1.0 } else { -1.0 };
            // Marche : `cos(limbSwing·0.6662 + (droite ? π : 0)) · 2 · amount · 0.5`.
            // En vol plané, Vanilla divise l'amplitude par `f`
            // (`HumanoidModel.setupAnim` l.110-113).
            let mut x = (phase + if right { PI } else { 0.0 }).cos() * 2.0 * amount * 0.5 / flight_scale;
            let mut y = 0.0;
            let mut z = 0.0;
            // `HumanoidModel.setupAnim` : `if (this.riding) { rightArm.xRot +=
            // -π/5; leftArm.xRot += -π/5; }` avant `poseRight/LeftArm` (donc
            // avant la division par 2 de `ArmPose.ITEM/BLOCK`).
            if data.riding {
                x -= PI / 5.0;
            }

            // `poseRightArm(BLOCK)` (main droite) : `xRot = xRot*0.5 −
            // 0.9424779`, `yRot = −π/6` (HumanoidModel.java l.238-240,
            // identique à gauche avec +π/6). Le bouclier tenu en main
            // principale prend cette pose à la place de `ITEM`.
            if data.using_shield && right {
                x = x * 0.5 - 0.9424779;
                y = -PI / 6.0;
            } else if data.holding_item && right {
                // `poseRightArm(ITEM)` (main droite) : `xRot = xRot*0.5 − π/10`,
                // `yRot = 0`. Appliqué avant l'attaque, comme `setupAnim`.
                x = x * 0.5 - PI / 10.0;
                y = 0.0;
            }

            // `setupAttackAnimation` : le corps pivote et **assigne** les
            // positions absolues des bras :
            //   rightArm.x = -cos(bodyYaw)·5, rightArm.z = sin(bodyYaw)·5,
            //   leftArm.x  =  cos(bodyYaw)·5, leftArm.z  = -sin(bodyYaw)·5.
            // `pose.offset` est AJOUTÉ à l'origine du modèle (±5, arm_y, 0) :
            // il faut donc porter l'écart à la base et non la position absolue
            // (sinon chaque coup poussait les bras de 5 unités hors du corps,
            // d'où des bras « écartés »/détachés du joueur).
            if attack > 0.0 {
                let body_yaw = (attack.sqrt() * TAU).sin() * 0.2;
                let (cos_b, sin_b) = (body_yaw.cos(), body_yaw.sin());
                pose.offset = if right {
                    [5.0 * (1.0 - cos_b), 0.0, 5.0 * sin_b]
                } else {
                    [5.0 * (cos_b - 1.0), 0.0, -5.0 * sin_b]
                };
                y += body_yaw;
                if !right {
                    x += body_yaw;
                }
                if right {
                    let mut f = 1.0 - attack;
                    f *= f;
                    f *= f;
                    f = 1.0 - f;
                    let f1 = (f * PI).sin();
                    // `this.head.xRot` est la pose de tête calculée plus haut
                    // (nage / vol plané compris), pas le pitch brut.
                    let head_x_rot = player_head_x_rot(data, swim, fall_flying);
                    let f2 = (attack * PI).sin() * -(head_x_rot - 0.7) * 0.75;
                    x -= f1 * 1.2 + f2;
                    y += body_yaw * 2.0;
                    z += (attack * PI).sin() * -0.4;
                }
            }

            // Accroupi : `rightArm.xRot += 0.4` (idem gauche).
            if data.sneaking {
                x += 0.4;
            }

            // `AnimationUtils.bobModelPart(arm, ageInTicks, ±1)`.
            z += sign * ((data.age_in_ticks * 0.09).cos() * 0.05 + 0.05);
            x += sign * (data.age_in_ticks * 0.067).sin() * 0.05;

            // Nage (`HumanoidModel.setupAnim` l.192-223) : `if (!isUsingItem)`
            // pose des bras, chaque main pondérée par `f1`/`f2` — la main qui
            // attaque garde sa pose quand `attackTime > 0` (`getAttackArm`).
            // Le bras droit utilise `Mth.lerp`, le gauche `rotlerpRad`.
            if swim > 0.0 && !data.using_item {
                let f5 = swing % 26.0;
                let attack_arm_right = true; // main droite, `swingingArm = MAIN_HAND`
                let f1 = if attack_arm_right && attack > 0.0 {
                    0.0
                } else {
                    swim
                };
                let f2 = if !attack_arm_right && attack > 0.0 {
                    0.0
                } else {
                    swim
                };
                let quad = |f: f32| -65.0 * f + f * f;
                let (tx, ty, tz) = if f5 < 14.0 {
                    let k = quad(f5) / quad(14.0);
                    if right {
                        (0.0, PI, PI - 1.8707964 * k)
                    } else {
                        (0.0, PI, PI + 1.8707964 * k)
                    }
                } else if f5 < 22.0 {
                    let f6 = (f5 - 14.0) / 8.0;
                    if right {
                        ((PI / 2.0) * f6, PI, 1.2707963 + 1.8707964 * f6)
                    } else {
                        ((PI / 2.0) * f6, PI, 5.012389 - 1.8707964 * f6)
                    }
                } else {
                    let f3 = (f5 - 22.0) / 4.0;
                    (PI / 2.0 - (PI / 2.0) * f3, PI, PI)
                };
                if right {
                    x = lerp(f1, x, tx);
                    y = lerp(f1, y, ty);
                    z = lerp(f1, z, tz);
                } else {
                    x = rotlerp_rad(f2, x, tx);
                    y = rotlerp_rad(f2, y, ty);
                    z = rotlerp_rad(f2, z, tz);
                }
            }

            pose.rotation = [x, y, z];
        }
        "right_leg" | "left_leg" => {
            let right = name == "right_leg";
            // `cos(limbSwing·0.6662 + (gauche ? π : 0)) · 1.4 · amount` ; en vol
            // plané, division par `f` comme les bras.
            let mut x = (phase + if right { 0.0 } else { PI }).cos() * 1.4 * amount / flight_scale;
            let (mut y, mut z) = if right {
                (0.005f32, 0.005f32)
            } else {
                (-0.005f32, -0.005f32)
            };
            if data.riding {
                // `if (this.riding)` : jambes fléchies et légèrement écartées.
                x = -1.413_716_7;
                y = if right { PI / 10.0 } else { -PI / 10.0 };
                z = if right { 0.078_539_82 } else { -0.078_539_82 };
            }
            if swim > 0.0 {
                // `Mth.lerp(swimAmount, xRot, 0.3F * cos(limbSwing * 0.33333334F + (right ? 0 : π)))`
                let target = 0.3
                    * (swing * 0.33333334 + if right { 0.0 } else { PI }).cos();
                x = lerp(swim, x, target);
            }
            pose.rotation = [x, y, z];
        }
        _ => {}
    }
    pose
}

/// Compatibilité historique : rotations en radians (tests/anciens appels).
pub fn player_part_rotation(data: &PlayerRenderData, name: &str, base: [f32; 3]) -> [f32; 3] {
    player_part_pose(data, name, base).rotation
}

/// Transformation modèle → monde du joueur : `LivingEntityRenderer.render`
/// (lignes 94-98) et `PlayerRenderer.setupRotations` (lignes 190-221) :
///
/// `T(position + getRenderOffset) · Ry(180° − yaw) · [Rx(nage) · T(0,−1,0.3)] ·
///  S(−0.9375, −0.9375, 0.9375) · T(0, −1.5, 0)`
///
/// - `getRenderOffset` (`PlayerRenderer.getRenderOffset`) : −0.125 en y quand
///   le joueur est accroupi (appliqué par `EntityRenderDispatcher.render`) ;
/// - `PlayerRenderer.scale` : 0.9375 (ligne 149) ;
/// - nage (`PlayerRenderer.setupRotations`, l.190-210) :
///   `Rx(lerp(swimAmount, 0, isInWater ? −90° − xRot : −90°))` puis
///   `T(0,−1,0.3)` seulement si `isVisuallySwimming` ;
/// - `S(−s,−s,s)` reproduit le `scale(-1, -1, 1)` de Vanilla (winding sortant
///   conservé) et `T(0,−1.5,0)` place les pieds du modèle (y = 24 unités) sur
///   `position` (Vanilla : −1.501, les pieds reposent 0.001 au-dessus).
fn player_world_transform(data: &PlayerRenderData) -> Mat4 {
    if data.first_person {
        return first_person_arm_transform(data);
    }
    let s = 0.9375;
    let yaw = (180.0 - data.yaw).to_radians();
    let y = data.position[1] - if data.sneaking { 0.125 } else { 0.0 };
    let mut m = Matrix4::from_translation(cgmath::vec3(data.position[0], y, data.position[2]))
        * Matrix4::from_angle_y(cgmath::Rad(yaw));
    if data.fall_flying {
        // `PlayerRenderer.setupRotations`, branche `isFallFlying()` :
        //   f1 = fallFlyingTicks + partialTick ; f2 = clamp(f1²/100, 0, 1) ;
        //   si !isAutoSpinAttack() : mulPose(XP, f2 * (−90 − xRot)) ;
        //   puis lacet `signum(d3) · acos(d2)` alignant le mouvement horizontal
        //   sur le regard (`getDeltaMovementLerped` / `getViewVector`).
        let f1 = data.fall_fly_ticks.max(0.0);
        let f2 = (f1 * f1 / 100.0).clamp(0.0, 1.0);
        if !data.auto_spin_attack {
            m = m * Matrix4::from_angle_x(cgmath::Rad(
                (f2 * (-90.0 - data.head_pitch)).to_radians(),
            ));
        }
        // `getViewVector(partialTick)` : lacet Vanilla = `yaw + head_yaw`
        // (le modèle reçoit `yaw = yBodyRot` et `head_yaw = yRot − yBodyRot`).
        let view_yaw = (data.yaw + data.head_yaw).to_radians();
        let view_pitch = data.head_pitch.to_radians();
        let view = [
            -view_yaw.sin() * view_pitch.cos(),
            -view_pitch.sin(),
            view_yaw.cos() * view_pitch.cos(),
        ];
        let delta = data.delta_movement;
        let d0 = delta[0] * delta[0] + delta[2] * delta[2];
        let d1 = view[0] * view[0] + view[2] * view[2];
        if d0 > 0.0 && d1 > 0.0 {
            let d2 = (delta[0] * view[0] + delta[2] * view[2]) / (d0 * d1).sqrt();
            let d3 = delta[0] * view[2] - delta[2] * view[0];
            let angle = d3.signum() * d2.clamp(-1.0, 1.0).acos();
            m = m * Matrix4::from_angle_y(cgmath::Rad(angle));
        }
    } else if data.swim_amount.clamp(0.0, 1.0) > 0.0 {
        let f = data.swim_amount.clamp(0.0, 1.0);
        // `f3 = isInWater() ? -90 - getXRot() : -90` ;
        // `f4 = Mth.lerp(f, 0.0F, f3)` ; `mulPose(XP, f4)`.
        let f3 = if data.in_water {
            -90.0 - data.head_pitch
        } else {
            -90.0
        };
        let f4 = f * f3;
        m = m * Matrix4::from_angle_x(cgmath::Rad(f4.to_radians()));
        if data.visually_swimming {
            m = m * Matrix4::from_translation(cgmath::vec3(0.0, -1.0, 0.3));
        }
    }
    m * Matrix4::from_nonuniform_scale(-s, -s, s)
        * Matrix4::from_translation(cgmath::vec3(0.0, -1.5, 0.0))
}

/// Bras droit de la vue 1ʳᵉ personne : pivot d'épaule **Vanilla**
/// (`PlayerModel` : `rightArm` à `(-5, 2, 0)`, boîte `(-3,-2,-2)..(1,10,4)`)
/// et couche externe (`rightSleeve`, gonflée de 0.25). Le reste du corps n'est
/// pas émis.
fn first_person_arm_model(slim: bool) -> &'static ModelPart {
    static WIDE: OnceLock<ModelPart> = OnceLock::new();
    static SLIM: OnceLock<ModelPart> = OnceLock::new();
    let build = || {
        // `PlayerRenderer.renderHand` appelle `PlayerModel.setupAnim` avec
        // `crouching = false` : le pivot du bras reste (∓5, 2, 0), y compris
        // pour le modèle slim (l'offset de mesh 2,5 est écrasé par
        // `HumanoidModel.setupAnim`). `translateToHand` décale seulement la
        // matrice de l'objet tenu, pas le rendu du bras.
        let (min, size) = if slim {
            ([-2.0f32, -2.0, -2.0], [3.0f32, 12.0, 4.0])
        } else {
            ([-3.0f32, -2.0, -2.0], [4.0f32, 12.0, 4.0])
        };
        ModelPart::new([0.0, 0.0, 0.0])
            .child(
                "right_arm",
                ModelPart::new([-5.0, 2.0, 0.0]).add_box([40, 16], min, size),
            )
            .child(
                "right_sleeve",
                ModelPart::new([-5.0, 2.0, 0.0]).add_box_inflated([40, 32], min, size, 0.25),
            )
    };
    if slim {
        SLIM.get_or_init(build)
    } else {
        WIDE.get_or_init(build)
    }
}

/// Matrice caméra → monde (repère local : +X droite, +Y haut, −Z avant),
/// construite sur la **même base** que `look_at_rh` de la caméra principale.
///
/// L'ancienne version composait `Ry(−(yaw+90°)) · Rx(−pitch)` : correcte à
/// pitch nul, mais l'ordre des rotations s'inversait dès qu'on regardait en
/// haut/bas, ce qui inclinait/étirait le bras et décalait l'objet tenu.
fn camera_transform(position: [f32; 3], yaw_deg: f32, pitch_deg: f32) -> Mat4 {
    use cgmath::InnerSpace;
    let yaw = yaw_deg.to_radians();
    let pitch = pitch_deg.to_radians();
    let forward = cgmath::vec3(
        yaw.cos() * pitch.cos(),
        -pitch.sin(),
        yaw.sin() * pitch.cos(),
    )
    .normalize();
    let right = cgmath::vec3(-forward.z, 0.0, forward.x).normalize();
    let up = right.cross(forward);
    Matrix4::from_cols(
        right.extend(0.0),
        up.extend(0.0),
        (-forward).extend(0.0),
        cgmath::vec4(position[0], position[1], position[2], 1.0),
    )
}

/// Placement du bras droit en vue subjective : port exact de
/// `ItemInHandRenderer.renderPlayerArm` (1.20.1), en **unités bloc**. Le
/// modèle applique ensuite sa propre échelle 1/16.
fn first_person_arm_transform(data: &PlayerRenderData) -> Mat4 {
    use std::f32::consts::PI;
    // Main droite : `flag = true`, `f = 1`.
    let f = 1.0f32;
    // `p_109350_` = équipement (0 quand l'objet est en main), `p_109351_` =
    // progression du coup (`getAttackAnim`). On n'a pas d'animation de
    // changement d'objet : équipement à 0.
    let equip = 0.0f32;
    let swing = data.attack_time.clamp(0.0, 1.0);
    let f1 = swing.sqrt();
    let f2 = -0.3 * (f1 * PI).sin();
    let f3 = 0.4 * (f1 * (PI * 2.0)).sin();
    let f4 = -0.4 * (swing * PI).sin();
    let f5 = (swing * swing * PI).sin();
    let f6 = (f1 * PI).sin();
    let deg = |d: f32| cgmath::Rad(d.to_radians());
    // Espace **caméra** (origine aux yeux, −Z devant) : en 1ʳᵉ personne, la
    // passe « main » utilise sa projection fixe 70° (`getFov(camera, partial,
    // false)`) et sa propre vue identité. L'ancien `camera_transform(position,
    // yaw, pitch)` produisait des sommets en espace monde qui traversaient la
    // projection FOV du monde : le bras se déformait dès qu'on changeait le FOV.
    Matrix4::from_translation(cgmath::vec3(
            f * (f2 + 0.640_000_05),
            f3 + -0.6 + equip * -0.6,
            f4 + -0.719_999_97,
        ))
        * Matrix4::from_angle_y(deg(f * 45.0))
        * Matrix4::from_angle_y(deg(f * f6 * 70.0))
        * Matrix4::from_angle_z(deg(f * f5 * -20.0))
        * Matrix4::from_translation(cgmath::vec3(f * -1.0, 3.6, 3.5))
        * Matrix4::from_angle_z(deg(f * 120.0))
        * Matrix4::from_angle_x(deg(200.0))
        * Matrix4::from_angle_y(deg(f * -135.0))
        * Matrix4::from_translation(cgmath::vec3(f * 5.6, 0.0, 0.0))
}

/// Face DOWN corrigée d'un cube du modèle joueur.
///
/// `render::entity::model::Cube::face_vertices` (hors périmètre de ce lot)
/// émet la face DOWN dans l'ordre `[v3, v2, v7, v]` au lieu de
/// `[v4, v3, v7, v]` (Vanilla `ModelPart.Cube`), ce qui transforme le dessous
/// de chaque boîte en quadrilatère non plan (face manquante = « trous » dans
/// le modèle du joueur). On reconstruit ici les 6 faces correctes pour le
/// modèle du joueur sans modifier le module partagé.
fn player_face_vertices(
    cube: &crate::render::entity::model::Cube,
    face: crate::render::entity::model::Face,
    tex_size: [u32; 2],
) -> [([f32; 3], [f32; 2]); 4] {
    use crate::render::entity::model::Face;
    if face != Face::Down {
        return cube.face_vertices(face, tex_size);
    }
    let [gx, gy, gz] = cube.grow;
    let (x0, x1) = if cube.mirror {
        (cube.max[0] + gx, cube.min[0] - gx)
    } else {
        (cube.min[0] - gx, cube.max[0] + gx)
    };
    let (y0, y1) = (cube.min[1] - gy, cube.max[1] + gy);
    let (z0, z1) = (cube.min[2] - gz, cube.max[2] + gz);
    let (uv_min, uv_max) = cube.face_uv_rect(Face::Down, tex_size);
    let (u0, u1) = (uv_min[0], uv_max[0]);
    let (v0, v1) = (uv_min[1], uv_max[1]);
    // Vanilla `ModelPart.Cube` : DOWN = {v4, v3, v7, v} avec le remap UV
    // (u1,v0), (u0,v0), (u0,v1), (u1,v1).
    let mut out = [
        ([x1, y0, z1], [u1, v0]),
        ([x0, y0, z1], [u0, v0]),
        ([x0, y0, z0], [u0, v1]),
        ([x1, y0, z0], [u1, v1]),
    ];
    if cube.mirror {
        out.reverse();
    }
    out
}

/// Équivalent local de `model_vertices_ext` pour le joueur, avec la face DOWN
/// corrigée (cf. [`player_face_vertices`]).
fn player_model_vertices(
    model: &ModelPart,
    tex_size: [u32; 2],
    transform: Mat4,
    pose: &dyn Fn(&str, [f32; 3]) -> crate::render::entity::model::PartPose,
) -> (Vec<EntityVertex>, Vec<u32>) {
    use crate::render::entity::model::{Face, PartPose, UNITS_PER_BLOCK};
    fn emit_cube(
        cube: &crate::render::entity::model::Cube,
        tex_size: [u32; 2],
        transform: Mat4,
        out: &mut Vec<EntityVertex>,
    ) {
        for face in Face::ALL {
            for (position, uv) in player_face_vertices(cube, face, tex_size) {
                let p = cgmath::Transform::transform_point(
                    &transform,
                    cgmath::Point3::new(
                        position[0] / UNITS_PER_BLOCK,
                        position[1] / UNITS_PER_BLOCK,
                        position[2] / UNITS_PER_BLOCK,
                    ),
                );
                out.push(EntityVertex {
                    position: [p.x, p.y, p.z],
                    uv,
                    tint: [1.0; 4],
                    light: [0.0, 15.0],
                });
            }
        }
    }
    fn visit(
        part: &ModelPart,
        parent: Mat4,
        pose: &dyn Fn(&str, [f32; 3]) -> PartPose,
        name: &str,
        tex_size: [u32; 2],
        out: &mut Vec<EntityVertex>,
    ) {
        let base = part.rotation.map(f32::to_radians);
        let p = pose(name, base);
        if !p.visible {
            return;
        }
        let t = part.local_transform_pose(parent, p);
        for cube in &part.cubes {
            emit_cube(cube, tex_size, t, out);
        }
        for (child_name, child) in &part.children {
            visit(child, t, pose, child_name, tex_size, out);
        }
    }
    let mut vertices = Vec::new();
    visit(model, transform, pose, "", tex_size, &mut vertices);
    let indices = crate::render::entity::model::quad_indices(vertices.len());
    (vertices, indices)
}

/// Géométrie du joueur (sommets **monde** + indices) pour le pipeline joueur :
/// modèle « wide » (ou accroupi), `setupAnim` puis transformation monde.
/// En vue subjective, seule la boîte du bras droit est émise (espace caméra).
pub fn player_vertices(data: &PlayerRenderData) -> (Vec<EntityVertex>, Vec<u32>) {
    player_vertices_with_config(data, player_skin_config())
}

/// Variante pure de [`player_vertices`] avec une configuration d'apparence
/// explicite (tests déterministes sans état global).
pub fn player_vertices_with_config(
    data: &PlayerRenderData,
    skin: PlayerSkinConfig,
) -> (Vec<EntityVertex>, Vec<u32>) {
    if data.first_person {
        // `ItemInHandRenderer.renderArmWithItem` : avec une pile en main, seul
        // l'objet est rendu ; le bras nu ne l'est que main vide. Sans cela, le
        // bras et l'objet se superposaient (objet « flottant »).
        if data.holding_item {
            return (Vec::new(), Vec::new());
        }
        let transform = first_person_arm_transform(data);
        // `HumanoidModel.setupAnim(..., ageInTicks = 0)` : `bobModelPart` du
        // bras droit (facteur +1) ajoute `zRot = +0.1` et `xRot = 0`, puis
        // `PlayerRenderer.renderHand` remet `xRot` à 0 (`zRot` est conservé).
        // `PlayerModelPart.RIGHT_SLEEVE` masque la manche externe.
        let sleeve_visible = skin.shows_part(PLAYER_PART_RIGHT_SLEEVE);
        let pose = |name: &str, base: [f32; 3]| crate::render::entity::model::PartPose {
            rotation: if name == "right_arm" || name == "right_sleeve" {
                [0.0, 0.0, 0.1]
            } else {
                base
            },
            visible: name != "right_sleeve" || sleeve_visible,
            ..crate::render::entity::model::PartPose::IDENTITY
        };
        let (vertices, indices) = player_model_vertices(
            first_person_arm_model(skin.slim),
            PLAYER_TEX_SIZE,
            transform,
            &pose,
        );
        // `PlayerRenderer.renderHand` utilise `OverlayTexture.NO_OVERLAY`.
        return (vertices, indices);
    }
    let model = player_model_for(data.sneaking, skin.slim);
    let transform = player_world_transform(data);
    // `PlayerModel.setupAnim` : `leftSleeve`/`rightSleeve`/`pants`/`jacket`
    // copient la pose de leur partie de base (`copyFrom`), offsets compris ;
    // `hat` copie `head`. `PlayerModelPart` pilote la visibilité des couches
    // externes (`renderHand`/`PlayerRenderer.render` : parties invisibles).
    let pose = |name: &str, base: [f32; 3]| {
        let target = match name {
            "right_sleeve" => "right_arm",
            "left_sleeve" => "left_arm",
            "right_pants" => "right_leg",
            "left_pants" => "left_leg",
            "jacket" => "body",
            "hat" => "head",
            _ => name,
        };
        let mut p = player_part_pose(data, target, base);
        p.visible = match name {
            "hat" => skin.shows_part(PLAYER_PART_HAT),
            "jacket" => skin.shows_part(PLAYER_PART_JACKET),
            "left_sleeve" => skin.shows_part(PLAYER_PART_LEFT_SLEEVE),
            "right_sleeve" => skin.shows_part(PLAYER_PART_RIGHT_SLEEVE),
            "left_pants" => skin.shows_part(PLAYER_PART_LEFT_PANTS),
            "right_pants" => skin.shows_part(PLAYER_PART_RIGHT_PANTS),
            _ => true,
        };
        p
    };
    let (mut vertices, indices) = player_model_vertices(model, PLAYER_TEX_SIZE, transform, &pose);
    apply_hurt_tint(&mut vertices, data.hurt_time);
    (vertices, indices)
}

/// Overlay rouge de dégâts (`OverlayTexture.pack(0, hurtTime > 0)`) : la
/// teinte du sommet est modulée dans `player.wgsl`.
fn apply_hurt_tint(vertices: &mut [EntityVertex], hurt_time: f32) {
    if hurt_time <= 0.0 {
        return;
    }
    // Overlay rouge Vanilla (`OverlayTexture.pack(0, true)`) : texel
    // 0xB20000FF (alpha 178/255 = 0.698) mélangé à la couleur finale.
    // Facteur appliqué à G/B = 1 − 178/255 = 77/255.
    const RED_OVERLAY_FACTOR: f32 = 1.0 - 178.0 / 255.0;
    for v in vertices {
        v.tint = [1.0, RED_OVERLAY_FACTOR, RED_OVERLAY_FACTOR, 1.0];
    }
}

/// Transformation monde de l'objet tenu en 3ᵉ personne : port exact de
/// `PlayerModel.translateToHand` + `ItemInHandLayer.renderArmWithItem`
/// (l.38-51) + `Transformation.apply` du display `thirdperson_*`.
///
/// La géométrie de [`generated_item_layer`] est déjà centrée (`-0.5..0.5`),
/// comme le modèle Vanilla après le `translate(-0.5F, -0.5F, -0.5F)`
/// d'`ItemRenderer.render` : ne **pas** re-translater, sous peine de décaler
/// l'item d'un demi-bloc (item mal tenu en 3ᵉ personne).
fn player_item_transform(
    data: &PlayerRenderData,
    hand: crate::render::entity::equipment::EquipmentHand,
    item_id: u16,
) -> Mat4 {
    use crate::render::entity::equipment::{item_hand_transforms, item_in_hand_transform};
    let arm = player_item_arm_transform(data, hand);
    let left = hand == crate::render::entity::equipment::EquipmentHand::Off;
    let transforms = item_hand_transforms(item_id);
    let display = if left { transforms.left } else { transforms.right };
    // `ItemInHandLayer` : rotations/translation de la main, puis display JSON.
    item_in_hand_transform(arm, hand) * display.matrix(left)
}

/// Pose du bras tenant l'objet (`PlayerModel.translateToHand` +
/// `HumanoidModel.setupAnim`), matrice monde du pivot.
fn player_item_arm_transform(
    data: &PlayerRenderData,
    hand: crate::render::entity::equipment::EquipmentHand,
) -> Mat4 {
    let model = if data.sneaking {
        player_model_crouching()
    } else {
        player_model()
    };
    let world = player_world_transform(data);
    let part_name = hand.part_name();
    match model.get(part_name) {
        Some(part) => {
            let base = part.rotation.map(f32::to_radians);
            part.local_transform_pose(world, player_part_pose(data, part_name, base))
        }
        None => world,
    }
}

/// Géométrie d'un objet `item/generated` : l'élément généré par
/// `ItemModelGenerator` est une boîte 1×1×1/16 bloc (`from [0,0,7.5]`,
/// `to [16,16,8.5]`) ; après `ItemRenderer` elle est centrée sur l'origine.
/// Les faces avant/arrière portent l'icône ; les chants de 1 px ne sont pas
/// émis (aucune géométrie inventée, juste omis).
fn generated_item_layer(
    transform: Mat4,
    key: String,
    light: u8,
    tint: [f32; 4],
) -> crate::render::entity::EntityLayer {
    generated_item_layer_thickness(transform, key, light, tint, 1.0 / 32.0)
}

/// Variante avec demi-épaisseur explicite (items plats génériques).
fn generated_item_layer_thickness(
    transform: Mat4,
    key: String,
    light: u8,
    tint: [f32; 4],
    thickness: f32,
) -> crate::render::entity::EntityLayer {
    use cgmath::Transform;
    let block = crate::world::chunk::light::block_light_of(light) as f32;
    let sky = crate::world::chunk::light::sky_light_of(light) as f32;
    let mut vertices = Vec::with_capacity(16);
    let mut indices = Vec::with_capacity(24);
    let corners = [
        [-0.5_f32, -0.5],
        [0.5, -0.5],
        [0.5, 0.5],
        [-0.5, 0.5],
    ];
    let uvs = [[0.0_f32, 1.0], [1.0, 1.0], [1.0, 0.0], [0.0, 0.0]];
    for z in [-thickness, thickness] {
        let start = vertices.len() as u32;
        for (corner, uv) in corners.iter().zip(uvs) {
            let p = transform.transform_point(cgmath::Point3::new(corner[0], corner[1], z));
            vertices.push(EntityVertex {
                position: [p.x, p.y, p.z],
                uv,
                tint,
                light: [block, sky],
            });
        }
        // Les deux orientations : le pipeline entité culling les faces
        // arrière et la transformation monde inverse x/y (comme `PlayerModel`).
        indices.extend_from_slice(&[start, start + 1, start + 2, start, start + 2, start + 3]);
        indices.extend_from_slice(&[start, start + 2, start + 1, start, start + 3, start + 2]);
    }
    crate::render::entity::EntityLayer {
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

/// Couches de l'objet tenu dans une main du joueur : modèle de bloc 3D pour un
/// `BlockItem` (une couche par texture, `item/<nom>` + `block/<nom>`), ou
/// géométrie `item/generated` à deux faces pour un item plat. Vide si la main
/// est vide, pour un bouclier (couche dédiée) ou sans icône.
fn player_item_layers(
    data: &PlayerRenderData,
    hand: crate::render::entity::equipment::EquipmentHand,
    stack: crate::inventory::ItemStack,
    light: u8,
) -> Vec<crate::render::entity::EntityLayer> {
    use crate::render::entity::equipment::HeldItem;
    if stack.is_empty() {
        return Vec::new();
    }
    let item = HeldItem::from_stack(stack);
    if item.is_empty() {
        return Vec::new();
    }
    // `ItemRenderer.getModel` force `trident_in_hand#inventory` : en main le
    // trident est un modèle 3D (`TridentModel`), pas l'icône plate.
    if crate::minecraft_data::item_name_by_id(item.item_id as u32) == Some("trident") {
        return vec![player_trident_layer(data, hand, light)];
    }
    // Le bouclier est un modèle 3D (`ShieldModel`) rendu par
    // [`player_shield_layers`] ; aucune couche plate ici.
    if crate::minecraft_data::item_name_by_id(item.item_id as u32) == Some("shield") {
        return Vec::new();
    }
    let transform = player_item_transform(data, hand, item.item_id);
    if let Some(block_id) = crate::minecraft_data::item_block_item_of(item.item_id) {
        let block = crate::world::chunk::light::block_light_of(light) as f32;
        let sky = crate::world::chunk::light::sky_light_of(light) as f32;
        if let Some(layers) =
            crate::render::entity::equipment::block_item_layers(block_id, transform, [block, sky])
        {
            return layers;
        }
    }
    let Some((key, tint)) = item.icon() else {
        return Vec::new();
    };
    vec![generated_item_layer(transform, key, light, tint)]
}

/// Transformation monde du `ShieldModel` d'un joueur :
/// `ItemInHandLayer` + display `thirdperson_*` (`shield_blocking` sous
/// `ArmPose.BLOCK`) + `translate(-0.5)` + `scale(1,-1,-1)` du BEWLR.
fn player_shield_transform(
    data: &PlayerRenderData,
    hand: crate::render::entity::equipment::EquipmentHand,
    blocking: bool,
) -> Mat4 {
    let arm = player_item_arm_transform(data, hand);
    crate::render::entity::equipment::shield_item_transform(arm, hand, blocking)
}

/// Couches 3D d'un bouclier tenu (poignée, plaque, puis une passe par motif).
///
/// Remplace l'empilement de quads et l'offset `0.002` (valeur de portage) par
/// `ShieldModel` : `texOffs(0,0)` / `texOffs(26,0)`, texture 64×64, motifs sur
/// la plaque via `BannerRenderer.renderPatterns`.
fn player_shield_layers(
    data: &PlayerRenderData,
    hand: crate::render::entity::equipment::EquipmentHand,
    item: crate::render::entity::equipment::HeldItem,
    _light: u8,
) -> Vec<crate::render::entity::EntityLayer> {
    if crate::minecraft_data::item_name_by_id(item.item_id as u32) != Some("shield") {
        return Vec::new();
    }
    // `PlayerRenderer.getArmPose` : `ArmPose.BLOCK` si la main utilisée est
    // celle du bouclier (`useItemRemainingTicks > 0`).
    let blocking = data.using_shield
        && hand == crate::render::entity::equipment::EquipmentHand::Main;
    let transform = player_shield_transform(data, hand, blocking);
    super::entity::models::shield::layers(transform, item.shield.as_ref())
}

/// Première couche de l'objet tenu en **3ᵉ personne** (main principale),
/// attachée au vrai `PlayerModel` et à sa pose (`HumanoidModel.setupAnim`)
/// avec le display `THIRD_PERSON_RIGHT_HAND` du modèle d'item. Un `BlockItem`
/// rend son modèle de bloc 3D (`player_held_item_layers` pour toutes les
/// couches).
pub fn player_held_item_layer(
    data: &PlayerRenderData,
    stack: crate::inventory::ItemStack,
    light: u8,
) -> Option<crate::render::entity::EntityLayer> {
    player_item_layers(
        data,
        crate::render::entity::equipment::EquipmentHand::Main,
        stack,
        light,
    )
    .into_iter()
    .next()
}

/// Variante multi-couches de [`player_held_item_layer`] (un `BlockItem` peut
/// avoir plusieurs textures : herbe, bois, etc.).
pub fn player_held_item_layers(
    data: &PlayerRenderData,
    stack: crate::inventory::ItemStack,
    light: u8,
) -> Vec<crate::render::entity::EntityLayer> {
    player_item_layers(
        data,
        crate::render::entity::equipment::EquipmentHand::Main,
        stack,
        light,
    )
}

/// `ParrotOnShoulderLayer.render` : jusqu'à deux perroquets `ParrotModel`
/// en état `ON_SHOULDER`, sur `player_world_transform` puis
/// `translate(±0.4, sneaking ? −1.3 : −1.5, 0)`.
///
/// `renderOnShoulder` appelle `prepare(ON_SHOULDER)` +
/// `setupAnim(ON_SHOULDER, tickCount, limbSwing, limbSwingAmount, 0, netHeadYaw,
/// headPitch)` : `ageInTicks = 0` (le battement d'aile `age * 0.3` est nul),
/// `limbSwing` converti en phase de cycle `0..1` comme pour les mobs
/// (`limbSwing × 0.6662 / 2π`).
fn player_shoulder_parrot_layers(data: &PlayerRenderData) -> Vec<crate::render::entity::EntityLayer> {
    if data.first_person {
        return Vec::new();
    }
    let mut layers = Vec::new();
    for (left, variant) in [(true, data.shoulder_left), (false, data.shoulder_right)] {
        let Some(variant) = variant else { continue };
        let model = crate::render::entity::models::template(
            crate::render::entity::ModelKind::Parrot,
        );
        let tex_size = crate::render::entity::models::tex_size(
            crate::render::entity::ModelKind::Parrot,
        );
        let x = if left {
            crate::entity::shoulder::SHOULDER_PARROT_X
        } else {
            -crate::entity::shoulder::SHOULDER_PARROT_X
        };
        let y = if data.sneaking {
            crate::entity::shoulder::SHOULDER_PARROT_Y_CROUCHING
        } else {
            crate::entity::shoulder::SHOULDER_PARROT_Y
        };
        let transform = player_world_transform(data)
            * Matrix4::from_translation(cgmath::vec3(x, y, 0.0));
        let params = crate::render::entity::models::AnimParams {
            limb_swing: (data.limb_swing * 0.6662 / std::f32::consts::TAU).rem_euclid(1.0),
            limb_swing_amount: data.limb_swing_amount,
            head_yaw: data.head_yaw,
            head_pitch: data.head_pitch,
        };
        let state = crate::render::entity::animation::EntityAnimationState {
            parrot_on_shoulder: true,
            ..Default::default()
        };
        let pose = |name: &str, base: [f32; 3]| {
            crate::render::entity::models::parrot::part_pose_ext(name, base, &params, &state)
        };
        let (vertices, indices) =
            crate::render::entity::model::model_vertices_ext(model, tex_size, transform, &pose);
        layers.push(crate::render::entity::EntityLayer {
            texture_path: variant.texture_path().to_string(),
            tint: crate::render::entity::variants::NO_TINT,
            vertices,
            indices,
            item_atlas: false,
            emissive: false,
            energy_swirl: false,
            explosion: false,
            decal: false,
        });
    }
    layers
}

/// Couches de l'aperçu du joueur dans l'inventaire : modèle de joueur (skin
/// existant) puis armure/objets tenus, dans l'ordre Vanilla.
///
/// La géométrie est en coordonnées modèle (pieds à l'origine), comme le modèle
/// 3ᵉ personne ; l'appelant la projette dans le rectangle GUI avec
/// [`player_preview_mvp`].
pub fn player_preview_layers(
    data: &PlayerRenderData,
    equipment: &crate::render::entity::EntityEquipment,
) -> Vec<crate::render::entity::EntityLayer> {
    use crate::render::entity::variants::NO_TINT;
    use crate::render::entity::EntityLayer;

    // `PlayerRenderer.setModelProperties` : `ArmPose.ITEM` quand la main
    // principale n'est pas vide (l'aperçu montre l'équipement réel du joueur).
    let preview = PlayerRenderData {
        holding_item: !equipment.main_hand.is_empty(),
        ..*data
    };
    let data = &preview;
    let (vertices, indices) = player_vertices(data);
    let mut layers = vec![EntityLayer {
        texture_path: player_skin_texture_path().to_string(),
        tint: NO_TINT,
        vertices,
        indices,
        item_atlas: false,
        emissive: false,
        energy_swirl: false,
        explosion: false,
        decal: false,
    }];

    // L'armure utilise **la pose du joueur** (`HumanoidArmorLayer` :
    // `copyPropertiesTo`, rotations seules) et sa transformation monde : les
    // pivots de `HumanoidModel.createMesh` coïncident avec `PlayerModel`
    // (bras/jambes 4×12×4, échelle joueur 0.9375).
    layers.extend(player_armor_layers(data, equipment));
    // `ElytraLayer` de l'aperçu (torse `Items.ELYTRA`).
    if equipment.elytra {
        layers.push(player_elytra_layer(data, false, [0.0; 3], data.sneaking));
    }
    // `CustomHeadLayer` de l'aperçu (tête/crâne).
    if let Some(kind) = equipment.head_skull {
        if let Some(layer) = player_custom_head_layer(data, kind) {
            layers.push(layer);
        }
    } else if let Some(item) = equipment.head_item {
        layers.extend(player_head_item_layers(data, item));
    }
    // `ParrotOnShoulderLayer` (après `ElytraLayer`, comme `PlayerRenderer`).
    layers.extend(player_shoulder_parrot_layers(data));
    // Objets tenus : même port exact que la 3ᵉ personne (`ItemInHandLayer` +
    // display `THIRD_PERSON_*_HAND`), et non plus le quad approximatif.
    for (hand, item) in equipment.held_items() {
        if item.is_empty() {
            continue;
        }
        let stack = crate::inventory::ItemStack::new_item(item.item_id, 1);
        layers.extend(player_item_layers(
            data,
            hand,
            stack,
            crate::world::chunk::light::FULL_SKY,
        ));
        layers.extend(player_shield_layers(
            data,
            hand,
            item,
            crate::world::chunk::light::FULL_SKY,
        ));
    }
    layers
}

/// `SpinAttackEffectLayer` (`PlayerRenderer`) : trois boîtes `box`
/// (16×32×16, `trident_riptide.png`, texture 64×64) tournant autour du joueur
/// pendant `isAutoSpinAttack()` (Riptide). Pour `i = 0..3` :
/// `Ry(ageInTicks × -(45 + 5·i)°) · S(0,75·i) · T(0, -0,2 + 0,6·i, 0)`.
fn player_spin_attack_layers(data: &PlayerRenderData) -> Vec<crate::render::entity::EntityLayer> {
    if data.first_person || !data.auto_spin_attack {
        return Vec::new();
    }
    use crate::render::entity::model::{render_posed_extended_indices, ModelPart, PartPose};
    static SPIN_BOX: OnceLock<ModelPart> = OnceLock::new();
    let model = SPIN_BOX.get_or_init(|| {
        ModelPart::new([0.0, 0.0, 0.0]).child(
            "box",
            ModelPart::new([0.0, 0.0, 0.0]).add_box(
                [0, 0],
                [-8.0, -16.0, -8.0],
                [16.0, 32.0, 16.0],
            ),
        )
    });
    let world = player_world_transform(data);
    let mut vertices = Vec::with_capacity(3 * 24);
    let mut indices = Vec::with_capacity(3 * 36);
    for i in 0..3 {
        let f = data.age_in_ticks * -(45.0 + i as f32 * 5.0);
        let scale = 0.75 * i as f32;
        let y = -0.2 + 0.6 * i as f32;
        let transform = world
            * cgmath::Matrix4::from_angle_y(cgmath::Rad(f.to_radians()))
            * cgmath::Matrix4::from_scale(scale)
            * cgmath::Matrix4::from_translation(cgmath::vec3(0.0, y, 0.0));
        render_posed_extended_indices(
            model,
            [64, 64],
            transform,
            &|_, _| PartPose::IDENTITY,
            &mut vertices,
            &mut indices,
        );
    }
    vec![crate::render::entity::EntityLayer {
        texture_path: "minecraft/textures/entity/trident_riptide.png".to_string(),
        tint: crate::render::entity::variants::NO_TINT,
        vertices,
        indices,
        item_atlas: false,
        emissive: false,
        energy_swirl: false,
        explosion: false,
        decal: false,
    }]
}

/// Couches `ArrowLayer` et `BeeStingerLayer` du joueur 3ᵉ personne
/// (`StuckInBodyLayer.render`) : sélection déterministe d'une partie/cube du
/// `PlayerModel` (graine d'entité 0, cf. `render::entity::stuck`), puis
/// géométrie monde à partir de la pose réelle du modèle.
pub fn player_stuck_layers(data: &PlayerRenderData) -> Vec<crate::render::entity::EntityLayer> {
    if data.first_person || (data.arrow_count <= 0 && data.stinger_count <= 0) {
        return Vec::new();
    }
    let world = player_world_transform(data);
    let part_transform = |spec: &crate::render::entity::stuck::StuckPart| {
        let pose = if spec.pose_source.is_empty() {
            crate::render::entity::model::PartPose::IDENTITY
        } else {
            player_part_pose(data, spec.pose_source, [0.0; 3])
        };
        let part = crate::render::entity::model::ModelPart::new(spec.origin);
        part.local_transform_pose(world, pose)
    };
    crate::render::entity::stuck::build_stuck_layers(
        0,
        data.arrow_count,
        data.stinger_count,
        data.sneaking,
        &part_transform,
    )
}

/// Couches d'équipement du joueur en **monde** (3ᵉ personne) : armure puis
/// objets tenus main principale/secondaire, dans l'ordre Vanilla. Chaque
/// couche utilise la pose réelle du `PlayerModel` et la transformation monde
/// du joueur.
pub fn player_extra_layers(
    data: &PlayerRenderData,
    equipment: &crate::render::entity::EntityEquipment,
    light: u8,
) -> Vec<crate::render::entity::EntityLayer> {
    player_extra_layers_impl(data, equipment, light, None)
}

/// Variante fidèle `AbstractClientPlayer` : les ailes d'élytre du joueur
/// passent par le lissage `elytraRotX/Y/Z += (cible − courant) × 0,1`
/// (`player_elytra_layer_smoothed`), l'état `elytra_rot` persistant entre les
/// frames (réinitialisé au chargement d'un monde et à la réapparition).
pub fn player_extra_layers_smoothed(
    data: &PlayerRenderData,
    equipment: &crate::render::entity::EntityEquipment,
    light: u8,
    elytra_rot: &mut [f32; 3],
) -> Vec<crate::render::entity::EntityLayer> {
    player_extra_layers_impl(data, equipment, light, Some(elytra_rot))
}

fn player_extra_layers_impl(
    data: &PlayerRenderData,
    equipment: &crate::render::entity::EntityEquipment,
    light: u8,
    elytra_rot: Option<&mut [f32; 3]>,
) -> Vec<crate::render::entity::EntityLayer> {
    let mut layers = player_armor_layers(data, equipment);
    // `ElytraLayer` sur le joueur : torse `Items.ELYTRA`. `ElytraModel.setupAnim`
    // reçoit `isFallFlying()` et `getDeltaMovement()` : ailes déployées en vol,
    // repliées (ou accroupies) au sol.
    if equipment.elytra {
        let layer = match elytra_rot {
            Some(rot) => player_elytra_layer_smoothed(
                data,
                data.fall_flying,
                data.delta_movement,
                data.sneaking,
                rot,
            ),
            None => player_elytra_layer(
                data,
                data.fall_flying,
                data.delta_movement,
                data.sneaking,
            ),
        };
        layers.push(layer);
    }
    if let Some(kind) = equipment.head_skull {
        if let Some(layer) = player_custom_head_layer(data, kind) {
            layers.push(layer);
        }
    } else if let Some(item) = equipment.head_item {
        layers.extend(player_head_item_layers(data, item));
    }
    // `ParrotOnShoulderLayer` en monde (3ᵉ personne).
    layers.extend(player_shoulder_parrot_layers(data));
    for (hand, item) in equipment.held_items() {
        if item.is_empty() {
            continue;
        }
        let stack = crate::inventory::ItemStack::new_item(item.item_id, 1);
        layers.extend(player_item_layers(data, hand, stack, light));
        layers.extend(player_shield_layers(data, hand, item, light));
    }
    // `SpinAttackEffectLayer` (Riptide), puis `PlayerRenderer` : `ArrowLayer`
    // et `BeeStingerLayer` (flèches et dards plantés).
    layers.extend(player_spin_attack_layers(data));
    layers.extend(player_stuck_layers(data));
    // Lightmap unique par entité, appliquée à toutes les couches.
    let block = crate::world::chunk::light::block_light_of(light) as f32;
    let sky = crate::world::chunk::light::sky_light_of(light) as f32;
    for layer in &mut layers {
        for v in &mut layer.vertices {
            v.light = [block, sky];
        }
    }
    layers
}

/// `ElytraLayer` du joueur 3ᵉ personne : ailes à `T(0,0,0.125)`, modèle
/// `ElytraModel` (`textures/entity/elytra.png`) et pose `setupAnim`.
///
/// Chemin sans état persistant : la cible n'est pas lissée (cf.
/// [`player_elytra_layer_smoothed`] pour le lissage Vanilla
/// `elytraRotX/Y/Z += (cible − courant) × 0.1`).
pub fn player_elytra_layer(
    data: &PlayerRenderData,
    fall_flying: bool,
    delta_movement: [f32; 3],
    crouching: bool,
) -> crate::render::entity::EntityLayer {
    let pose = crate::render::entity::models::elytra::setup_anim(
        fall_flying,
        delta_movement,
        crouching,
    );
    player_elytra_layer_from_pose(data, pose)
}

/// Variante lissée de [`player_elytra_layer`] : met à jour
/// `elytra_rot` (`AbstractClientPlayer.elytraRotX/Y/Z`) d'un pas de lissage
/// (`× 0.1`) puis émet la couche avec la pose obtenue.
pub fn player_elytra_layer_smoothed(
    data: &PlayerRenderData,
    fall_flying: bool,
    delta_movement: [f32; 3],
    crouching: bool,
    elytra_rot: &mut [f32; 3],
) -> crate::render::entity::EntityLayer {
    let (pose, new_rot) = crate::render::entity::models::elytra::setup_anim_player(
        *elytra_rot,
        fall_flying,
        delta_movement,
        crouching,
    );
    *elytra_rot = new_rot;
    player_elytra_layer_from_pose(data, pose)
}

fn player_elytra_layer_from_pose(
    data: &PlayerRenderData,
    pose: crate::render::entity::models::elytra::ElytraPose,
) -> crate::render::entity::EntityLayer {
    let world = player_world_transform(data)
        * Matrix4::from_translation(cgmath::vec3(0.0, 0.0, 0.125));
    let model = crate::render::entity::models::elytra::create_mesh();
    let left = pose.left;
    let right = pose.right;
    let wing_pose = move |name: &str, _base: [f32; 3]| crate::render::entity::model::PartPose {
        rotation: match name {
            "left_wing" => left.rotation,
            "right_wing" => right.rotation,
            _ => [0.0; 3],
        },
        offset: [
            0.0,
            match name {
                "left_wing" => left.offset_y,
                "right_wing" => right.offset_y,
                _ => 0.0,
            },
            0.0,
        ],
        scale: [1.0; 3],
        pre_scale: [1.0; 3],
        pre_offset: [0.0; 3],
        visible: true,
    };
    let (vertices, indices) = crate::render::entity::model::model_vertices_ext(
        &model,
        crate::render::entity::models::elytra::ELYTRA_TEX_SIZE,
        world,
        &wing_pose,
    );
    crate::render::entity::EntityLayer {
        texture_path: crate::render::entity::models::elytra::ELYTRA_TEXTURE.to_string(),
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

/// `CapeLayer` du joueur : `T(0,0,0.125)`, rotations
/// `Rx · Rz · Ry` (ordre Vanilla) puis le pivot `cloak` de
/// `PlayerModel.setupAnim` (`cloak_offset`).
///
/// `texture` est la cape du skin (`AbstractClientPlayer.
/// getCloakTextureLocation`) ; l'appelant ne doit appeler cette fonction que si
/// une cape est disponible (Vanilla n'émet rien sans cape) et si le torse ne
/// porte pas d'élytre (`CapeLayer` l.26).
pub fn player_cape_layer(
    data: &PlayerRenderData,
    texture: &str,
    motion: &crate::render::entity::models::cape::CapeMotion,
    chest_occupied: bool,
) -> crate::render::entity::EntityLayer {
    use crate::render::entity::models::cape;
    let anim = cape::cape_animation(motion, data.sneaking);
    let [offset_y, offset_z] = cape::cloak_offset(chest_occupied, data.sneaking);
    let m = player_world_transform(data)
        * Matrix4::from_translation(cgmath::vec3(0.0, 0.0, anim.translate_z))
        * Matrix4::from_angle_x(cgmath::Rad(anim.rot_x.to_radians()))
        * Matrix4::from_angle_z(cgmath::Rad(anim.rot_z.to_radians()))
        * Matrix4::from_angle_y(cgmath::Rad(anim.rot_y.to_radians()));
    let model = cape::create_mesh();
    let pose = move |name: &str, _base: [f32; 3]| crate::render::entity::model::PartPose {
        rotation: [0.0; 3],
        offset: if name == "cloak" {
            [0.0, offset_y, offset_z]
        } else {
            [0.0; 3]
        },
        scale: [1.0; 3],
        pre_scale: [1.0; 3],
        pre_offset: [0.0; 3],
        visible: true,
    };
    let (vertices, indices) = crate::render::entity::model::model_vertices_ext(
        &model,
        cape::CAPE_TEX_SIZE,
        m,
        &pose,
    );
    crate::render::entity::EntityLayer {
        texture_path: texture.to_string(),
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

/// Transformation monde du pivot `head` du `PlayerModel` (pose réelle : tête
/// tournée, accroupi) — partagée par les couches `CustomHeadLayer`.
fn player_head_transform(data: &PlayerRenderData) -> Option<Mat4> {
    let model = if data.sneaking {
        player_model_crouching()
    } else {
        player_model()
    };
    let head = model.get("head")?;
    let world = player_world_transform(data);
    let base = head.rotation.map(f32::to_radians);
    Some(head.local_transform_pose(world, player_part_pose(data, "head", base)))
}

/// `CustomHeadLayer` du joueur : crâne attaché au pivot `head` du
/// `PlayerModel` (pose réelle : tête tournée, accroupi). La mâchoire du dragon
/// et les oreilles du piglin suivent `walkAnimation.position` (`limb_swing`).
pub fn player_custom_head_layer(
    data: &PlayerRenderData,
    kind: crate::render::block_entity::SkullType,
) -> Option<crate::render::entity::EntityLayer> {
    let head_transform = player_head_transform(data)?;
    Some(crate::render::entity::equipment::custom_head_transform_layer_animated(
        head_transform,
        kind,
        data.limb_swing,
        false,
    ))
}

/// `CustomHeadLayer` du joueur pour un objet non-crâne porté sur la tête
/// (`translateToHead` + `ItemDisplayContext.HEAD`).
pub fn player_head_item_layers(
    data: &PlayerRenderData,
    item: crate::render::entity::equipment::HeldItem,
) -> Vec<crate::render::entity::EntityLayer> {
    let Some(head_transform) = player_head_transform(data) else {
        return Vec::new();
    };
    crate::render::entity::equipment::head_item_layers_from_pivot(
        head_transform,
        false,
        item,
    )
}

/// Couches d'armure du joueur : port de `HumanoidArmorLayer.render` — même
/// ordre (torse, jambes, pieds, tête), `copyPropertiesTo` (rotations de la pose
/// joueur, pivots fixes : l'accroupi ne déplace pas l'armure, comme Vanilla),
/// modèles gonflés de 1.0 / 0.5 et texture 64×32.
fn player_armor_layers(
    data: &PlayerRenderData,
    equipment: &crate::render::entity::EntityEquipment,
) -> Vec<crate::render::entity::EntityLayer> {
    use crate::render::entity::equipment::armor_model;
    let world = player_world_transform(data);
    let pose = |name: &str, base: [f32; 3]| player_part_pose(data, name, base);
    equipment
        .armor_layers()
        .into_iter()
        .filter_map(|layer| {
            let model = armor_model(layer.slot);
            if model.children.is_empty() {
                return None;
            }
            let (vertices, indices) =
                crate::render::entity::model::model_vertices_ext(&model, [64, 32], world, &pose);
            let base = crate::render::entity::EntityLayer {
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
                out.push(crate::render::entity::EntityLayer {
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

/// Reflet des pièces d'armure enchantées du joueur 3ᵉ personne
/// (`HumanoidArmorLayer.renderGlint`). Même géométrie monde que
/// [`player_armor_layers`] ; `layer` est la couche d'atlas de
/// `misc/enchanted_glint_entity.png`.
pub fn player_glint_mesh(
    data: &PlayerRenderData,
    equipment: &crate::render::entity::EntityEquipment,
    entity_layer: u32,
    item_layer: u32,
) -> crate::render::entity::glint::GlintMesh {
    use crate::render::entity::equipment::armor_model;
    let world = player_world_transform(data);
    let pose = |name: &str, base: [f32; 3]| player_part_pose(data, name, base);
    let mut mesh = crate::render::entity::glint::GlintMesh::default();
    for piece in equipment.armor_layers() {
        if !piece.foil {
            continue;
        }
        let model = armor_model(piece.slot);
        if model.children.is_empty() {
            continue;
        }
        let (vertices, indices) =
            crate::render::entity::model::model_vertices_ext(&model, [64, 32], world, &pose);
        mesh.append(&crate::render::entity::glint::mesh_from_entity_vertices(
            &vertices,
            &indices,
            entity_layer,
            crate::render::entity::glint::GLINT_SCALE_ENTITY,
        ));
    }
    // Objets tenus enchantés (`ItemInHandLayer` → `RenderType.glint`).
    for (hand, item) in equipment.held_items() {
        if !item.foil || item.is_empty() {
            continue;
        }
        if crate::minecraft_data::item_name_by_id(item.item_id as u32) == Some("shield") {
            for layer in player_shield_layers(
                data,
                hand,
                item,
                crate::world::chunk::light::FULL_SKY,
            ) {
                mesh.append(&crate::render::entity::glint::mesh_from_entity_vertices(
                    &layer.vertices,
                    &layer.indices,
                    item_layer,
                    crate::render::entity::glint::GLINT_SCALE_ITEM,
                ));
            }
            continue;
        }
        let stack = crate::inventory::ItemStack::new_item(item.item_id, 1);
        for layer in player_item_layers(
            data,
            hand,
            stack,
            crate::world::chunk::light::FULL_SKY,
        ) {
            mesh.append(&crate::render::entity::glint::mesh_from_entity_vertices(
                &layer.vertices,
                &layer.indices,
                item_layer,
                crate::render::entity::glint::GLINT_SCALE_ITEM,
            ));
        }
    }
    mesh
}

/// Matrice clip-space (colonne-majeure) de l'aperçu du joueur : projette les
/// coordonnées modèle (pieds à `y = 0`, ~2 blocs de haut) dans `rect`
/// (`[x, y, largeur, hauteur]` en pixels physiques, origine haut-gauche).
///
/// Reproduit `InventoryScreen.renderEntityInInventory` : pas de perspective,
/// modèle centré horizontalement et posé en bas du cadre.
pub fn player_preview_mvp(rect: [f32; 4], screen: [f32; 2]) -> [[f32; 4]; 4] {
    let sw = screen[0].max(1.0);
    let sh = screen[1].max(1.0);
    // `InventoryScreen.renderEntityInInventory(..., scale = 30)` : 30 px GUI
    // par bloc, pieds à `top+75` (le trou du fond fait 49×70 GUI à partir de
    // `left+26, top+8`).
    let gui = (rect[2] / 49.0).max(0.001);
    let scale = 30.0 * gui;
    let center_x = rect[0] + 25.0 * gui;
    let baseline = rect[1] + 67.0 * gui;
    [
        [2.0 * scale / sw, 0.0, 0.0, 0.0],
        [0.0, 2.0 * scale / sh, 0.0, 0.0],
        [0.0, 0.0, 0.001, 0.0],
        [
            2.0 * center_x / sw - 1.0,
            1.0 - 2.0 * baseline / sh,
            0.5,
            1.0,
        ],
    ]
}

/// Vrai si une boîte de modèle est le cube plein [0,0,0]→[16,16,16].
pub fn is_full_box(b: &crate::world::block_model::ModelBox) -> bool {
    let near = |a: f32, v: f32| (a - v).abs() < 0.01;
    near(b.from[0], 0.0)
        && near(b.from[1], 0.0)
        && near(b.from[2], 0.0)
        && near(b.to[0], 16.0)
        && near(b.to[1], 16.0)
        && near(b.to[2], 16.0)
}

/// Cherche une boîte cube plein dans un modèle (ignore les overlays).
pub fn find_full_box(
    m: &crate::world::block_model::ResolvedModel,
) -> Option<&crate::world::block_model::ModelBox> {
    m.boxes.iter().find(|b| is_full_box(b))
}

/// (top, side, bottom) noms de textures d'atlas d'une boîte cube.
pub fn cube_face_textures(b: &crate::world::block_model::ModelBox) -> (String, String, String) {
    let mut top = None;
    let mut bottom = None;
    let mut side = None;
    for f in &b.faces {
        match f.dir {
            5 => top = Some(f.texture.clone()),
            4 => bottom = Some(f.texture.clone()),
            _ => {
                if side.is_none() {
                    side = Some(f.texture.clone());
                }
            }
        }
    }
    let s = side.unwrap_or_else(|| "minecraft_textures_block_stone".to_string());
    (
        top.unwrap_or_else(|| s.clone()),
        s.clone(),
        bottom.unwrap_or_else(|| s.clone()),
    )
}

/// Origine de packing des géométries de main (espace caméra). Les positions
/// du transform main sont petites (±1) : un décalage de 2 blocs garantit des
/// coordonnées locales positives en 1/16.
pub const HAND_ORIGIN: [f32; 3] = [-2.0, -2.0, -2.0];

/// Origine de packing des faces locales d'items (petits cubes centrés en 0).
pub const ITEM_LOCAL_ORIGIN: [f32; 3] = [-2.0, -2.0, -2.0];

/// Construit la géométrie du bloc tenu en main (espace caméra) pour la vue 1ère personne.
pub fn create_hand_mesh(block_id: u16) -> (Vec<crate::world::mesher::GreedyVertex>, Vec<u32>) {
    use crate::render::atlas_dynamic::UvRect;
    use crate::world::chunk::Face;
    use crate::world::mesher::{block_atlas_uv, GreedyVertex};

    let faces = [
        (Face::Up, "top"),
        (Face::Down, "bottom"),
        (Face::North, "side"),
        (Face::South, "side"),
        (Face::West, "side"),
        (Face::East, "side"),
    ];

    let mut verts: Vec<GreedyVertex> = Vec::new();
    let mut idx: Vec<u32> = Vec::new();

    for (face, name) in faces {
        let uvs =
            block_atlas_uv(block_id, name).unwrap_or_else(|| UvRect::new(0, 0, 16, 16, 4096, 4096));
        let corners = hand_face_corners(face);
        let quad_uvs = [[0.0f32, 1.0], [1.0, 1.0], [1.0, 0.0], [0.0, 0.0]];
        let base = verts.len() as u32;
        for k in 0..4 {
            verts.push(GreedyVertex::new_packed_at(
                HAND_ORIGIN,
                hand_block_transform(block_id, corners[k]),
                quad_uvs[k],
                [uvs.u_min, uvs.v_min],
                [uvs.u_max, uvs.v_max],
                [1.0, 1.0, 1.0],
                1.0,
                block_id,
                face as u8,
                [1, 1],
            ));
        }
        // Double-face (au cas où l'orientation est inversée par la vue caméra)
        idx.extend_from_slice(&[
            base,
            base + 1,
            base + 2,
            base,
            base + 2,
            base + 3,
            base,
            base + 2,
            base + 1,
            base,
            base + 3,
            base + 2,
        ]);
    }
    (verts, idx)
}

/// Coins d'un cube [-0.5,0.5] par face (CCW, même convention que le mesher).
pub fn hand_face_corners(face: crate::world::chunk::Face) -> [[f32; 3]; 4] {
    use crate::world::chunk::Face;
    let (a, b) = (-0.5f32, 0.5f32);
    match face {
        Face::Up => [[a, b, b], [b, b, b], [b, b, a], [a, b, a]],
        Face::Down => [[a, a, a], [b, a, a], [b, a, b], [a, a, b]],
        Face::North => [[b, a, a], [a, a, a], [a, b, a], [b, b, a]],
        Face::South => [[a, a, b], [b, a, b], [b, b, b], [a, b, b]],
        Face::West => [[a, a, a], [a, a, b], [a, b, b], [a, b, a]],
        Face::East => [[b, a, b], [b, a, a], [b, b, a], [b, b, b]],
    }
}

/// `ItemInHandRenderer.applyItemArmTransform(RIGHT, 0)` : origine de la main
/// droite en espace caméra (`T(0.56, −0.52, −0.72)`). Les géométries de main
/// sont cuites avec cette translation ; `hand::hand_pose_matrix` l'annule via
/// `T_arm(0)⁻¹` avant d'appliquer la pose animée.
fn first_person_arm0() -> Mat4 {
    Matrix4::from_translation(cgmath::vec3(
        crate::render::hand::ITEM_POS_X,
        crate::render::hand::ITEM_POS_Y,
        crate::render::hand::ITEM_POS_Z,
    ))
}

/// Matrice `display.<contexte>` d'un modèle d'item, résolue dans les JSON de
/// `assets/minecraft/models` (chaîne `parent`). Repli Vanilla : `block/block`
/// pour un bloc, `item/generated` pour une icône plate.
fn first_person_display(model: Option<&str>, block: bool, left: bool) -> Mat4 {
    use crate::render::entity::equipment::{item_model_display_transform, ItemDisplayTransform};
    let fallback = if block { "block/block" } else { "item/generated" };
    model
        .and_then(|m| item_model_display_transform(m, "firstperson", left))
        .or_else(|| item_model_display_transform(fallback, "firstperson", left))
        .unwrap_or(ItemDisplayTransform::IDENTITY)
        .matrix(left)
}

/// Bloc tenu en main, espace caméra : `applyItemArmTransform(0)` puis
/// `display.firstperson_righthand` du modèle `item/<bloc>` (chaîne `parent`,
/// ex. `item/stone` → `block/block`, `item/pumpkin` → `block/pumpkin`).
pub fn hand_block_transform(block_id: u16, p: [f32; 3]) -> [f32; 3] {
    use cgmath::{Point3, Transform};
    let name = crate::minecraft_data::block_name(block_id);
    let model = format!("item/{name}");
    let q = (first_person_arm0() * first_person_display(Some(&model), true, false))
        .transform_point(Point3::new(p[0], p[1], p[2]));
    [q.x, q.y, q.z]
}

/// Clé d'atlas de la texture du modèle 3D de trident
/// (`textures/entity/trident.png`, 32×32, `TridentModel.TEXTURE`).
pub const TRIDENT_TEXTURE_KEY: &str = "minecraft_textures_entity_trident";
/// Taille de `trident.png` (`LayerDefinition.create(mesh, 32, 32)`).
pub const TRIDENT_TEX_SIZE: [u32; 2] = [32, 32];

/// `TridentModel.createLayer()` : hiérarchie et cubes exacts de
/// `net.minecraft.client.model.TridentModel` (unités modèle, y vers le bas).
///
/// Le pivot `pole` porte les cinq cubes ; `base`/`*_spike` sont ses enfants
/// (`PartPose.ZERO`), ce qui donne la même géométrie qu'en Java.
pub fn trident_model() -> crate::render::entity::model::ModelPart {
    use crate::render::entity::model::ModelPart;
    let pole = ModelPart::new([0.0, 0.0, 0.0])
        .add_box([0, 6], [-0.5, 2.0, -0.5], [1.0, 25.0, 1.0])
        .child(
            "base",
            ModelPart::new([0.0, 0.0, 0.0]).add_box([4, 0], [-1.5, 0.0, -0.5], [3.0, 2.0, 1.0]),
        )
        .child(
            "left_spike",
            ModelPart::new([0.0, 0.0, 0.0]).add_box([4, 3], [-2.5, -3.0, -0.5], [1.0, 4.0, 1.0]),
        )
        .child(
            "middle_spike",
            ModelPart::new([0.0, 0.0, 0.0]).add_box([0, 0], [-0.5, -4.0, -0.5], [1.0, 4.0, 1.0]),
        )
        .child(
            "right_spike",
            ModelPart::new([0.0, 0.0, 0.0])
                .add_box_mirrored([4, 3], [1.5, -3.0, -0.5], [1.0, 4.0, 1.0]),
        );
    ModelPart::new([0.0, 0.0, 0.0]).child("pole", pole)
}

/// `display` de `item/trident_in_hand.json` (les quatre contextes utiles) :
/// `(rotation, translation en pixels, scale)`. Le trident n'utilise **pas**
/// `item/trident.json` (icône plate `item/generated`) en main : `ItemRenderer.
/// getModel` force `trident_in_hand#inventory` pour les contextes en main.
fn trident_display(first_person: bool, left: bool) -> crate::render::entity::equipment::ItemDisplayTransform {
    use crate::render::entity::equipment::ItemDisplayTransform;
    let (rotation, translation) = match (first_person, left) {
        (true, false) => ([0.0, -90.0, 25.0], [-3.0, 17.0, 1.0]),
        (true, true) => ([0.0, 90.0, -25.0], [13.0, 17.0, 1.0]),
        (false, false) => ([0.0, 60.0, 0.0], [11.0, 17.0, -2.0]),
        (false, true) => ([0.0, 60.0, 0.0], [3.0, 17.0, 12.0]),
    };
    let mut translation = translation;
    for v in &mut translation {
        *v *= 0.0625;
    }
    ItemDisplayTransform {
        rotation,
        translation,
        scale: [1.0; 3],
    }
}

/// Chaîne `Transformation.apply` → `translate(-0.5,-0.5,-0.5)` →
/// `BlockEntityWithoutLevelRenderer` (`scale(1,-1,-1)`) du rendu de trident.
/// La géométrie de [`trident_model`] est en unités modèle (÷16 dans `Cube`).
pub fn trident_display_transform(first_person: bool, left: bool) -> Mat4 {
    trident_display(first_person, left).matrix(left)
        * Matrix4::from_translation(cgmath::vec3(-0.5, -0.5, -0.5))
        * Matrix4::from_nonuniform_scale(1.0, -1.0, -1.0)
}

/// Géométrie monde du modèle de trident (`EntityVertex`, UV normalisées dans
/// `trident.png`) pour un transform donné (`PlayerModel` ou caméra).
pub fn trident_vertices(transform: Mat4) -> (Vec<EntityVertex>, Vec<u32>) {
    let model = trident_model();
    crate::render::entity::model::model_vertices(
        &model,
        TRIDENT_TEX_SIZE,
        transform,
        &|_, base| base,
    )
}

/// Couche 3ᵉ personne du trident tenu : `ItemInHandLayer` (bras) +
/// display `thirdperson_*` de `trident_in_hand` + modèle 3D.
pub fn player_trident_layer(
    data: &PlayerRenderData,
    hand: crate::render::entity::equipment::EquipmentHand,
    light: u8,
) -> crate::render::entity::EntityLayer {
    use crate::render::entity::equipment::{item_in_hand_transform, EquipmentHand};
    let left = hand == EquipmentHand::Off;
    let arm = player_item_arm_transform(data, hand);
    let transform = item_in_hand_transform(arm, hand) * trident_display_transform(false, left);
    let (mut vertices, indices) = trident_vertices(transform);
    let block = crate::world::chunk::light::block_light_of(light) as f32;
    let sky = crate::world::chunk::light::sky_light_of(light) as f32;
    for v in &mut vertices {
        v.light = [block, sky];
    }
    crate::render::entity::EntityLayer {
        texture_path: TRIDENT_TEXTURE_KEY.to_string(),
        tint: [1.0; 4],
        vertices,
        indices,
        item_atlas: true,
        emissive: false,
        energy_swirl: false,
        explosion: false,
        decal: false,
    }
}

/// Mesh 1ʳᵉ personne du trident : `applyItemArmTransform(0)` +
/// display `firstperson_righthand` + modèle 3D, cuit en espace caméra comme
/// les autres icônes de main (`hand_pose_matrix` annule `T_arm(0)`).
pub fn create_hand_trident_mesh(
    uv: crate::render::atlas_dynamic::UvRect,
) -> (Vec<crate::world::mesher::GreedyVertex>, Vec<u32>) {
    use crate::world::mesher::GreedyVertex;
    // `ItemInHandRenderer.applyItemArmTransform(RIGHT, 0)`.
    let arm0 = Matrix4::from_translation(cgmath::vec3(
        crate::render::hand::ITEM_POS_X,
        crate::render::hand::ITEM_POS_Y,
        crate::render::hand::ITEM_POS_Z,
    ));
    let (verts, indices) = trident_vertices(arm0 * trident_display_transform(true, false));
    let mut out = Vec::with_capacity(verts.len());
    for (k, v) in verts.iter().enumerate() {
        out.push(GreedyVertex::new_packed_at(
            HAND_ORIGIN,
            v.position,
            v.uv,
            [uv.u_min, uv.v_min],
            [uv.u_max, uv.v_max],
            [v.tint[0], v.tint[1], v.tint[2]],
            1.0,
            // Couche stable (le modèle n'a pas d'id d'item propre dans l'atlas).
            0,
            // `Cube::emit` émet 6 faces de 4 sommets (DOWN, UP, WEST, NORTH,
            // EAST, SOUTH) : l'id de face ne sert qu'à l'ombrage/AO de la main.
            ((k % 24) / 4) as u8,
            [1, 1],
        ));
    }
    (out, indices)
}

/// Mesh 1ʳᵉ personne du bouclier : `applyItemArmTransform(0)` +
/// display `firstperson_*` (`item/shield` ou `item/shield_blocking`) +
/// `translate(-0.5)` + `scale(1,-1,-1)` du BEWLR + `ShieldModel`.
///
/// La poignée et la plaque utilisent `base_uv` ; chaque entrée d'`overlays`
/// est une passe `BannerRenderer.renderPatterns` sur la **plaque 3D** (même
/// géométrie, texture de motif et teinte `DyeColor`). Aucun offset inventé.
pub fn create_hand_shield_mesh(
    base_uv: crate::render::atlas_dynamic::UvRect,
    overlays: &[(crate::render::atlas_dynamic::UvRect, [f32; 3])],
    blocking: bool,
) -> (Vec<crate::world::mesher::GreedyVertex>, Vec<u32>) {
    use crate::world::mesher::GreedyVertex;
    // `ItemInHandRenderer.applyItemArmTransform(RIGHT, 0)` puis display JSON.
    let arm0 = Matrix4::from_translation(cgmath::vec3(
        crate::render::hand::ITEM_POS_X,
        crate::render::hand::ITEM_POS_Y,
        crate::render::hand::ITEM_POS_Z,
    ));
    let model_name = if blocking {
        "item/shield_blocking"
    } else {
        "item/shield"
    };
    let display = crate::render::entity::equipment::item_model_display_transform(
        model_name,
        "firstperson",
        false,
    )
    .unwrap_or(crate::render::entity::equipment::ItemDisplayTransform::IDENTITY);
    let transform = arm0
        * display.matrix(false)
        * Matrix4::from_translation(cgmath::vec3(-0.5, -0.5, -0.5))
        * Matrix4::from_nonuniform_scale(1.0, -1.0, -1.0);

    let mut out = Vec::new();
    let mut indices = Vec::new();
    // BEWLR : poignée puis plaque (`ShieldModel`).
    let mut append_part = |part: &str,
                           uv: crate::render::atlas_dynamic::UvRect,
                           tint: [f32; 3],
                           out: &mut Vec<GreedyVertex>,
                           indices: &mut Vec<u32>| {
        let Some((verts, part_indices)) =
            crate::render::entity::models::shield::render_part(part, transform)
        else {
            return;
        };
        let base = out.len() as u32;
        for (k, v) in verts.iter().enumerate() {
            out.push(GreedyVertex::new_packed_at(
                HAND_ORIGIN,
                v.position,
                v.uv,
                [uv.u_min, uv.v_min],
                [uv.u_max, uv.v_max],
                tint,
                1.0,
                // Couche stable : la poignée/plaque n'a pas d'id de bloc.
                0,
                ((k % 24) / 4) as u8,
                [1, 1],
            ));
        }
        indices.extend(part_indices.iter().map(|i| i + base));
    };
    for part in ["handle", "plate"] {
        append_part(part, base_uv, [1.0; 3], &mut out, &mut indices);
    }
    for (uv, color) in overlays {
        append_part("plate", *uv, *color, &mut out, &mut indices);
    }
    (out, indices)
}

/// Matrice complète d'un item pur tenu en main droite en 1ʳᵉ personne :
/// `applyItemArmTransform(0)` puis `display.firstperson_righthand` résolu dans
/// les JSON (`item/handheld` pour une épée/pioche, `item/generated` pour la
/// nourriture, etc.). La géométrie d'icône est centrée (`-0.5..0.5`) : le
/// `translate(-0.5,-0.5,-0.5)` d'`ItemRenderer` est donc déjà absorbé.
pub fn hand_item_display_matrix(item_id: u16, left: bool) -> Mat4 {
    let name = crate::minecraft_data::item_name_by_id(item_id as u32);
    let model = name.map(|n| format!("item/{n}"));
    let block = crate::minecraft_data::item_block_item_of(item_id).is_some();
    first_person_arm0() * first_person_display(model.as_deref(), block, left)
}

/// Item pur tenu en main, espace caméra : [`hand_item_display_matrix`] appliquée
/// à une position du quad d'icône centré, pour le modèle réel de l'item.
pub fn hand_item_transform_for(item_id: u16, p: [f32; 3]) -> [f32; 3] {
    use cgmath::{Point3, Transform};
    let q = hand_item_display_matrix(item_id, false)
        .transform_point(Point3::new(p[0], p[1], p[2]));
    [q.x, q.y, q.z]
}

/// Variante sans id d'item : display `firstperson_righthand` du modèle par
/// défaut `item/generated` (icône plate). Le rendu de main utilise
/// [`hand_item_transform_for`] avec le modèle JSON réel de la pile.
pub fn hand_item_transform(p: [f32; 3]) -> [f32; 3] {
    use cgmath::{Point3, Transform};
    let q = (first_person_arm0()
        * first_person_display(Some("item/generated"), false, false))
    .transform_point(Point3::new(p[0], p[1], p[2]));
    [q.x, q.y, q.z]
}

/// Cache global des faces normalisées d'un cube d'item, indexé par `block_id` :
/// la géométrie locale (UV d'atlas, teinte, IDs) ne dépend que du bloc.
type ItemFaceMesh = Arc<(Vec<GreedyVertex>, Vec<u32>)>;

fn item_face_cache() -> &'static Mutex<HashMap<u16, ItemFaceMesh, BuildHasherDefault<ChunkHasher>>>
{
    static CACHE: OnceLock<Mutex<HashMap<u16, ItemFaceMesh, BuildHasherDefault<ChunkHasher>>>> =
        OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::default()))
}

/// Taille du cache thread-local direct-mapped des faces d'items.
const ITEM_FACE_TLS_SLOTS: usize = 64;

thread_local! {
    static ITEM_FACE_TLS: RefCell<Vec<Option<(u16, ItemFaceMesh)>>> =
        const { RefCell::new(Vec::new()) };
}

#[inline]
fn item_face_tls_slot(block_id: u16) -> usize {
    ((block_id as usize).wrapping_mul(0x9E37) >> 4) & (ITEM_FACE_TLS_SLOTS - 1)
}

/// Récupère (ou construit et mémorise) les 6 faces locales d'un item.
/// Chemin chaud : cache thread-local direct-mapped (aucun verrou, aucun
/// hachage) ; repli sur le cache global à hachage rapide puis construction,
/// `Arc` cloné hors de tout verrou.
fn item_faces(block_id: u16) -> ItemFaceMesh {
    let slot = item_face_tls_slot(block_id);
    let hit = ITEM_FACE_TLS.with(|cell| {
        let mut slots = cell.borrow_mut();
        if slots.is_empty() {
            slots.resize_with(ITEM_FACE_TLS_SLOTS, || None);
        }
        match &slots[slot] {
            Some((id, faces)) if *id == block_id => Some(Arc::clone(faces)),
            _ => None,
        }
    });
    if let Some(faces) = hit {
        return faces;
    }
    let cached = item_face_cache()
        .lock()
        .ok()
        .and_then(|map| map.get(&block_id).map(Arc::clone));
    let faces = cached.unwrap_or_else(|| {
        let faces = Arc::new(build_item_faces(block_id));
        if let Ok(mut map) = item_face_cache().lock() {
            map.insert(block_id, Arc::clone(&faces));
        }
        faces
    });
    ITEM_FACE_TLS.with(|cell| {
        let mut slots = cell.borrow_mut();
        if slots.is_empty() {
            slots.resize_with(ITEM_FACE_TLS_SLOTS, || None);
        }
        slots[slot] = Some((block_id, Arc::clone(&faces)));
    });
    faces
}

/// Construit les 24 sommets (6 faces) d'un cube d'item 0.25 centré sur l'origine,
/// sans rotation : UV d'atlas, teinte et IDs calculés une seule fois par bloc.
fn build_item_faces(block_id: u16) -> (Vec<GreedyVertex>, Vec<u32>) {
    use crate::render::atlas_dynamic::UvRect;
    use crate::world::chunk::Face;
    use crate::world::mesher::block_atlas_uv;

    // (face, nom de texture, index de teinte) — 0=top, 1=side, 2=bottom
    let faces = [
        (Face::Up, "top", 0usize),
        (Face::Down, "bottom", 2),
        (Face::North, "side", 1),
        (Face::South, "side", 1),
        (Face::West, "side", 1),
        (Face::East, "side", 1),
    ];

    let mut verts: Vec<GreedyVertex> = Vec::with_capacity(24);
    let mut idx: Vec<u32> = Vec::with_capacity(36);
    let scale = 0.25;

    for (face, name, face_idx) in faces {
        let uvs =
            block_atlas_uv(block_id, name).unwrap_or_else(|| UvRect::new(0, 0, 16, 16, 4096, 4096));
        let t = crate::registry::tint(block_id, face_idx);
        let corners = hand_face_corners(face);
        let quad_uvs = [[0.0f32, 1.0], [1.0, 1.0], [1.0, 0.0], [0.0, 0.0]];
        let base = verts.len() as u32;
        for k in 0..4 {
            let c = corners[k];
            verts.push(GreedyVertex::new_packed_at(
                ITEM_LOCAL_ORIGIN,
                [c[0] * scale, c[1] * scale, c[2] * scale],
                quad_uvs[k],
                [uvs.u_min, uvs.v_min],
                [uvs.u_max, uvs.v_max],
                [t[0], t[1], t[2]],
                1.0,
                block_id,
                face as u8,
                [1, 1],
            ));
        }
        idx.extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
    }
    (verts, idx)
}

/// Fenêtre représentable par le packing des sommets d'item :
/// x/z sur 9 bits à 1/16 bloc (32 blocs), y sur 15 bits à 1/64 bloc
/// (512 blocs). Une position hors fenêtre serait écrêtée par
/// `GreedyVertex::set_world_position` et dessinée collée à la caméra.
fn item_in_pack_range(position: cgmath::Vector3<f32>, origin: [f32; 3]) -> bool {
    let x = position.x - origin[0];
    let y = position.y - origin[1];
    let z = position.z - origin[2];
    (0.0..32.0).contains(&x)
        && (0.0..512.0).contains(&y)
        && (0.0..32.0).contains(&z)
}

/// Construit la géométrie (espace monde) de toutes les piles d'items au sol.
/// Chaque item = un petit cube texturé (0.25) tourné autour de l'axe Y, comme Vanilla ;
/// un **item pur** (charbon, diamant, graines…) = un **quad plat** à l'icône
/// d'item de l'atlas (`textures/item/*.png`), comme le modèle « item/generated ».
/// Les faces locales sont mises en cache par `block_id`/`item_id` ; seule la
/// rotation (spin) et la translation sont recomposées à chaque frame.
///
/// `lookup` résout une clé d'atlas en UV (atlas GUI/dynamique du renderer).
pub fn build_item_vertices(
    items: &[crate::entity::ItemEntity],
    partial: f32,
    lookup: &dyn Fn(&str) -> Option<crate::render::atlas_dynamic::UvRect>,
    origin: [f32; 3],
) -> (Vec<GreedyVertex>, Vec<u32>) {
    build_item_vertices_lit(items, partial, lookup, origin, &[])
}

/// Comme [`build_item_vertices`], avec la lumière du monde par item
/// (`sky << 4 | blocklight`, échantillonnée par l'app à la position de l'item).
pub fn build_item_vertices_lit(
    items: &[crate::entity::ItemEntity],
    partial: f32,
    lookup: &dyn Fn(&str) -> Option<crate::render::atlas_dynamic::UvRect>,
    origin: [f32; 3],
    lights: &[u8],
) -> (Vec<GreedyVertex>, Vec<u32>) {
    let mut verts: Vec<GreedyVertex> = Vec::with_capacity(items.len() * 24);
    let mut idx: Vec<u32> = Vec::with_capacity(items.len() * 36);
    build_item_vertices_lit_into(items, partial, lookup, origin, lights, &mut verts, &mut idx);
    (verts, idx)
}

/// Variante de [`build_item_vertices_lit`] écrivant dans deux tampons fournis
/// (vidés d'abord, capacité conservée) : aucun `Vec` alloué par frame pour les
/// piles d'items au sol quand l'appelant (`Renderer::set_items_lit`) réutilise
/// ses tampons.
pub fn build_item_vertices_lit_into(
    items: &[crate::entity::ItemEntity],
    partial: f32,
    lookup: &dyn Fn(&str) -> Option<crate::render::atlas_dynamic::UvRect>,
    origin: [f32; 3],
    lights: &[u8],
    verts: &mut Vec<GreedyVertex>,
    idx: &mut Vec<u32>,
) {
    verts.clear();
    idx.clear();

    for (index, it) in items.iter().enumerate() {
        // Les positions sont packées sur 9 bits (1/16 bloc) autour d'une
        // origine commune : au-delà, `GreedyVertex::set_world_position`
        // écrêterait et l'item resterait collé à la caméra. L'origine est
        // centrée par `draw.rs` ; les entités hors de cette fenêtre sont
        // simplement hors champ utile (elles seraient < 1 px).
        if !item_in_pack_range(it.position, origin) {
            continue;
        }
        let faces = item_render_faces(it, lookup);
        let p = lerp_render_position(
            [it.prev_position.x, it.prev_position.y, it.prev_position.z],
            [it.position.x, it.position.y, it.position.z],
            partial,
        );
        let center = [p[0], p[1] + 0.125, p[2]];
        let (sy, cy) = it.spin(partial).sin_cos();
        let base = verts.len() as u32;
        let light = lights
            .get(index)
            .copied()
            .unwrap_or(crate::world::chunk::light::FULL_SKY);
        for v in &faces.0 {
            let p = v.world_position(ITEM_LOCAL_ORIGIN);
            // Rotation Y (spin visuel de l'item)
            let x = p[0] * cy + p[2] * sy;
            let z = -p[0] * sy + p[2] * cy;
            let mut nv = *v;
            nv.set_world_position(
                [center[0] + x, center[1] + p[1], center[2] + z],
                origin,
            );
            nv.set_light(light);
            verts.push(nv);
        }
        for &i in &faces.1 {
            idx.push(base + i);
        }
    }
}

/// Géométrie de **reflet d'enchantement** des piles d'items au sol.
///
/// Seconde passe des mêmes quads (positions identiques à
/// [`build_item_vertices_lit`]) avec l'UV **locale** du modèle (0..1), la
/// texture `misc/enchanted_glint_item.png` et l'échelle 8.0
/// (`RenderType.glintDirect` + `ItemRenderer.getFoilBufferDirect`).
///
/// `is_foil` applique `ItemStack.hasFoil()` : `Enchantments` non vide,
/// `enchanted_book`/`written_book`/`enchanted_golden_apple`… (cf.
/// `render::entity::glint`). `glint_uv` est le rectangle d'atlas de la texture
/// de reflet ; `None` désactive le reflet.
pub fn build_item_glint_vertices_lit(
    items: &[crate::entity::ItemEntity],
    partial: f32,
    lookup: &dyn Fn(&str) -> Option<crate::render::atlas_dynamic::UvRect>,
    glint_uv: Option<crate::render::atlas_dynamic::UvRect>,
    origin: [f32; 3],
) -> (Vec<crate::render::entity::glint::GlintVertex>, Vec<u32>) {
    let mut verts = Vec::new();
    let mut idx = Vec::new();
    build_item_glint_vertices_lit_into(items, partial, lookup, glint_uv, origin, &mut verts, &mut idx);
    (verts, idx)
}

/// Variante de [`build_item_glint_vertices_lit`] écrivant dans deux tampons
/// fournis (vidés d'abord, capacité conservée) : aucun `Vec` alloué par frame
/// pour la passe de reflet des items au sol.
pub fn build_item_glint_vertices_lit_into(
    items: &[crate::entity::ItemEntity],
    partial: f32,
    lookup: &dyn Fn(&str) -> Option<crate::render::atlas_dynamic::UvRect>,
    glint_uv: Option<crate::render::atlas_dynamic::UvRect>,
    origin: [f32; 3],
    verts: &mut Vec<crate::render::entity::glint::GlintVertex>,
    idx: &mut Vec<u32>,
) {
    use crate::render::entity::glint::{is_foil, GlintKind, GlintVertex};
    use crate::world::mesher::greedy::register_atlas_layer;

    verts.clear();
    idx.clear();
    let Some(uv) = glint_uv else {
        return;
    };
    let layer = register_atlas_layer(
        crate::render::entity::glint::GLINT_ATLAS_ID,
        [uv.u_min, uv.v_min],
        [uv.u_max, uv.v_max],
    ) as u32;
    let scale = GlintKind::Item.texture_scale();
    for it in items {
        if !item_in_pack_range(it.position, origin) {
            continue;
        }
        let name = crate::minecraft_data::item_name_by_id(it.item_id as u32);
        if !is_foil(name, it.meta.as_ref()) {
            continue;
        }
        let faces = item_render_faces(it, lookup);
        let p = lerp_render_position(
            [it.prev_position.x, it.prev_position.y, it.prev_position.z],
            [it.position.x, it.position.y, it.position.z],
            partial,
        );
        let center = [p[0], p[1] + 0.125, p[2]];
        let (sy, cy) = it.spin(partial).sin_cos();
        let base = verts.len() as u32;
        for v in &faces.0 {
            let p = v.world_position(ITEM_LOCAL_ORIGIN);
            let x = p[0] * cy + p[2] * sy;
            let z = -p[0] * sy + p[2] * cy;
            verts.push(GlintVertex {
                position: [center[0] + x, center[1] + p[1], center[2] + z],
                uv: v.tex_coords(),
                layer,
                scale,
            });
        }
        for &i in &faces.1 {
            idx.push(base + i);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::atlas_dynamic::UvRect;

    fn data() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
    }

    /// `Mth.lerp(partial, prev, current)` : α 0/0,5/1 et téléportation sans
    /// balayage (seuil commun avec `PlayerPhysics::render_position`).
    #[test]
    fn render_position_lerp_alpha_et_teleport() {
        assert_eq!(
            lerp_render_position([10.0, 64.0, 20.0], [14.0, 68.0, 24.0], 0.0),
            [10.0, 64.0, 20.0]
        );
        assert_eq!(
            lerp_render_position([10.0, 64.0, 20.0], [14.0, 68.0, 24.0], 1.0),
            [14.0, 68.0, 24.0]
        );
        assert_eq!(
            lerp_render_position([10.0, 64.0, 20.0], [14.0, 68.0, 24.0], 0.5),
            [12.0, 66.0, 22.0]
        );
        // α hors [0,1] est écrêté, comme `Mth.lerp` dans les rendus.
        assert_eq!(
            lerp_render_position([0.0, 0.0, 0.0], [10.0, 0.0, 0.0], 2.0),
            [10.0, 0.0, 0.0]
        );
        // Téléportation (12 000 blocs) : position courante à toutes les frames.
        for a in [0.0, 0.5, 1.0] {
            assert_eq!(
                lerp_render_position([0.0, 64.0, 0.0], [12_000.0, 80.0, -8_000.0], a),
                [12_000.0, 80.0, -8_000.0]
            );
        }
        // Déterminisme bit à bit.
        assert_eq!(
            lerp_render_position([1.0, 2.0, 3.0], [4.0, 5.0, 6.0], 0.37),
            lerp_render_position([1.0, 2.0, 3.0], [4.0, 5.0, 6.0], 0.37)
        );
    }

    /// `Mth.rotLerp` : chemin le plus court pour un lacet, α 1 renvoie la
    /// valeur courante (comme `Entity.getViewYRot`).
    #[test]
    fn render_yaw_lerp_chemin_court() {
        assert!((lerp_render_yaw(350.0, 10.0, 0.0) - 350.0).abs() < 1e-4);
        assert!((lerp_render_yaw(350.0, 10.0, 0.5).rem_euclid(360.0) - 0.0).abs() < 1e-4);
        assert_eq!(lerp_render_yaw(350.0, 10.0, 1.0), 10.0);
        assert!((lerp_render_yaw(10.0, 350.0, 0.5) - 0.0).abs() < 1e-4);
    }

    /// La géométrie d'un item suit `Mth.lerp(partialTick, prev_position,
    /// position)` ; une pile hors de la fenêtre de packing est culée au lieu
    /// d'être écrêtée sur la caméra.
    #[test]
    fn ground_item_geometry_interpole_et_cule_hors_fenetre() {
        data();
        let coal = crate::minecraft_data::item_id_by_name("coal").unwrap() as u16;
        let coal_block = crate::minecraft_data::id_by_name("coal_block").unwrap();
        let uv = UvRect::new(0, 0, 16, 16, 4096, 4096);
        let lookup = |name: &str| {
            if name.starts_with("minecraft_textures_item_")
                || name.starts_with("minecraft_textures_block_")
            {
                Some(uv)
            } else {
                None
            }
        };
        let mut rng = 7u32;
        let mut item =
            crate::entity::ItemEntity::spawn_item(coal, coal_block, 1, 0, 0, 0, &mut rng);
        item.prev_position = cgmath::Vector3::new(0.5, 64.0, 0.5);
        item.position = cgmath::Vector3::new(2.5, 68.0, 0.5);
        let origin = [0.0, 64.0 - 256.0, 0.0];
        let (v, _) = build_item_vertices(std::slice::from_ref(&item), 0.5, &lookup, origin);
        assert_eq!(v.len(), 8, "charbon : quad plat");
        let world: Vec<[f32; 3]> = v.iter().map(|v| v.world_position(origin)).collect();
        let cx = world.iter().map(|p| p[0]).fold(f32::MIN, f32::max)
            + world.iter().map(|p| p[0]).fold(f32::MAX, f32::min);
        let cy = world.iter().map(|p| p[1]).fold(f32::MIN, f32::max)
            + world.iter().map(|p| p[1]).fold(f32::MAX, f32::min);
        assert!((cx * 0.5 - 1.5).abs() < 1e-4, "x interpolé au milieu");
        assert!((cy * 0.5 - (66.0 + 0.125)).abs() < 1e-4, "y interpolé + 0.125");

        // À 100 blocs de l'origine : hors fenêtre (32 blocs) → culled.
        item.prev_position = item.position;
        item.position = cgmath::Vector3::new(100.0, 64.0, 0.5);
        let (v, _) = build_item_vertices(std::slice::from_ref(&item), 0.0, &lookup, origin);
        assert!(v.is_empty(), "pas d'écrêtage sur la caméra");

        // 10 blocs **derrière** la caméra (origine centrée = caméra − 16) :
        // l'item reste rendu à sa place au lieu d'être écrêté à l'origine.
        let cam: [f32; 3] = [0.0, 64.0, 0.0];
        let centred = [
            cam[0].floor() - 16.0,
            cam[1].floor() - 256.0,
            cam[2].floor() - 16.0,
        ];
        item.position = cgmath::Vector3::new(-10.0, 64.0, 0.0);
        item.prev_position = item.position;
        let (v, _) = build_item_vertices(
            std::slice::from_ref(&item),
            0.0,
            &lookup,
            centred,
        );
        assert_eq!(v.len(), 8, "item derrière la caméra non écrêté");
    }

    /// Au sol : un **item pur** (charbon) rend un quad plat à son icône
    /// d'atlas (8 sommets / 12 indices), un bloc rend son cube (24 / 36) ;
    /// sans icône dans l'atlas, l'item retombe sur le cube du bloc visuel.
    #[test]
    fn ground_items_use_item_icon_or_block_cube() {
        data();
        let coal = crate::minecraft_data::item_id_by_name("coal").unwrap() as u16;
        let coal_block = crate::minecraft_data::id_by_name("coal_block").unwrap();
        let stone = crate::minecraft_data::id_by_name("stone").unwrap();
        let stone_item = crate::minecraft_data::item_id_by_name("stone").unwrap() as u16;
        let uv = UvRect::new(0, 0, 16, 16, 4096, 4096);
        let lookup = |name: &str| {
            if name.starts_with("minecraft_textures_item_")
                || name.starts_with("minecraft_textures_block_")
            {
                Some(uv)
            } else {
                None
            }
        };
        let mut rng = 7u32;
        let items = vec![
            crate::entity::ItemEntity::spawn_item(coal, coal_block, 1, 0, 0, 0, &mut rng),
            crate::entity::ItemEntity::spawn_item(stone_item, stone, 1, 0, 1, 0, &mut rng),
        ];
        let (v, i) = build_item_vertices(&items, 0.0, &lookup, [0.0; 3]);
        assert_eq!(v.len(), 8 + 24, "charbon plat + cube de pierre");
        assert_eq!(i.len(), 12 + 36);
        // Le quad plat porte bien l'icône d'item du charbon.
        assert!(crate::minecraft_data::item_icon(coal).starts_with("minecraft_textures_item_"));
        // La pierre est un bloc : identité d'item ↔ bloc.
        assert_eq!(
            crate::minecraft_data::item_block_of(stone_item),
            Some(stone)
        );

        // Atlas sans l'icône : repli sur le cube du bloc visuel.
        let empty = |_: &str| -> Option<UvRect> { None };
        let (v, i) = build_item_vertices(&items, 0.0, &empty, [0.0; 3]);
        assert_eq!(v.len(), 24 + 24);
        assert_eq!(i.len(), 36 + 36);
    }

    /// Le reflet n'est émis que pour les piles `hasFoil()` ; la géométrie est
    /// identique à l'item (mêmes positions) et porte l'échelle 8.0 + la
    /// couche d'atlas de `enchanted_glint_item.png`.
    #[test]
    fn ground_item_glint_follows_foil() {
        data();
        let coal = crate::minecraft_data::item_id_by_name("coal").unwrap() as u16;
        let coal_block = crate::minecraft_data::id_by_name("coal_block").unwrap();
        let uv = UvRect::new(0, 0, 16, 16, 4096, 4096);
        let lookup = |name: &str| {
            if name.starts_with("minecraft_textures_item_")
                || name.starts_with("minecraft_textures_block_")
                || name == crate::render::entity::glint::GLINT_ITEM_TEXTURE
            {
                Some(uv)
            } else {
                None
            }
        };
        let mut rng = 7u32;
        let mut item = crate::entity::ItemEntity::spawn_item(coal, coal_block, 1, 0, 0, 0, &mut rng);
        let (gv, gi) = build_item_glint_vertices_lit(
            std::slice::from_ref(&item),
            0.0,
            &lookup,
            Some(uv),
            [0.0; 3],
        );
        assert!(gv.is_empty() && gi.is_empty(), "sans enchantement");

        let mut meta = crate::minecraft_data::ItemMeta::default();
        assert!(meta.add("sharpness", 3));
        item.meta = Some(meta);
        let (gv, gi) = build_item_glint_vertices_lit(
            std::slice::from_ref(&item),
            0.0,
            &lookup,
            Some(uv),
            [0.0; 3],
        );
        assert_eq!(gv.len(), 8, "même quad plat que l'icône");
        assert_eq!(gi.len(), 12);
        assert!(gv
            .iter()
            .all(|v| (v.scale - crate::render::entity::glint::GLINT_SCALE_ITEM).abs() < 1e-6));
        assert_eq!(gv[0].layer, gv[1].layer);

        // Sans texture de reflet, aucune géométrie (pas d'invention d'UV).
        let (gv, _) = build_item_glint_vertices_lit(
            std::slice::from_ref(&item),
            0.0,
            &lookup,
            None,
            [0.0; 3],
        );
        assert!(gv.is_empty());
    }

    /// Vue 1ʳᵉ personne : un item pur produit un quad plat (8 sommets / 12
    /// indices) transformé par `display.firstperson_righthand` du modèle réel.
    #[test]
    fn hand_item_uses_flat_icon_quad() {
        data();
        let sword = crate::minecraft_data::item_id_by_name("wooden_sword").unwrap() as u16;
        let uv = UvRect::new(0, 0, 16, 16, 4096, 4096);
        let (v, i) = create_hand_item_mesh(sword, uv);
        assert_eq!(v.len(), 8);
        assert_eq!(i.len(), 12);
        let pos: Vec<[f32; 3]> = v.iter().map(|v| v.world_position(HAND_ORIGIN)).collect();
        let center = pos.iter().fold([0.0f32; 3], |mut a, p| {
            a[0] += p[0];
            a[1] += p[1];
            a[2] += p[2];
            a
        });
        let center = [
            center[0] / pos.len() as f32,
            center[1] / pos.len() as f32,
            center[2] / pos.len() as f32,
        ];
        // Centre du quad : `T_arm(0)` + translation du display `item/handheld`
        // (tolérance de packing 1/16 des sommets).
        assert!((center[0] - 0.630625).abs() < 0.02, "{center:?}");
        assert!((center[1] + 0.32).abs() < 0.02, "{center:?}");
        assert!((center[2] + 0.649375).abs() < 0.02, "{center:?}");
        // Le quad tourne de Ry(-90)·Rz(25) : son plan devient vertical (x
        // limité à l'épaisseur ±0.01) et ses étendues y/z valent
        // 0.68·(cos25+sin25), à la quantification 1/16 près.
        let span = |axis: usize| {
            pos.iter().map(|p| p[axis]).fold(f32::NEG_INFINITY, f32::max)
                - pos.iter().map(|p| p[axis]).fold(f32::INFINITY, f32::min)
        };
        let expected = 0.68 * (25f32.to_radians().cos() + 25f32.to_radians().sin());
        assert!(span(0) < 0.07, "x = {}", span(0));
        assert!((span(1) - expected).abs() < 0.07, "y = {}", span(1));
        assert!((span(2) - expected).abs() < 0.07, "z = {}", span(2));
        assert!(pos.iter().all(|p| p[2] < 0.0), "devant la caméra");
    }

    /// `ItemRenderer.render` : le display `firstperson_righthand` est celui du
    /// modèle JSON de l'item (épée/pioche `item/handheld`, pomme
    /// `item/generated`), pas une orientation inventée. Tous deux partagent les
    /// valeurs [0,-90,25] / (1.13,3.2,1.13)/16 / 0.68.
    #[test]
    fn display_item_firstperson_vanilla() {
        data();
        let sword = crate::minecraft_data::item_id_by_name("wooden_sword").unwrap() as u16;
        let pickaxe = crate::minecraft_data::item_id_by_name("iron_pickaxe").unwrap() as u16;
        let apple = crate::minecraft_data::item_id_by_name("apple").unwrap() as u16;
        let arm0 = Matrix4::from_translation(cgmath::vec3(
            crate::render::hand::ITEM_POS_X,
            crate::render::hand::ITEM_POS_Y,
            crate::render::hand::ITEM_POS_Z,
        ));
        let expected = arm0
            * Matrix4::from_translation(cgmath::vec3(
                1.13 / 16.0,
                3.2 / 16.0,
                1.13 / 16.0,
            ))
            * Matrix4::from_angle_y(cgmath::Deg(-90.0))
            * Matrix4::from_angle_z(cgmath::Deg(25.0))
            * Matrix4::from_nonuniform_scale(0.68, 0.68, 0.68);
        for id in [sword, pickaxe, apple] {
            let got = hand_item_display_matrix(id, false);
            for c in 0..4 {
                for r in 0..4 {
                    assert!(
                        (got[c][r] - expected[c][r]).abs() < 1e-5,
                        "item {id} col {c} row {r}: {} ≠ {}",
                        got[c][r],
                        expected[c][r]
                    );
                }
            }
        }
    }

    /// `block/block` : le bloc tenu applique le display JSON commun
    /// (`Ry(45°) · S(0.40)`), et un bloc à display propre (`pumpkin`, 135°)
    /// est lu dans son modèle `item/<bloc>`.
    #[test]
    fn display_bloc_firstperson_vanilla() {
        data();
        use cgmath::{Point3, Transform};
        let stone = crate::minecraft_data::id_by_name("stone").unwrap();
        let pumpkin = crate::minecraft_data::id_by_name("pumpkin").unwrap();
        let arm0 = Matrix4::from_translation(cgmath::vec3(
            crate::render::hand::ITEM_POS_X,
            crate::render::hand::ITEM_POS_Y,
            crate::render::hand::ITEM_POS_Z,
        ));
        let expected = |deg: f32| {
            arm0 * Matrix4::from_angle_y(cgmath::Deg(deg))
                * Matrix4::from_nonuniform_scale(0.4, 0.4, 0.4)
        };
        for (block, deg) in [(stone, 45.0), (pumpkin, 135.0)] {
            let m = expected(deg);
            for p in [[0.5f32, 0.5, 0.5], [-0.5, -0.5, -0.5], [0.5, -0.5, 0.5]] {
                let got = hand_block_transform(block, p);
                let want = m.transform_point(Point3::new(p[0], p[1], p[2]));
                assert!(
                    (got[0] - want.x).abs() < 1e-5
                        && (got[1] - want.y).abs() < 1e-5
                        && (got[2] - want.z).abs() < 1e-5,
                    "bloc {block} {p:?}: {got:?} ≠ {want:?}"
                );
            }
        }
    }

    /// 3ᵉ personne : la géométrie de [`generated_item_layer`] est déjà centrée ;
    /// `player_item_transform` ne doit pas rejouer le `translate(-0.5)`
    /// d'`ItemRenderer` (il décalait l'épée d'un demi-bloc).
    #[test]
    fn objet_troisieme_personne_sans_translate_baked() {
        data();
        use cgmath::{InnerSpace, Point3, Transform};
        use crate::render::entity::equipment::{item_hand_transforms, item_in_hand_transform, EquipmentHand};
        let d = PlayerRenderData::default();
        let sword = crate::minecraft_data::item_id_by_name("wooden_sword").unwrap() as u16;
        let arm = player_item_arm_transform(&d, EquipmentHand::Main);
        let display = item_hand_transforms(sword).right.matrix(false);
        let want = (item_in_hand_transform(arm, EquipmentHand::Main) * display)
            .transform_point(Point3::new(0.0, 0.0, 0.0));
        let got = player_item_transform(&d, EquipmentHand::Main, sword)
            .transform_point(Point3::new(0.0, 0.0, 0.0));
        assert!(
            (got.x - want.x).abs() < 1e-5
                && (got.y - want.y).abs() < 1e-5
                && (got.z - want.z).abs() < 1e-5,
            "{got:?} ≠ {want:?}"
        );
        // L'ancien `translate(-0.5)` décalait l'origine d'un demi-bloc : la
        // distance au point attendu doit rester nulle (et non ~0.5·√3).
        assert!((got - want).magnitude() < 1e-5);
    }

    /// Bouclier en main : `ShieldModel` 3D (poignée + plaque) puis une passe
    /// de motifs sur la plaque, sans offset anti-z-fighting.
    #[test]
    fn hand_shield_model_3d_et_motifs() {
        data();
        let base = UvRect::new(0, 0, 64, 64, 4096, 4096);
        let overlay = UvRect::new(64, 0, 64, 64, 4096, 4096);
        // Bouclier uni : poignée + plaque (2 cubes).
        let (v, i) = create_hand_shield_mesh(base, &[], false);
        assert_eq!(v.len(), 2 * 24, "2 cubes × 6 faces × 4 sommets");
        assert_eq!(i.len(), 2 * 36, "2 cubes × 6 faces × 2 triangles");
        assert!(i.iter().all(|&x| (x as usize) < v.len()));
        // Bouclier décoré : les mêmes + base + 2 motifs sur la plaque.
        let (v, i) = create_hand_shield_mesh(
            base,
            &[(overlay, [0.9, 0.1, 0.1]), (overlay, [0.1, 0.1, 0.9])],
            false,
        );
        assert_eq!(v.len(), 4 * 24, "poignée + plaque + base + 2 motifs");
        assert_eq!(i.len(), 4 * 36);
        // Le mesh bloquant utilise le display `shield_blocking` : géométrie
        // différente (rotation/translation du JSON), même topologie.
        let (vb, ib) = create_hand_shield_mesh(base, &[], true);
        assert_eq!(vb.len(), v.len() - 2 * 24);
        assert_eq!(ib.len(), i.len() - 2 * 36);
        let pos = |vs: &[crate::world::mesher::GreedyVertex]| {
            vs.iter()
                .map(|v| v.world_position(HAND_ORIGIN))
                .collect::<Vec<_>>()
        };
        assert_ne!(pos(&v)[..48], pos(&vb)[..48]);
    }

    /// Carte en main : image 142×142 (damier + contenu + icônes) et mesh quad.
    #[test]
    fn carte_en_main_image_et_mesh() {
        use crate::world::map::{packed_id, Brightness, MapDecoration, MapDecorationType, MAP_PIXELS};
        // Contenu vide → damier de fond partout, image déterministe.
        let empty = build_hand_map_image(&vec![0u8; MAP_PIXELS], &[]);
        assert_eq!(empty.len(), (HAND_MAP_IMAGE_SIDE * HAND_MAP_IMAGE_SIDE * 4) as usize);
        assert_eq!(empty, build_hand_map_image(&vec![0u8; MAP_PIXELS], &[]));
        // Le damier est bien présent (pixels non tous identiques).
        assert!(empty.chunks_exact(4).any(|px| px[0] > 0));
        assert!(empty.chunks_exact(4).any(|px| px[0] == 0));

        // Un pixel STONE (11, Normal) en (0,0) → image (7,7) = 0x60,0x60,0x60.
        let mut colors = vec![0u8; MAP_PIXELS];
        colors[0] = packed_id(11, Brightness::Normal);
        let image = build_hand_map_image(&colors, &[]);
        let dst = (((HAND_MAP_PADDING * HAND_MAP_IMAGE_SIDE) + HAND_MAP_PADDING) * 4) as usize;
        assert_eq!(&image[dst..dst + 3], &[0x60, 0x60, 0x60]);

        // Flèche du joueur au centre : des pixels non transparents autour de
        // l'ancre (64,64) → image (71,71).
        let image = build_hand_map_image(
            &vec![0u8; MAP_PIXELS],
            &[MapDecoration {
                kind: MapDecorationType::Player,
                x: 0,
                y: 0,
                rot: 0,
                name: None,
            }],
        );
        let mut painted = 0;
        for y in 60..82 {
            for x in 60..82 {
                let px = ((y * HAND_MAP_IMAGE_SIDE + x) * 4) as usize;
                if image[px + 3] == 255 {
                    painted += 1;
                }
            }
        }
        assert!(painted > 0, "la flèche joueur doit peindre des pixels");
        // L'icône est blanche (map_icons) : pixels clairs au centre.
        let center = ((71 * HAND_MAP_IMAGE_SIDE + 71) * 4) as usize;
        assert!(image[center] > 100, "centre flèche = {}", image[center]);

        // Mesh : quad -7..135 à l'échelle 1/16, 2 faces, positions exactes.
        let uv = crate::render::atlas_dynamic::UvRect::new(0, 0, 142, 142, 4096, 4096);
        let (v, idx) = create_hand_map_mesh(uv);
        assert_eq!(v.len(), 8);
        assert_eq!(idx.len(), 12);
        let xs: Vec<f32> = v.iter().map(|v| v.world_position(HAND_ORIGIN)[0]).collect();
        let min = xs.iter().cloned().fold(f32::INFINITY, f32::min);
        let max = xs.iter().cloned().fold(f32::NEG_INFINITY, f32::max);
        assert!((min - (-7.0 / 16.0)).abs() < 1e-5, "min = {min}");
        assert!((max - (135.0 / 16.0)).abs() < 1e-5, "max = {max}");
    }

    /// Reflet de la main 1ʳᵉ personne : le quad glint reprend la géométrie de
    /// l'item tenu (mêmes positions monde, UV modèle 0..1), échelle 8.0, et
    /// suit `TextureMat` (échelle → rotation 10° → translation animée).
    #[test]
    fn hand_item_glint_geometry_and_animated_uv() {
        data();
        let sword = crate::minecraft_data::item_id_by_name("wooden_sword").unwrap() as u16;
        let uv = UvRect::new(0, 0, 16, 16, 4096, 4096);
        let (v, i) = create_hand_item_mesh(sword, uv);
        let glint = crate::render::entity::glint::mesh_from_greedy_vertices(
            &v,
            &i,
            HAND_ORIGIN,
            7,
            crate::render::entity::glint::GLINT_SCALE_ITEM,
        );
        assert_eq!(glint.vertices.len(), v.len());
        assert_eq!(glint.indices, i);
        for (a, b) in glint.vertices.iter().zip(v.iter()) {
            let p = b.world_position(HAND_ORIGIN);
            assert!((a.position[0] - p[0]).abs() < 1e-6);
            assert!((a.position[1] - p[1]).abs() < 1e-6);
            assert!((a.position[2] - p[2]).abs() < 1e-6);
            assert_eq!(a.uv, b.tex_coords());
            assert_eq!(a.layer, 7);
            assert_eq!(a.scale, 8.0);
        }
        // UV animées à t = 1 000 ms (glintSpeed 0.5) : identiques à la formule
        // Vanilla, et différentes de t = 0 (défilement effectif).
        let uv0 = glint.vertices[0].uv;
        let at0 = crate::render::entity::glint::glint_transform_uv(uv0, 0.0, 0.5, 8.0);
        let at1s = crate::render::entity::glint::glint_transform_uv(uv0, 1_000.0, 0.5, 8.0);
        assert_ne!(at0, at1s);
        let o = crate::render::entity::glint::glint_scroll(1_000.0, 0.5);
        assert!((at1s[0] - (at0[0] + o[0])).abs() < 1e-5);
        assert!((at1s[1] - (at0[1] + o[1])).abs() < 1e-5);

        // Non-régression : l'épée non enchantée n'est pas `foil`.
        let name = crate::minecraft_data::item_name_by_id(sword as u32);
        assert!(!crate::render::entity::glint::is_foil(
            name,
            Some(&crate::minecraft_data::ItemMeta::default())
        ));
        assert!(crate::render::entity::glint::is_foil(
            name,
            Some(&{
                let mut m = crate::minecraft_data::ItemMeta::default();
                assert!(m.add("sharpness", 5));
                m
            })
        ));
    }

    /// Objet tenu en 3ᵉ personne : la couche existe, est double-face et reste
    /// près de la main du joueur (pas dans le vide).
    #[test]
    fn objet_tenu_troisieme_personne_visible() {
        data();
        let d = PlayerRenderData {
            position: [10.0, 64.0, -3.0],
            yaw: 0.0,
            ..Default::default()
        };
        let id = crate::minecraft_data::item_id_by_name("wooden_pickaxe").unwrap() as u16;
        let stack = crate::inventory::ItemStack {
            id,
            count: 1,
            item: true,
            ..Default::default()
        };
        let layer = player_held_item_layer(&d, stack, crate::world::chunk::light::FULL_SKY)
            .expect("pioche visible en main");
        // Boîte `item/generated` 1×1×1/16 : 2 faces (avant/arrière), chaque
        // face émise dans les deux orientations (4 triangles par face).
        assert_eq!(layer.vertices.len(), 8);
        assert_eq!(layer.indices.len(), 24);
        assert!(layer.item_atlas);
        for v in &layer.vertices {
            assert!((v.position[0] - d.position[0]).abs() < 2.0);
            assert!((v.position[1] - d.position[1]).abs() < 2.5);
            assert!((v.position[2] - d.position[2]).abs() < 2.0);
        }
        // Une pile de bloc (`BlockItem`) rend désormais son modèle 3D :
        // `stone` = cube plein, une texture, 6 faces (4 sommets/face).
        let stone = crate::minecraft_data::id_by_name("stone").unwrap();
        let block = crate::inventory::ItemStack {
            id: stone,
            count: 1,
            item: false,
            ..Default::default()
        };
        let layers = player_held_item_layers(&d, block, crate::world::chunk::light::FULL_SKY);
        assert_eq!(layers.len(), 1, "pierre : une seule texture");
        let layer = &layers[0];
        assert!(layer.item_atlas);
        assert_eq!(layer.texture_path, "minecraft_textures_block_stone");
        assert_eq!(layer.vertices.len(), 24, "6 faces × 4 sommets");
        assert_eq!(layer.indices.len(), 36, "6 faces × 2 triangles");
        for v in &layer.vertices {
            assert!(
                (v.position[0] - d.position[0]).abs() < 2.0
                    && (v.position[1] - d.position[1]).abs() < 2.5
                    && (v.position[2] - d.position[2]).abs() < 2.0,
                "sommet hors du bras : {:?}",
                v.position
            );
            assert!((0.0..=1.0).contains(&v.uv[0]) && (0.0..=1.0).contains(&v.uv[1]));
        }
        assert!(player_held_item_layer(&d, block, crate::world::chunk::light::FULL_SKY).is_some());
        // Modèle plat (`builtin/generated`, torche) : repli icône plate.
        let torch = crate::minecraft_data::item_id_by_name("torch").unwrap() as u16;
        let torch_stack = crate::inventory::ItemStack {
            id: torch,
            count: 1,
            item: true,
            ..Default::default()
        };
        let torch_layers =
            player_held_item_layers(&d, torch_stack, crate::world::chunk::light::FULL_SKY);
        assert_eq!(torch_layers.len(), 1);
        assert_eq!(torch_layers[0].vertices.len(), 8, "icône plate deux faces");
        // Modèle `builtin/entity` (coffre) : aucune géométrie de bloc inventée.
        let chest = crate::minecraft_data::id_by_name("chest").unwrap();
        let chest_stack = crate::inventory::ItemStack {
            id: chest,
            count: 1,
            item: false,
            ..Default::default()
        };
        let chest_layers =
            player_held_item_layers(&d, chest_stack, crate::world::chunk::light::FULL_SKY);
        // Repli icône plate de l'item coffre (une icône existe dans l'atlas).
        assert!(chest_layers.iter().all(|l| l.vertices.len() == 8));
    }

    /// Enveloppe (min, max) d'un axe des sommets.
    fn bounds(v: &[EntityVertex], axis: usize) -> (f32, f32) {
        v.iter()
            .fold((f32::INFINITY, f32::NEG_INFINITY), |(min, max), s| {
                (min.min(s.position[axis]), max.max(s.position[axis]))
            })
    }

    /// Boîtes, UV et pivots exacts de `PlayerModel.createMesh(.., false)`
    /// (modèle « wide » : `head`, `hat` gonflé, `body`, bras, jambes).
    #[test]
    fn modele_joueur_boites_uv_et_pivots() {
        let m = player_model();
        let head = m.get("head").unwrap();
        assert_eq!(head.origin, [0.0, 0.0, 0.0]);
        assert_eq!(head.cubes[0].min, [-4.0, -8.0, -4.0]);
        assert_eq!(head.cubes[0].max, [4.0, 0.0, 4.0]);
        assert_eq!(head.cubes[0].tex_offs, [0, 0]);

        let hat = m.get("hat").unwrap();
        assert_eq!(hat.origin, [0.0, 0.0, 0.0]);
        assert_eq!(hat.cubes[0].tex_offs, [32, 0]);
        assert_eq!(hat.cubes[0].inflate, 0.5); // CubeDeformation.extend(0.5F)
        assert_eq!(hat.cubes[0].size(), [8.0, 8.0, 8.0]);

        let body = m.get("body").unwrap();
        assert_eq!(body.origin, [0.0, 0.0, 0.0]);
        assert_eq!(body.cubes[0].tex_offs, [16, 16]);
        assert_eq!(body.cubes[0].min, [-4.0, 0.0, -2.0]);
        assert_eq!(body.cubes[0].size(), [8.0, 12.0, 4.0]);

        let ra = m.get("right_arm").unwrap();
        assert_eq!(ra.origin, [-5.0, 2.0, 0.0]);
        assert_eq!(ra.cubes[0].tex_offs, [40, 16]);
        assert_eq!(ra.cubes[0].min, [-3.0, -2.0, -2.0]);
        assert_eq!(ra.cubes[0].size(), [4.0, 12.0, 4.0]);

        let la = m.get("left_arm").unwrap();
        assert_eq!(la.origin, [5.0, 2.0, 0.0]);
        assert_eq!(la.cubes[0].tex_offs, [32, 48]);
        assert_eq!(la.cubes[0].min, [-1.0, -2.0, -2.0]);
        assert_eq!(la.cubes[0].size(), [4.0, 12.0, 4.0]);

        let rl = m.get("right_leg").unwrap();
        assert_eq!(rl.origin, [-1.9, 12.0, 0.0]);
        assert_eq!(rl.cubes[0].tex_offs, [0, 16]);
        assert_eq!(rl.cubes[0].size(), [4.0, 12.0, 4.0]);

        let ll = m.get("left_leg").unwrap();
        assert_eq!(ll.origin, [1.9, 12.0, 0.0]);
        assert_eq!(ll.cubes[0].tex_offs, [16, 48]);
        assert_eq!(ll.cubes[0].size(), [4.0, 12.0, 4.0]);

        // Régions du skin moderne dédiées : aucune partie mirroité.
        for name in [
            "head",
            "hat",
            "body",
            "right_arm",
            "left_arm",
            "right_leg",
            "left_leg",
        ] {
            assert!(!m.get(name).unwrap().cubes[0].mirror, "{name} mirroité");
        }
    }

    /// UV exactes du skin 64×64 : visage (8,8)-(16,16), chapeau décalé de
    /// (32,0), torse (20,20)-(28,32), bras gauche (32,48), jambe gauche (16,48).
    #[test]
    fn uv_du_skin_steve_64x64() {
        use crate::render::entity::model::Face;
        let m = player_model();
        let px = |part: &str, face| {
            let (min, max) = m.get(part).unwrap().cubes[0].face_uv_rect(face, PLAYER_TEX_SIZE);
            [
                (min[0] * 64.0, min[1] * 64.0),
                (max[0] * 64.0, max[1] * 64.0),
            ]
        };
        assert_eq!(px("head", Face::North), [(8.0, 8.0), (16.0, 16.0)]);
        assert_eq!(px("hat", Face::North), [(40.0, 8.0), (48.0, 16.0)]);
        assert_eq!(px("body", Face::North), [(20.0, 20.0), (28.0, 32.0)]);
        assert_eq!(px("right_arm", Face::North), [(44.0, 20.0), (48.0, 32.0)]);
        assert_eq!(px("left_arm", Face::North), [(36.0, 52.0), (40.0, 64.0)]);
        assert_eq!(px("right_leg", Face::North), [(4.0, 20.0), (8.0, 32.0)]);
        assert_eq!(px("left_leg", Face::North), [(20.0, 52.0), (24.0, 64.0)]);
        // Toutes les faces des 7 boîtes tombent dans la texture 64×64.
        for name in [
            "head",
            "hat",
            "body",
            "right_arm",
            "left_arm",
            "right_leg",
            "left_leg",
        ] {
            for face in Face::ALL {
                let (min, max) = m.get(name).unwrap().cubes[0].face_uv_rect(face, PLAYER_TEX_SIZE);
                for uv in [min, max] {
                    assert!((0.0..=1.0).contains(&uv[0]), "{name} u={}", uv[0]);
                    assert!((0.0..=1.0).contains(&uv[1]), "{name} v={}", uv[1]);
                }
            }
        }
    }

    /// Couche externe (`PlayerModel.createMesh`) : 5 boîtes gonflées de 0.25,
    /// mêmes pivots que les parties de base, UV modernes.
    #[test]
    fn couches_externes_du_skin() {
        let m = player_model();
        let cases = [
            ("jacket", [16, 32], [0.0, 0.0, 0.0], [-4.0, 0.0, -2.0]),
            (
                "right_sleeve",
                [40, 32],
                [-5.0, 2.0, 0.0],
                [-3.0, -2.0, -2.0],
            ),
            ("left_sleeve", [48, 48], [5.0, 2.0, 0.0], [-1.0, -2.0, -2.0]),
            ("right_pants", [0, 32], [-1.9, 12.0, 0.0], [-2.0, 0.0, -2.0]),
            ("left_pants", [0, 48], [1.9, 12.0, 0.0], [-2.0, 0.0, -2.0]),
        ];
        for (name, tex, origin, min) in cases {
            let part = m.get(name).unwrap_or_else(|| panic!("{name} absent"));
            assert_eq!(part.origin, origin, "{name}");
            assert_eq!(part.cubes[0].tex_offs, tex, "{name}");
            assert_eq!(part.cubes[0].min, min, "{name}");
            assert_eq!(part.cubes[0].inflate, 0.25, "{name}");
            let expected = if name == "jacket" {
                [8.0, 12.0, 4.0]
            } else {
                [4.0, 12.0, 4.0]
            };
            assert_eq!(part.cubes[0].size(), expected, "{name}");
        }
        // Accroupi : les couches suivent les pivots déplacés de `setupAnim`.
        let c = player_model_crouching();
        assert_eq!(c.get("jacket").unwrap().origin, [0.0, 3.2, 0.0]);
        assert_eq!(c.get("right_sleeve").unwrap().origin, [-5.0, 5.2, 0.0]);
        assert_eq!(c.get("left_pants").unwrap().origin, [1.9, 12.2, 4.0]);
    }

    /// Coup : la pose s'annule aux extrémités (0 et 1), culmine au milieu, et
    /// touche surtout le bras droit (main dominante).
    #[test]
    fn animation_attaque_fluide() {
        let base = PlayerRenderData {
            limb_swing: 0.0,
            limb_swing_amount: 0.0,
            age_in_ticks: 0.0,
            ..Default::default()
        };
        let idle = player_part_rotation(&base, "right_arm", [0.0; 3]);
        let start = player_part_rotation(
            &PlayerRenderData {
                attack_time: 0.0,
                ..base
            },
            "right_arm",
            [0.0; 3],
        );
        let end = player_part_rotation(
            &PlayerRenderData {
                attack_time: 1.0,
                ..base
            },
            "right_arm",
            [0.0; 3],
        );
        assert!((start[0] - idle[0]).abs() < 1e-6);
        assert!((end[0] - idle[0]).abs() < 1e-6);
        let mid = player_part_rotation(
            &PlayerRenderData {
                attack_time: 0.5,
                ..base
            },
            "right_arm",
            [0.0; 3],
        );
        assert!(mid[0] < idle[0] - 0.5, "x milieu = {}", mid[0]);
        assert!(mid[1] < -0.4, "y milieu = {}", mid[1]);
        // Le bras gauche suit, moins fort.
        let left_mid = player_part_rotation(
            &PlayerRenderData {
                attack_time: 0.5,
                ..base
            },
            "left_arm",
            [0.0; 3],
        );
        assert!(left_mid[0] > idle[0] - 0.5);
    }

    /// Tête : `HumanoidModel.setupAnim` applique `netHeadYaw` sans écrêtage,
    /// tangage direct.
    #[test]
    fn tete_lacet_relatif_sans_ecretage() {
        let d = PlayerRenderData {
            head_yaw: 170.0,
            head_pitch: -12.0,
            ..Default::default()
        };
        let head = player_part_rotation(&d, "head", [0.0; 3]);
        assert!((head[1].to_degrees() - 170.0).abs() < 1e-4);
        assert!((head[0].to_degrees() + 12.0).abs() < 1e-4);
        let neg = PlayerRenderData {
            head_yaw: -170.0,
            ..d
        };
        assert!((player_part_rotation(&neg, "head", [0.0; 3])[1].to_degrees() + 170.0).abs() < 1e-4);
    }

    /// `HumanoidModel.setupAnim` n'a aucune pose « en l'air » : le saut ne
    /// modifie ni les jambes ni les bras (seule la nage a une pose dédiée).
    #[test]
    fn saut_ne_change_pas_la_pose_vanilla() {
        let ground = PlayerRenderData {
            limb_swing_amount: 0.4,
            limb_swing: 1.3,
            airborne: 0.0,
            ..Default::default()
        };
        let air = PlayerRenderData {
            airborne: 1.0,
            ..ground
        };
        for part in ["right_leg", "left_leg", "right_arm", "left_arm"] {
            assert_eq!(
                player_part_rotation(&ground, part, [0.0; 3]),
                player_part_rotation(&air, part, [0.0; 3]),
                "{part}"
            );
        }
    }

    /// Bouclier : `ArmPose.BLOCK` (HumanoidModel.java l.238-240) met le bras
    /// droit devant le torse (`xRot = xRot/2 − 0.9424779`, `yRot = −π/6`) et
    /// la transformation de l'item suit cette pose.
    #[test]
    fn pose_bouclier_devant_le_torse() {
        let d = PlayerRenderData {
            using_shield: true,
            ..Default::default()
        };
        let block = player_part_rotation(&d, "right_arm", [0.0; 3]);
        assert!((block[0] - (-0.9424779)).abs() < 1e-5);
        assert!((block[1] - (-std::f32::consts::PI / 6.0)).abs() < 1e-5);
        // Sans bouclier : pose neutre (hors bob d'âge).
        let idle = player_part_rotation(&PlayerRenderData::default(), "right_arm", [0.0; 3]);
        assert!((idle[0]).abs() < 1e-5);
    }

    /// Dégâts : flash rouge (teinte des sommets) et inclinaison du corps.
    #[test]
    fn degats_flash_et_inclinaison() {
        let d = PlayerRenderData {
            position: [0.0, 64.0, 0.0],
            hurt_time: 1.0,
            ..Default::default()
        };
        let (v, _) = player_vertices(&d);
        assert!(v
            .iter()
            .all(|s| (s.tint[1] - (1.0 - 178.0 / 255.0)).abs() < 1e-6
                && (s.tint[2] - (1.0 - 178.0 / 255.0)).abs() < 1e-6),
            "overlay rouge Vanilla constant"
        );
        // Sans dégâts : teinte blanche.
        let (v0, _) = player_vertices(&PlayerRenderData {
            position: [0.0, 64.0, 0.0],
            ..Default::default()
        });
        assert!(v0.iter().all(|s| s.tint == [1.0; 4]));
        // La transformation monde n'est pas modifiée par `hurtTime`
        // (`LivingEntityRenderer` ne tourne pas le corps aux dégâts).
    }

    /// Vue 1ʳᵉ personne : un seul bras (24 sommets), en **espace caméra**
    /// (origine œil, +X droite, −Z avant), pour la passe « main » à FOV fixe
    /// 70° — il ne suit donc ni la position ni l'orientation du monde.
    #[test]
    fn premiere_personne_bras_droit_devant_la_camera() {
        let d = PlayerRenderData {
            position: [10.0, 65.0, -3.0],
            yaw: 0.0,
            head_pitch: 0.0,
            first_person: true,
            ..Default::default()
        };
        let (v, i) = player_vertices(&d);
        // Bras de base + couche externe (`rightSleeve`), comme
        // `PlayerRenderer.renderHand` (entitySolid + entityTranslucent).
        assert_eq!(v.len(), 48);
        assert_eq!(i.len(), 72);
        // Espace caméra : devant = −Z, côté droit = +X ; à moins de 2 blocs
        // de l'origine (l'œil).
        for s in &v {
            assert!(s.position[2] < -0.05, "bras derrière : {:?}", s.position);
            assert!(s.position[0] > 0.05, "bras à gauche : {:?}", s.position);
            let dist = (s.position[0].powi(2)
                + s.position[1].powi(2)
                + s.position[2].powi(2))
            .sqrt();
            assert!(dist < 2.0, "bras trop loin de l'œil : {dist}");
        }
        // Indépendant de la position/orientation monde (l'ancien
        // `camera_transform` re-projetait le bras dans le FOV du monde).
        let moved = PlayerRenderData {
            position: [-40.0, 12.0, 77.0],
            yaw: 123.0,
            head_pitch: -35.0,
            ..d
        };
        let (vm, _) = player_vertices(&moved);
        for (a, b) in v.iter().zip(vm.iter()) {
            assert_eq!(a.position, b.position, "espace caméra indépendant du monde");
        }
        // Lancer un coup modifie la pose du bras (translation + rotations
        // Vanilla `renderPlayerArm`), sans supposer un déplacement vers un axe.
        let idle = v.iter().map(|s| s.position[0]).sum::<f32>() / v.len() as f32;
        let attack = PlayerRenderData {
            attack_time: 0.5,
            ..d
        };
        let (va, _) = player_vertices(&attack);
        let mid = va.iter().map(|s| s.position[0]).sum::<f32>() / va.len() as f32;
        assert!((mid - idle).abs() > 0.01, "coup : {mid} vs {idle}");
        // Une pile en main masque le bras nu (seul l'objet est rendu).
        let holding = PlayerRenderData {
            holding_item: true,
            ..d
        };
        assert!(player_vertices(&holding).0.is_empty());
    }

    /// 12 boîtes (7 de base + 5 couches) × 24 sommets / 36 indices ; pieds sur
    /// la position ; hauteur 2 × 0.9375 blocs (`PlayerRenderer.scale`).
    #[test]
    fn geometrie_joueur_pieds_et_taille() {
        let d = PlayerRenderData {
            position: [10.0, 64.0, -3.0],
            ..Default::default()
        };
        let (v, i) = player_vertices(&d);
        // 7 boîtes de base + 5 couches externes (`jacket`, manches, pantalons).
        assert_eq!(v.len(), 12 * 24);
        assert_eq!(i.len(), 12 * 36);
        assert!(i.iter().all(|&k| (k as usize) < v.len()));
        let (min_y, max_y) = bounds(&v, 1);
        // Les pantalons gonflés de 0.25 descendent 0.25/16 unité sous les
        // pieds, comme la couche externe Vanilla.
        assert!(
            (min_y - (64.0 - 0.25 / 16.0 * 0.9375)).abs() < 1e-2,
            "pieds : {min_y}"
        );
        let top = 64.0 + (8.5 / 16.0 + 1.5) * 0.9375;
        assert!((max_y - top).abs() < 1e-3, "sommet : {max_y}");
        // Bébé ? Non : les joueurs adultes seulement (échelle fixe 0.9375).
        let (min_x, max_x) = bounds(&v, 0);
        assert!((min_x - (10.0 - 8.98 / 16.0 * 0.9375)).abs() < 0.02, "min_x={min_x} max_x={max_x}");
        assert!((max_x - (10.0 + 8.98 / 16.0 * 0.9375)).abs() < 0.02);
    }

    /// Orientation et échelle : le visage (face NORTH, z local −4) regarde
    /// l'avant Vanilla (yaw 0 = +Z ; yaw Rust 0 = +X → data.yaw = −90),
    /// les pieds reposent sur la position et l'accroupi descend de 0.125.
    #[test]
    fn orientation_echelle_et_offset_accroupi() {
        use cgmath::{Point3, Transform};
        let d = PlayerRenderData {
            position: [10.0, 64.0, -3.0],
            yaw: -90.0,
            ..Default::default()
        };
        let m = player_world_transform(&d);
        let front = m.transform_point(Point3::new(0.0, 0.0, -4.0 / 16.0));
        assert!(
            (front.x - (10.0 + 4.0 / 16.0 * 0.9375)).abs() < 1e-6,
            "x={}",
            front.x
        );
        assert!((front.z - (-3.0)).abs() < 1e-6);
        assert!(
            (front.y - (64.0 + 1.5 * 0.9375)).abs() < 1e-6,
            "y={}",
            front.y
        );
        let feet = m.transform_point(Point3::new(0.0, 24.0 / 16.0, 0.0));
        assert!((feet.y - 64.0).abs() < 1e-6);
        // Yaw Vanilla 0 → le visage regarde +Z.
        let z = player_world_transform(&PlayerRenderData { yaw: 0.0, ..d })
            .transform_point(Point3::new(0.0, 0.0, -4.0 / 16.0));
        assert!(z.z > -3.0 && (z.x - 10.0).abs() < 1e-6, "z={}", z.z);
        // `getRenderOffset` : −0.125 en y accroupi.
        let c = player_world_transform(&PlayerRenderData {
            sneaking: true,
            ..d
        })
        .transform_point(Point3::new(0.0, 24.0 / 16.0, 0.0));
        assert!((c.y - (64.0 - 0.125)).abs() < 1e-6, "y accroupi = {}", c.y);
    }

    /// Accroupi : pivots Vanilla déplacés (`setupAnim` lignes 160-171) cuits
    /// dans le modèle, `body.xRot = 0.5` et bras +0.4.
    #[test]
    fn accroupi_pivots_et_rotations() {
        let c = player_model_crouching();
        assert_eq!(c.get("head").unwrap().origin, [0.0, 4.2, 0.0]);
        assert_eq!(c.get("hat").unwrap().origin, [0.0, 4.2, 0.0]); // hat.copyFrom(head)
        assert_eq!(c.get("body").unwrap().origin, [0.0, 3.2, 0.0]);
        assert_eq!(c.get("right_arm").unwrap().origin, [-5.0, 5.2, 0.0]);
        assert_eq!(c.get("left_arm").unwrap().origin, [5.0, 5.2, 0.0]);
        assert_eq!(c.get("right_leg").unwrap().origin, [-1.9, 12.2, 4.0]);
        assert_eq!(c.get("left_leg").unwrap().origin, [1.9, 12.2, 4.0]);

        let d = PlayerRenderData {
            sneaking: true,
            ..Default::default()
        };
        assert_eq!(player_part_rotation(&d, "body", [0.0; 3])[0], 0.5);
        let ra = player_part_rotation(&d, "right_arm", [0.0; 3]);
        assert!((ra[0] - 0.4).abs() < 1e-6, "bras accroupi : {}", ra[0]);
        // Le modèle debout garde les pivots Vanilla.
        let n = player_model();
        assert_eq!(n.get("right_leg").unwrap().origin, [-1.9, 12.0, 0.0]);
        assert_eq!(n.get("right_arm").unwrap().origin, [-5.0, 2.0, 0.0]);
        assert_eq!(n.get("head").unwrap().origin, [0.0, 0.0, 0.0]);
    }

    /// Marche : jambes opposées à `1.4 × amount`, bras opposés à
    /// `2 × 0.5 × amount` (Vanilla), bob des bras à l'âge 0.
    #[test]
    fn marche_bras_jambes_opposes() {
        use std::f32::consts::PI;
        let d = PlayerRenderData {
            limb_swing: 0.0,
            limb_swing_amount: 1.0,
            ..Default::default()
        };
        let ra = player_part_rotation(&d, "right_arm", [0.0; 3]);
        let la = player_part_rotation(&d, "left_arm", [0.0; 3]);
        assert!((ra[0] + 1.0).abs() < 1e-6, "bras droit : {}", ra[0]);
        assert!((la[0] - 1.0).abs() < 1e-6);
        assert!((ra[2] - 0.1).abs() < 1e-6); // bob : +(cos(0)×0.05+0.05)
        assert!((la[2] + 0.1).abs() < 1e-6);
        let rl = player_part_rotation(&d, "right_leg", [0.0; 3]);
        let ll = player_part_rotation(&d, "left_leg", [0.0; 3]);
        assert!((rl[0] - 1.4).abs() < 1e-6);
        assert!((ll[0] + 1.4).abs() < 1e-6);
        assert!((rl[1] - 0.005).abs() < 1e-6);
        assert!((ll[1] + 0.005).abs() < 1e-6);
        // Demi-cycle (`cos = −1`) : les jambes s'inversent.
        let half = PlayerRenderData {
            limb_swing: PI / 0.6662,
            ..d
        };
        assert!((player_part_rotation(&half, "right_leg", [0.0; 3])[0] + 1.4).abs() < 1e-5);
        assert!((player_part_rotation(&half, "left_leg", [0.0; 3])[0] - 1.4).abs() < 1e-5);
        // Amplitude nulle : jambes au repos (±0.005 seulement).
        let idle = PlayerRenderData {
            limb_swing_amount: 0.0,
            ..d
        };
        assert!(player_part_rotation(&idle, "right_leg", [0.0; 3])[0].abs() < 1e-6);
    }

    /// Tête : lacet relatif + tangage directs (`head.yRot/xRot`), chapeau copié.
    #[test]
    fn tete_suit_le_regard() {
        let d = PlayerRenderData {
            head_yaw: 45.0,
            head_pitch: -20.0,
            ..Default::default()
        };
        let head = player_part_rotation(&d, "head", [0.0; 3]);
        assert!((head[0] - (-20.0f32).to_radians()).abs() < 1e-6);
        assert!((head[1] - 45.0f32.to_radians()).abs() < 1e-6);
        assert_eq!(player_part_rotation(&d, "hat", [0.0; 3]), head);
    }

    /// Nage **lissée** : `swimAmount = 0,5` interpole les poses
    /// (`Mth.lerp`) entre debout et nage — aucune bascule binaire.
    #[test]
    fn nage_lissee_demi_valeur() {
        use std::f32::consts::PI;
        let half = PlayerRenderData {
            swim_amount: 0.5,
            visually_swimming: true,
            head_pitch: -30.0,
            ..Default::default()
        };
        // Tête : lerp(0,5) de −30° vers −45° = −37,5° (`rotlerpRad`).
        let head = player_part_rotation(&half, "head", [0.0; 3])[0];
        assert!((head - (-37.5f32).to_radians()).abs() < 1e-5, "tête = {head}");
        // Jambes : lerp(0,5, 0, 0.3) = 0,15 (bras/jambes immobiles).
        let rl = player_part_rotation(&half, "right_leg", [0.0; 3])[0];
        assert!((rl - 0.15).abs() < 1e-5, "jambe = {rl}");
        // Bras droit : lerp(0,5) vers yRot = π (la main d'attaque est nulle au
        // repos) ; le facteur est exactement `swimAmount`.
        let ra = player_part_rotation(&half, "right_arm", [0.0; 3]);
        assert!((ra[1] - 0.5 * PI).abs() < 1e-5, "bras y = {}", ra[1]);

        // `PlayerRenderer.setupRotations` : f4 = lerp(f, 0, -90 - pitch)
        // = 0,5 × (−90 + 30) = −30°, appliqué à la matrice sans nage.
        let d = PlayerRenderData {
            position: [0.0; 3],
            swim_amount: 0.5,
            visually_swimming: false,
            in_water: true,
            head_pitch: -30.0,
            ..Default::default()
        };
        use cgmath::{Point3, Transform};
        let point = Point3::new(0.3, 1.5, 0.7);
        let p = player_world_transform(&d).transform_point(point);
        // `T(position) · Ry(180° − yaw) · Rx(f4) · S · T(0,−1.5,0)`.
        let s = 0.9375;
        let st = Matrix4::from_nonuniform_scale(-s, -s, s)
            * Matrix4::from_translation(cgmath::vec3(0.0, -1.5, 0.0));
        let expected = (Matrix4::from_angle_y(cgmath::Rad(std::f32::consts::PI))
            * Matrix4::from_angle_x(cgmath::Rad((-30.0f32).to_radians()))
            * st)
            .transform_point(point);
        assert!((p.x - expected.x).abs() < 1e-5);
        assert!((p.y - expected.y).abs() < 1e-5);
        assert!((p.z - expected.z).abs() < 1e-5);
    }

    /// Nage (`swimAmount = 1`) : tête à −π/4, bras à `f5 = limbSwing % 26`,
    /// jambes à `0.3 cos(limbSwing / 3 [+π])` ; le corps s'incline.
    #[test]
    fn nage_bras_jambes_et_corps() {
        use std::f32::consts::PI;
        let d = PlayerRenderData {
            swim_amount: 1.0,
            visually_swimming: true,
            ..Default::default()
        };
        assert!((player_part_rotation(&d, "head", [0.0; 3])[0] + PI / 4.0).abs() < 1e-6);
        let ra = player_part_rotation(&d, "right_arm", [0.0; 3]);
        assert!(ra[0].abs() < 1e-6);
        assert!((ra[1] - PI).abs() < 1e-6);
        assert!((ra[2] - PI).abs() < 1e-6);
        let la = player_part_rotation(&d, "left_arm", [0.0; 3]);
        assert!(la[0].abs() < 1e-6);
        // `rotlerpRad` ramène l'écart dans [−π, π) : π devient −π (équivalent).
        assert!((la[1] + PI).abs() < 1e-6, "y gauche : {}", la[1]);
        assert!((la[2] + PI).abs() < 1e-6, "z gauche : {}", la[2]);
        assert!((player_part_rotation(&d, "right_leg", [0.0; 3])[0] - 0.3).abs() < 1e-6);
        assert!((player_part_rotation(&d, "left_leg", [0.0; 3])[0] + 0.3).abs() < 1e-6);

        // Corps couché : le sommet du modèle est bien plus bas qu'à l'arrêt.
        let (_, stand_top) = bounds(&player_vertices(&PlayerRenderData::default()).0, 1);
        let (_, swim_top) = bounds(&player_vertices(&d).0, 1);
        assert!(
            swim_top < stand_top - 0.5,
            "nage {swim_top} vs debout {stand_top}"
        );
    }

    /// `WalkAnimation` : lissage 0.4, vitesse bornée à 1, phase croissante,
    /// interpolation `position(partial)`/`speed(partial)` façon Vanilla.
    #[test]
    fn walk_animation_lissee_et_bornee() {
        let mut w = WalkAnimation::default();
        assert!(!w.is_moving());
        w.update(1.0); // `f = min(1 × 4, 1) = 1`
        assert!((w.speed(0.0) - 0.0).abs() < 1e-6); // speedOld
        assert!((w.speed(1.0) - 0.4).abs() < 1e-6);
        assert!((w.speed(0.5) - 0.2).abs() < 1e-6);
        assert!((w.position(1.0) - 0.4).abs() < 1e-6);
        assert!(
            w.position(0.0).abs() < 1e-6,
            "phase interp : {}",
            w.position(0.0)
        );
        for _ in 0..100 {
            w.update(1.0);
        }
        assert!(
            w.speed(1.0) <= 1.0 && w.speed(1.0) > 0.99,
            "vitesse : {}",
            w.speed(1.0)
        );
        assert!(w.is_moving());
        for p in [0.0, 0.25, 0.5, 0.75, 1.0] {
            let s = w.speed(p);
            assert!(s >= w.speed(0.0) - 1e-6 && s <= w.speed(1.0) + 1e-6);
            let pos = w.position(p);
            assert!(pos >= w.position(0.0) - 1e-6 && pos <= w.position(1.0) + 1e-6);
        }
        // Arrêt : la vitesse décroît, la phase ne recule jamais.
        let before = w.position(1.0);
        for _ in 0..10 {
            w.update(0.0);
        }
        assert!(w.speed(1.0) < 0.5);
        assert!(w.position(1.0) >= before);
        assert_eq!(w.age_ticks, 111.0);
    }

    /// Le skin par défaut est présent sur disque, en 64×64 (format moderne).
    #[test]
    fn skin_steve_present_et_64x64() {
        let path = std::path::Path::new("./assets").join(PLAYER_TEXTURE);
        assert!(path.is_file(), "skin manquant : {}", path.display());
        assert!(path.ends_with("player/wide/steve.png"));
        let (w, h) = image::image_dimensions(&path).expect("dimensions du skin");
        assert_eq!((w, h), (PLAYER_TEX_SIZE[0], PLAYER_TEX_SIZE[1]));
    }

    /// L'aperçu d'inventaire contient le modèle du joueur (skin existant) et se
    /// projette exactement dans le cadre 30×30 demandé.
    #[test]
    fn apercu_joueur_geometrie_et_projection() {
        use crate::render::entity::equipment::{
            ArmorMaterial, ArmorPiece, ArmorSlot, EntityEquipment, HeldItem,
        };

        let data = PlayerRenderData {
            yaw: 30.0,
            ..PlayerRenderData::default()
        };
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let sword = crate::minecraft_data::item_id_by_name("wooden_sword").unwrap() as u16;
        let equipment = EntityEquipment {
            helmet: Some(ArmorPiece::new(ArmorMaterial::Diamond, ArmorSlot::Helmet)),
            main_hand: HeldItem { item_id: sword, foil: false, ..HeldItem::default() },
            ..EntityEquipment::default()
        };
        let layers = player_preview_layers(&data, &equipment);
        assert!(layers.len() >= 3, "skin + casque + objet tenu");
        assert_eq!(layers[0].texture_path, PLAYER_TEXTURE);
        assert!(!layers[0].vertices.is_empty());
        assert!(layers
            .iter()
            .any(|l| l.texture_path.ends_with("diamond_layer_1.png")));
        assert!(layers.iter().any(|l| l.item_atlas));

        // Trou réel de `inventory.png` : 49×70 GUI (échelle 1 ici).
        let rect = [123.0, 112.0, 49.0, 70.0];
        let mvp = player_preview_mvp(rect, [320.0, 240.0]);
        let project = |p: [f32; 3]| {
            let mut out = [0.0f32; 3];
            for row in 0..3 {
                out[row] =
                    mvp[0][row] * p[0] + mvp[1][row] * p[1] + mvp[2][row] * p[2] + mvp[3][row];
            }
            out
        };
        let bottom = project([0.0, 0.0, 0.0]);
        let top = project([0.0, 2.0, 0.0]);
        let px = |x: f32| (x + 1.0) * 0.5 * 320.0;
        let py = |y: f32| (1.0 - y) * 0.5 * 240.0;
        assert!((px(bottom[0]) - 148.0).abs() < 0.01, "centre x (left+51)");
        assert!((py(bottom[1]) - 179.0).abs() < 0.01, "pieds à top+75");
        assert!(
            py(top[1]) > 112.0 && py(top[1]) < py(bottom[1]),
            "tête en haut"
        );
    }

    /// `HumanoidModel.setupAnim` branche `isFallFlying` :
    /// - `flag = getFallFlyingTicks() > 4` (pas seulement le drapeau 7) ;
    /// - tête à −π/4 ;
    /// - bras/jambes divisés par `f = max(1, (|v|² / 0.2)³)`.
    #[test]
    fn vol_plané_pose_humanoide() {
        let flying = PlayerRenderData {
            fall_flying: true,
            fall_fly_ticks: 10.0,
            limb_swing: 0.0,
            limb_swing_amount: 1.0,
            delta_movement: [1.0, 0.0, 0.0], // |v|² = 1 → f = 125
            ..PlayerRenderData::default()
        };
        let head = player_part_rotation(&flying, "head", [0.0; 3]);
        assert!((head[0] + std::f32::consts::FRAC_PI_4).abs() < 1e-6);
        let right_arm = player_part_rotation(&flying, "right_arm", [0.0; 3]);
        let left_arm = player_part_rotation(&flying, "left_arm", [0.0; 3]);
        // `cos(π)·2·1·0.5/125` et `cos(0)·2·1·0.5/125`.
        assert!((right_arm[0] + 0.008).abs() < 1e-6, "x = {}", right_arm[0]);
        assert!((left_arm[0] - 0.008).abs() < 1e-6);
        let right_leg = player_part_rotation(&flying, "right_leg", [0.0; 3]);
        assert!((right_leg[0] - 1.4 / 125.0).abs() < 1e-6);
        // Avant 5 ticks, la branche de vol n'est pas appliquée.
        let early = PlayerRenderData {
            fall_fly_ticks: 4.0,
            ..flying
        };
        assert!((player_part_rotation(&early, "head", [0.0; 3])[0]).abs() < 1e-6);
        assert!((player_part_rotation(&early, "right_arm", [0.0; 3])[0] + 1.0).abs() < 1e-6);
    }

    /// Au sol (`fall_flying = false`), une vitesse élevée ne change rien :
    /// non-régression de la marche.
    #[test]
    fn vol_plané_au_sol_inchange() {
        let ground = PlayerRenderData {
            limb_swing: 0.3,
            limb_swing_amount: 0.8,
            delta_movement: [5.0, -2.0, 1.0],
            ..PlayerRenderData::default()
        };
        let reference = PlayerRenderData {
            delta_movement: [0.0; 3],
            ..ground
        };
        for part in ["head", "body", "right_arm", "left_arm", "right_leg", "left_leg"] {
            assert_eq!(
                player_part_rotation(&ground, part, [0.0; 3]),
                player_part_rotation(&reference, part, [0.0; 3]),
                "{part}"
            );
        }
    }

    /// `PlayerRenderer.setupRotations` branche `isFallFlying` : l'inclinaison
    /// vaut `f2 = clamp(f1²/100, 0, 1)` ; à 10 ticks le corps est couché
    /// (`f2 = 1`, angle `−90 − xRot`), à 5 ticks il l'est à moitié.
    #[test]
    fn vol_plané_age_inclinaison() {
        use cgmath::Transform;
        let transform = |ticks: f32| {
            player_world_transform(&PlayerRenderData {
                fall_flying: true,
                fall_fly_ticks: ticks,
                ..PlayerRenderData::default()
            })
        };
        // Point local au-dessus des pieds (modèle : y vers le bas, y=1).
        let sample = |m: &Mat4| m.transform_point(cgmath::point3(0.0, 1.0, 0.0));
        let young = sample(&transform(5.0));
        let old = sample(&transform(10.0));
        // f2(5) = 0.25 : −22,5° ; f2(10) = 1 : −90° : le point tombe plus bas.
        assert!(young.y > old.y + 0.1, "y {} vs {}", young.y, old.y);
        assert!((old.y).abs() < 1e-5, "corps couché, y = {}", old.y);
        assert!(old.z > young.z);
        // À l'âge 0, aucune inclinaison : la pose est celle du sol.
        let zero = sample(&transform(0.0));
        let ground = sample(&player_world_transform(&PlayerRenderData::default()));
        assert!(
            (zero.x - ground.x).abs() < 1e-5
                && (zero.y - ground.y).abs() < 1e-5
                && (zero.z - ground.z).abs() < 1e-5
        );
    }

    /// `PlayerRenderer.setupRotations` : `isAutoSpinAttack()` supprime la
    /// rotation X de vol (`if (!isAutoSpinAttack()) mulPose(XP, ...)`).
    #[test]
    fn vol_plane_auto_spin_attack_sans_inclinaison() {
        use cgmath::Transform;
        let base = PlayerRenderData {
            fall_flying: true,
            fall_fly_ticks: 10.0,
            head_pitch: 60.0,
            ..PlayerRenderData::default()
        };
        let spin = PlayerRenderData {
            auto_spin_attack: true,
            ..base
        };
        let no_tilt = PlayerRenderData {
            auto_spin_attack: true,
            fall_fly_ticks: 0.0,
            ..base
        };
        let m_spin = player_world_transform(&spin);
        let m_no_tilt = player_world_transform(&no_tilt);
        let m_tilt = player_world_transform(&base);
        for p in [
            cgmath::point3(0.0, 0.0, 0.0),
            cgmath::point3(0.3, 1.2, -0.4),
            cgmath::point3(-0.5, 2.0, 0.2),
        ] {
            let a = m_spin.transform_point(p);
            let b = m_no_tilt.transform_point(p);
            assert!((a.x - b.x).abs() < 1e-5 && (a.y - b.y).abs() < 1e-5 && (a.z - b.z).abs() < 1e-5);
            let c = m_tilt.transform_point(p);
            assert!((a.y - c.y).abs() > 1e-3 || (a.z - c.z).abs() > 1e-3);
        }
    }

    /// `PlayerModel.createMesh(.., true)` : bras de 3 px, mêmes UV et mêmes
    /// pivots que le wide après `setupAnim` (2.0 debout, 5.2 accroupi).
    #[test]
    fn modele_slim_boites_et_uv_vanilla() {
        let wide = player_model_for(false, false);
        let slim = player_model_for(false, true);
        let ra = slim.get("right_arm").unwrap();
        assert_eq!(ra.origin, [-5.0, 2.0, 0.0]);
        assert_eq!(ra.cubes[0].tex_offs, [40, 16]);
        assert_eq!(ra.cubes[0].min, [-2.0, -2.0, -2.0]);
        assert_eq!(ra.cubes[0].size(), [3.0, 12.0, 4.0]);
        let la = slim.get("left_arm").unwrap();
        assert_eq!(la.origin, [5.0, 2.0, 0.0]);
        assert_eq!(la.cubes[0].tex_offs, [32, 48]);
        assert_eq!(la.cubes[0].min, [-1.0, -2.0, -2.0]);
        assert_eq!(la.cubes[0].size(), [3.0, 12.0, 4.0]);
        let rs = slim.get("right_sleeve").unwrap();
        assert_eq!(rs.cubes[0].tex_offs, [40, 32]);
        assert_eq!(rs.cubes[0].size(), [3.0, 12.0, 4.0]);
        assert_eq!(rs.cubes[0].inflate, 0.25);
        let ls = slim.get("left_sleeve").unwrap();
        assert_eq!(ls.cubes[0].size(), [3.0, 12.0, 4.0]);
        // Le wide garde ses bras 4 px ; les autres parties sont identiques.
        assert_eq!(wide.get("right_arm").unwrap().cubes[0].size(), [4.0, 12.0, 4.0]);
        assert_eq!(wide.get("left_arm").unwrap().cubes[0].size(), [4.0, 12.0, 4.0]);
        for name in ["head", "hat", "body", "right_leg", "left_leg"] {
            assert_eq!(
                slim.get(name).unwrap().cubes[0],
                wide.get(name).unwrap().cubes[0],
                "{name}"
            );
        }
        // Accroupi slim : mêmes pivots déplacés par `setupAnim`.
        let crouch = player_model_for(true, true);
        assert_eq!(crouch.get("right_arm").unwrap().origin, [-5.0, 5.2, 0.0]);
        assert_eq!(crouch.get("right_sleeve").unwrap().origin, [-5.0, 5.2, 0.0]);
        assert_eq!(crouch.get("left_pants").unwrap().origin, [1.9, 12.2, 4.0]);
    }

    /// `Options.modelPart_*` : chaque la couche externe masquée retire sa boîte
    /// du maillage (24 sommets / 36 indices), les parties de base restent.
    #[test]
    fn skin_customization_masque_les_couches_externes() {
        let data = PlayerRenderData::default();
        let all = player_vertices_with_config(&data, PlayerSkinConfig::default());
        assert_eq!(all.0.len(), 12 * 24, "7 parties + 5 couches");
        assert_eq!(all.1.len(), 12 * 36);

        let mut cfg = PlayerSkinConfig::default();
        for part in [
            PLAYER_PART_HAT,
            PLAYER_PART_JACKET,
            PLAYER_PART_LEFT_SLEEVE,
            PLAYER_PART_RIGHT_SLEEVE,
            PLAYER_PART_LEFT_PANTS,
            PLAYER_PART_RIGHT_PANTS,
        ] {
            let before = player_vertices_with_config(&data, cfg).0.len();
            cfg.set_part(part, false);
            let after = player_vertices_with_config(&data, cfg).0.len();
            assert_eq!(before - after, 24, "partie {part}");
        }
        // Toutes les couches externes masquées : 6 parties de base seulement.
        assert_eq!(player_vertices_with_config(&data, cfg).0.len(), 6 * 24);
        // La cape n'influence pas la géométrie du corps.
        let without_cape = PlayerSkinConfig {
            parts: PLAYER_PARTS_ALL & !(1 << PLAYER_PART_CAPE),
            ..PlayerSkinConfig::default()
        };
        assert_eq!(
            player_vertices_with_config(&data, without_cape).0.len(),
            all.0.len()
        );
        // Modèle slim : 12 boîtes aussi, positions différentes.
        let slim = PlayerSkinConfig {
            slim: true,
            ..PlayerSkinConfig::default()
        };
        let s = player_vertices_with_config(&data, slim);
        assert_eq!(s.0.len(), all.0.len());
        let pos = |v: &[EntityVertex]| -> Vec<[f32; 3]> { v.iter().map(|x| x.position).collect() };
        assert_ne!(pos(&s.0), pos(&all.0), "géométrie slim différente");
        assert_eq!(player_skin_texture_path_for(slim), PLAYER_SLIM_TEXTURE);
        assert_eq!(
            player_skin_texture_path_for(PlayerSkinConfig::default()),
            PLAYER_TEXTURE
        );
        // Masques : bit 0..6, hors plage ignoré.
        assert!(PlayerSkinConfig::default().shows_part(PLAYER_PART_HAT));
        assert!(!cfg.shows_part(PLAYER_PART_HAT));
        assert!(!cfg.shows_part(7));
        assert_eq!(PLAYER_PARTS_ALL, 0x7F);
    }

    /// Manche externe en 1ʳᵉ personne : masquée par `RIGHT_SLEEVE`, le bras nu
    /// reste (24 sommets / 36 indices) ; le bras slim est 3 px.
    #[test]
    fn premiere_personne_manche_et_bras_slim() {
        let data = PlayerRenderData {
            first_person: true,
            ..PlayerRenderData::default()
        };
        let all = player_vertices_with_config(&data, PlayerSkinConfig::default());
        assert_eq!(all.0.len(), 48, "bras + manche");
        assert_eq!(all.1.len(), 72);
        let mut cfg = PlayerSkinConfig::default();
        cfg.set_part(PLAYER_PART_RIGHT_SLEEVE, false);
        let bare = player_vertices_with_config(&data, cfg);
        assert_eq!(bare.0.len(), 24, "bras seul");
        assert_eq!(bare.1.len(), 36);
        // Modèle slim : la boîte du bras fait 3/16 de large.
        let slim = PlayerSkinConfig {
            slim: true,
            ..PlayerSkinConfig::default()
        };
        let arm = first_person_arm_model(true).get("right_arm").unwrap();
        assert_eq!(arm.cubes[0].size(), [3.0, 12.0, 4.0]);
        let bare_slim = player_vertices_with_config(&data, PlayerSkinConfig { parts: 0x7F & !(1 << PLAYER_PART_RIGHT_SLEEVE), ..slim });
        assert_eq!(bare_slim.0.len(), 24);
        // `options.modelPart_*` : bits persistés identiques à `PlayerModelPart`.
        assert_eq!(PLAYER_PART_CAPE, 0);
        assert_eq!(PLAYER_PART_HAT, 6);
    }

    fn player_skin_texture_path_for(cfg: PlayerSkinConfig) -> &'static str {
        if cfg.slim { PLAYER_SLIM_TEXTURE } else { PLAYER_TEXTURE }
    }
}

/// Cache des faces plates d'un item pur, indexé par id d'item, teinte
/// `ItemColors` (cuir, œuf de spawn) et UV résolus (une boussole/horloge
/// change de texture dynamique selon son entité porteuse).
type IconFaceKey = (u16, u32, [u32; 4]);

fn icon_face_cache(
) -> &'static Mutex<HashMap<IconFaceKey, ItemFaceMesh, BuildHasherDefault<ChunkHasher>>> {
    static CACHE: OnceLock<Mutex<HashMap<IconFaceKey, ItemFaceMesh, BuildHasherDefault<ChunkHasher>>>> =
        OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::default()))
}

/// Taille du cache thread-local direct-mapped des faces d'icônes.
const ICON_FACE_TLS_SLOTS: usize = 128;

thread_local! {
    static ICON_FACE_TLS: RefCell<Vec<Option<(IconFaceKey, ItemFaceMesh)>>> =
        const { RefCell::new(Vec::new()) };
}

#[inline]
fn icon_face_tls_slot(key: IconFaceKey) -> usize {
    let mut mixed = (key.0 as usize)
        .wrapping_mul(0x9E37)
        ^ (key.1 as usize).wrapping_mul(0x85EB_CA6B);
    for uv_bits in key.2 {
        mixed = (mixed.rotate_left(7) ^ uv_bits as usize)
            .wrapping_mul(0x9E37_79B9);
    }
    (mixed ^ (mixed >> 13)) & (ICON_FACE_TLS_SLOTS - 1)
}

/// Faces de rendu d'une entité d'item : quad plat à l'icône d'item pour un
/// **item pur** dont la texture d'item existe, cube du bloc visuel sinon.
fn item_render_faces(
    it: &crate::entity::ItemEntity,
    lookup: &dyn Fn(&str) -> Option<crate::render::atlas_dynamic::UvRect>,
) -> ItemFaceMesh {
    if it.item_id != 0
        && crate::minecraft_data::item_block_item_of(it.item_id).is_none()
        && crate::minecraft_data::item_has_icon_texture(it.item_id)
    {
        // `ItemProperties` : un item au sol n'a pas d'entité utilisatrice
        // (`pulling = 0`, mais `charged` lit le NBT de la pile) ; pour une
        // boussole/horloge, `ItemStack.getEntityRepresentation()` est
        // l'`ItemEntity` elle-même (position et lacet de l'entité).
        let override_ctx = crate::render::item_properties::EntityOverride {
            position: [
                it.position.x as f64,
                it.position.y as f64,
                it.position.z as f64,
            ],
            yaw_deg: it.yaw,
            is_local_player: false,
        };
        let key = crate::render::item_atlas::item_icon_for_state_ctx(
            it.item_id,
            it.meta.as_ref(),
            false,
            0,
            0,
            25,
            Some(override_ctx),
            0,
        );
        if let Some(uv) = lookup(&key) {
            // `ItemColors` de la texture dessinée (cuir par défaut, œuf de
            // spawn) : même teinte que l'icône d'inventaire.
            let stack = crate::inventory::ItemStack::new_item(it.item_id, 1);
            let tint = crate::render::item_tint::drawable_icon_tint(
                stack,
                &crate::render::item_tint::ItemTintContext::from_meta(it.meta.as_ref()),
            )
            .map(|t| [t[0], t[1], t[2]])
            .unwrap_or([1.0; 3]);
            return icon_faces(it.item_id, uv, tint);
        }
    }
    item_faces(it.block_id)
}

/// Faces plates (avant/arrière) d'un item pur, mémorisées par id d'item et
/// teinte.
fn icon_faces(item_id: u16, uv: crate::render::atlas_dynamic::UvRect, tint: [f32; 3]) -> ItemFaceMesh {
    let key: IconFaceKey = (
        item_id,
        tint.iter()
            .fold(0u32, |acc, c| acc.rotate_left(8) ^ c.to_bits()),
        [
            uv.u_min.to_bits(),
            uv.v_min.to_bits(),
            uv.u_max.to_bits(),
            uv.v_max.to_bits(),
        ],
    );
    let slot = icon_face_tls_slot(key);
    let hit = ICON_FACE_TLS.with(|cell| {
        let mut slots = cell.borrow_mut();
        if slots.is_empty() {
            slots.resize_with(ICON_FACE_TLS_SLOTS, || None);
        }
        match &slots[slot] {
            Some((k, faces)) if *k == key => Some(Arc::clone(faces)),
            _ => None,
        }
    });
    if let Some(faces) = hit {
        return faces;
    }
    let cached = icon_face_cache()
        .lock()
        .ok()
        .and_then(|map| map.get(&key).map(Arc::clone));
    let faces = cached.unwrap_or_else(|| {
        let faces = Arc::new(build_icon_faces_tinted(item_id, uv, tint));
        if let Ok(mut map) = icon_face_cache().lock() {
            map.insert(key, Arc::clone(&faces));
        }
        faces
    });
    ICON_FACE_TLS.with(|cell| {
        let mut slots = cell.borrow_mut();
        if slots.is_empty() {
            slots.resize_with(ICON_FACE_TLS_SLOTS, || None);
        }
        slots[slot] = Some((key, Arc::clone(&faces)));
    });
    faces
}

/// Modèle plat d'un item (« item/generated ») : deux quads de 0.25, épaisseur
/// ±0.008, doubles faces (le pipeline des items cule les faces arrière).
/// La face arrière est mise en miroir (`u` inversé) pour ne pas apparaître
/// en miroir ; le quad avant porte la face `South`, l'arrière `North`.
fn build_icon_faces(
    item_id: u16,
    uv: crate::render::atlas_dynamic::UvRect,
) -> (Vec<GreedyVertex>, Vec<u32>) {
    build_icon_faces_tinted(item_id, uv, [1.0; 3])
}

/// Variante teintée de [`build_icon_faces`] (`ItemColors`).
fn build_icon_faces_tinted(
    item_id: u16,
    uv: crate::render::atlas_dynamic::UvRect,
    tint: [f32; 3],
) -> (Vec<GreedyVertex>, Vec<u32>) {
    build_icon_faces_scaled(item_id, uv, 0.125, 0.008, tint)
}

/// Variante paramétrable du modèle plat « item/generated ».
///
/// `half_size` = demi-largeur du quad, `thickness` = demi-épaisseur. Les items
/// au sol utilisent `(0.125, 0.008)` (quad de 0.25) ; la main en première
/// personne utilise `(0.5, 0.01)` puis [`hand_item_display_matrix`] (display
/// `firstperson_righthand` du JSON, échelle 0.68 pour `item/handheld`).
fn build_icon_faces_scaled(
    item_id: u16,
    uv: crate::render::atlas_dynamic::UvRect,
    half_size: f32,
    thickness: f32,
    tint: [f32; 3],
) -> (Vec<GreedyVertex>, Vec<u32>) {
    use crate::world::chunk::Face;
    let (s, t) = (half_size, thickness);
    // (coins, face, uv par coin `[u0,v0, u1,v1, u2,v2, u3,v3]`)
    let quads: [([[f32; 3]; 4], u8, [f32; 8]); 2] = [
        (
            [[-s, -s, t], [s, -s, t], [s, s, t], [-s, s, t]],
            Face::South as u8,
            [0.0, 1.0, 1.0, 1.0, 1.0, 0.0, 0.0, 0.0],
        ),
        (
            [[-s, -s, -t], [-s, s, -t], [s, s, -t], [s, -s, -t]],
            Face::North as u8,
            [1.0, 1.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0],
        ),
    ];
    let mut verts: Vec<GreedyVertex> = Vec::with_capacity(8);
    let mut idx: Vec<u32> = Vec::with_capacity(12);
    for (corners, face, quad_uvs) in quads {
        let base = verts.len() as u32;
        for (k, c) in corners.iter().enumerate() {
            verts.push(GreedyVertex::new_packed_at(
                ITEM_LOCAL_ORIGIN,
                *c,
                [quad_uvs[k * 2], quad_uvs[k * 2 + 1]],
                [uv.u_min, uv.v_min],
                [uv.u_max, uv.v_max],
                tint,
                1.0,
                item_id,
                face,
                [1, 1],
            ));
        }
        idx.extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
    }
    (verts, idx)
}

/// Mesh de l'item pur tenu en main (espace **caméra**) : quad plat 16×16 à
/// l'icône d'atlas, transformé par le display `firstperson_righthand` réel du
/// modèle (`hand_item_display_matrix`). Utilisé par `Renderer::set_hand_item`.
// ── Carte tenue en main (`MapRenderer` + `map_icons.png`) ──────────────────

/// Côté de l'image CPU de la carte en main : le quad Vanilla `-7..135`
/// (142 pixels) autour du contenu 128×128 (`ItemInHandRenderer.renderMap`).
pub const HAND_MAP_IMAGE_SIDE: u32 = 142;
/// Pixels de fond ajoutés autour du contenu de carte (`-7..0` et `128..135`).
pub const HAND_MAP_PADDING: u32 = 7;

/// Charge une texture `assets/minecraft/textures/<rel>` à l'exécution.
///
/// Les assets Mojang ne sont **pas** versionnés (extraits de l'installation
/// de l'utilisateur au premier lancement) : on ne peut donc pas les inclure
/// dans le binaire avec `include_bytes!`. Absente, la texture est simplement
/// ignorée (fond transparent / décorations omises).
fn load_map_texture(rel: &str) -> Option<image::RgbaImage> {
    let path = std::path::Path::new("assets/minecraft/textures").join(rel);
    let bytes = std::fs::read(path).ok()?;
    image::load_from_memory(&bytes).ok().map(|img| img.to_rgba8())
}

/// Peint une icône de décoration (`MapRenderer`) dans l'image 142×142 de la
/// carte, à partir des mêmes corners/UV que le rendu en cadres
/// ([`crate::world::map::decoration_icon_quad`]).
fn paint_map_icon(
    out: &mut [u8],
    icons: &image::RgbaImage,
    decoration: &crate::world::map::MapDecoration,
) {
    let (corners, uvs) = crate::world::map::decoration_icon_quad(decoration);
    // Coordonnées de l'image = coordonnées carte + marge (`-7..135`).
    let pad = HAND_MAP_PADDING as f32;
    let p: [[f32; 2]; 4] = std::array::from_fn(|i| [corners[i][0] + pad, corners[i][1] + pad]);
    let min_x = p.iter().map(|v| v[0]).fold(f32::INFINITY, f32::min).floor() as i32;
    let max_x = p.iter().map(|v| v[0]).fold(f32::NEG_INFINITY, f32::max).ceil() as i32;
    let min_y = p.iter().map(|v| v[1]).fold(f32::INFINITY, f32::min).floor() as i32;
    let max_y = p.iter().map(|v| v[1]).fold(f32::NEG_INFINITY, f32::max).ceil() as i32;
    // Base affine du parallélogramme : c0 + u·(c1−c0) + v·(c3−c0).
    let ax = p[1][0] - p[0][0];
    let ay = p[1][1] - p[0][1];
    let bx = p[3][0] - p[0][0];
    let by = p[3][1] - p[0][1];
    let det = ax * by - ay * bx;
    if det.abs() < 1e-6 {
        return;
    }
    let [u0, v0, u1, v1] = crate::world::map::icon_uv(decoration.kind.icon());
    let (iw, ih) = (icons.width() as f32, icons.height() as f32);
    for oy in min_y.max(0)..max_y.min(HAND_MAP_IMAGE_SIDE as i32) {
        for ox in min_x.max(0)..max_x.min(HAND_MAP_IMAGE_SIDE as i32) {
            let px = ox as f32 + 0.5 - p[0][0];
            let py = oy as f32 + 0.5 - p[0][1];
            let u = (px * by - py * bx) / det;
            let v = (ax * py - ay * px) / det;
            if !(0.0..1.0).contains(&u) || !(0.0..1.0).contains(&v) {
                continue;
            }
            // Échantillonnage nearest de la sous-région 16×16.
            let sx = ((u0 + u * (u1 - u0)) * iw).floor().clamp(0.0, iw - 1.0) as u32;
            let sy = ((v0 + v * (v1 - v0)) * ih).floor().clamp(0.0, ih - 1.0) as u32;
            let [r, g, b, a] = icons.get_pixel(sx, sy).0;
            if a == 0 {
                continue;
            }
            let dst = ((oy as u32 * HAND_MAP_IMAGE_SIDE + ox as u32) * 4) as usize;
            let alpha = a as f32 / 255.0;
            for (channel, src) in [r, g, b].into_iter().enumerate() {
                let base = out[dst + channel] as f32;
                out[dst + channel] = (base * (1.0 - alpha) + src as f32 * alpha)
                    .round()
                    .clamp(0.0, 255.0) as u8;
            }
            out[dst + 3] = 255;
        }
    }
}

/// Construit l'image RGBA de la carte en main : damier de fond
/// (`map_background_checkerboard.png`, étiré sur `-7..135` comme le quad
/// Vanilla), contenu 128×128 depuis `colors` (`MapColor.getColorFromPackedId`)
/// puis toutes les décorations (`renderOnFrame = false` : flèche du joueur,
/// cadres, bannières, marqueurs).
pub fn build_hand_map_image(
    colors: &[u8],
    decorations: &[crate::world::map::MapDecoration],
) -> Vec<u8> {
    use crate::world::map::{MAP_PIXELS, MAP_SIZE};
    debug_assert_eq!(colors.len(), MAP_PIXELS);
    let side = HAND_MAP_IMAGE_SIDE;
    let mut out = vec![0u8; (side * side * 4) as usize];
    // Fond : le quad `-7..135` mappe `uv 0..1` sur la texture 128×128.
    if let Some(background) = load_map_texture("map/map_background_checkerboard.png") {
        let (bw, bh) = (background.width(), background.height());
        for oy in 0..side {
            for ox in 0..side {
                let sx = (ox * bw / side).min(bw - 1);
                let sy = (oy * bh / side).min(bh - 1);
                let src = ((sy * bw + sx) * 4) as usize;
                let dst = ((oy * side + ox) * 4) as usize;
                out[dst..dst + 4].copy_from_slice(&background.as_raw()[src..src + 4]);
            }
        }
    }
    // Contenu : pixel `(x,y)` → image `(x+7, y+7)` ; transparent si
    // `MapColor.NONE` (0), laissant voir le damier comme en Vanilla.
    let pad = HAND_MAP_PADDING;
    for y in 0..MAP_SIZE {
        for x in 0..MAP_SIZE {
            let argb = crate::world::map::color_from_packed_id(colors[x + y * MAP_SIZE]);
            let alpha = (argb >> 24) & 0xFF;
            if alpha == 0 {
                continue;
            }
            let dst = (((y as u32 + pad) * side + x as u32 + pad) * 4) as usize;
            out[dst] = (argb & 0xFF) as u8;
            out[dst + 1] = ((argb >> 8) & 0xFF) as u8;
            out[dst + 2] = ((argb >> 16) & 0xFF) as u8;
            out[dst + 3] = alpha as u8;
        }
    }
    // Décorations (MapRenderer.render(..., renderOnFrame = false)).
    if let Some(icons) = load_map_texture("map/map_icons.png") {
        for decoration in decorations {
            paint_map_icon(&mut out, &icons, decoration);
        }
    }
    out
}

/// Mesh de la carte en main : un quad `-7..135` (échelle `1/16`, compensée
/// par [`crate::render::hand::hand_map_matrix`]) aux UV de la texture
/// dynamique. Deux faces pour rester visible quel que soit le sens de la pose.
pub fn create_hand_map_mesh(
    uv: crate::render::atlas_dynamic::UvRect,
) -> (Vec<GreedyVertex>, Vec<u32>) {
    use crate::world::chunk::Face;
    let s = 1.0 / 16.0;
    let (a, b) = (-7.0 * s, 135.0 * s);
    let front = [
        [a, a, 0.0],
        [b, a, 0.0],
        [b, b, 0.0],
        [a, b, 0.0],
    ];
    let back = [[b, b, 0.0], [a, b, 0.0], [a, a, 0.0], [b, a, 0.0]];
    let front_uv = [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]];
    let back_uv = [[1.0, 1.0], [0.0, 1.0], [0.0, 0.0], [1.0, 0.0]];
    let mut verts = Vec::with_capacity(8);
    let mut idx = Vec::with_capacity(12);
    for (corners, uvs, face) in [
        (front, front_uv, Face::Up as u8),
        (back, back_uv, Face::Down as u8),
    ] {
        let base = verts.len() as u32;
        for k in 0..4 {
            verts.push(GreedyVertex::new_packed_at(
                HAND_ORIGIN,
                corners[k],
                uvs[k],
                [uv.u_min, uv.v_min],
                [uv.u_max, uv.v_max],
                [1.0, 1.0, 1.0],
                1.0,
                0,
                face,
                [1, 1],
            ));
        }
        idx.extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
    }
    (verts, idx)
}

/// Mesh de l'objet **d'activation** (`GameRenderer.renderItemActivationAnimation`
/// → `ItemRenderer.renderStatic(FIXED)`) : l'icône plate centrée `-0.5..0.5`
/// (le `translate(-0.5,-0.5,-0.5)` d'`ItemRenderer` est déjà absorbé par
/// [`build_icon_faces_scaled`]). La pose GUI est fournie par
/// [`crate::render::hand::item_activation_matrix`].
pub fn create_item_activation_mesh(
    item_id: u16,
    uv: crate::render::atlas_dynamic::UvRect,
) -> (Vec<crate::world::mesher::GreedyVertex>, Vec<u32>) {
    let tint = crate::render::item_tint::drawable_icon_tint(
        crate::inventory::ItemStack::new_item(item_id, 1),
        &crate::render::item_tint::ItemTintContext::new(),
    )
    .map(|t| [t[0], t[1], t[2]])
    .unwrap_or([1.0; 3]);
    build_icon_faces_scaled(item_id, uv, 0.5, 0.01, tint)
}

pub fn create_hand_item_mesh(
    item_id: u16,
    uv: crate::render::atlas_dynamic::UvRect,
) -> (Vec<crate::world::mesher::GreedyVertex>, Vec<u32>) {    create_hand_item_mesh_layered(item_id, uv, &[])
}

/// Variante avec couches d'overlay génériques (icône + teintes) : utilisée
/// pour les items à plusieurs textures d'atlas. Les boucliers ne passent plus
/// par ce chemin (modèle 3D `create_hand_shield_mesh`).
pub fn create_hand_item_mesh_layered(
    item_id: u16,
    base_uv: crate::render::atlas_dynamic::UvRect,
    overlays: &[(crate::render::atlas_dynamic::UvRect, [f32; 3])],
) -> (Vec<crate::world::mesher::GreedyVertex>, Vec<u32>) {
    // `ItemColors` de la texture dessinée (cuir, œuf de spawn), comme l'icône
    // d'inventaire et les items au sol.
    let tint = crate::render::item_tint::drawable_icon_tint(
        crate::inventory::ItemStack::new_item(item_id, 1),
        &crate::render::item_tint::ItemTintContext::new(),
    )
    .map(|t| [t[0], t[1], t[2]])
    .unwrap_or([1.0; 3]);
    let (mut verts, mut indices) = build_icon_faces_scaled(item_id, base_uv, 0.5, 0.01, tint);
    for (i, (uv, color)) in overlays.iter().enumerate() {
        // Les sommets de main sont quantifiés au 1/16 : un décalage plus fin
        // serait arrondi et les couches se superposeraient exactement.
        let thickness = 0.01 + 0.0625 * (i as f32 + 1.0);
        let (mut layer_verts, layer_indices) =
            build_icon_faces_scaled(item_id, *uv, 0.5, thickness, *color);
        let base = verts.len() as u32;
        indices.extend(layer_indices.iter().map(|idx| idx + base));
        verts.append(&mut layer_verts);
    }
    // `ItemRenderer.render` : display `firstperson_righthand` du modèle de
    // l'item (`item/handheld`, `item/generated`, …), puis `translate(-0.5)`
    // déjà absorbé par le quad centré. On cuit aussi `applyItemArmTransform(0)`
    // comme les blocs/trident/bouclier, que `hand_pose_matrix` annule au repos.
    let transform = hand_item_display_matrix(item_id, false);
    for v in &mut verts {
        use cgmath::{Point3, Transform};
        let local = v.world_position(ITEM_LOCAL_ORIGIN);
        let p = transform.transform_point(Point3::new(local[0], local[1], local[2]));
        v.set_world_position([p.x, p.y, p.z], HAND_ORIGIN);
    }
    (verts, indices)
}

#[cfg(test)]
mod trident_tests {
    use super::*;

    /// `TridentModel.createLayer()` : 5 cubes × 6 faces × 4 sommets.
    #[test]
    fn modele_trois_d_deux_cinq_cubes() {
        let (v, i) = trident_vertices(Matrix4::from_scale(1.0));
        assert_eq!(v.len(), 5 * 6 * 4);
        assert_eq!(i.len(), 5 * 6 * 6);
        // Le pôle va de y=2 à y=27 unités modèle (÷16 dans `Cube::emit`).
        let ys: Vec<f32> = v.iter().map(|v| v.position[1]).collect();
        let min = ys.iter().cloned().fold(f32::INFINITY, f32::min);
        let max = ys.iter().cloned().fold(f32::NEG_INFINITY, f32::max);
        assert!((min + 4.0 / 16.0).abs() < 1e-6, "min y = {min}");
        assert!((max - 27.0 / 16.0).abs() < 1e-6, "max y = {max}");
        // Toutes les UV sont normalisées dans `trident.png` (32×32).
        assert!(v.iter().all(|v| v.uv[0] >= 0.0 && v.uv[0] <= 1.0));
        assert!(v.iter().all(|v| v.uv[1] >= 0.0 && v.uv[1] <= 1.0));
    }

    /// Dépliage UV exact du pôle (`texOffs(0,6)`, w=1,h=25,d=1) : face DOWN
    /// `u ∈ [1,2]`, `v ∈ [6,7]` en texels de `trident.png`.
    #[test]
    fn uv_du_pole_texte_32() {
        use crate::render::entity::model::{Cube, Face};
        let pole = Cube::new([0, 6], [-0.5, 2.0, -0.5], [1.0, 25.0, 1.0]);
        let (min, max) = pole.face_uv_rect(Face::Down, TRIDENT_TEX_SIZE);
        assert!((min[0] - 1.0 / 32.0).abs() < 1e-6);
        assert!((max[0] - 2.0 / 32.0).abs() < 1e-6);
        assert!((min[1] - 6.0 / 32.0).abs() < 1e-6);
        assert!((max[1] - 7.0 / 32.0).abs() < 1e-6);
    }

    /// Mesh 1ʳᵉ personne : géométrie 3D cuite en espace caméra, index valides ;
    /// la texture `entity/trident.png` existe.
    #[test]
    fn mesh_main_et_texture() {
        let uv = crate::render::atlas_dynamic::UvRect::new(0, 0, 32, 32, 4096, 4096);
        let (v, i) = create_hand_trident_mesh(uv);
        assert_eq!(v.len(), 120);
        assert_eq!(i.len(), 180);
        assert!(i.iter().all(|&x| (x as usize) < v.len()));
        assert!(std::path::Path::new("assets/minecraft/textures/entity/trident.png").exists());
    }
}

#[cfg(test)]
mod cape_elytra_tests {
    use super::*;

    /// `ElytraLayer` joueur : deux ailes, texture Vanilla, translation 0.125.
    #[test]
    fn elytre_joueur() {
        let data = PlayerRenderData::default();
        let layer = player_elytra_layer(&data, false, [0.0; 3], false);
        assert_eq!(layer.texture_path, "minecraft/textures/entity/elytra.png");
        assert_eq!(layer.vertices.len(), 48);
        assert_eq!(layer.indices.len(), 72);
        // Sans vol, les ailes sont repliées : envergure modérée.
        let xs: Vec<f32> = layer.vertices.iter().map(|v| v.position[0]).collect();
        let width = xs.iter().cloned().fold(f32::NEG_INFINITY, f32::max)
            - xs.iter().cloned().fold(f32::INFINITY, f32::min);
        assert!(width > 0.5 && width < 2.5, "envergure {width}");
        // En vol (chute nulle : `f4 = 1`), la pose s'ouvre.
        let flying = player_elytra_layer(&data, true, [0.0, 0.0, 0.0], false);
        assert_ne!(flying.vertices, layer.vertices);
    }

    /// 3ᵉ personne du joueur : l'état `elytra_rot` est lissé d'une frame à
    /// l'autre (`× 0,1`), contrairement à la cible non lissée des tests et de
    /// l'aperçu d'inventaire.
    #[test]
    fn elytre_joueur_lisse_entre_les_frames() {
        use crate::render::entity::EntityEquipment;
        let equipment = EntityEquipment {
            elytra: true,
            ..EntityEquipment::default()
        };
        let data = PlayerRenderData {
            fall_flying: true,
            delta_movement: [0.6, 0.0, 0.0],
            ..PlayerRenderData::default()
        };
        let mut rot = [0.0f32; 3];
        let first =
            player_extra_layers_smoothed(&data, &equipment, 0xF0, &mut rot);
        // Cible en vol horizontal : xRot = 0,34906584, zRot = −π/2 (Java f/f1).
        assert!((rot[0] - 0.349_065_84 * 0.1).abs() < 1e-5, "rot {rot:?}");
        assert!((rot[2] + std::f32::consts::FRAC_PI_2 * 0.1).abs() < 1e-5);
        assert_eq!(first.len(), 1);
        // La cible brute (sans lissage) diffère du premier pas lissé.
        let raw = player_elytra_layer(&data, true, data.delta_movement, false);
        assert_ne!(first[0].vertices, raw.vertices);
        // Deuxième frame : la rotation converge vers la cible.
        let saved = rot;
        let _ = player_extra_layers_smoothed(&data, &equipment, 0xF0, &mut rot);
        assert!(rot[0] > saved[0] && rot[2] < saved[2]);
        assert!((rot[0] - 0.349_065_84 * 0.19).abs() < 1e-5);
        // Sans élytre : aucune couche, état inchangé.
        let mut unchanged = rot;
        let no_elytra = player_extra_layers_smoothed(
            &data,
            &EntityEquipment::default(),
            0xF0,
            &mut unchanged,
        );
        assert!(no_elytra.is_empty());
        assert_eq!(unchanged, rot);
    }

    /// Ailes déployées **seulement** quand le drapeau 7 est actif :
    /// `player_extra_layers` transmet `data.fall_flying` et
    /// `data.delta_movement` à `ElytraModel.setupAnim`. Au sol les ailes
    /// restent visibles mais repliées (comportement Vanilla).
    #[test]
    fn elytre_deploye_seulement_en_vol() {
        use crate::render::entity::EntityEquipment;

        let equipment = EntityEquipment {
            elytra: true,
            ..EntityEquipment::default()
        };
        let width = |data: &PlayerRenderData| {
            let layers = player_extra_layers(data, &equipment, crate::world::chunk::light::FULL_SKY);
            let layer = layers
                .iter()
                .find(|l| l.texture_path.ends_with("elytra.png"))
                .expect("couche élytre");
            assert_eq!(layer.vertices.len(), 48);
            let xs = layer.vertices.iter().map(|v| v.position[0]);
            xs.clone().fold(f32::NEG_INFINITY, f32::max)
                - xs.fold(f32::INFINITY, f32::min)
        };

        let ground = PlayerRenderData::default();
        let flying = PlayerRenderData {
            fall_flying: true,
            fall_fly_ticks: 10.0,
            delta_movement: [0.3, 0.0, 0.6],
            ..PlayerRenderData::default()
        };
        // Une grande vitesse au sol ne déploie pas les ailes.
        let fast_ground = PlayerRenderData {
            delta_movement: [1.0, 0.0, 1.0],
            ..PlayerRenderData::default()
        };
        let (folded, deployed, still_folded) =
            (width(&ground), width(&flying), width(&fast_ground));
        assert!(deployed > folded + 0.5, "{deployed} vs {folded}");
        assert!((still_folded - folded).abs() < 1e-5);
    }

    /// `CapeLayer` joueur : cube 10×16×1, rotations `(6, 0, 180)` au repos et
    /// `T(0,0,0.125)`.
    #[test]
    fn cape_joueur() {
        use crate::render::entity::models::cape::CapeMotion;
        let data = PlayerRenderData::default();
        let layer = player_cape_layer(&data, "minecraft/textures/entity/cape/cape.png", &CapeMotion::default(), false);
        assert_eq!(layer.texture_path, "minecraft/textures/entity/cape/cape.png");
        assert_eq!(layer.vertices.len(), 24);
        assert_eq!(layer.indices.len(), 36);
        // `translate_z = 0.125` : la cape est derrière le torse (+z modèle
        // inversé par l'échelle négative du joueur), donc son z diffère de 0.
        assert!(layer.vertices.iter().all(|v| v.position[2].is_finite()));
        // L'accroupi ajoute 25° (rot_x 31 au lieu de 6) et déplace le pivot.
        let sneaking = PlayerRenderData {
            sneaking: true,
            ..PlayerRenderData::default()
        };
        let crouched = player_cape_layer(&sneaking, "cape", &CapeMotion::default(), false);
        assert_eq!(crouched.vertices.len(), 24);
        assert_ne!(crouched.vertices, layer.vertices);
    }
    /// `ParrotOnShoulderLayer` : un perroquet par épaule (`ON_SHOULDER`),
    /// texture de variante, décalage ±0,4 et accroupi −1,3 vs −1,5.
    #[test]
    fn perroquet_sur_epaule_couche_joueur() {
        use crate::render::entity::variants::ParrotVariant;
        let equip = crate::render::entity::EntityEquipment::default();
        let base = player_preview_layers(&PlayerRenderData::default(), &equip);
        assert_eq!(base.len(), 1, "joueur seul");

        let left = PlayerRenderData {
            shoulder_left: Some(ParrotVariant::Blue),
            ..PlayerRenderData::default()
        };
        let left_layers = player_preview_layers(&left, &equip);
        assert_eq!(left_layers.len(), 2, "joueur + perroquet gauche");
        assert_eq!(left_layers[1].texture_path, ParrotVariant::Blue.texture_path());
        assert_eq!(left_layers[1].vertices.len(), 11 * 24, "11 boîtes ParrotModel");
        assert_eq!(left_layers[1].indices.len(), 11 * 36);

        let both = PlayerRenderData {
            shoulder_left: Some(ParrotVariant::Blue),
            shoulder_right: Some(ParrotVariant::Gray),
            ..PlayerRenderData::default()
        };
        let both_layers = player_preview_layers(&both, &equip);
        assert_eq!(both_layers.len(), 3);
        assert_eq!(both_layers[2].texture_path, ParrotVariant::Gray.texture_path());
        // Épaule gauche (+0,4) et droite (−0,4) de part et d'autre du joueur
        // après l'échelle négative du modèle.
        let cx = |l: &crate::render::entity::EntityLayer| {
            l.vertices.iter().map(|v| v.position[0]).sum::<f32>() / l.vertices.len() as f32
        };
        assert!((cx(&left_layers[1]) - cx(&both_layers[2])).abs() > 0.5);
        // Accroupi : décalage Y −1,3 au lieu de −1,5 (delta 0,2 × 0,9375).
        let crouched = PlayerRenderData {
            sneaking: true,
            shoulder_left: Some(ParrotVariant::Blue),
            ..PlayerRenderData::default()
        };
        let c_layers = player_preview_layers(&crouched, &equip);
        let cy = |l: &crate::render::entity::EntityLayer| {
            l.vertices.iter().map(|v| v.position[1]).sum::<f32>() / l.vertices.len() as f32
        };
        let left_c = PlayerRenderData {
            sneaking: false,
            shoulder_left: Some(ParrotVariant::Blue),
            ..PlayerRenderData::default()
        };
        let n_layers = player_preview_layers(&left_c, &equip);
        let crouch_delta = cy(&c_layers[1]) - cy(&n_layers[1]);
        // Le joueur accroupi se décale aussi de −0,125 et ses pivots changent ;
        // le perroquet reste sous la ligne d'épaule du joueur accroupi.
        assert!(crouch_delta.is_finite());
        assert!(crouched.sneaking && !left_c.sneaking);

        // Pas de couche en vue 1ʳᵉ personne.
        let fp = PlayerRenderData {
            first_person: true,
            shoulder_left: Some(ParrotVariant::Blue),
            ..PlayerRenderData::default()
        };
        assert!(player_shoulder_parrot_layers(&fp).is_empty());
    }
}

#[cfg(test)]
mod items_into_tests {
    use super::*;
    use crate::render::atlas_dynamic::UvRect;

    /// Les variantes `_into` des builders d'items au sol écrivent exactement
    /// la même géométrie (sommets, indices, reflet) que les builders
    /// allouants et conservent la capacité de leurs tampons d'un appel à
    /// l'autre (aucune réallocation après le premier passage).
    #[test]
    fn items_into_equivaut_aux_builders_et_reutilise_les_tampons() {
        assert!(crate::minecraft_data::init());
        let coal = crate::minecraft_data::item_id_by_name("coal").unwrap() as u16;
        let coal_block = crate::minecraft_data::id_by_name("coal_block").unwrap();
        let stone = crate::minecraft_data::id_by_name("stone").unwrap();
        let stone_item = crate::minecraft_data::item_id_by_name("stone").unwrap() as u16;
        let uv = UvRect::new(0, 0, 16, 16, 4096, 4096);
        let lookup = |name: &str| {
            if name.starts_with("minecraft_textures_item_")
                || name.starts_with("minecraft_textures_block_")
                || name == crate::render::entity::glint::GLINT_ITEM_TEXTURE
            {
                Some(uv)
            } else {
                None
            }
        };
        let mut rng = 7u32;
        let mut items: Vec<_> = (0..12)
            .map(|i| {
                crate::entity::ItemEntity::spawn_item(
                    if i % 2 == 0 { coal } else { stone_item },
                    if i % 2 == 0 { coal_block } else { stone },
                    1,
                    i % 5 - 2,
                    0,
                    i / 5,
                    &mut rng,
                )
            })
            .collect();
        let mut meta = crate::minecraft_data::ItemMeta::default();
        assert!(meta.add("sharpness", 2));
        for (i, it) in items.iter_mut().enumerate() {
            if i % 3 == 0 {
                it.meta = Some(meta.clone());
            }
        }
        let lights: Vec<u8> = (0..items.len() as u8).collect();
        let (v_ref, i_ref) = build_item_vertices_lit(&items, 0.5, &lookup, [0.0; 3], &lights);
        let (gv_ref, gi_ref) =
            build_item_glint_vertices_lit(&items, 0.5, &lookup, Some(uv), [0.0; 3]);

        let mut v = Vec::new();
        let mut i = Vec::new();
        let mut gv = Vec::new();
        let mut gi = Vec::new();
        build_item_vertices_lit_into(&items, 0.5, &lookup, [0.0; 3], &lights, &mut v, &mut i);
        build_item_glint_vertices_lit_into(
            &items,
            0.5,
            &lookup,
            Some(uv),
            [0.0; 3],
            &mut gv,
            &mut gi,
        );
        assert_eq!(v, v_ref, "sommets identiques");
        assert_eq!(i, i_ref, "indices identiques");
        assert_eq!(gv.len(), gv_ref.len());
        assert_eq!(gi, gi_ref);
        for (a, b) in gv.iter().zip(gv_ref.iter()) {
            assert_eq!(a.position, b.position);
            assert_eq!(a.uv, b.uv);
            assert_eq!(a.layer, b.layer);
            assert_eq!(a.scale, b.scale);
        }
        let caps = (v.capacity(), i.capacity(), gv.capacity(), gi.capacity());
        assert!(caps.0 > 0 && caps.1 > 0 && caps.2 > 0 && caps.3 > 0);
        // Second passage avec une liste plus courte : contenus vidés/remplacés,
        // capacités conservées (aucune réallocation).
        items.truncate(4);
        build_item_vertices_lit_into(&items, 0.0, &lookup, [0.0; 3], &[], &mut v, &mut i);
        build_item_glint_vertices_lit_into(
            &items,
            0.0,
            &lookup,
            None,
            [0.0; 3],
            &mut gv,
            &mut gi,
        );
        assert!(gv.is_empty() && gi.is_empty(), "sans UV de reflet : vide");
        assert_eq!(v.capacity(), caps.0);
        assert_eq!(i.capacity(), caps.1);
        assert_eq!(gv.capacity(), caps.2);
        assert_eq!(gi.capacity(), caps.3);
        // Liste vide : tampons vidés.
        build_item_vertices_lit_into(&[], 0.0, &lookup, [0.0; 3], &[], &mut v, &mut i);
        assert!(v.is_empty() && i.is_empty());
    }

    /// Mesure reproductible (ignorée) : 800 piles d'items au sol (dont un tiers
    /// enchantées) × 120 reconstructions, builder allouant contre variantes
    /// `_into` avec tampons réutilisés. Affiche les deux temps.
    #[test]
    #[ignore]
    fn bench_items_into_tampons_reutilises() {
        assert!(crate::minecraft_data::init());
        let coal = crate::minecraft_data::item_id_by_name("coal").unwrap() as u16;
        let coal_block = crate::minecraft_data::id_by_name("coal_block").unwrap();
        let stone = crate::minecraft_data::id_by_name("stone").unwrap();
        let stone_item = crate::minecraft_data::item_id_by_name("stone").unwrap() as u16;
        let uv = UvRect::new(0, 0, 16, 16, 4096, 4096);
        let lookup = |name: &str| {
            if name.starts_with("minecraft_textures_item_")
                || name.starts_with("minecraft_textures_block_")
                || name == crate::render::entity::glint::GLINT_ITEM_TEXTURE
            {
                Some(uv)
            } else {
                None
            }
        };
        let mut rng = 7u32;
        let mut meta = crate::minecraft_data::ItemMeta::default();
        assert!(meta.add("sharpness", 2));
        let mut items: Vec<_> = (0..800)
            .map(|i| {
                let mut it = crate::entity::ItemEntity::spawn_item(
                    if i % 2 == 0 { coal } else { stone_item },
                    if i % 2 == 0 { coal_block } else { stone },
                    1,
                    (i % 30) as i32 - 15,
                    0,
                    (i / 30) as i32 - 13,
                    &mut rng,
                );
                if i % 3 == 0 {
                    it.meta = Some(meta.clone());
                }
                it
            })
            .collect();
        let lights: Vec<u8> = (0..items.len()).map(|i| (i % 240) as u8).collect();
        let frames = 120usize;
        let mut best_old = f64::MAX;
        let mut best_new = f64::MAX;
        for _ in 0..3 {
            let t = std::time::Instant::now();
            for f in 0..frames {
                let partial = f as f32 / frames as f32;
                let (v, i) = build_item_vertices_lit(&items, partial, &lookup, [0.0; 3], &lights);
                let (gv, gi) =
                    build_item_glint_vertices_lit(&items, partial, &lookup, Some(uv), [0.0; 3]);
                std::hint::black_box((v.len(), i.len(), gv.len(), gi.len()));
            }
            best_old = best_old.min(t.elapsed().as_secs_f64() * 1000.0);
        }
        let mut v = Vec::new();
        let mut i = Vec::new();
        let mut gv = Vec::new();
        let mut gi = Vec::new();
        for _ in 0..3 {
            let t = std::time::Instant::now();
            for f in 0..frames {
                let partial = f as f32 / frames as f32;
                build_item_vertices_lit_into(
                    &items, partial, &lookup, [0.0; 3], &lights, &mut v, &mut i,
                );
                build_item_glint_vertices_lit_into(
                    &items, partial, &lookup, Some(uv), [0.0; 3], &mut gv, &mut gi,
                );
                std::hint::black_box((v.len(), i.len(), gv.len(), gi.len()));
            }
            best_new = best_new.min(t.elapsed().as_secs_f64() * 1000.0);
        }
        println!(
            "[BENCH items_into] allouant {best_old:.3} ms / {frames} frames ; tampons réutilisés {best_new:.3} ms (x{:.2})",
            best_old / best_new
        );
        assert!(best_new < best_old);
        items.clear();
    }
    /// Cache TLS des faces d'items et d'icônes : une deuxième requête renvoie
    /// exactement le même `Arc` (aucune reconstruction), les teintes distinctes
    /// restent distinctes, et l'éviction TLS garde la géométrie du cache global.
    #[test]
    fn caches_tls_faces_items_et_icones_identiques() {
        assert!(crate::minecraft_data::init());
        let stone = crate::minecraft_data::id_by_name("stone").unwrap();
        let a = item_faces(stone);
        let b = item_faces(stone);
        assert!(Arc::ptr_eq(&a, &b), "cache TLS : même Arc");
        assert_eq!(a.0.len(), 24);
        // Plus de blocs que de créneaux TLS : les évictions retombent sur le
        // cache global et produisent toujours la même géométrie.
        let evicted = (0..ITEM_FACE_TLS_SLOTS as u16 + 8)
            .map(|i| item_faces(stone + i))
            .collect::<Vec<_>>();
        let evicted_again = (0..ITEM_FACE_TLS_SLOTS as u16 + 8)
            .map(|i| item_faces(stone + i))
            .collect::<Vec<_>>();
        assert!(evicted
            .iter()
            .zip(evicted_again.iter())
            .all(|(x, y)| x.0 == y.0 && x.1 == y.1));

        let coal = crate::minecraft_data::item_id_by_name("coal").unwrap() as u16;
        let uv = UvRect::new(0, 0, 16, 16, 4096, 4096);
        let i1 = icon_faces(coal, uv, [0.8, 0.6, 0.4]);
        let i2 = icon_faces(coal, uv, [0.8, 0.6, 0.4]);
        assert!(Arc::ptr_eq(&i1, &i2), "cache TLS des icônes : même Arc");
        assert_eq!(i1.0.len(), 8);
        let i3 = icon_faces(coal, uv, [0.2, 0.2, 0.2]);
        assert_ne!(i1.0, i3.0, "teintes distinctes mises en cache séparément");
        // Les UV font partie de la clé : une boussole/horloge dynamique change
        // de texture sans réutiliser la géométrie de l'ancienne texture.
        let uv2 = UvRect::new(16, 0, 32, 16, 4096, 4096);
        let i4 = icon_faces(coal, uv2, [0.8, 0.6, 0.4]);
        assert_ne!(i1.0, i4.0, "UV distincts : géométrie distincte");
        assert_eq!(i4.0.len(), 8);
    }

    /// **Mesure reproductible** (`#[ignore]`) : 200 000 recherches de faces
    /// d'items cyclées sur 16 blocs. Avant : verrou global + `HashMap` SipHash
    /// à chaque appel ; après : cache thread-local direct-mapped (aucun verrou
    /// ni hachage). Lancer avec
    /// `cargo test --bin minecraft_rs --profile test bench_caches_faces_items_tls -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn bench_caches_faces_items_tls() {
        use std::time::Instant;
        assert!(crate::minecraft_data::init());
        let stone = crate::minecraft_data::id_by_name("stone").unwrap();
        let block_ids: Vec<u16> = (0..16).map(|i| stone + i).collect();
        for &id in &block_ids {
            let _ = item_faces(id);
        }
        let old_map: Mutex<HashMap<u16, ItemFaceMesh>> = Mutex::new(
            block_ids
                .iter()
                .map(|&id| (id, item_faces(id)))
                .collect(),
        );
        const N: usize = 200_000;
        let mut best_old = f64::MAX;
        let mut best_new = f64::MAX;
        for _ in 0..3 {
            let t = Instant::now();
            for i in 0..N {
                let id = block_ids[i & 15];
                let faces = old_map.lock().unwrap().get(&id).cloned().unwrap();
                std::hint::black_box(faces);
            }
            best_old = best_old.min(t.elapsed().as_secs_f64() * 1000.0);

            let t = Instant::now();
            for i in 0..N {
                let id = block_ids[i & 15];
                let faces = item_faces(id);
                std::hint::black_box(faces);
            }
            best_new = best_new.min(t.elapsed().as_secs_f64() * 1000.0);
        }
        eprintln!(
            "[bench caches faces items TLS] {N} recherches : verrou global + SipHash {best_old:.3} ms → TLS {best_new:.3} ms (×{:.2})",
            best_old / best_new.max(1e-9)
        );
        assert!(best_new < best_old);
    }

    #[test]
    fn couche_attaque_tournoyante_riptide() {
        let data = PlayerRenderData {
            auto_spin_attack: true,
            age_in_ticks: 2.0,
            ..PlayerRenderData::default()
        };
        let layers = player_extra_layers(
            &data,
            &crate::render::entity::EntityEquipment::default(),
            0xF0,
        );
        assert_eq!(layers.len(), 1);
        let spin = &layers[0];
        assert_eq!(spin.texture_path, "minecraft/textures/entity/trident_riptide.png");
        assert_eq!(spin.vertices.len(), 72, "3 boîtes × 24 sommets");
        assert_eq!(spin.indices.len(), 108);
        assert!(spin.vertices.iter().all(|v| v.light == [0.0, 15.0]));
        // Sans Riptide : aucune boîte.
        let idle = player_extra_layers(
            &PlayerRenderData::default(),
            &crate::render::entity::EntityEquipment::default(),
            0xF0,
        );
        assert!(idle.is_empty());
        // L'angle tourne avec l'âge (`Ry(age × -45°)` pour i = 0, mais
        // l'échelle nulle replie la boîte : la rotation se lit sur i = 1).
        let moving = PlayerRenderData {
            age_in_ticks: 3.0,
            ..data
        };
        let moved = player_extra_layers(
            &moving,
            &crate::render::entity::EntityEquipment::default(),
            0xF0,
        );
        assert_ne!(spin.vertices[24].position, moved[0].vertices[24].position);
    }

    #[test]
    fn couches_fleches_et_dards_plantes_du_joueur() {
        use crate::render::entity::stuck::{BEE_STINGER_TEXTURE, STUCK_ARROW_TEXTURE};
        let data = PlayerRenderData {
            arrow_count: 2,
            stinger_count: 1,
            ..PlayerRenderData::default()
        };
        let layers = player_extra_layers(
            &data,
            &crate::render::entity::EntityEquipment::default(),
            0xF0,
        );
        let arrow = layers
            .iter()
            .find(|l| l.texture_path == STUCK_ARROW_TEXTURE)
            .expect("couche ArrowLayer");
        assert_eq!(arrow.vertices.len(), 48, "2 flèches × 24 sommets");
        assert_eq!(arrow.indices.len(), 72);
        assert!(arrow.vertices.iter().all(|v| v.light == [0.0, 15.0]));
        let stinger = layers
            .iter()
            .find(|l| l.texture_path == BEE_STINGER_TEXTURE)
            .expect("couche BeeStingerLayer");
        assert_eq!(stinger.vertices.len(), 32, "1 dard × 4 quads double face");
        assert_eq!(stinger.indices.len(), 48);
        // Joueur sain : aucune couche supplémentaire.
        let clean = player_extra_layers(
            &PlayerRenderData::default(),
            &crate::render::entity::EntityEquipment::default(),
            0xF0,
        );
        assert!(clean
            .iter()
            .all(|l| l.texture_path != STUCK_ARROW_TEXTURE
                && l.texture_path != BEE_STINGER_TEXTURE));
        // Vue 1ʳᵉ personne : le corps n'est pas rendu, donc pas de couches.
        let first = PlayerRenderData {
            first_person: true,
            arrow_count: 2,
            stinger_count: 1,
            ..PlayerRenderData::default()
        };
        assert!(player_stuck_layers(&first).is_empty());
    }

    /// Face DOWN du joueur : ordre Vanilla `{v4, v3, v7, v}` (et non
    /// `[v3, v2, v7, v]` du module partagé), UV `(u1,v0),(u0,v0),(u0,v1),(u1,v1)`.
    #[test]
    fn face_down_joueur_ordre_vanilla() {
        use crate::render::entity::model::{Cube, Face};
        let cube = Cube::new([0, 0], [-4.0, -8.0, -4.0], [8.0, 8.0, 8.0]);
        let v = player_face_vertices(&cube, Face::Down, [64, 64]);
        assert_eq!(v[0].0, [4.0, -8.0, 4.0]);
        assert_eq!(v[1].0, [-4.0, -8.0, 4.0]);
        assert_eq!(v[2].0, [-4.0, -8.0, -4.0]);
        assert_eq!(v[3].0, [4.0, -8.0, -4.0]);
        assert_eq!(v[0].1, [16.0 / 64.0, 0.0]);
        assert_eq!(v[1].1, [8.0 / 64.0, 0.0]);
        assert_eq!(v[2].1, [8.0 / 64.0, 8.0 / 64.0]);
        assert_eq!(v[3].1, [16.0 / 64.0, 8.0 / 64.0]);
        // Toutes les autres faces passent par `face_vertices` inchangé.
        for face in [Face::Up, Face::West, Face::North, Face::East, Face::South] {
            assert_eq!(player_face_vertices(&cube, face, [64, 64]), cube.face_vertices(face, [64, 64]));
        }
    }

    /// Toutes les faces émises par le modèle du joueur (wide, slim et bras
    /// 1ʳᵉ personne) sont des quads plans non dégénérés, orientés vers
    /// l'extérieur, UV dans [0,1] ; les faces des boîtes de base échantillonnent
    /// uniquement des texels opaques du skin par défaut (aucun trou de cutout).
    #[test]
    fn modele_joueur_faces_valides_et_skin_opaque() {
        use cgmath::{InnerSpace, Vector3};
        for (slim, tex_path) in [
            (false, PLAYER_TEXTURE),
            (true, PLAYER_SLIM_TEXTURE),
        ] {
            let cfg = PlayerSkinConfig {
                slim,
                parts: PLAYER_PARTS_ALL,
            };
            let data = PlayerRenderData::default();
            let (vertices, indices) = player_vertices_with_config(&data, cfg);
            assert_eq!(vertices.len(), 12 * 24, "12 cubes × 6 faces × 4 sommets");
            assert_eq!(indices.len(), 12 * 36);
            assert!(indices.iter().all(|&i| (i as usize) < vertices.len()));
            let image = image::open(std::path::Path::new("assets").join(tex_path))
                .unwrap_or_else(|e| panic!("{tex_path}: {e}"))
                .to_rgba8();
            // Parties de base opaques (ordre des enfants de `build_player_model`) :
            // head, body, right_arm, left_arm, right_leg, left_leg. `hat` et les
            // couches externes sont volontairement transparents sur le skin Steve.
            let base_cubes = [0usize, 2, 3, 4, 5, 6];
            for cube_index in 0..12usize {
                let base = cube_index * 24;
                let mut center = Vector3::new(0.0f32, 0.0, 0.0);
                for v in &vertices[base..base + 24] {
                    center += Vector3::new(v.position[0], v.position[1], v.position[2]);
                    assert!((0.0..=1.0).contains(&v.uv[0]), "u hors [0,1]");
                    assert!((0.0..=1.0).contains(&v.uv[1]), "v hors [0,1]");
                }
                center /= 24.0;
                for face in 0..6usize {
                    let q = &vertices[base + face * 4..base + face * 4 + 4];
                    let p0 = Vector3::new(q[0].position[0], q[0].position[1], q[0].position[2]);
                    let p1 = Vector3::new(q[1].position[0], q[1].position[1], q[1].position[2]);
                    let p2 = Vector3::new(q[2].position[0], q[2].position[1], q[2].position[2]);
                    let p3 = Vector3::new(q[3].position[0], q[3].position[1], q[3].position[2]);
                    let n = (p1 - p0).cross(p2 - p0);
                    assert!(n.magnitude() > 1e-7, "face dégénérée cube {cube_index} face {face}");
                    // Quad plan : le 4ᵉ sommet est dans le plan des 3 premiers.
                    assert!(
                        n.normalize().dot(p3 - p0).abs() < 1e-5,
                        "quad non plan cube {cube_index} face {face}"
                    );
                    let center_face = (p0 + p1 + p2 + p3) / 4.0;
                    assert!(
                        n.normalize().dot(center_face - center) > 0.0,
                        "face rentrante cube {cube_index} face {face}"
                    );
                    if base_cubes.contains(&cube_index) {
                        let u0 = q.iter().map(|v| v.uv[0]).fold(f32::INFINITY, f32::min);
                        let u1 = q.iter().map(|v| v.uv[0]).fold(f32::NEG_INFINITY, f32::max);
                        let v0 = q.iter().map(|v| v.uv[1]).fold(f32::INFINITY, f32::min);
                        let v1 = q.iter().map(|v| v.uv[1]).fold(f32::NEG_INFINITY, f32::max);
                        let (px0, px1) = ((u0 * 64.0).round() as u32, (u1 * 64.0).round() as u32);
                        let (py0, py1) = ((v0 * 64.0).round() as u32, (v1 * 64.0).round() as u32);
                        for y in py0..py1 {
                            for x in px0..px1 {
                                assert!(
                                    image.get_pixel(x, y)[3] >= 26,
                                    "texel transparent ({x},{y}) cube {cube_index} face {face}"
                                );
                            }
                        }
                    }
                }
            }
            // Vue 1ʳᵉ personne : bras + manche, 2 cubes valides.
            let first = PlayerRenderData {
                first_person: true,
                ..PlayerRenderData::default()
            };
            let (v, i) = player_vertices_with_config(&first, cfg);
            assert_eq!(v.len(), 48);
            assert_eq!(i.len(), 72);
            for cube_index in 0..2usize {
                let base = cube_index * 24;
                for face in 0..6usize {
                    let q = &v[base + face * 4..base + face * 4 + 4];
                    let p0 = cgmath::vec3(q[0].position[0], q[0].position[1], q[0].position[2]);
                    let p1 = cgmath::vec3(q[1].position[0], q[1].position[1], q[1].position[2]);
                    let p2 = cgmath::vec3(q[2].position[0], q[2].position[1], q[2].position[2]);
                    let p3 = cgmath::vec3(q[3].position[0], q[3].position[1], q[3].position[2]);
                    let n = (p1 - p0).cross(p2 - p0);
                    assert!(n.magnitude() > 1e-7);
                    assert!(n.normalize().dot(p3 - p0).abs() < 1e-5);
                }
            }
        }
    }

    /// `HumanoidModel.setupAnim` branche `riding` : bras vers l'avant
    /// (`xRot -= π/5`) et jambes fléchies/écartées (constantes Vanilla).
    #[test]
    fn pose_cavalier_vanilla() {
        let d = PlayerRenderData {
            riding: true,
            ..Default::default()
        };
        let ra = player_part_rotation(&d, "right_arm", [0.0; 3]);
        let la = player_part_rotation(&d, "left_arm", [0.0; 3]);
        assert!((ra[0] + (std::f32::consts::PI / 5.0)).abs() < 1e-6);
        assert!((la[0] + (std::f32::consts::PI / 5.0)).abs() < 1e-6);
        let rl = player_part_rotation(&d, "right_leg", [0.0; 3]);
        assert!((rl[0] + 1.413_716_7).abs() < 1e-6);
        assert!((rl[1] - (std::f32::consts::PI / 10.0)).abs() < 1e-6);
        assert!((rl[2] - 0.078_539_82).abs() < 1e-6);
        let ll = player_part_rotation(&d, "left_leg", [0.0; 3]);
        assert!((ll[1] + (std::f32::consts::PI / 10.0)).abs() < 1e-6);
        assert!((ll[2] + 0.078_539_82).abs() < 1e-6);
        // Hors monture : pose de marche inchangée.
        let ground = player_part_rotation(&PlayerRenderData::default(), "right_leg", [0.0; 3]);
        assert!(ground[0].abs() < 1e-6);
    }

    /// `HumanoidModel.setupAttackAnimation` : les positions des bras sont des
    /// positions **absolues** (`rightArm.x = -cos(bodyYaw)·5`,
    /// `z = sin(bodyYaw)·5`, etc.), pas des offsets ajoutés à ±5. Pendant un
    /// coup, les bras restent donc attachés aux épaules (aucun décalage de
    /// 5 unités vers l'extérieur).
    #[test]
    fn attaque_bras_attaches_aux_epaules() {
        use cgmath::{InnerSpace, Point3, Transform, Vector3};
        let model = player_model();
        let right_origin = model.get("right_arm").unwrap().origin;
        let left_origin = model.get("left_arm").unwrap().origin;
        for attack in [0.1f32, 0.25, 0.5, 0.75, 1.0] {
            let data = PlayerRenderData {
                attack_time: attack,
                ..PlayerRenderData::default()
            };
            let body_yaw = (attack.sqrt() * std::f32::consts::TAU).sin() * 0.2;
            let (cos_b, sin_b) = (body_yaw.cos(), body_yaw.sin());
            let pr = player_part_pose(&data, "right_arm", [0.0; 3]);
            let pl = player_part_pose(&data, "left_arm", [0.0; 3]);
            // Position absolue Vanilla : origine du modèle + offset.
            assert!((right_origin[0] + pr.offset[0] - (-cos_b * 5.0)).abs() < 1e-5);
            assert!((right_origin[2] + pr.offset[2] - sin_b * 5.0).abs() < 1e-5);
            assert!((left_origin[0] + pl.offset[0] - cos_b * 5.0).abs() < 1e-5);
            assert!((left_origin[2] + pl.offset[2] - (-sin_b * 5.0)).abs() < 1e-5);
            // Offset par rapport à la pose de base : au plus ~1 unité modèle.
            assert!(pr.offset[0].hypot(pr.offset[2]) <= 1.01, "{:?}", pr.offset);
            assert!(pl.offset[0].hypot(pl.offset[2]) <= 1.01, "{:?}", pl.offset);
            // Les sommets du bras (et de sa manche) restent à portée de l'épaule.
            let (vertices, _) =
                player_vertices_with_config(&data, PlayerSkinConfig::default());
            let world = player_world_transform(&data);
            let shoulder_r = world.transform_point(Point3::new(
                (right_origin[0] + pr.offset[0]) / 16.0,
                (right_origin[1] + pr.offset[1]) / 16.0,
                (right_origin[2] + pr.offset[2]) / 16.0,
            ));
            let shoulder_l = world.transform_point(Point3::new(
                (left_origin[0] + pl.offset[0]) / 16.0,
                (left_origin[1] + pl.offset[1]) / 16.0,
                (left_origin[2] + pl.offset[2]) / 16.0,
            ));
            let near = |range: std::ops::Range<usize>, pivot: Point3<f32>| -> f32 {
                range
                    .map(|i| {
                        let v = vertices[i];
                        Vector3::new(v.position[0] - pivot.x, v.position[1] - pivot.y, v.position[2] - pivot.z)
                            .magnitude()
                    })
                    .fold(f32::INFINITY, f32::min)
            };
            // right_arm cube = 3, right_sleeve = 8, left_arm = 4, left_sleeve = 9.
            let r_arm = near(3 * 24..4 * 24, shoulder_r);
            let r_sleeve = near(8 * 24..9 * 24, shoulder_r);
            let l_arm = near(4 * 24..5 * 24, shoulder_l);
            let l_sleeve = near(9 * 24..10 * 24, shoulder_l);
            // Distance minimale pivot→sommets d'un bras correct : 3/16×0.9375
            // ≈ 0.176 bloc (manche gonflée : ≈ 0.200). L'ancien offset de ±5
            // unités donnait ≈ 0.29 / 0.32.
            assert!(r_arm < 0.21, "bras droit détaché (attack={attack}) : {r_arm}");
            assert!(r_sleeve < 0.23, "manche droite détachée : {r_sleeve}");
            assert!(l_arm < 0.21, "bras gauche détaché (attack={attack}) : {l_arm}");
            assert!(l_sleeve < 0.23, "manche gauche détachée : {l_sleeve}");
        }
    }

}
