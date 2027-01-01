// render/entity/projectile.rs — Rendu des entités non-vivantes (projectiles,
// TNT amorcé, blocs qui tombent), Minecraft Java 1.20.1.
//
// Portage des renderers client (référence ABSOLUE
// `mcp_reborn/src/main/java/net/minecraft/client/renderer/entity/`) :
//   - `ArrowRenderer.java` / `SpectralArrowRenderer.java` :
//     `textures/entity/projectiles/arrow.png` (ou `spectral_arrow.png`),
//     hampe en **4 quads croisés** (rotations X de 90°, l. 48-58) et tête en
//     2 quads (l. 45-47). Orientation `yaw − 90°` autour de Y puis `pitch`
//     autour de Z, secousse `−sin(shake × 3) × shake` (l. 38-42), échelle
//     0.05625 et translation `(-4, 0, 0)` (l. 44-46) ;
//   - `ThrownItemRenderer.java` : œuf, boule de neige, perle de l'ender,
//     potion, fiole d'expérience, œil de l'ender — **quad billboard** à
//     l'icône d'item de l'atlas, orienté par la caméra (`cameraOrientation`),
//     échelle 1.0 et transformation `GROUND` (`item/generated` : translation
//     Y +2/16, échelle 0.5) ;
//   - `TntRenderer.java` : bloc TNT plein (1 × 1 × 1) centré à
//     `position + (0, 0.5, 0)`, pulsation `fuse + 1 < 10`
//     (`1 + f⁴ × 0.3`) et clignotement `fuse / 5 % 2 == 0` (l. 25-40) ;
//   - `FallingBlockRenderer.java` : le modèle du bloc tombant, translaté de
//     `(-0.5, 0, -0.5)` (l. 33), donc cube 1 × 1 × 1 centré à
//     `position + (0, 0.5, 0)` ;
//   - `CarriedBlockLayer.java` : bloc porté par l'Enderman (cube `[0,1]³`,
//     échelle 0,5, rotations `Ry90·S(−0,5,−0,5,0,5)·T(0,25,0,1875,0,25)·
//     Ry45·Rx20·T(0,0,6875,−0,75)` dans l'espace modèle de l'entité) ;
//   - `MushroomCowMushroomLayer.java` : trois blocs `red_mushroom`/
//     `brown_mushroom` (modèle croisé `cross`, deux plans diagonaux) sur le
//     dos et la tête des vaches champignon adultes, avec les trois chaînes de
//     transformation Vanilla (`Ry(-48°)`/`Ry(42°)→Ry(-48°)` sur le corps,
//     `head.translateAndRotate` puis `Ry(-78°)` sur la tête) ;
//   - `EvokerFangsRenderer.java` + `EvokerFangsModel.java` : base 10×12×10 et
//     deux mâchoires 4×14×8 (`illager/evoker_fangs.png` 64×32), animation
//     `zRot = π ∓ (1 − min(2f,1)³)·0,35π`, descente
//     `y = 24 − (f + sin(2,7f))·7,2`, transformation
//     `Ry(90−yaw)·S(−f1,−f1,f1)·T(0,−0,626,0)·S(0,5)` avec
//     `f1 = 2` (réduit à `2·(1−f)/0,1` pour `f > 0,9`) ; aucun rendu tant que
//     `getAnimationProgress` vaut 0 ;
//   - `ExperienceOrbRenderer.java` : billboard `cameraOrientation` + rotation Y
//     180°, `translate(0, 0.1, 0)`, `scale(0.3)`, quad
//     `(-0.5,-0.25)..(0.5,0.75)` (0.3 × 0.3, centre à `y + 0.175`), sprite
//     `experience_orb.png` choisi par `ExperienceOrb.getIcon()` (11 teintes,
//     planche 4 × 3 de 16 px) ; teinte animée
//     `(sin(f8)+1)/2, 1, (sin(f8+4.1887903)+1)×0.1` avec
//     `f8 = (tickCount + partial) / 2`, alpha Vanilla 128.
//
// Le renderer n'a **pas** de pipeline dédié : la géométrie est packée en
// `GreedyVertex` (UV d'atlas dynamique, lightmap, brouillard) et dessinée par
// le pass des items au sol (`render_pipeline`, couche cutout). Chaque quad
// porte donc une **vraie texture Vanilla** de l'atlas (`arrow`,
// `spectral_arrow`, icônes `textures/item/*.png`, faces du bloc TNT/sable,
// `textures/entity/experience_orb.png`).
//
// Écarts documentés (aucune invention) :
//   - la secousse d'impact et la pulsation TNT utilisent la fraction de tick
//     fournie par l'app (`partial`) ; les positions de projectile ne sont pas
//     interpolées (le registre ne conserve pas la position précédente) ;
//   - le clignotement TNT Vanilla est un **overlay blanc** (`OverlayTexture`
//     u=1, v=10, alpha 63/255) ; le shader des items n'a pas d'overlay : la
//     teinte du bloc est mélangée vers le blanc avec ce même alpha pendant les
//     ticks de flash ;
//   - l'alpha 128 de `ExperienceOrbRenderer` n'est pas représentable dans la
//     teinte 7 bits du vertex (le fragment shader garde l'alpha de la
//     texture) : l'orbe est dessinée opaque, aux teintes Vanilla près.

use crate::entity::falling_block::FallingBlock;
use crate::entity::mob::projectile::{ProjectileKind, ProjectileRenderData};
use crate::entity::xp_orb::XpOrb;
use crate::render::atlas_dynamic::UvRect;
use crate::world::block_entity::tnt::PrimedTnt;
use crate::world::mesher::greedy::GreedyVertex;

/// Texture Vanilla de la flèche (`ArrowRenderer` : `textures/entity/projectiles/arrow.png`).
pub const ARROW_TEXTURE: &str = "minecraft_textures_entity_projectiles_arrow";
/// Texture du trident (`ThrownTridentRenderer.TRIDENT_LOCATION` :
/// `textures/entity/trident.png`).
pub const TRIDENT_TEXTURE: &str = "minecraft_textures_entity_trident";
/// Texture Vanilla de la flèche spectrale (`SpectralArrowRenderer`).
pub const SPECTRAL_ARROW_TEXTURE: &str =
    "minecraft_textures_entity_projectiles_spectral_arrow";
/// Texture de la boule de feu du dragon (`DragonFireballRenderer`).
pub const DRAGON_FIREBALL_TEXTURE: &str =
    "minecraft_textures_entity_enderdragon_dragon_fireball";
/// Texture du projectile de shulker (`ShulkerBulletRenderer` : `shulker/spark.png`).
pub const SHULKER_BULLET_TEXTURE: &str = "minecraft_textures_entity_shulker_spark";
/// Texture du crâne du wither (`WitherSkullRenderer`).
pub const WITHER_SKULL_TEXTURE: &str = "minecraft_textures_entity_wither_wither";
/// Texture du crâne bleu (`WitherSkull.isDangerous()`).
pub const WITHER_SKULL_DANGEROUS_TEXTURE: &str =
    "minecraft_textures_entity_wither_wither_invulnerable";
/// Texture du crachat de lama (`LlamaSpitRenderer`).
pub const LLAMA_SPIT_TEXTURE: &str = "minecraft_textures_entity_llama_spit";
/// Texture des crocs d'évocateur (`EvokerFangsRenderer.TEXTURE_LOCATION` :
/// `textures/entity/illager/evoker_fangs.png`).
pub const EVOKER_FANGS_TEXTURE: &str = "minecraft_textures_entity_illager_evoker_fangs";
/// Texture du flotteur de pêche (`FishingHookRenderer`).
pub const FISHING_HOOK_TEXTURE: &str = "minecraft_textures_entity_fishing_hook";
/// Texture blanche 1×1 (fil de pêche teinté noir).
pub const WHITE_TEXTURE: &str = "minecraft_textures_misc_white";
/// Texture Vanilla des orbes d'expérience (`ExperienceOrbRenderer` :
/// `textures/entity/experience_orb.png`, planche 64×64 de 11 sprites 16×16).
pub const EXPERIENCE_ORB_TEXTURE: &str = "minecraft_textures_entity_experience_orb";
/// Texture du champignon rouge (`MushroomCow.MushroomType.RED`
/// `Blocks.RED_MUSHROOM`, modèle croisé `block/red_mushroom`).
pub const MOOSHROOM_RED_MUSHROOM_TEXTURE: &str = "minecraft_textures_block_red_mushroom";
/// Texture du champignon brun (`MushroomCow.MushroomType.BROWN`
/// `Blocks.BROWN_MUSHROOM`, modèle croisé `block/brown_mushroom`).
pub const MOOSHROOM_BROWN_MUSHROOM_TEXTURE: &str = "minecraft_textures_block_brown_mushroom";
/// Demi-largeur en blocs d'un plan du modèle `block/cross` : `from 0.8..15.2`
/// sur 16 px, avec `rescale` 45° → plan diagonal de `0.05` à `0.95`.
pub const CROSS_PLANE_INSET: f32 = 0.8 / 16.0;

/// Échelle du modèle de flèche (`ArrowRenderer.java:44`).
pub const ARROW_MODEL_SCALE: f32 = 0.05625;
/// Demi-taille du quad d'un item lancé (`ItemRenderer` + `GROUND` 0.5).
pub const THROWN_ITEM_HALF_SIZE: f32 = 0.25;
/// Décalage vertical de l'item lancé (`item/generated` ground : 2/16).
pub const THROWN_ITEM_Y_OFFSET: f32 = 0.125;
/// Taille d'un bloc rendu (TNT et bloc tombant).
pub const BLOCK_RENDER_SIZE: f32 = 1.0;
/// Échelle du quad d'orbe (`ExperienceOrbRenderer.render` : `scale(0.3)`).
pub const XP_ORB_RENDER_SCALE: f32 = 0.3;
/// Demi-taille du quad d'orbe : `0.5 × 0.3`.
pub const XP_ORB_HALF_SIZE: f32 = 0.15;
/// Décalage vertical du centre du quad : `translate(0, 0.1, 0)` puis
/// `(-0.25 + 0.75) / 2 × 0.3 = +0.075`.
pub const XP_ORB_Y_OFFSET: f32 = 0.175;
/// Alpha Vanilla du quad (`color(..., 128)`) — non représentable dans la
/// teinte 7 bits, conservé ici comme référence documentaire.
pub const XP_ORB_ALPHA: u8 = 128;

/// Base de la caméra pour les quads billboard (`cameraOrientation`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CameraBasis {
    pub forward: [f32; 3],
    pub right: [f32; 3],
    pub up: [f32; 3],
}

impl CameraBasis {
    /// Construit une base orthonormée à partir du vecteur de visée caméra.
    /// `right = forward × up_monde`, `up = right × forward` (repère main droite).
    pub fn from_forward(forward: [f32; 3]) -> Self {
        let f = normalize3(forward).unwrap_or([0.0, 0.0, -1.0]);
        let world_up = [0.0, 1.0, 0.0];
        let right = normalize3(cross3(f, world_up)).unwrap_or([1.0, 0.0, 0.0]);
        let up = cross3(right, f);
        Self {
            forward: f,
            right,
            up,
        }
    }

    /// Base par défaut (caméra regardant vers −Z, comme la vue de test).
    pub fn identity() -> Self {
        Self {
            forward: [0.0, 0.0, -1.0],
            right: [1.0, 0.0, 0.0],
            up: [0.0, 1.0, 0.0],
        }
    }
}

impl Default for CameraBasis {
    fn default() -> Self {
        Self::identity()
    }
}

/// Données du fil de pêche (`FishingHookRenderer`).
///
/// Les positions du joueur sont déjà interpolées (`partialTick`) par l'app ;
/// `body_yaw` suit la convention **Vanilla** (`yBodyRot`, 0 = +Z).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FishingRenderData {
    /// Position du flotteur (`FishingHook`).
    pub bobber: [f32; 3],
    /// Pieds du joueur interpolés (`Mth.lerp(partial, yo, y)`).
    pub player_feet: [f32; 3],
    /// Hauteur des yeux (`getEyeHeight`).
    pub eye_height: f32,
    /// `yBodyRot` interpolé (degrés, 0 = +Z).
    pub body_yaw: f32,
    /// `getAttackAnim(partial)` (0..1).
    pub attack: f32,
    /// `player.isCrouching()` (`f3 = −0.1875` en 3ᵉ personne).
    pub sneaking: bool,
    /// Caméra première personne (`Player == Minecraft.player`).
    pub first_person: bool,
    /// FOV courant en degrés (`options.fov()` / `getFov`).
    pub fov: f32,
    /// Rapport d'aspect de la fenêtre (`getNearPlane`).
    pub aspect: f32,
}

/// Bloc porté par un Enderman (`CarriedBlockLayer`, `EndermanRenderer.java`).
///
/// La transformation Vanilla complète est :
/// `T(pos) · Ry(180−yaw) · S(−s,−s,s) · T(0,−1,5,0) ·
///  T(0, 0,6875, −0,75) · Rx(20°) · Ry(45°) · T(0,25, 0,1875, 0,25) ·
///  S(−0,5, −0,5, 0,5) · Ry(90°)`
/// appliquée au cube de bloc `[0,1]³` (textures `top`/`bottom`/`side`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CarriedBlockRenderData {
    /// Pieds de l'Enderman (position interpolée).
    pub position: [f32; 3],
    /// Lacet du corps, convention `EntityRenderData` (Vanilla, 0 = +Z).
    pub yaw: f32,
    /// Échelle globale de l'entité (`scale × renderer_scale`).
    pub scale: f32,
    /// Id de bloc porté (`EnderMan.getCarriedBlock()`).
    pub block_id: u16,
    /// Lumière packée (`sky << 4 | blocklight`) à la position de l'entité.
    pub light: u8,
}

/// Couche des champignons d'une vache champignon adulte
/// (`MushroomCowMushroomLayer`, `MushroomCowRenderer.java`).
///
/// Trois blocs croisés : deux sur le corps (transformations `Ry(-48°)` et
/// `T(0.1,0,-0.6)·Ry(-48°)` après `Ry(42°)`) et un sur la tête
/// (`getHead().translateAndRotate` puis `T(0,-0,7,-0,2)·Ry(-78°)`). Le modèle
/// `block/cross` est émis en quads (deux plans diagonaux, faces avant et
/// arrière) texturés par `block/red_mushroom` ou `block/brown_mushroom`.
#[derive(Clone, Debug, PartialEq)]
pub struct MooshroomMushroomRenderData {
    /// Pieds de l'entité (position interpolée).
    pub position: [f32; 3],
    /// Lacet du corps en degrés (0 = +Z comme Vanilla).
    pub yaw: f32,
    /// Échelle d'âge (`0.5` bébé, `1.0` adulte ; la couche est vide si bébé).
    pub scale: f32,
    /// Échelle par axe du renderer (`[1.0; 3]` pour la vache champignon).
    pub renderer_scale: [f32; 3],
    /// Variante (`MushroomCow.MushroomType.BROWN`) : choisit la texture.
    pub brown: bool,
    /// Lacet de la tête en degrés (déjà écrêté comme `setupAnim`).
    pub head_yaw: f32,
    /// Tangage de la tête en degrés.
    pub head_pitch: f32,
    /// Lumière packée (`sky << 4 | blocklight`) à la position de l'entité.
    pub light: u8,
}

/// Données d'une frame de rendu des entités non-vivantes.
pub struct ProjectileFrame<'a> {
    pub projectiles: &'a [ProjectileRenderData],
    pub primed_tnt: &'a [PrimedTnt],
    pub falling_blocks: &'a [FallingBlock],
    /// Orbes d'expérience (`ExperienceOrbRenderer`).
    pub experience_orbs: &'a [XpOrb],
    /// Lumière packée (`sky << 4 | blocklight`) par projectile.
    pub projectile_lights: &'a [u8],
    /// Lumière packée par TNT amorcé.
    pub tnt_lights: &'a [u8],
    /// Lumière packée par bloc tombant.
    pub falling_lights: &'a [u8],
    /// Blocs portés par les Endermans (`CarriedBlockLayer`).
    pub carried_blocks: &'a [CarriedBlockRenderData],
    /// Champignons des vaches champignon adultes
    /// (`MushroomCowMushroomLayer`).
    pub mooshrooms: &'a [MooshroomMushroomRenderData],
    /// Lumière packée par orbe d'expérience.
    pub xp_orb_lights: &'a [u8],
    /// Bateaux (`BoatRenderer`) — état moteur `world::vehicle::Boat`.
    pub boats: &'a [crate::world::vehicle::Boat],
    /// Lumière packée par bateau.
    pub boat_lights: &'a [u8],
    /// Wagonnets (`MinecartRenderer`) — état moteur `world::vehicle::Minecart`.
    pub minecarts: &'a [crate::world::vehicle::Minecart],
    /// Lumière packée par wagonnet.
    pub minecart_lights: &'a [u8],
    /// Flotteur + fil de pêche, si une ligne est lancée.
    pub fishing: Option<FishingRenderData>,
    /// Cordes/nœuds de laisse (`MobRenderer.renderLeash`).
    pub leashes: &'a [crate::render::entity::leash::LeashRenderData],
    /// Faisceaux des gardiens (`GuardianRenderer.render` +
    /// `GuardianAttackGoal`) : état attaque actif → cible.
    pub guardian_beams: &'a [crate::render::entity::guardian_beam::GuardianBeamRenderData],
    pub partial: f32,
    pub camera: CameraBasis,
}

impl<'a> ProjectileFrame<'a> {
    /// Frame vide (menu, monde sans entité) — évite d'allouer des slices.
    pub fn empty() -> Self {
        Self {
            projectiles: &[],
            primed_tnt: &[],
            falling_blocks: &[],
            experience_orbs: &[],
            projectile_lights: &[],
            tnt_lights: &[],
            falling_lights: &[],
            carried_blocks: &[],
            mooshrooms: &[],
            xp_orb_lights: &[],
            boats: &[],
            boat_lights: &[],
            minecarts: &[],
            minecart_lights: &[],
            fishing: None,
            leashes: &[],
            guardian_beams: &[],
            partial: 0.0,
            camera: CameraBasis::identity(),
        }
    }
}

/// Fenêtre du packing `GreedyVertex` (x/z 9 bits à 1/16 = 32 blocs, y 15 bits
/// à 1/64 = 512 blocs) autour de l'origine de la frame. Une entité hors
/// fenêtre serait écrêtée et dessinée collée à la caméra : on la cule.
pub(crate) fn packed_in_range(position: [f32; 3], origin: [f32; 3]) -> bool {
    let x = position[0] - origin[0];
    let y = position[1] - origin[1];
    let z = position[2] - origin[2];
    (0.0..32.0).contains(&x)
        && (0.0..512.0).contains(&y)
        && (0.0..32.0).contains(&z)
}

/// Construit la géométrie monde de toutes les entités non-vivantes.
///
/// `lookup` résout une clé d'atlas (`minecraft_textures_...`) en UV ; l'app
/// passe l'atlas dynamique du renderer. Une texture absente est simplement
/// ignorée (aucune couleur inventée).
///
/// `origin` est l'origine de packing des sommets (position caméra, comme les
/// items au sol) : les positions stockées tiennent sur 32 blocs x/z.
pub fn build_projectile_geometry(
    frame: &ProjectileFrame<'_>,
    lookup: &dyn Fn(&str) -> Option<UvRect>,
    origin: [f32; 3],
) -> (Vec<GreedyVertex>, Vec<u32>) {
    let mut vertices = Vec::new();
    let mut indices = Vec::new();

    for (index, data) in frame.projectiles.iter().enumerate() {
        if data.kind == ProjectileKind::FireworkRocket && data.age < 0.0 {
            continue; // `shouldRender` faux (attachée à l'élytre)
        }
        if data.kind == ProjectileKind::EvokerFangs && !data.fang_started {
            continue; // `getAnimationProgress == 0` → aucun rendu ni texture
        }
        if !packed_in_range(data.position, origin) {
            continue; // hors fenêtre de packing (voir `packed_entity_origin`)
        }
        let light = frame
            .projectile_lights
            .get(index)
            .copied()
            .unwrap_or(crate::world::chunk::light::FULL_SKY);
        match data.kind {
            ProjectileKind::Arrow | ProjectileKind::SpectralArrow => {
                let key = if data.kind == ProjectileKind::SpectralArrow {
                    SPECTRAL_ARROW_TEXTURE
                } else {
                    ARROW_TEXTURE
                };
                if let Some(uv) = lookup(key) {
                    append_arrow(
                        &mut vertices,
                        &mut indices,
                        data,
                        uv,
                        frame.partial,
                        light,
                        origin,
                    );
                }
            }
            ProjectileKind::Trident => {
                if let Some(uv) = lookup(TRIDENT_TEXTURE) {
                    append_trident(
                        &mut vertices,
                        &mut indices,
                        data,
                        uv,
                        light,
                        origin,
                    );
                }
            }
            ProjectileKind::Fireball | ProjectileKind::SmallFireball => {
                // `EntityRenderers` : `ThrownItemRenderer(scale)` avec l'icône
                // `fire_charge` (plein bright), 3.0 pour la ghast, 0.75 pour le
                // blaze. La transformation `GROUND` subit l'échelle complète.
                let scale = if data.kind == ProjectileKind::Fireball {
                    3.0
                } else {
                    0.75
                };
                if let Some(key) = item_icon_key("fire_charge") {
                    if let Some(uv) = lookup(&key) {
                        append_billboard(
                            &mut vertices,
                            &mut indices,
                            [
                                data.position[0],
                                data.position[1] + THROWN_ITEM_Y_OFFSET * scale,
                                data.position[2],
                            ],
                            THROWN_ITEM_HALF_SIZE * scale,
                            uv,
                            fullbright(light),
                            frame.camera,
                            origin,
                        );
                    }
                }
            }
            ProjectileKind::DragonFireball => {
                if let Some(uv) = lookup(DRAGON_FIREBALL_TEXTURE) {
                    // `DragonFireballRenderer` : scale(2) puis quad
                    // (−0.5,−0.25)..(0.5,0.75), donc 2×2 centré à y+0.5.
                    append_billboard(
                        &mut vertices,
                        &mut indices,
                        [
                            data.position[0],
                            data.position[1] + 0.5,
                            data.position[2],
                        ],
                        1.0,
                        uv,
                        fullbright(light),
                        frame.camera,
                        origin,
                    );
                }
            }
            ProjectileKind::ShulkerBullet => {
                if let Some(uv) = lookup(SHULKER_BULLET_TEXTURE) {
                    append_shulker_bullet(
                        &mut vertices,
                        &mut indices,
                        data,
                        uv,
                        frame.partial,
                        fullbright(light),
                        origin,
                    );
                }
            }
            ProjectileKind::WitherSkull | ProjectileKind::WitherSkullDangerous => {
                let key = if data.kind == ProjectileKind::WitherSkullDangerous {
                    WITHER_SKULL_DANGEROUS_TEXTURE
                } else {
                    WITHER_SKULL_TEXTURE
                };
                if let Some(uv) = lookup(key) {
                    append_wither_skull(
                        &mut vertices,
                        &mut indices,
                        data,
                        uv,
                        fullbright(light),
                        origin,
                    );
                }
            }
            ProjectileKind::EvokerFangs => {
                if let Some(uv) = lookup(EVOKER_FANGS_TEXTURE) {
                    append_evoker_fangs(
                        &mut vertices,
                        &mut indices,
                        data,
                        uv,
                        frame.partial,
                        light,
                        origin,
                    );
                }
            }
            ProjectileKind::LlamaSpit => {
                if let Some(uv) = lookup(LLAMA_SPIT_TEXTURE) {
                    append_llama_spit(
                        &mut vertices,
                        &mut indices,
                        data,
                        uv,
                        light,
                        origin,
                    );
                }
            }
            kind => {
                if let Some(name) = thrown_item_name(kind) {
                    if let Some(key) = item_icon_key(name) {
                        if let Some(uv) = lookup(&key) {
                            append_billboard(
                                &mut vertices,
                                &mut indices,
                                [
                                    data.position[0],
                                    data.position[1] + THROWN_ITEM_Y_OFFSET,
                                    data.position[2],
                                ],
                                THROWN_ITEM_HALF_SIZE,
                                uv,
                                if kind == ProjectileKind::EyeOfEnder {
                                    fullbright(light)
                                } else {
                                    light
                                },
                                frame.camera,
                                origin,
                            );
                        }
                    }
                }
            }
        }
    }

    if let Some(fishing) = frame.fishing {
        append_fishing(
            &mut vertices,
            &mut indices,
            &fishing,
            frame.camera,
            lookup,
            origin,
        );
    }

    // Laisses (`MobRenderer.renderLeash` + `LeashKnotRenderer`).
    let (leash_vertices, leash_indices) =
        crate::render::entity::leash::build_leash_geometry(frame.leashes, lookup, origin);
    let base = vertices.len() as u32;
    vertices.extend_from_slice(&leash_vertices);
    indices.extend(leash_indices.into_iter().map(|i| i + base));

    // Bateaux et wagonnets (`BoatRenderer` / `MinecartRenderer`).
    let (vehicle_vertices, vehicle_indices) =
        crate::render::entity::vehicle::build_vehicle_geometry(
            frame.boats,
            frame.boat_lights,
            frame.minecarts,
            frame.minecart_lights,
            frame.partial,
            lookup,
            origin,
        );
    let base = vertices.len() as u32;
    vertices.extend(vehicle_vertices);
    indices.extend(vehicle_indices.into_iter().map(|index| index + base));

    for (index, tnt) in frame.primed_tnt.iter().enumerate() {
        if !packed_in_range([tnt.position.x, tnt.position.y, tnt.position.z], origin) {
            continue;
        }
        let light = frame
            .tnt_lights
            .get(index)
            .copied()
            .unwrap_or(crate::world::chunk::light::FULL_SKY);
        let block = crate::minecraft_data::id_by_name("tnt").unwrap_or(0);
        // `TntRenderer.java:26-34` : `fuse + 1 < 10` → `1 + f⁴ × 0.3`.
        let fuse = tnt.fuse as f32 + 1.0;
        let scale = if fuse < 10.0 {
            let f = (1.0 - fuse / 10.0).clamp(0.0, 1.0);
            1.0 + f * f * f * f * 0.3
        } else {
            1.0
        };
        // `TntMinecartRenderer.renderWhiteSolidBlock` : overlay blanc quand
        // `fuse / 5 % 2 == 0`. `OverlayTexture.pack(u(1), 10)` donne un texel
        // alpha 63/255 ; on reproduit ce mélange vers le blanc.
        let flash = if tnt.fuse / 5 % 2 == 0 {
            63.0 / 255.0
        } else {
            0.0
        };
        append_block_cube(
            &mut vertices,
            &mut indices,
            block,
            [
                tnt.position.x,
                tnt.position.y + 0.5,
                tnt.position.z,
            ],
            BLOCK_RENDER_SIZE * scale,
            flash,
            light,
            origin,
        );
    }

    for (index, falling) in frame.falling_blocks.iter().enumerate() {
        if !packed_in_range(
            [falling.position.x, falling.position.y, falling.position.z],
            origin,
        ) {
            continue;
        }
        let light = frame
            .falling_lights
            .get(index)
            .copied()
            .unwrap_or(crate::world::chunk::light::FULL_SKY);
        append_block_cube(
            &mut vertices,
            &mut indices,
            falling.block_id,
            [
                falling.position.x,
                falling.position.y + 0.5,
                falling.position.z,
            ],
            BLOCK_RENDER_SIZE,
            0.0,
            light,
            origin,
        );
    }

    // `CarriedBlockLayer` : bloc porté par un Enderman au-dessus de la tête.
    for carried in frame.carried_blocks {
        if !packed_in_range(carried.position, origin) {
            continue;
        }
        let data = *carried;
        let transform = move |p: [f32; 3]| carried_block_world_point(p, &data);
        append_block_cube_transformed(
            &mut vertices,
            &mut indices,
            carried.block_id,
            &transform,
            0.0,
            carried.light,
            origin,
        );
    }

    // `MushroomCowMushroomLayer` : trois blocs croisés sur les mooshrooms
    // adultes (le corps et la tête portent la texture rouge ou brune).
    for mushroom in frame.mooshrooms {
        if !packed_in_range(mushroom.position, origin) {
            continue;
        }
        let key = if mushroom.brown {
            MOOSHROOM_BROWN_MUSHROOM_TEXTURE
        } else {
            MOOSHROOM_RED_MUSHROOM_TEXTURE
        };
        if let Some(uv) = lookup(key) {
            append_mooshroom_mushrooms(
                &mut vertices,
                &mut indices,
                mushroom,
                uv,
                origin,
            );
        }
    }

    for (index, orb) in frame.experience_orbs.iter().enumerate() {
        if !packed_in_range([orb.position.x, orb.position.y, orb.position.z], origin) {
            continue;
        }
        let light = frame
            .xp_orb_lights
            .get(index)
            .copied()
            .unwrap_or(crate::world::chunk::light::FULL_SKY);
        if let Some(uv) = lookup(EXPERIENCE_ORB_TEXTURE) {
            append_experience_orb(
                &mut vertices,
                &mut indices,
                orb,
                uv,
                frame.partial,
                orb_light(light),
                frame.camera,
                origin,
            );
        }
    }

    (vertices, indices)
}

/// Variante de [`build_projectile_geometry`] qui ajoute les faisceaux de
/// gardiens (`GuardianRenderer.render` — `render/entity/guardian_beam.rs`).
///
/// Point de branchement du faisceau dans le rendu des entités non-vivantes :
/// `app/frame.rs` (hors périmètre de ce lot) appellera cette fonction avec
/// les `GuardianBeamRenderData` issus de l'état d'attaque des gardiens quand
/// `GuardianAttackGoal`/`clientSideAttackTime` existera côté serveur ;
/// [`build_projectile_geometry`] reste strictement inchangée (aucun faisceau).
pub fn build_projectile_geometry_with_beams(
    frame: &ProjectileFrame<'_>,
    guardian_beams: &[crate::render::entity::guardian_beam::GuardianBeamRenderData],
    lookup: &dyn Fn(&str) -> Option<UvRect>,
    origin: [f32; 3],
) -> (Vec<GreedyVertex>, Vec<u32>) {
    let (mut vertices, mut indices) = build_projectile_geometry(frame, lookup, origin);
    if !guardian_beams.is_empty() {
        let (beam_vertices, beam_indices) =
            crate::render::entity::guardian_beam::build_guardian_beam_geometry(
                guardian_beams,
                lookup,
                origin,
            );
        let base = vertices.len() as u32;
        vertices.extend(beam_vertices);
        indices.extend(beam_indices.into_iter().map(|index| index + base));
    }
    (vertices, indices)
}

/// Géométrie de reflet des items **lancés** (`ThrownItemRenderer` :
/// `ItemRenderer.getFoilBufferDirect` → `RenderType.glintDirect`, texture
/// `misc/enchanted_glint_item.png`, échelle 8.0).
///
/// Les projectiles ne portent pas d'`ItemStack` : seuls les items dont
/// `isFoil` ne dépend pas du NBT sont détectables (`experience_bottle`).
/// `layer` est la couche d'atlas de la texture de reflet.
pub fn build_projectile_glint_mesh(
    frame: &ProjectileFrame<'_>,
    layer: u32,
) -> crate::render::entity::glint::GlintMesh {
    use crate::render::entity::glint::{is_foil, GlintMesh, GLINT_SCALE_ITEM};
    let mut mesh = GlintMesh::default();
    for data in frame.projectiles {
        if data.kind == ProjectileKind::FireworkRocket && data.age < 0.0 {
            continue;
        }
        let Some(name) = thrown_item_name(data.kind) else {
            continue;
        };
        if !is_foil(Some(name), None) {
            continue;
        }
        // Même quad billboard que `append_billboard` (icône d'item lancé).
        let center = [
            data.position[0],
            data.position[1] + THROWN_ITEM_Y_OFFSET,
            data.position[2],
        ];
        let r = scale3(frame.camera.right, THROWN_ITEM_HALF_SIZE);
        let u = scale3(frame.camera.up, THROWN_ITEM_HALF_SIZE);
        let corners = [
            [center[0] - r[0] - u[0], center[1] - r[1] - u[1], center[2] - r[2] - u[2]],
            [center[0] + r[0] - u[0], center[1] + r[1] - u[1], center[2] + r[2] - u[2]],
            [center[0] + r[0] + u[0], center[1] + r[1] + u[1], center[2] + r[2] + u[2]],
            [center[0] - r[0] + u[0], center[1] - r[1] + u[1], center[2] - r[2] + u[2]],
        ];
        let uvs = [[0.0, 1.0], [1.0, 1.0], [1.0, 0.0], [0.0, 0.0]];
        mesh.push_quad(corners, uvs, layer, GLINT_SCALE_ITEM);
    }
    mesh
}

/// Nom d'item Vanilla (`ItemSupplier.getItem`) pour un projectile lancé.
pub fn thrown_item_name(kind: ProjectileKind) -> Option<&'static str> {
    match kind {
        ProjectileKind::Arrow | ProjectileKind::SpectralArrow => None,
        ProjectileKind::Snowball => Some("snowball"),
        ProjectileKind::Egg => Some("egg"),
        ProjectileKind::EnderPearl => Some("ender_pearl"),
        ProjectileKind::Potion => Some("splash_potion"),
        ProjectileKind::ExperienceBottle => Some("experience_bottle"),
        ProjectileKind::EyeOfEnder => Some("ender_eye"),
        ProjectileKind::Fireball | ProjectileKind::SmallFireball => Some("fire_charge"),
        ProjectileKind::FireworkRocket => Some("firework_rocket"),
        ProjectileKind::Trident
        | ProjectileKind::EvokerFangs
        | ProjectileKind::DragonFireball
        | ProjectileKind::ShulkerBullet
        | ProjectileKind::WitherSkull
        | ProjectileKind::WitherSkullDangerous
        | ProjectileKind::LlamaSpit => None,
    }
}

/// Clé d'atlas de l'icône d'un item, si les données Prismarine sont chargées.
fn item_icon_key(name: &str) -> Option<String> {
    let id = crate::minecraft_data::item_id_by_name(name)? as u16;
    Some(crate::minecraft_data::item_icon(id))
}

/// Ajoute les 6 quads d'une flèche (2 tête + 4 hampe) — `ArrowRenderer`.
fn append_arrow(
    vertices: &mut Vec<GreedyVertex>,
    indices: &mut Vec<u32>,
    data: &ProjectileRenderData,
    uv: UvRect,
    partial: f32,
    light: u8,
    origin: [f32; 3],
) {
    // `ArrowRenderer.java:38-42` : `f9 = shakeTime - partialTick`.
    let f9 = data.shake_time - partial;
    let shake = if f9 > 0.0 {
        -(f9 * 3.0).sin() * f9
    } else {
        0.0
    };
    let yaw = data.yaw - 90.0;
    let pitch = data.pitch;

    let point = |p: [f32; 3], extra_x: f32| -> [f32; 3] {
        let q = [p[0] - 4.0, p[1], p[2]];
        let q = [
            q[0] * ARROW_MODEL_SCALE,
            q[1] * ARROW_MODEL_SCALE,
            q[2] * ARROW_MODEL_SCALE,
        ];
        let q = rot_x(q, 45.0 + extra_x);
        let q = rot_z(q, shake);
        let q = rot_z(q, pitch);
        let q = rot_y(q, yaw);
        [
            q[0] + data.position[0],
            q[1] + data.position[1],
            q[2] + data.position[2],
        ]
    };

    // Tête (l. 45-52) : deux quads dos-à-dos, `u/v` Vanilla 0..0.15625.
    let head = [
        (
            [[-7.0, -2.0, -2.0], [-7.0, -2.0, 2.0], [-7.0, 2.0, 2.0], [-7.0, 2.0, -2.0]],
            [[0.0, 0.15625], [0.15625, 0.15625], [0.15625, 0.3125], [0.0, 0.3125]],
        ),
        (
            [[-7.0, 2.0, -2.0], [-7.0, 2.0, 2.0], [-7.0, -2.0, 2.0], [-7.0, -2.0, -2.0]],
            [[0.0, 0.15625], [0.15625, 0.15625], [0.15625, 0.3125], [0.0, 0.3125]],
        ),
    ];
    for (corners, uvs) in head {
        let base = vertices.len() as u32;
        for k in 0..4 {
            vertices.push(quad_vertex(
                origin,
                point(corners[k], 0.0),
                uvs[k],
                uv,
                1.0,
                light,
                5,
            ));
        }
        indices.extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
    }

    // Hampe (l. 54-61) : 4 quads à 90°, `u` 0..0.5, `v` 0..0.15625.
    let shaft = [
        [-8.0, -2.0, 0.0],
        [8.0, -2.0, 0.0],
        [8.0, 2.0, 0.0],
        [-8.0, 2.0, 0.0],
    ];
    let shaft_uv = [[0.0, 0.0], [0.5, 0.0], [0.5, 0.15625], [0.0, 0.15625]];
    for j in 0..4 {
        let extra_x = 90.0 * (j + 1) as f32;
        let base = vertices.len() as u32;
        for (k, corner) in shaft.iter().enumerate() {
            vertices.push(quad_vertex(
                origin,
                point(*corner, extra_x),
                shaft_uv[k],
                uv,
                1.0,
                light,
                5,
            ));
        }
        indices.extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
    }
}

/// Ajoute un quad billboard face caméra (icône d'item lancé).
fn append_billboard(
    vertices: &mut Vec<GreedyVertex>,
    indices: &mut Vec<u32>,
    center: [f32; 3],
    half: f32,
    uv: UvRect,
    light: u8,
    camera: CameraBasis,
    origin: [f32; 3],
) {
    append_billboard_tinted(
        vertices,
        indices,
        center,
        half,
        uv,
        1.0,
        light,
        camera,
        origin,
    );
}

/// Variante teintée de [`append_billboard`] (orbe d'expérience).
#[allow(clippy::too_many_arguments)]
fn append_billboard_tinted(
    vertices: &mut Vec<GreedyVertex>,
    indices: &mut Vec<u32>,
    center: [f32; 3],
    half: f32,
    uv: UvRect,
    tint: impl Into<Tint>,
    light: u8,
    camera: CameraBasis,
    origin: [f32; 3],
) {
    let r = scale3(camera.right, half);
    let u = scale3(camera.up, half);
    let corners = [
        [
            center[0] - r[0] - u[0],
            center[1] - r[1] - u[1],
            center[2] - r[2] - u[2],
        ],
        [
            center[0] + r[0] - u[0],
            center[1] + r[1] - u[1],
            center[2] + r[2] - u[2],
        ],
        [
            center[0] + r[0] + u[0],
            center[1] + r[1] + u[1],
            center[2] + r[2] + u[2],
        ],
        [
            center[0] - r[0] + u[0],
            center[1] - r[1] + u[1],
            center[2] - r[2] + u[2],
        ],
    ];
    let uvs = [[0.0, 1.0], [1.0, 1.0], [1.0, 0.0], [0.0, 0.0]];
    let tint = tint.into();
    let base = vertices.len() as u32;
    for k in 0..4 {
        vertices.push(quad_vertex(
            origin, corners[k], uvs[k], uv, tint, light, 5,
        ));
    }
    indices.extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
}

/// `ExperienceOrbRenderer.render` : billboard 0.3 × 0.3, sprite
/// `getIcon()` (planche 4 × 3 de 16 px) et teinte animée par `age + partial`.
#[allow(clippy::too_many_arguments)]
fn append_experience_orb(
    vertices: &mut Vec<GreedyVertex>,
    indices: &mut Vec<u32>,
    orb: &XpOrb,
    uv: UvRect,
    partial: f32,
    light: u8,
    camera: CameraBasis,
    origin: [f32; 3],
) {
    // `int i = getIcon()` : sélection du sprite 16×16 dans la planche 64×64.
    let icon = orb.icon();
    let sx = (icon % 4) as f32 * 0.25;
    let sy = (icon / 4) as f32 * 0.25;
    let sprite = UvRect {
        u_min: uv.u_min + (uv.u_max - uv.u_min) * sx,
        v_min: uv.v_min + (uv.v_max - uv.v_min) * sy,
        u_max: uv.u_min + (uv.u_max - uv.u_min) * (sx + 0.25),
        v_max: uv.v_min + (uv.v_max - uv.v_min) * (sy + 0.25),
    };
    // `f8 = (tickCount + partialTick) / 2` ; j = rouge, 255 vert, l = bleu.
    let f8 = (orb.age as f32 + partial) / 2.0;
    let r = (f8.sin() + 1.0) * 0.5;
    let b = (f8 + 4.1887903).sin().mul_add(0.1, 0.1);
    let center = [
        orb.position.x,
        orb.position.y + XP_ORB_Y_OFFSET,
        orb.position.z,
    ];
    append_billboard_tinted(
        vertices,
        indices,
        center,
        XP_ORB_HALF_SIZE,
        sprite,
        [r, 1.0, b],
        light,
        camera,
        origin,
    );
}

/// `ExperienceOrbRenderer.getBlockLightLevel` : blocklight + 7, borné à 15.
fn orb_light(light: u8) -> u8 {
    let sky = light & 0xF0;
    let block = (light & 0x0F).saturating_add(7).min(15);
    sky | block
}

/// Ajoute un cube de bloc plein (TNT, bloc tombant), 6 faces texturées par le
/// registre de rendu (`block_atlas_uv` : top/side/bottom).
fn append_block_cube(
    vertices: &mut Vec<GreedyVertex>,
    indices: &mut Vec<u32>,
    block_id: u16,
    center: [f32; 3],
    size: f32,
    white_mix: f32,
    light: u8,
    origin: [f32; 3],
) {
    let transform = move |p: [f32; 3]| {
        [
            center[0] + p[0] * size,
            center[1] + p[1] * size,
            center[2] + p[2] * size,
        ]
    };
    append_block_cube_transformed(
        vertices,
        indices,
        block_id,
        &transform,
        white_mix,
        light,
        origin,
    );
}

/// Cube de bloc `[-0,5, 0,5]³` transformé par `transform` (point local →
/// position monde), avec les faces/UV/teintes d'`ItemRenderer`
/// (`top`/`bottom`/`side`).
fn append_block_cube_transformed(
    vertices: &mut Vec<GreedyVertex>,
    indices: &mut Vec<u32>,
    block_id: u16,
    transform: &dyn Fn([f32; 3]) -> [f32; 3],
    white_mix: f32,
    light: u8,
    origin: [f32; 3],
) {
    use crate::world::chunk::Face;
    let white_mix = white_mix.clamp(0.0, 1.0);
    // (face, nom de texture, index de teinte) — ordre `ItemRenderer` :
    // dessus, dessous, puis les quatre côtés.
    let faces = [
        (Face::Up, "top", 0usize),
        (Face::Down, "bottom", 2),
        (Face::North, "side", 1),
        (Face::South, "side", 1),
        (Face::West, "side", 1),
        (Face::East, "side", 1),
    ];
    let quad_uvs = [[0.0f32, 1.0], [1.0, 1.0], [1.0, 0.0], [0.0, 0.0]];
    for (face, name, face_idx) in faces {
        let uv = crate::world::mesher::block_atlas_uv(block_id, name)
            .unwrap_or_else(|| UvRect::new(0, 0, 16, 16, 4096, 4096));
        let tint = crate::registry::tint(block_id, face_idx);
        let tint = [
            tint[0] * (1.0 - white_mix) + white_mix,
            tint[1] * (1.0 - white_mix) + white_mix,
            tint[2] * (1.0 - white_mix) + white_mix,
        ];
        let corners = crate::render::models::hand_face_corners(face);
        let base = vertices.len() as u32;
        for k in 0..4 {
            vertices.push(quad_vertex(
                origin,
                transform(corners[k]),
                quad_uvs[k],
                uv,
                tint,
                light,
                face as u8,
            ));
        }
        indices.extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
    }
}

/// Transformation `CarriedBlockLayer.render` d'un point du cube de bloc :
/// le cube modèle `[0,1]³` correspond à `corners + 0.5`.
fn carried_block_world_point(p: [f32; 3], data: &CarriedBlockRenderData) -> [f32; 3] {
    // Cube bloc `[0,1]³` dans l'espace du modèle Vanilla.
    let mut q = [p[0] + 0.5, p[1] + 0.5, p[2] + 0.5];
    // Couches de `CarriedBlockLayer.render` (de la dernière à la première) :
    // Ry(90°), S(−0,5), T(0,25, 0,1875, 0,25), Ry(45°), Rx(20°),
    // T(0, 0,6875, −0,75).
    q = rot_y(q, 90.0);
    q = [-0.5 * q[0], -0.5 * q[1], 0.5 * q[2]];
    q = [q[0] + 0.25, q[1] + 0.1875, q[2] + 0.25];
    q = rot_y(q, 45.0);
    q = rot_x(q, 20.0);
    q = [q[0], q[1] + 0.6875, q[2] - 0.75];
    // Base `LivingEntityRenderer.render` : T(pos) · Ry(180−yaw) ·
    // S(−s,−s,s) · T(0,−1,5,0).
    q = [q[0], q[1] - 1.5, q[2]];
    q = [-data.scale * q[0], -data.scale * q[1], data.scale * q[2]];
    q = rot_y(q, 180.0 - data.yaw);
    [
        q[0] + data.position[0],
        q[1] + data.position[1],
        q[2] + data.position[2],
    ]
}

/// Quads du modèle `block/cross` : deux plans diagonaux verticaux
/// (`(u, y, 1-u)` et `(u, y, u)` pour `u` de `CROSS_PLANE_INSET` à
/// `1 - CROSS_PLANE_INSET`), avec les coins bas-gauche/bas-droit/haut-droit/
/// haut-gauche et leurs UV `0..1` (texture pleine).
fn cross_plane_corners() -> [[[f32; 3]; 4]; 2] {
    let a = CROSS_PLANE_INSET;
    let b = 1.0 - CROSS_PLANE_INSET;
    [
        [
            [a, 0.0, 1.0 - a],
            [b, 0.0, 1.0 - b],
            [b, 1.0, 1.0 - b],
            [a, 1.0, 1.0 - a],
        ],
        [
            [a, 0.0, a],
            [b, 0.0, b],
            [b, 1.0, b],
            [a, 1.0, a],
        ],
    ]
}

/// Transformation locale d'un sommet `q ∈ [0,1]³` du modèle croisé pour la
/// couche `MushroomCowMushroomLayer` (`mushroom` = 0 corps, 1 corps décalé,
/// 2 tête), dans l'espace modèle de la vache (blocs, `y` vers le bas).
///
/// Reproduit les trois `PoseStack` Vanilla :
///   - 0 : `T(0,2,−0,35,0,5)·Ry(−48°)·S(−1,−1,1)·T(−0,5,−0,5,−0,5)` ;
///   - 1 : `T(0,2,−0,35,0,5)·Ry(42°)·T(0,1,0,−0,6)·Ry(−48°)·S·T(−0,5)` ;
///   - 2 : `T(0,4/16,−8/16)·Rz(0)·Ry(headYaw)·Rx(headPitch)·
///          T(0,−0,7,−0,2)·Ry(−78°)·S(−1,−1,1)·T(−0,5,−0,5,−0,5)`.
fn mooshroom_local_point(
    q: [f32; 3],
    mushroom: usize,
    head_yaw_deg: f32,
    head_pitch_deg: f32,
) -> [f32; 3] {
    // `translate(-0.5, -0.5, -0.5)` puis `scale(-1, -1, 1)`.
    let mut p = [-(q[0] - 0.5), -(q[1] - 0.5), q[2] - 0.5];
    match mushroom {
        0 => {
            p = rot_y(p, -48.0);
            [p[0] + 0.2, p[1] - 0.35, p[2] + 0.5]
        }
        1 => {
            p = rot_y(p, -48.0);
            p = [p[0] + 0.1, p[1], p[2] - 0.6];
            p = rot_y(p, 42.0);
            [p[0] + 0.2, p[1] - 0.35, p[2] + 0.5]
        }
        _ => {
            p = rot_y(p, -78.0);
            p = [p[0], p[1] - 0.7, p[2] - 0.2];
            // `ModelPart.translateAndRotate` : rotation ZYX (Z=0, Y=headYaw,
            // X=headPitch), puis translation du pivot de la tête.
            p = rot_x(p, head_pitch_deg);
            p = rot_y(p, head_yaw_deg);
            [p[0], p[1] + 4.0 / 16.0, p[2] - 8.0 / 16.0]
        }
    }
}

/// Transforme un point de l'espace modèle de la vache en position monde :
/// `T(pos)·Ry(180−yaw)·S(−s·rx,−s·ry,s·rz)·T(0,−1,5,0)` (même convention que
/// `render::entity::model::world_transform`).
fn mooshroom_world_point(p: [f32; 3], data: &MooshroomMushroomRenderData) -> [f32; 3] {
    let s = data.scale;
    let [rx, ry, rz] = data.renderer_scale;
    let mut q = [p[0], p[1] - 1.5, p[2]];
    q = [-s * rx * q[0], -s * ry * q[1], s * rz * q[2]];
    q = rot_y(q, 180.0 - data.yaw);
    [
        q[0] + data.position[0],
        q[1] + data.position[1],
        q[2] + data.position[2],
    ]
}

/// Émet les trois blocs croisés d'une vache champignon (chaque plan est émis
/// dans les deux sens, le modèle `cross` étant sans culling).
fn append_mooshroom_mushrooms(
    vertices: &mut Vec<GreedyVertex>,
    indices: &mut Vec<u32>,
    data: &MooshroomMushroomRenderData,
    uv: UvRect,
    origin: [f32; 3],
) {
    const QUAD_UVS: [[f32; 2]; 4] = [[0.0, 1.0], [1.0, 1.0], [1.0, 0.0], [0.0, 0.0]];
    let planes = cross_plane_corners();
    for mushroom in 0..3 {
        for plane in &planes {
            let base = vertices.len() as u32;
            for (corner, tex) in plane.iter().zip(QUAD_UVS.iter()) {
                let local = mooshroom_local_point(
                    *corner,
                    mushroom,
                    data.head_yaw,
                    data.head_pitch,
                );
                vertices.push(quad_vertex(
                    origin,
                    mooshroom_world_point(local, data),
                    *tex,
                    uv,
                    1.0,
                    data.light,
                    5,
                ));
            }
            indices.extend_from_slice(&[
                base,
                base + 1,
                base + 2,
                base,
                base + 2,
                base + 3,
            ]);
            indices.extend_from_slice(&[
                base,
                base + 2,
                base + 1,
                base,
                base + 3,
                base + 2,
            ]);
        }
    }
}

/// Plein bright des projectiles lumineux (`getBlockLightLevel` = 15).
fn fullbright(light: u8) -> u8 {
    (light & 0xF0) | 0x0F
}

/// `ShulkerBulletRenderer` : modèle `ShulkerBulletModel` (trois boîtes
/// croisées, texture `shulker/spark.png` 64×32), rotations de flottement et
/// échelle `(-0.5, -0.5, 0.5)`.
fn append_shulker_bullet(
    vertices: &mut Vec<GreedyVertex>,
    indices: &mut Vec<u32>,
    data: &ProjectileRenderData,
    uv: UvRect,
    partial: f32,
    light: u8,
    origin: [f32; 3],
) {
    let t = data.age + partial;
    let spin_y = (t * 0.1).sin() * 180.0;
    let spin_x = (t * 0.1).cos() * 180.0;
    let spin_z = (t * 0.15).sin() * 360.0;
    let yaw = data.yaw;
    let pitch = data.pitch;
    let transform = |p: [f32; 3]| -> [f32; 3] {
        let mut q = [p[0] / 16.0, p[1] / 16.0, p[2] / 16.0];
        q = rot_x(q, pitch);
        q = rot_y(q, yaw);
        q = [-q[0] * 0.5, -q[1] * 0.5, q[2] * 0.5];
        q = rot_z(q, spin_z);
        q = rot_x(q, spin_x);
        q = rot_y(q, spin_y);
        [q[0] + data.position[0], q[1] + 0.15 + data.position[1], q[2] + data.position[2]]
    };
    // `ShulkerBulletModel.createBodyLayer` (texOffs, addBox).
    let boxes = [
        ((0, 0), [-4.0, -4.0, -1.0], [8.0, 8.0, 2.0]),
        ((0, 10), [-1.0, -4.0, -4.0], [2.0, 8.0, 8.0]),
        ((20, 0), [-4.0, -1.0, -4.0], [8.0, 2.0, 8.0]),
    ];
    for ((u, v), min, dims) in boxes {
        append_model_box(
            vertices, indices, uv, 64, 32, u, v, min, dims, &transform, light, origin,
        );
    }
}

/// `WitherSkullRenderer` : crâne 8×8×8 (`texOffs(0, 35)`, texture 64×64),
/// pose `scale(-1, -1, 1)` et rotations `yRot`/`xRot` du crâne.
fn append_wither_skull(
    vertices: &mut Vec<GreedyVertex>,
    indices: &mut Vec<u32>,
    data: &ProjectileRenderData,
    uv: UvRect,
    light: u8,
    origin: [f32; 3],
) {
    let yaw = data.yaw;
    let pitch = data.pitch;
    let transform = |p: [f32; 3]| -> [f32; 3] {
        let mut q = [p[0] / 16.0, p[1] / 16.0, p[2] / 16.0];
        q = rot_x(q, pitch);
        q = rot_y(q, yaw);
        q = [-q[0], -q[1], q[2]];
        [q[0] + data.position[0], q[1] + data.position[1], q[2] + data.position[2]]
    };
    append_model_box(
        vertices,
        indices,
        uv,
        64,
        64,
        0,
        35,
        [-4.0, -8.0, -4.0],
        [8.0, 8.0, 8.0],
        &transform,
        light,
        origin,
    );
}

/// `ThrownTridentRenderer` : `TridentModel` (pôle + base + 3 pointes, texture
/// 32×32), `yaw − 90°` puis `pitch + 90°` (`Axis.YP` puis `Axis.ZP`, donc Z
/// appliqué en premier au vecteur), positions en pixels du modèle (÷16).
fn append_trident(
    vertices: &mut Vec<GreedyVertex>,
    indices: &mut Vec<u32>,
    data: &ProjectileRenderData,
    uv: UvRect,
    light: u8,
    origin: [f32; 3],
) {
    let transform = |p: [f32; 3]| -> [f32; 3] {
        let mut q = [p[0] / 16.0, p[1] / 16.0, p[2] / 16.0];
        q = rot_z(q, data.pitch + 90.0);
        q = rot_y(q, data.yaw - 90.0);
        [
            q[0] + data.position[0],
            q[1] + data.position[1],
            q[2] + data.position[2],
        ]
    };
    // `TridentModel.createLayer` : (min, dimensions, texOffs).
    let parts: [([f32; 3], [f32; 3], u32, u32); 5] = [
        ([-0.5, 2.0, -0.5], [1.0, 25.0, 1.0], 0, 6),
        ([-1.5, 0.0, -0.5], [3.0, 2.0, 1.0], 4, 0),
        ([-2.5, -3.0, -0.5], [1.0, 4.0, 1.0], 4, 3),
        ([-0.5, -4.0, -0.5], [1.0, 4.0, 1.0], 0, 0),
        ([1.5, -3.0, -0.5], [1.0, 4.0, 1.0], 4, 3),
    ];
    for (min, dims, tex_u, tex_v) in parts {
        append_model_box(
            vertices, indices, uv, 32, 32, tex_u, tex_v, min, dims, &transform, light, origin,
        );
    }
}

/// `EvokerFangsRenderer` + `EvokerFangsModel` (texture `illager/evoker_fangs.png`
/// 64×32) : base 10×12×10 (`texOffs(0,0)`, pivot `(-5,24,-5)`), mâchoires
/// 4×14×8 (`texOffs(40,0)`), supérieure pivot `(1.5,24,-4)` et inférieure
/// pivot `(-1.5,24,4)` avec `yRot = π` initial. `setupAnim` fait battre les
/// mâchoires (`zRot = π ∓ f×0.35π`, `f = 1 - min(2×limb, 1)³`) et descend
/// l'ensemble (`y = 24 - (limb + sin(limb×2.7))×0.6×12`). Le renderer applique
/// `rotY(90 - yaw) · scale(-f1,-f1,f1) · translate(0,-0.626,0) · scale(0.5)`
/// avec `f1 = 2` (réduit à `2 × (1-f)/0.1` pour `f > 0.9`).
fn evoker_fangs_pose(progress: f32) -> (f32, f32, f32, f32) {
    // `EvokerFangsRenderer.render` : `f1 = 2.0`, réduit à `2 × (1-f)/0.1`
    // au-delà de 0.9.
    let mut f1 = 2.0f32;
    if progress > 0.9 {
        f1 *= (1.0 - progress) / 0.1;
    }
    // `EvokerFangsModel.setupAnim` (args : limbSwing = f, ageInTicks = 0).
    let limb2 = (progress * 2.0).min(1.0);
    let jaw = 1.0 - limb2 * limb2 * limb2;
    let z_upper = std::f32::consts::PI - jaw * 0.35 * std::f32::consts::PI;
    let z_lower = std::f32::consts::PI + jaw * 0.35 * std::f32::consts::PI;
    let y_pivot = 24.0 - (progress + (progress * 2.7).sin()) * 0.6 * 12.0;
    (z_upper, z_lower, y_pivot, f1)
}

fn append_evoker_fangs(
    vertices: &mut Vec<GreedyVertex>,
    indices: &mut Vec<u32>,
    data: &ProjectileRenderData,
    uv: UvRect,
    partial: f32,
    light: u8,
    origin: [f32; 3],
) {
    // `EvokerFangs.getAnimationProgress(partialTick)` : 0 tant que l'attaque
    // n'a pas commencé (`clientSideAttackStarted`), puis courbe sur 20 ticks.
    let progress = if !data.fang_started {
        0.0
    } else {
        let i = data.fang_life - 2;
        if i <= 0 {
            1.0
        } else {
            1.0 - (i as f32 - partial) / 20.0
        }
    };
    if progress == 0.0 {
        return;
    }
    let (z_upper, z_lower, y_pivot, f1) = evoker_fangs_pose(progress);

    // Transformation renderer : vertex modèle (pixels) → monde.
    let renderer_xform = |q: [f32; 3]| -> [f32; 3] {
        let mut p = [q[0] / 16.0, q[1] / 16.0, q[2] / 16.0];
        p = [p[0] * 0.5, p[1] * 0.5, p[2] * 0.5];
        p[1] -= 0.626;
        p = [-p[0] * f1, -p[1] * f1, p[2] * f1];
        p = rot_y(p, 90.0 - data.yaw);
        [
            p[0] + data.position[0],
            p[1] + data.position[1],
            p[2] + data.position[2],
        ]
    };
    let rot_rad = |p: [f32; 3], rot: [f32; 3]| -> [f32; 3] {
        // `PartPose` : `rotationZYX(z, y, x)` appliqué aux coordonnées pixels.
        let (sx, cx) = rot[0].sin_cos();
        let (sy, cy) = rot[1].sin_cos();
        let (sz, cz) = rot[2].sin_cos();
        let after_x = [p[0], p[1] * cx - p[2] * sx, p[1] * sx + p[2] * cx];
        let after_y = [
            after_x[0] * cy + after_x[2] * sy,
            after_x[1],
            -after_x[0] * sy + after_x[2] * cy,
        ];
        [
            after_y[0] * cz - after_y[1] * sz,
            after_y[0] * sz + after_y[1] * cz,
            after_y[2],
        ]
    };
    let parts: [([f32; 3], [f32; 3], [f32; 3], u32, u32); 3] = [
        // (pivot, rotation, dims, tex_u, tex_v)
        ([-5.0, y_pivot, -5.0], [0.0, 0.0, 0.0], [10.0, 12.0, 10.0], 0, 0),
        ([1.5, y_pivot, -4.0], [0.0, 0.0, z_upper], [4.0, 14.0, 8.0], 40, 0),
        (
            [-1.5, y_pivot, 4.0],
            [0.0, std::f32::consts::PI, z_lower],
            [4.0, 14.0, 8.0],
            40,
            0,
        ),
    ];
    for (pivot, rot, dims, tex_u, tex_v) in parts {
        let transform = |local: [f32; 3]| -> [f32; 3] {
            let r = rot_rad(local, rot);
            renderer_xform([pivot[0] + r[0], pivot[1] + r[1], pivot[2] + r[2]])
        };
        append_model_box(
            vertices,
            indices,
            uv,
            64,
            32,
            tex_u,
            tex_v,
            [0.0, 0.0, 0.0],
            dims,
            &transform,
            light,
            origin,
        );
    }
}

/// `LlamaSpitRenderer` : `LlamaSpitModel` (sept cubes 2×2×2, texture 64×32),
/// translate `(0, 0.15, 0)`, `yaw − 90°`, `pitch`.
fn append_llama_spit(
    vertices: &mut Vec<GreedyVertex>,
    indices: &mut Vec<u32>,
    data: &ProjectileRenderData,
    uv: UvRect,
    light: u8,
    origin: [f32; 3],
) {
    let yaw = data.yaw - 90.0;
    let pitch = data.pitch;
    let transform = |p: [f32; 3]| -> [f32; 3] {
        let mut q = [p[0] / 16.0, p[1] / 16.0, p[2] / 16.0];
        q = rot_z(q, pitch);
        q = rot_y(q, yaw);
        [
            q[0] + data.position[0],
            q[1] + 0.15 + data.position[1],
            q[2] + data.position[2],
        ]
    };
    let boxes = [
        [-4.0, 0.0, 0.0],
        [0.0, -4.0, 0.0],
        [0.0, 0.0, -4.0],
        [0.0, 0.0, 0.0],
        [2.0, 0.0, 0.0],
        [0.0, 2.0, 0.0],
        [0.0, 0.0, 2.0],
    ];
    for min in boxes {
        append_model_box(
            vertices,
            indices,
            uv,
            64,
            32,
            0,
            0,
            min,
            [2.0, 2.0, 2.0],
            &transform,
            light,
            origin,
        );
    }
}

/// Boîte `ModelPart.Cube` : UV par face identiques à `ModelPart.Polygon`
/// (`texOffs` + dimensions), positions en pixels du modèle (÷16).
#[allow(clippy::too_many_arguments)]
fn append_model_box(
    vertices: &mut Vec<GreedyVertex>,
    indices: &mut Vec<u32>,
    uv: UvRect,
    tex_w: u32,
    tex_h: u32,
    tex_u: u32,
    tex_v: u32,
    min: [f32; 3],
    dims: [f32; 3],
    transform: &dyn Fn([f32; 3]) -> [f32; 3],
    light: u8,
    origin: [f32; 3],
) {
    let [x0, y0, z0] = min;
    let [w, h, d] = dims;
    let x1 = x0 + w;
    let y1 = y0 + h;
    let z1 = z0 + d;
    // Sommets `ModelPart.Cube` (z min puis z max).
    let v7 = [x0, y0, z0];
    let v = [x1, y0, z0];
    let v1 = [x1, y1, z0];
    let v2 = [x0, y1, z0];
    let v3 = [x0, y0, z1];
    let v4 = [x1, y0, z1];
    let v5 = [x1, y1, z1];
    let v6 = [x0, y1, z1];

    let u = tex_u as f32;
    let vv = tex_v as f32;
    let f4 = u;
    let f5 = u + d;
    let f6 = u + d + w;
    let f7 = u + d + w + w;
    let f8 = u + d + w + d;
    let f9 = u + d + w + d + w;
    let f10 = vv;
    let f11 = vv + d;
    let f12 = vv + d + h;

    // (coins, u0, v0, u1, v1, face_id) — ordre et UV de `ModelPart.Cube`.
    let faces: [([ [f32; 3]; 4], f32, f32, f32, f32, u8); 6] = [
        ([v4, v3, v7, v], f5, f10, f6, f11, 4), // DOWN
        ([v1, v2, v6, v5], f6, f11, f7, f10, 5), // UP
        ([v7, v3, v6, v2], f4, f11, f5, f12, 2), // WEST
        ([v, v7, v2, v1], f5, f11, f6, f12, 0),  // NORTH
        ([v4, v, v1, v5], f6, f11, f8, f12, 3),  // EAST
        ([v3, v4, v5, v6], f8, f11, f9, f12, 1), // SOUTH
    ];
    let tw = tex_w as f32;
    let th = tex_h as f32;
    for (corners, u0, v0, u1, v1, face_id) in faces {
        let tex_coords = [
            [u1 / tw, v0 / th],
            [u0 / tw, v0 / th],
            [u0 / tw, v1 / th],
            [u1 / tw, v1 / th],
        ];
        let base = vertices.len() as u32;
        for k in 0..4 {
            vertices.push(quad_vertex(
                origin,
                transform(corners[k]),
                tex_coords[k],
                uv,
                1.0,
                light,
                face_id,
            ));
        }
        indices.extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
    }
}

/// `FishingHookRenderer` : flotteur billboard 0.5 + fil de pêche noir.
///
/// Le fil suit `stringVertex` : 17 points (x·t, y·(t²+t)/2 + 0.25, z·t)
/// ajoutés à la position du flotteur. Vanilla dessine une `lineStrip` de 1 px
/// d'écran ; le pass items étant un `TriangleList`, on approxime par un ruban
/// de largeur fixe face caméra, teinté noir (`RenderType.lineStrip`).
fn append_fishing(
    vertices: &mut Vec<GreedyVertex>,
    indices: &mut Vec<u32>,
    fishing: &FishingRenderData,
    camera: CameraBasis,
    lookup: &dyn Fn(&str) -> Option<UvRect>,
    origin: [f32; 3],
) {
    let bobber = fishing.bobber;
    if let Some(uv) = lookup(FISHING_HOOK_TEXTURE) {
        // Quad `(−0.5,−0.5)..(0.5,0.5)` avec `scale(0.5)`.
        append_billboard(
            vertices,
            indices,
            bobber,
            0.25,
            uv,
            crate::world::chunk::light::FULL_SKY,
            camera,
            origin,
        );
    }

    let Some(line_uv) = lookup(WHITE_TEXTURE) else {
        return;
    };
    let f = fishing.attack;
    let f1 = (f.sqrt() * std::f32::consts::PI).sin();
    let body = fishing.body_yaw.to_radians();
    let d0 = body.sin();
    let d1 = body.cos();
    // `HumanoidArm.RIGHT` et canne en main principale : i = 1 (le gaucher
    // n'est pas modélisé par le moteur).
    let i = 1.0f32;
    let d2 = i * 0.35;
    let d3 = 0.8;
    let feet = fishing.player_feet;
    let (d4, d5, d6, f3) = if fishing.first_person {
        let fov = fishing.fov.max(1.0);
        let d1n = (fov.to_radians() / 2.0).tan() * 0.05;
        let d2n = d1n * fishing.aspect;
        let forward = scale3(camera.forward, 0.05);
        // `left` de la caméra Vanilla = −right ; `up` mis à l'échelle d1n.
        let left = scale3(camera.right, -d2n);
        let up = scale3(camera.up, d1n);
        let point = [
            forward[0] + up[0] * -0.1 - left[0] * (i * 0.525),
            forward[1] + up[1] * -0.1 - left[1] * (i * 0.525),
            forward[2] + up[2] * -0.1 - left[2] * (i * 0.525),
        ];
        let d7 = 960.0 / fov;
        let mut vec = scale3(point, d7);
        vec = rot_y(vec, f1 * 0.5);
        vec = rot_x(vec, -f1 * 0.7);
        (
            feet[0] + vec[0],
            feet[1] + vec[1],
            feet[2] + vec[2],
            fishing.eye_height,
        )
    } else {
        (
            feet[0] - d1 * d2 - d0 * d3,
            feet[1] + fishing.eye_height - 0.45,
            feet[2] - d0 * d2 + d1 * d3,
            if fishing.sneaking { -0.1875 } else { 0.0 },
        )
    };
    let f4 = d4 - bobber[0];
    let f5 = d5 - (bobber[1] + 0.25) + f3;
    let f6 = d6 - bobber[2];

    let mut points = Vec::with_capacity(17);
    for k in 0..=16 {
        let t = k as f32 / 16.0;
        points.push([
            bobber[0] + f4 * t,
            bobber[1] + f5 * (t * t + t) * 0.5 + 0.25,
            bobber[2] + f6 * t,
        ]);
    }
    // Ruban de 2 cm face caméra, teinte noire (`lineStrip` noir Vanilla).
    let half = 0.01;
    let r = scale3(camera.right, half);
    for pair in points.windows(2) {
        let base = vertices.len() as u32;
        let quad = [
            [pair[0][0] - r[0], pair[0][1] - r[1], pair[0][2] - r[2]],
            [pair[0][0] + r[0], pair[0][1] + r[1], pair[0][2] + r[2]],
            [pair[1][0] + r[0], pair[1][1] + r[1], pair[1][2] + r[2]],
            [pair[1][0] - r[0], pair[1][1] - r[1], pair[1][2] - r[2]],
        ];
        for corner in quad {
            vertices.push(quad_vertex(
                origin,
                corner,
                [0.5, 0.5],
                line_uv,
                [0.0, 0.0, 0.0],
                crate::world::chunk::light::FULL_SKY,
                5,
            ));
        }
        indices.extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn quad_vertex(
    origin: [f32; 3],
    position: [f32; 3],
    tex_coords: [f32; 2],
    uv: UvRect,
    tint: impl Into<Tint>,
    light: u8,
    face_id: u8,
) -> GreedyVertex {
    let tint = tint.into();
    GreedyVertex::new_packed_light_at(
        origin,
        position,
        tex_coords,
        [uv.u_min, uv.v_min],
        [uv.u_max, uv.v_max],
        [tint.r, tint.g, tint.b],
        1.0,
        light,
        0,
        face_id,
        [1, 1],
    )
}

/// Petite conversion `f32`/`[f32; 3]` vers une teinte uniforme.
#[derive(Clone, Copy)]
pub struct Tint {
    pub r: f32,
    pub g: f32,
    pub b: f32,
}

impl From<f32> for Tint {
    fn from(v: f32) -> Self {
        Self { r: v, g: v, b: v }
    }
}

impl From<[f32; 3]> for Tint {
    fn from(v: [f32; 3]) -> Self {
        Self {
            r: v[0],
            g: v[1],
            b: v[2],
        }
    }
}

fn rot_x(p: [f32; 3], deg: f32) -> [f32; 3] {
    let (s, c) = deg.to_radians().sin_cos();
    [p[0], p[1] * c - p[2] * s, p[1] * s + p[2] * c]
}

fn rot_y(p: [f32; 3], deg: f32) -> [f32; 3] {
    let (s, c) = deg.to_radians().sin_cos();
    [p[0] * c + p[2] * s, p[1], -p[0] * s + p[2] * c]
}

fn rot_z(p: [f32; 3], deg: f32) -> [f32; 3] {
    let (s, c) = deg.to_radians().sin_cos();
    [p[0] * c - p[1] * s, p[0] * s + p[1] * c, p[2]]
}

fn cross3(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn scale3(v: [f32; 3], s: f32) -> [f32; 3] {
    [v[0] * s, v[1] * s, v[2] * s]
}

fn normalize3(v: [f32; 3]) -> Option<[f32; 3]> {
    let len = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    if len < 1.0e-6 {
        return None;
    }
    Some([v[0] / len, v[1] / len, v[2] / len])
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Origine de packing sous la géométrie : les positions locales restent
    /// positives (comme l'origine caméra au runtime).
    const O: [f32; 3] = [-16.0, -16.0, -16.0];

    fn uv() -> UvRect {
        UvRect::new(0, 0, 16, 16, 4096, 4096)
    }

    fn arrow(kind: ProjectileKind, yaw: f32, pitch: f32) -> ProjectileRenderData {
        ProjectileRenderData {
            kind,
            position: [0.0, 0.0, 0.0],
            yaw,
            pitch,
            shake_time: 0.0,
            crit: false,
            fang_started: false,
            fang_life: 0,
            age: 0.0,
        }
    }

    fn bounds(verts: &[GreedyVertex], origin: [f32; 3]) -> ([f32; 3], [f32; 3]) {
        let mut min = [f32::INFINITY; 3];
        let mut max = [f32::NEG_INFINITY; 3];
        for v in verts {
            let p = v.world_position(origin);
            for k in 0..3 {
                min[k] = min[k].min(p[k]);
                max[k] = max[k].max(p[k]);
            }
        }
        (min, max)
    }

    /// `ArrowRenderer` : 2 quads de tête + 4 de hampe = 24 sommets, 36 indices,
    /// longueur ≈ 16 × 0.05625 = 0.9 bloc le long de l'axe de visée.
    #[test]
    fn arrow_has_six_quads_and_vanilla_length() {
        let frame = ProjectileFrame {
            projectiles: &[arrow(ProjectileKind::Arrow, 0.0, 0.0)],
            ..ProjectileFrame::empty()
        };
        let lookup = |name: &str| (name == ARROW_TEXTURE).then(uv);
        let (v, i) = build_projectile_geometry(&frame, &lookup, O);
        assert_eq!(v.len(), 24);
        assert_eq!(i.len(), 36);
        let (min, max) = bounds(&v, O);
        // yaw 0 = +Z : la hampe locale +X devient +Z. Longueur Vanilla 0.9,
        // quantifiée à 1/16 de bloc par le vertex (tolérance 0.07).
        assert!((max[2] - min[2] - 0.9).abs() < 0.07, "longueur Z {:?}", (min, max));
        // Section de la hampe (4 quads croisés) et tête 4×4 : la projection
        // diagonale fait ~4√2 × 0.05625 ≈ 0.318 bloc.
        let width = max[0] - min[0];
        assert!((0.25..0.4).contains(&width), "largeur X {width}");
    }

    /// `ThrownTridentRenderer` : `TridentModel` = 5 cubes (`pôle`, base et 3
    /// pointes) → 30 quads, texture `trident.png`, longueur 31 px = 1.9375.
    #[test]
    fn trident_has_five_cubes_and_vanilla_texture() {
        let data = ProjectileRenderData {
            kind: ProjectileKind::Trident,
            position: [0.0, 0.0, 0.0],
            yaw: 0.0,
            pitch: 0.0,
            shake_time: 0.0,
            crit: false,
            fang_started: false,
            fang_life: 0,
            age: 0.0,
        };
        let frame = ProjectileFrame {
            projectiles: &[data],
            ..ProjectileFrame::empty()
        };
        let asked = std::cell::RefCell::new(Vec::new());
        let lookup = |name: &str| {
            asked.borrow_mut().push(name.to_string());
            Some(uv())
        };
        let (v, i) = build_projectile_geometry(&frame, &lookup, O);
        assert_eq!(v.len(), 5 * 24);
        assert_eq!(i.len(), 5 * 36);
        assert_eq!(asked.into_inner(), vec![TRIDENT_TEXTURE.to_string()]);
        let (min, max) = bounds(&v, O);
        assert!(
            (max[2] - min[2] - 31.0 / 16.0).abs() < 0.05,
            "longueur {:?}",
            (min, max)
        );
    }

    /// Yaw 90° fait pivoter la flèche sur l'axe X ; pitch 45° incline la
    /// longueur en Y (rotation Z de `ArrowRenderer.java:27`).
    #[test]
    fn arrow_yaw_and_pitch_orient_quads() {
        let frame = ProjectileFrame {
            projectiles: &[arrow(ProjectileKind::Arrow, 90.0, 0.0)],
            ..ProjectileFrame::empty()
        };
        let lookup = |_: &str| Some(uv());
        let (v, _) = build_projectile_geometry(&frame, &lookup, O);
        let (min, max) = bounds(&v, O);
        assert!((max[0] - min[0] - 0.9).abs() < 0.07, "yaw 90 → longueur X");
        let width = max[2] - min[2];
        assert!((0.25..0.4).contains(&width), "largeur Z {width}");

        let frame = ProjectileFrame {
            projectiles: &[arrow(ProjectileKind::Arrow, 0.0, 45.0)],
            ..ProjectileFrame::empty()
        };
        let (v, _) = build_projectile_geometry(&frame, &lookup, O);
        let (min, max) = bounds(&v, O);
        assert!(max[1] > 0.2 && min[1] < -0.2, "pitch incline en Y");
        assert!((max[2] - min[2]) < 0.85, "projection Z réduite");
    }

    /// La secousse d'impact tourne la flèche autour de Z (signe Vanilla) et
    /// disparaît quand `shakeTime <= partial`.
    #[test]
    fn arrow_shake_rotates_then_stops() {
        let mut data = arrow(ProjectileKind::Arrow, 0.0, 0.0);
        data.shake_time = 7.0;
        let frame = ProjectileFrame {
            projectiles: &[data],
            partial: 0.0,
            ..ProjectileFrame::empty()
        };
        let lookup = |_: &str| Some(uv());
        let (shaken, _) = build_projectile_geometry(&frame, &lookup, O);

        let frame = ProjectileFrame {
            projectiles: &[data],
            partial: 8.0,
            ..ProjectileFrame::empty()
        };
        let (still, _) = build_projectile_geometry(&frame, &lookup, O);
        // `f9 = shakeTime - partial` : à 7 s la rotation de secousse est
        // appliquée (`−sin(21) × 7` degrés), à 8 (f9 < 0) elle disparaît.
        assert_ne!(shaken, still, "la secousse doit modifier les sommets");
        let (min_s, max_s) = bounds(&shaken, O);
        let (min_c, max_c) = bounds(&still, O);
        assert!(
            (max_s[1] - min_s[1]) > (max_c[1] - min_c[1]),
            "la secousse inclina la flèche en Y"
        );
    }

    /// Les flèches spectrales utilisent `spectral_arrow.png`.
    #[test]
    fn spectral_arrow_uses_its_own_texture() {
        let frame = ProjectileFrame {
            projectiles: &[arrow(ProjectileKind::SpectralArrow, 0.0, 0.0)],
            ..ProjectileFrame::empty()
        };
        let asked = std::cell::RefCell::new(Vec::new());
        let lookup = |name: &str| {
            asked.borrow_mut().push(name.to_string());
            Some(uv())
        };
        let (v, _) = build_projectile_geometry(&frame, &lookup, O);
        assert_eq!(v.len(), 24);
        assert_eq!(asked.into_inner(), vec![SPECTRAL_ARROW_TEXTURE.to_string()]);

        // Sans la texture, aucun quad (pas de couleur inventée).
        let none = |_: &str| None;
        let (v, i) = build_projectile_geometry(&frame, &none, O);
        assert!(v.is_empty() && i.is_empty());
    }

    /// Œuf, boule de neige, perle, potion, fiole d'expérience et œil de
    /// l'ender : un quad billboard de 0.5, centré à `position + 0.125 Y`,
    /// avec l'icône d'item Vanilla.
    #[test]
    fn thrown_items_use_vanilla_item_icons() {
        assert!(crate::minecraft_data::init());
        let kinds = [
            (ProjectileKind::Snowball, "snowball"),
            (ProjectileKind::Egg, "egg"),
            (ProjectileKind::EnderPearl, "ender_pearl"),
            (ProjectileKind::Potion, "splash_potion"),
            (ProjectileKind::ExperienceBottle, "experience_bottle"),
            (ProjectileKind::EyeOfEnder, "ender_eye"),
        ];
        for (kind, name) in kinds {
            let data = ProjectileRenderData {
                kind,
                position: [0.0, 0.0, 0.0],
                yaw: 0.0,
                pitch: 0.0,
                shake_time: 0.0,
                crit: false,
                fang_started: false,
                fang_life: 0,
                age: 0.0,
            };
            let frame = ProjectileFrame {
                projectiles: &[data],
                ..ProjectileFrame::empty()
            };
            let expected = crate::minecraft_data::item_icon(
                crate::minecraft_data::item_id_by_name(name).unwrap() as u16,
            );
            let asked = std::cell::RefCell::new(Vec::new());
            let lookup = |key: &str| {
                asked.borrow_mut().push(key.to_string());
                Some(uv())
            };
            let (v, i) = build_projectile_geometry(&frame, &lookup, O);
            assert_eq!(v.len(), 4, "{name}");
            assert_eq!(i.len(), 6, "{name}");
            assert_eq!(asked.into_inner(), vec![expected], "{name} : icône Vanilla");
            let (min, max) = bounds(&v, O);
            assert!((max[0] - min[0] - 0.5).abs() < 1e-4);
            assert!((max[1] - min[1] - 0.5).abs() < 1e-4);
            assert!((min[1] - 0.125 + 0.25).abs() < 1e-4, "centre Y +0.125");
        }
    }

    /// Le quad billboard suit la base caméra (X/Y écran) : avec une caméra
    /// tournée de 90°, le plan du quad change.
    #[test]
    fn billboard_faces_camera() {
        assert!(crate::minecraft_data::init());
        let data = ProjectileRenderData {
            kind: ProjectileKind::Snowball,
            position: [0.0, 0.0, 0.0],
            yaw: 0.0,
            pitch: 0.0,
            shake_time: 0.0,
            crit: false,
            fang_started: false,
            fang_life: 0,
            age: 0.0,
        };
        let camera = CameraBasis::from_forward([-1.0, 0.0, 0.0]);
        let frame = ProjectileFrame {
            projectiles: &[data],
            camera,
            ..ProjectileFrame::empty()
        };
        let lookup = |_: &str| Some(uv());
        let (v, _) = build_projectile_geometry(&frame, &lookup, O);
        let (min, max) = bounds(&v, O);
        // Caméra vers −X : le quad est dans le plan YZ.
        assert!((max[0] - min[0]) < 1e-4);
        assert!((max[1] - min[1] - 0.5).abs() < 1e-4);
        assert!((max[2] - min[2] - 0.5).abs() < 1e-4);
    }

    /// TNT : cube plein 1 × 1 × 1 centré à `position + (0, 0.5, 0)`,
    /// 24 sommets / 36 indices, pulsation d'échelle et clignotement.
    #[test]
    fn primed_tnt_is_a_full_block_with_pulse_and_flash() {
        assert!(crate::minecraft_data::init());
        let tnt = PrimedTnt {
            position: cgmath::Vector3::new(2.0, 64.0, 3.0),
            prev_position: cgmath::Vector3::new(2.0, 64.0, 3.0),
            velocity: cgmath::Vector3::new(0.0, 0.0, 0.0),
            fuse: 80,
            on_ground: true,
            owner: None,
        };
        let frame = ProjectileFrame {
            primed_tnt: &[tnt],
            ..ProjectileFrame::empty()
        };
        let (v, i) = build_projectile_geometry(&frame, &|_: &str| Some(uv()), O);
        assert_eq!(v.len(), 24);
        assert_eq!(i.len(), 36);
        let (min, max) = bounds(&v, O);
        assert!((min[0] - 1.5).abs() < 1e-4 && (max[0] - 2.5).abs() < 1e-4);
        assert!((min[1] - 64.0).abs() < 1e-4 && (max[1] - 65.0).abs() < 1e-4);
        assert!((min[2] - 2.5).abs() < 1e-4 && (max[2] - 3.5).abs() < 1e-4);

        // Fuse 80 → `80 / 5 % 2 == 0` : flash ; fuse 79 → pas de flash.
        assert!(tnt.flash());
        let mut off = tnt;
        off.fuse = 79;
        assert!(!off.flash());
    }

    /// `MushroomCowMushroomLayer` : trois blocs croisés (2 plans × 2 sens =
    /// 12 faces = 24 sommets, 72 indices), texture rouge ou brune selon la
    /// variante, absents pour un bébé ou hors de la fenêtre de packing.
    #[test]
    fn couche_champignons_vache_champignon() {
        let mut red = MooshroomMushroomRenderData {
            position: [0.0, 64.0, 0.0],
            yaw: 0.0,
            scale: 1.0,
            renderer_scale: [1.0; 3],
            brown: false,
            head_yaw: 0.0,
            head_pitch: 0.0,
            light: crate::world::chunk::light::FULL_SKY,
        };
        let frame = ProjectileFrame {
            mooshrooms: std::slice::from_ref(&red),
            ..ProjectileFrame::empty()
        };
        let asked = std::cell::RefCell::new(Vec::new());
        let lookup = |name: &str| {
            asked.borrow_mut().push(name.to_string());
            (name == MOOSHROOM_RED_MUSHROOM_TEXTURE).then(uv)
        };
        let (v, i) = build_projectile_geometry(&frame, &lookup, O);
        assert_eq!(*asked.borrow(), vec![MOOSHROOM_RED_MUSHROOM_TEXTURE.to_string()]);
        assert_eq!(v.len(), 24);
        assert_eq!(i.len(), 72);
        let (min, max) = bounds(&v, O);
        // Les champignons du corps sont au-dessus (~1,8–2,2) et en arrière
        // (z positif) de la vache ; la tête (z négatif) porte le troisième.
        assert!(min[1] > 65.0 && max[1] < 66.6, "y {:?}", (min[1], max[1]));
        assert!(min[2] < -0.5 && max[2] > 0.5, "z {:?}", (min[2], max[2]));
        assert!(min[0] < 0.0 && max[0] > 0.0, "x {:?}", (min[0], max[0]));

        // Variante brune : texture `brown_mushroom`.
        red.brown = true;
        let frame = ProjectileFrame {
            mooshrooms: std::slice::from_ref(&red),
            ..ProjectileFrame::empty()
        };
        let asked = std::cell::RefCell::new(Vec::new());
        let lookup_brown = |name: &str| {
            asked.borrow_mut().push(name.to_string());
            (name == MOOSHROOM_BROWN_MUSHROOM_TEXTURE).then(uv)
        };
        let (v, _) = build_projectile_geometry(&frame, &lookup_brown, O);
        assert_eq!(*asked.borrow(), vec![MOOSHROOM_BROWN_MUSHROOM_TEXTURE.to_string()]);
        assert_eq!(v.len(), 24);

        // Rotation de la tête : le champignon de tête se déplace (angle
        // Vanilla `head.translateAndRotate`).
        let turn = MooshroomMushroomRenderData {
            head_yaw: 60.0,
            head_pitch: -20.0,
            ..red
        };
        let q = [0.5, 0.9, 0.5];
        let a = mooshroom_world_point(mooshroom_local_point(q, 2, 0.0, 0.0), &red);
        let b = mooshroom_world_point(mooshroom_local_point(q, 2, 60.0, -20.0), &turn);
        assert!((a[0] - b[0]).abs() + (a[2] - b[2]).abs() > 0.05);

        // Hors fenêtre de packing : rien n'est émis.
        let far = MooshroomMushroomRenderData {
            position: [100.0, 64.0, 100.0],
            ..red
        };
        let frame = ProjectileFrame {
            mooshrooms: &[far],
            ..ProjectileFrame::empty()
        };
        let (v, i) = build_projectile_geometry(&frame, &lookup_brown, O);
        assert!(v.is_empty() && i.is_empty());
    }

    /// `CarriedBlockLayer` : bloc 0,5 porté par l'Enderman, transformé par
    /// `T(pos)·Ry(180−yaw)·S(−1,−1,1)·T(0,−1,5,0)·T(0,0,6875,−0,75)·Rx20·
    ///  Ry45·T(0,25,0,1875,0,25)·S(−0,5,−0,5,0,5)·Ry90` (cube `[0,1]³`).
    #[test]
    fn enderman_carried_block_layer() {
        assert!(crate::minecraft_data::init());
        let stone = crate::minecraft_data::id_by_name("stone").unwrap();
        let carried = CarriedBlockRenderData {
            position: [0.0, 64.0, 0.0],
            yaw: 0.0,
            scale: 1.0,
            block_id: stone,
            light: crate::world::chunk::light::FULL_SKY,
        };
        let frame = ProjectileFrame {
            carried_blocks: &[carried],
            ..ProjectileFrame::empty()
        };
        let lookup = |_: &str| Some(uv());
        let (v, i) = build_projectile_geometry(&frame, &lookup, O);
        assert_eq!(v.len(), 24);
        assert_eq!(i.len(), 36);
        let (min, max) = bounds(&v, O);
        // Enveloppe du cube 0,5 tourné (centre à y = 64 + 0,8712,
        // z = 0,7714 ; devant +Z à yaw 0).
        // Les sommets `GreedyVertex` sont quantifiés (x/z 1/16, y 1/64) :
        // tolérance de quantification sur les bornes.
        let near = |a: f32, b: f32| (a - b).abs() < 0.02;
        assert!(near((min[0] + max[0]) * 0.5, 0.0), "centre x {:?}", min);
        assert!(near((min[1] + max[1]) * 0.5, 64.0 + 0.8712), "centre y {:?}", min);
        assert!(near((min[2] + max[2]) * 0.5, 0.7714), "centre z {:?}", min);
        assert!(
            ((max[0] - min[0]) - 0.7071).abs() < 0.08,
            "largeur {:?}",
            max[0] - min[0]
        );
        assert!(
            ((max[1] - min[1]) - 0.7117).abs() < 0.08,
            "hauteur {:?}",
            max[1] - min[1]
        );

        // Lacet 90° : le bloc passe devant −X (même convention Vanilla).
        let turned = CarriedBlockRenderData { yaw: 90.0, ..carried };
        let frame = ProjectileFrame {
            carried_blocks: &[turned],
            ..ProjectileFrame::empty()
        };
        let (v, _) = build_projectile_geometry(&frame, &lookup, O);
        let (min, max) = bounds(&v, O);
        assert!(near((min[0] + max[0]) * 0.5, -0.7714), "centre x {:?}", min);
        assert!(near((min[2] + max[2]) * 0.5, 0.0), "centre z {:?}", min);

        // Échelle de l'entité (bébé/espèce) appliquée autour des pieds.
        let half = CarriedBlockRenderData { scale: 0.5, ..carried };
        let frame = ProjectileFrame {
            carried_blocks: &[half],
            ..ProjectileFrame::empty()
        };
        let (v, _) = build_projectile_geometry(&frame, &lookup, O);
        let (min, max) = bounds(&v, O);
        let dy = (min[1] + max[1]) * 0.5 - 64.0;
        assert!((dy - 0.8712 * 0.5).abs() < 0.02, "demi-échelle y = {dy}");
    }

    /// Bloc qui tombe : cube 1 × 1 × 1 centré à `position + (0, 0.5, 0)`,
    /// avec les faces du bloc (`FallingBlockRenderer`).
    #[test]
    fn falling_block_renders_its_block_cube() {
        assert!(crate::minecraft_data::init());
        let sand = crate::minecraft_data::id_by_name("sand").unwrap();
        let falling = FallingBlock::from_block(sand, 4, 300, 6);
        let frame = ProjectileFrame {
            falling_blocks: &[falling],
            ..ProjectileFrame::empty()
        };
        let (v, i) = build_projectile_geometry(&frame, &|_: &str| Some(uv()), O);
        assert_eq!(v.len(), 24);
        assert_eq!(i.len(), 36);
        let (min, max) = bounds(&v, O);
        assert!((min[0] - 4.0).abs() < 1e-4 && (max[0] - 5.0).abs() < 1e-4);
        assert!((min[1] - 300.0).abs() < 1e-4 && (max[1] - 301.0).abs() < 1e-4);
        assert!((min[2] - 6.0).abs() < 1e-4 && (max[2] - 7.0).abs() < 1e-4);
    }

    /// Déterminisme : deux constructions identiques produisent exactement les
    /// mêmes sommets/indices, quel que soit l'ordre d'ajout des entités.
    #[test]
    fn geometry_is_deterministic() {
        assert!(crate::minecraft_data::init());
        let a = arrow(ProjectileKind::Arrow, 33.0, 12.0);
        let b = arrow(ProjectileKind::SpectralArrow, -70.0, -5.0);
        let frame = ProjectileFrame {
            projectiles: &[a, b],
            ..ProjectileFrame::empty()
        };
        let lookup = |_: &str| Some(uv());
        let first = build_projectile_geometry(&frame, &lookup, O);
        let second = build_projectile_geometry(&frame, &lookup, O);
        assert_eq!(first.0, second.0);
        assert_eq!(first.1, second.1);
        assert_eq!(first.0.len(), 48);
    }

    /// Positions au-delà de la fenêtre de packing (32 blocs x/z) : l'entité est
    /// culée, jamais écrêtée puis collée à la caméra.
    #[test]
    fn geometry_culls_far_from_origin() {
        assert!(crate::minecraft_data::init());
        let data = ProjectileRenderData {
            kind: ProjectileKind::Egg,
            position: [200.0, 100.0, -200.0],
            yaw: 0.0,
            pitch: 0.0,
            shake_time: 0.0,
            crit: false,
            fang_started: false,
            fang_life: 0,
            age: 0.0,
        };
        let frame = ProjectileFrame {
            projectiles: &[data],
            ..ProjectileFrame::empty()
        };
        let lookup = |_: &str| Some(uv());
        let (v, i) = build_projectile_geometry(&frame, &lookup, O);
        assert!(v.is_empty() && i.is_empty(), "hors fenêtre de packing");
    }

    fn projectile(kind: ProjectileKind) -> ProjectileRenderData {
        ProjectileRenderData {
            kind,
            position: [0.0, 0.0, 0.0],
            yaw: 0.0,
            pitch: 0.0,
            shake_time: 0.0,
            crit: false,
            fang_started: false,
            fang_life: 0,
            age: 0.0,
        }
    }

    /// `DragonFireballRenderer` : `scale(2)` + quad `(−0.5,−0.25)..(0.5,0.75)`
    /// → billboard 2×2 centré à `y + 0.5`, texture `dragon_fireball.png`.
    #[test]
    fn dragon_fireball_is_a_two_block_billboard() {
        let frame = ProjectileFrame {
            projectiles: &[projectile(ProjectileKind::DragonFireball)],
            ..ProjectileFrame::empty()
        };
        let asked = std::cell::RefCell::new(Vec::new());
        let lookup = |key: &str| {
            asked.borrow_mut().push(key.to_string());
            Some(uv())
        };
        let (v, i) = build_projectile_geometry(&frame, &lookup, O);
        assert_eq!(v.len(), 4);
        assert_eq!(i.len(), 6);
        assert_eq!(
            asked.into_inner(),
            vec![DRAGON_FIREBALL_TEXTURE.to_string()]
        );
        let (min, max) = bounds(&v, O);
        assert!((max[0] - min[0] - 2.0).abs() < 1e-4);
        assert!((max[1] - min[1] - 2.0).abs() < 1e-4);
        assert!((min[1] - (-0.5)).abs() < 1e-4 && (max[1] - 1.5).abs() < 1e-4);
    }

    /// Ghast/blaze : `ThrownItemRenderer` d'échelle 3.0 / 0.75 sur l'icône
    /// `fire_charge` (plein bright), pas `fireball.png` (inexistante en 1.20.1).
    #[test]
    fn fireball_uses_fire_charge_item_at_vanilla_scales() {
        assert!(crate::minecraft_data::init());
        let charge = crate::minecraft_data::item_id_by_name("fire_charge").unwrap() as u16;
        let expected = crate::minecraft_data::item_icon(charge);
        for (kind, scale) in [
            (ProjectileKind::Fireball, 3.0f32),
            (ProjectileKind::SmallFireball, 0.75),
        ] {
            let frame = ProjectileFrame {
                projectiles: &[projectile(kind)],
                ..ProjectileFrame::empty()
            };
            let asked = std::cell::RefCell::new(Vec::new());
            let lookup = |key: &str| {
                asked.borrow_mut().push(key.to_string());
                Some(uv())
            };
            let (v, _) = build_projectile_geometry(&frame, &lookup, O);
            assert_eq!(asked.into_inner(), vec![expected.clone()]);
            let (min, max) = bounds(&v, O);
            assert!((max[0] - min[0] - 0.5 * scale).abs() < 1e-4);
            assert!((max[1] - min[1] - 0.5 * scale).abs() < 1e-4);
            assert!((min[1] - (0.125 * scale - 0.25 * scale)).abs() < 1e-4);
        }
    }

    /// `ShulkerBulletRenderer` : trois boîtes du modèle (72 sommets / 108
    /// indices), texture `spark.png`, UV de la première face = `texOffs(0,0)`
    /// avec `d=2, w=8` → `u 2/64..10/64`, `v 0..2/32`.
    #[test]
    fn shulker_bullet_has_three_boxes_and_exact_uvs() {
        let frame = ProjectileFrame {
            projectiles: &[projectile(ProjectileKind::ShulkerBullet)],
            ..ProjectileFrame::empty()
        };
        let asked = std::cell::RefCell::new(Vec::new());
        let lookup = |key: &str| {
            asked.borrow_mut().push(key.to_string());
            Some(uv())
        };
        let (v, i) = build_projectile_geometry(&frame, &lookup, O);
        assert_eq!(v.len(), 3 * 24);
        assert_eq!(i.len(), 3 * 36);
        assert_eq!(
            asked.into_inner(),
            vec![SHULKER_BULLET_TEXTURE.to_string()]
        );
        let uv0 = v[0].tex_coords();
        assert!((uv0[0] - 10.0 / 64.0).abs() < 1e-3, "u1 = (0+2+8)/64");
        assert!((uv0[1] - 0.0).abs() < 1e-3);
        let (min, max) = bounds(&v, O);
        for axis in 0..3 {
            assert!((max[axis] - min[axis] - 0.25).abs() < 0.02, "axe {axis}");
        }
        assert!((min[1] - 0.025).abs() < 0.03, "centré à y + 0.15");
    }

    /// `WitherSkullRenderer` : crâne 8×8×8, `texOffs(0, 35)`, pose
    /// `scale(-1,-1,1)` (0.5 bloc, base à y = 0).
    #[test]
    fn wither_skull_uses_dangerous_texture_and_half_block() {
        for (kind, expected) in [
            (ProjectileKind::WitherSkull, WITHER_SKULL_TEXTURE),
            (
                ProjectileKind::WitherSkullDangerous,
                WITHER_SKULL_DANGEROUS_TEXTURE,
            ),
        ] {
            let frame = ProjectileFrame {
                projectiles: &[projectile(kind)],
                ..ProjectileFrame::empty()
            };
            let asked = std::cell::RefCell::new(Vec::new());
            let lookup = |key: &str| {
                asked.borrow_mut().push(key.to_string());
                Some(uv())
            };
            let (v, i) = build_projectile_geometry(&frame, &lookup, O);
            assert_eq!(v.len(), 24);
            assert_eq!(i.len(), 36);
            assert_eq!(asked.into_inner(), vec![expected.to_string()]);
            let (min, max) = bounds(&v, O);
            assert!((max[0] - min[0] - 0.5).abs() < 1e-4);
            assert!((max[1] - min[1] - 0.5).abs() < 1e-4);
            assert!((min[1] - 0.0).abs() < 1e-4 && (max[1] - 0.5).abs() < 1e-4);
        }
    }

    /// `LlamaSpitRenderer` : sept cubes 2×2×2 (168 sommets), texture 64×32,
    /// `translate(0, 0.15, 0)`.
    #[test]
    fn llama_spit_has_seven_cubes() {
        let frame = ProjectileFrame {
            projectiles: &[projectile(ProjectileKind::LlamaSpit)],
            ..ProjectileFrame::empty()
        };
        let lookup = |_: &str| Some(uv());
        let (v, i) = build_projectile_geometry(&frame, &lookup, O);
        assert_eq!(v.len(), 7 * 24);
        assert_eq!(i.len(), 7 * 36);
        let (min, max) = bounds(&v, O);
        assert!((max[0] - min[0] - 0.5).abs() < 1e-4);
        // Cubes de y −4..4 px autour de la translation +0.15.
        assert!((min[1] - (-0.1)).abs() < 0.03);
        assert!((max[1] - 0.4).abs() < 0.03);
    }

    /// `FishingHookRenderer` : un quad de flotteur (0.5) + 16 quads de fil
    /// (17 points paraboliques), fil **noir**.
    #[test]
    fn fishing_hook_draws_bobber_and_black_line() {
        let fishing = FishingRenderData {
            bobber: [0.0, 0.0, 0.0],
            player_feet: [2.0, 0.0, 0.0],
            eye_height: 1.62,
            body_yaw: 0.0,
            attack: 0.0,
            sneaking: false,
            first_person: false,
            fov: 70.0,
            aspect: 16.0 / 9.0,
        };
        let frame = ProjectileFrame {
            fishing: Some(fishing),
            camera: CameraBasis::identity(),
            ..ProjectileFrame::empty()
        };
        let lookup = |_: &str| Some(uv());
        let (v, i) = build_projectile_geometry(&frame, &lookup, O);
        assert_eq!(v.len(), 4 + 16 * 4);
        assert_eq!(i.len(), 6 + 16 * 6);
        // Flotteur : quad 0.5 centré sur le bouchon.
        let (min, max) = bounds(&v[..4], O);
        assert!((max[0] - min[0] - 0.5).abs() < 1e-4);
        assert!((max[1] - min[1] - 0.5).abs() < 1e-4);
        // Fil : teinte noire, fin au point de départ 3ᵉ personne
        // (`x − cos(yaw)·0.35 − sin(yaw)·0.8` = 1.65, yeux − 0.45 = 1.17).
        assert_eq!(v[4].tint_bytes(), [0, 0, 0]);
        let end = v[v.len() - 1].world_position(O);
        assert!((end[0] - 1.65).abs() < 0.1, "fin du fil vers la main");
        assert!((end[1] - 1.17).abs() < 0.1, "fil remonté vers les yeux");
    }

    /// Sans textures dans l'atlas, aucune géométrie n'est inventée (ni
    /// fireball, ni shulker, ni crâne, ni crachat, ni fil).
    #[test]
    fn missing_textures_skip_geometry() {
        let frame = ProjectileFrame {
            projectiles: &[
                projectile(ProjectileKind::DragonFireball),
                projectile(ProjectileKind::ShulkerBullet),
                projectile(ProjectileKind::WitherSkull),
                projectile(ProjectileKind::LlamaSpit),
            ],
            fishing: Some(FishingRenderData {
                bobber: [0.0; 3],
                player_feet: [1.0, 0.0, 0.0],
                eye_height: 1.62,
                body_yaw: 0.0,
                attack: 0.0,
                sneaking: false,
                first_person: false,
                fov: 70.0,
                aspect: 1.0,
            }),
            ..ProjectileFrame::empty()
        };
        let (v, i) = build_projectile_geometry(&frame, &|_: &str| None, O);
        assert!(v.is_empty());
        assert!(i.is_empty());
    }

    /// `ExperienceOrbRenderer` : un billboard 0.3 × 0.3 centré à
    /// `position + (0, 0.175, 0)`, sprite `getIcon()` (value 5 → icône 1,
    /// colonne 1 ligne 0) et teinte `(j, 255, l)` animée.
    #[test]
    fn experience_orb_is_a_tinted_sprite_billboard() {
        let mut orb = XpOrb::new(5, cgmath::Vector3::new(2.0, 64.0, 3.0));
        orb.age = 20;
        let frame = ProjectileFrame {
            experience_orbs: &[orb],
            partial: 0.5,
            ..ProjectileFrame::empty()
        };
        let full = UvRect {
            u_min: 0.0,
            v_min: 0.0,
            u_max: 1.0,
            v_max: 1.0,
        };
        let asked = std::cell::RefCell::new(Vec::new());
        let lookup = |key: &str| {
            asked.borrow_mut().push(key.to_string());
            Some(full)
        };
        let (v, i) = build_projectile_geometry(&frame, &lookup, O);
        assert_eq!(v.len(), 4);
        assert_eq!(i.len(), 6);
        assert_eq!(
            asked.into_inner(),
            vec![EXPERIENCE_ORB_TEXTURE.to_string()]
        );

        // Icône 1 : `(i % 4) * 16 / 64 = 0.25`, `(i / 4) * 16 / 64 = 0`.
        let (uv_min, uv_max) = v[0].atlas_uv();
        assert!((uv_min[0] - 0.25).abs() < 1e-5, "{uv_min:?}");
        assert!((uv_min[1] - 0.0).abs() < 1e-5);
        assert!((uv_max[0] - 0.5).abs() < 1e-5);
        assert!((uv_max[1] - 0.25).abs() < 1e-5);

        // Quad 0.3 × 0.3, centre Y = 64 + 0.175 (translate 0.1 + quad 0.075).
        // Positions quantifiées à 1/16 de bloc par le vertex : la largeur
        // packée vaut 0.25 (0.15 → 2/16 par côté), tolérance 0.06.
        let (min, max) = bounds(&v, O);
        assert!(
            (max[0] - min[0] - 0.3).abs() < 0.06,
            "largeur X {} (min {:?} max {:?})",
            max[0] - min[0],
            min,
            max
        );
        assert!((max[1] - min[1] - 0.3).abs() < 0.06);
        assert!((min[1] - (64.0 + 0.025)).abs() < 0.04);
        assert!((max[1] - (64.0 + 0.325)).abs() < 0.04);

        // Teinte : vert plein, rouge = (sin(f8)+1)/2, bleu ≤ 0.2.
        let f8: f32 = (20.0 + 0.5) / 2.0;
        let expected_r = ((f8.sin() + 1.0) * 0.5 * 127.0 / 1.5).round() as i32;
        let tint = v[0].tint_bytes();
        assert_eq!(tint[1], 85, "vert 255 → 1.0 / 1.5 × 127");
        assert!((tint[0] as i32 - expected_r).abs() <= 1, "rouge animé");
        assert!(tint[2] <= 18, "bleu `(sin+1)×0.1` : {}", tint[2]);
    }

    /// Les 11 icônes Vanilla choisissent les 11 sprites de la planche 4 × 3.
    #[test]
    fn experience_orb_icons_map_to_the_eleven_sprites() {
        for icon in 0..=10u32 {
            let value = match icon {
                0 => 1,
                1 => 3,
                2 => 7,
                3 => 17,
                4 => 37,
                5 => 73,
                6 => 149,
                7 => 307,
                8 => 617,
                9 => 1237,
                _ => 2477,
            };
            let orb = XpOrb::new(value, cgmath::Vector3::new(0.0, 0.0, 0.0));
            assert_eq!(orb.icon(), icon, "value {value}");
            let frame = ProjectileFrame {
                experience_orbs: &[orb],
                ..ProjectileFrame::empty()
            };
            let full = UvRect {
                u_min: 0.0,
                v_min: 0.0,
                u_max: 1.0,
                v_max: 1.0,
            };
            let (v, _) = build_projectile_geometry(&frame, &|_: &str| Some(full), O);
            let (uv_min, uv_max) = v[0].atlas_uv();
            assert!((uv_min[0] - (icon % 4) as f32 * 0.25).abs() < 1e-5);
            assert!((uv_min[1] - (icon / 4) as f32 * 0.25).abs() < 1e-5);
            assert!((uv_max[0] - uv_min[0] - 0.25).abs() < 1e-5);
            assert!((uv_max[1] - uv_min[1] - 0.25).abs() < 1e-5);
        }
    }

    /// Reflet des items lancés : `experience_bottle` est toujours `isFoil`,
    /// les autres items lancés n'ont pas de NBT (donc pas de reflet).
    #[test]
    fn thrown_item_glint_only_for_always_foil() {
        let bottle = ProjectileRenderData {
            kind: ProjectileKind::ExperienceBottle,
            position: [1.0, 2.0, 3.0],
            yaw: 0.0,
            pitch: 0.0,
            shake_time: 0.0,
            crit: false,
            fang_started: false,
            fang_life: 0,
            age: 0.0,
        };
        let frame = ProjectileFrame {
            projectiles: &[bottle],
            ..ProjectileFrame::empty()
        };
        let mesh = build_projectile_glint_mesh(&frame, 5);
        assert_eq!(mesh.vertices.len(), 4);
        assert_eq!(mesh.indices, vec![0, 1, 2, 0, 2, 3]);
        assert!(mesh.vertices.iter().all(|v| v.layer == 5));
        assert!(mesh.vertices.iter().all(|v| v.scale == 8.0));
        // Centre à `position + 0.125` en y (GROUND).
        let cy: f32 = mesh.vertices.iter().map(|v| v.position[1]).sum::<f32>() / 4.0;
        assert!((cy - 2.125).abs() < 1e-5, "y = {cy}");

        let snowball = ProjectileRenderData {
            kind: ProjectileKind::Snowball,
            ..bottle
        };
        let frame = ProjectileFrame {
            projectiles: &[snowball],
            ..ProjectileFrame::empty()
        };
        assert!(build_projectile_glint_mesh(&frame, 5).is_empty());
    }
    /// `EvokerFangsRenderer` : tant que `clientSideAttackStarted` est faux
    /// (`getAnimationProgress == 0`), rien n'est dessiné ; une fois lancé, le
    /// modèle `EvokerFangsModel` produit 3 boîtes (base + 2 mâchoires) avec la
    /// texture `illager/evoker_fangs.png` et les UV `texOffs(0,0)/(40,0)`.
    #[test]
    fn evoker_fangs_model_and_texture() {
        assert!(crate::minecraft_data::init());
        let mut fang = projectile(ProjectileKind::EvokerFangs);
        let frame_off = ProjectileFrame {
            projectiles: &[fang],
            ..ProjectileFrame::empty()
        };
        let asked = std::cell::RefCell::new(Vec::new());
        let lookup = |key: &str| {
            asked.borrow_mut().push(key.to_string());
            Some(uv())
        };
        let (v, i) = build_projectile_geometry(&frame_off, &lookup, O);
        assert!(v.is_empty() && i.is_empty(), "pas de rendu avant l'attaque");
        assert!(asked.into_inner().is_empty());

        fang.fang_started = true;
        fang.fang_life = 21;
        let frame_on = ProjectileFrame {
            projectiles: &[fang],
            ..ProjectileFrame::empty()
        };
        let asked = std::cell::RefCell::new(Vec::new());
        let lookup = |key: &str| {
            asked.borrow_mut().push(key.to_string());
            Some(uv())
        };
        let (v, i) = build_projectile_geometry(&frame_on, &lookup, O);
        assert_eq!(v.len(), 3 * 24);
        assert_eq!(i.len(), 3 * 36);
        assert_eq!(asked.into_inner(), vec![EVOKER_FANGS_TEXTURE.to_string()]);

        // Les trois boîtes proviennent de uv() (rectangle atlas de test) :
        // chaque quad porte l'UV d'atlas complet.
        let want = uv();
        for vert in &v {
            assert_eq!(vert.atlas_uv(), ([want.u_min, want.v_min], [want.u_max, want.v_max]));
        }
    }

    /// Animation des crocs : `setupAnim` fait battre les mâchoires
    /// (`zRot = π ∓ (1 − min(2f,1)³)×0,35π`), descend l'ensemble
    /// (`y = 24 − (f + sin(2,7f))×7,2`) et `render` réduit `f1` au-delà de 0,9.
    /// Valeurs comparées aux formules Vanilla exactes.
    #[test]
    fn evoker_fangs_jaw_animation_and_shrink() {
        let pi = std::f32::consts::PI;
        let (zu, zl, y, f1) = evoker_fangs_pose(0.05);
        let jaw = 1.0 - 0.1f32.powi(3);
        assert!((zu - (pi - jaw * 0.35 * pi)).abs() < 1e-5);
        assert!((zl - (pi + jaw * 0.35 * pi)).abs() < 1e-5);
        let expected_y = 24.0 - (0.05 + (0.05f32 * 2.7).sin()) * 7.2;
        assert!((y - expected_y).abs() < 1e-5);
        assert!((f1 - 2.0).abs() < 1e-5);

        let (zu2, zl2, _, _) = evoker_fangs_pose(0.9);
        assert!((zu2 - pi).abs() < 1e-5 && (zl2 - pi).abs() < 1e-5);
        assert!((evoker_fangs_pose(0.95).3 - 1.0).abs() < 1e-4);
        assert!((evoker_fangs_pose(0.99).3 - 0.2).abs() < 1e-4);

        // La géométrie rétrécit avec f1 à f > 0,9 (largeur de la base
        // 10 px / 16 × 0,5 × f1 = 0,3125 × f1).
        let build = |life: i32| {
            let mut fang = projectile(ProjectileKind::EvokerFangs);
            fang.fang_started = true;
            fang.fang_life = life;
            let frame = ProjectileFrame {
                projectiles: &[fang],
                ..ProjectileFrame::empty()
            };
            let lookup = |_: &str| Some(uv());
            let (v, _) = build_projectile_geometry(&frame, &lookup, O);
            let (min, max) = bounds(&v, O);
            max[0] - min[0]
        };
        // partial = 0 : f = 1 − (life − 2)/20. life = 12 → f = 0,5 → f1 = 2
        // → largeur 0,625 ; life = 3 → i = 1 → f = 0,95 → f1 = 1 → 0,3125.
        let wide = build(12);
        let narrow = build(3);
        assert!((wide - 0.625).abs() < 0.03, "largeur f=0,5 : {wide}");
        assert!((narrow - 0.3125).abs() < 0.03, "largeur f=0,95 : {narrow}");
    }

}
