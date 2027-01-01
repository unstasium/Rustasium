// render/entity/vehicle.rs — Rendu des bateaux et wagonnets (Java 1.20.1).
//
// Portage des renderers client (référence ABSOLUE
// `mcp_reborn/src/main/java/net/minecraft/client/renderer/entity/`) :
//
//   - `BoatRenderer.java` : `translate(0, 0.375, 0)`, `Ry(180° − yaw)`,
//     secousse de dégâts `Rx(sin(hurtTime) · hurtTime · damage / 10 · hurtDir)`,
//     angle de bulle, `scale(-1, -1, 1)` puis `Ry(90°)`. Le modèle est
//     `BoatRenderer.createBoatModel` / `ChestBoatModel` (essence `Bamboo` =
//     `RaftModel` / `ChestRaftModel`) ; texture
//     `textures/entity/boat/<bois>.png` ou `entity/chest_boat/<bois>.png`.
//   - `MinecartRenderer.java` : gigue déterministe par id, `translate(0, .375, 0)`,
//     `Ry(180° − yaw)`, `Rz(−xRot)` (pente de rail), secousse de dégâts,
//     bloc de display (`scale(.75) · T(−.5, (offset − 8)/16, .5) · Ry(90°)`)
//     puis `scale(-1, -1, 1)` du modèle `MinecartModel` (texture
//     `textures/entity/minecart.png`).
//   - `TntMinecartRenderer.java` : pulsation `fuse + 1 < 10`
//     (`1 + f⁴ · 0.3`) et clignotement `fuse / 5 % 2 == 0`.
//   - `MinecartChest`/`Furnace`/`Hopper`/`Spawner`/`CommandBlock` :
//     `getDefaultDisplayBlockState` / `getDefaultDisplayOffset` (voir
//     `default_display`).
//
// Le pass est celui des entités non-vivantes (`render/entity/projectile.rs`) :
// géométrie packée en `GreedyVertex` (atlas dynamique, lightmap, brouillard),
// donc aucune pipeline dédiée. Chaque quad porte la vraie texture de l'atlas
// (`minecraft_textures_entity_boat_*`, `..._minecart`, textures de bloc).
//
// Écarts documentés (aucune invention) :
//   - la gigue déterministe `MinecartRenderer` consomme `Minecart::entity_id`
//     (compteur atomique runtime du moteur, non persisté comme l'id Vanilla) ;
//     son amplitude `0.004` est plus fine que la quantification `1/16` des
//     sommets `GreedyVertex` : la translation est exacte dans
//     `minecart_transform`/`minecart_display_transform`, mais arrondie au
//     1/16 sur la géométrie packée ;
//   - `Minecart` n'a pas d'état de bulle ni de rame ; `Boat` alimente
//     désormais `hurt_time`/`hurt_dir`/`damage`/`paddle_state`,
//     `paddle_positions` et l'angle de bulle depuis sa simulation ;
//   - l'angle de bulle est appliqué autour d'un axe `(1,0,1)` **normalisé**
//     (JOML reçoit l'axe non normalisé ; écart invisible) ; il est alimenté
//     par `Boat::tick` (`bubbleTime`/`bubbleMultiplier`, formule cliente
//     Vanilla) et interpolé par `partial` ;
//   - le bloc de display est rendu par le modèle de bloc résolu
//     (`code_model` pour le coffre, `block_model` pour l'entonnoir) ou par un
//     cube plein (fourneau, TNT, spawner, bloc de commande) exactement comme
//     `BlockRenderDispatcher.renderSingleBlock` ; les textures de bloc sont
//     celles de l'atlas ;
//   - le clignotement blanc de la TNT mélange la teinte vers le blanc avec
//     l'alpha du texel d'overlay `u=1, v=10` (63/255), le shader des items
//     n'ayant pas d'`OverlayTexture` (comme `render/entity/projectile.rs`) ;
//   - le `water_patch` de `WaterPatchModel` (`RenderType.waterMask`, masque
//     d'eau sous la coque) n'est pas reproduit : il n'appartient pas à la
//     géométrie texturée du bateau et nécessite une passe translucide dédiée.

use crate::render::atlas_dynamic::UvRect;
use crate::render::entity::model::{Face as ModelFace, Mat4, ModelPart};
use crate::world::mesher::greedy::GreedyVertex;
use crate::world::vehicle::{Boat, BoatKind, Minecart, MinecartKind};
use cgmath::{InnerSpace, Matrix4, Point3, Rad, Transform, Vector3};
use std::f32::consts::PI;

/// Rayon d'ombre d'un bateau (`BoatRenderer.shadowRadius`).
pub const BOAT_SHADOW_RADIUS: f32 = 0.8;
/// Rayon d'ombre d'un wagonnet (`MinecartRenderer.shadowRadius`).
pub const MINECART_SHADOW_RADIUS: f32 = 0.7;
/// `BoatRenderer.render` : translation verticale du modèle.
pub const BOAT_Y_OFFSET: f32 = 0.375;
/// `MinecartRenderer.render` : translation verticale du modèle.
pub const MINECART_Y_OFFSET: f32 = 0.375;
/// `MinecartRenderer` : échelle du bloc de display.
pub const DISPLAY_BLOCK_SCALE: f32 = 0.75;
/// `AbstractMinecart.getDefaultDisplayOffset`.
pub const DEFAULT_DISPLAY_OFFSET: i32 = 6;
/// `MinecartChest.getDefaultDisplayOffset`.
pub const CHEST_DISPLAY_OFFSET: i32 = 8;
/// `MinecartHopper.getDefaultDisplayOffset`.
pub const HOPPER_DISPLAY_OFFSET: i32 = 1;
/// `MinecartRenderer` : échelle de la gigue par id (`0.004`).
pub const JITTER_SCALE: f32 = 0.004;
/// Conversion degrés → radians.
const DEG: f32 = PI / 180.0;

// ─────────────────────────────── Données ────────────────────────────────────

/// Données de rendu d'un bateau (état Vanilla consommé par `BoatRenderer`).
#[derive(Clone, Debug, PartialEq)]
pub struct BoatRenderData {
    pub kind: BoatKind,
    pub chest: bool,
    /// Bas de la coque (position de l'entité).
    pub position: [f32; 3],
    /// Lacet moteur : 0 = +X, 90 = +Z (`Boat.yaw`).
    pub yaw: f32,
    /// `Boat.getPaddleState(0/1)` (faux sans passager qui rame).
    pub paddle_state: [bool; 2],
    /// `paddlePositions[0/1]` (radians).
    pub paddle_positions: [f32; 2],
    /// `Boat.getHurtTime()`.
    pub hurt_time: f32,
    /// `Boat.getHurtDir()`.
    pub hurt_dir: i32,
    /// `Boat.getDamage()`.
    pub damage: f32,
    /// `Boat.getBubbleAngle(partial)` (degrés) : bornes d'interpolation
    /// `bubbleAngleO` → `bubbleAngle`.
    pub bubble_angle_o: f32,
    pub bubble_angle: f32,
}

impl BoatRenderData {
    /// État du moteur : dégâts (`hurt_time`/`hurt_dir`/`damage`) et rames
    /// (`paddle_state`/`paddle_positions`) lus depuis `Boat`.
    pub fn from_boat(boat: &Boat) -> Self {
        Self {
            kind: boat.kind,
            chest: boat.chest,
            position: [boat.position.x, boat.position.y, boat.position.z],
            yaw: boat.yaw,
            paddle_state: boat.paddle_state,
            paddle_positions: boat.paddle_positions,
            hurt_time: boat.hurt_time as f32,
            hurt_dir: boat.hurt_dir,
            damage: boat.damage,
            bubble_angle_o: boat.bubble_angle_o,
            bubble_angle: boat.bubble_angle,
        }
    }

    /// Pose interpolée par `partialTick` (`LevelRenderer.renderEntity` :
    /// `Mth.lerp(partial, xOld, getX())`, `Mth.rotLerp(partial, yRotO,
    /// getYRot())`).
    pub fn from_boat_at(boat: &Boat, partial: f32) -> Self {
        let mut data = Self::from_boat(boat);
        data.position = crate::render::models::lerp_render_position(
            [
                boat.prev_position.x,
                boat.prev_position.y,
                boat.prev_position.z,
            ],
            [boat.position.x, boat.position.y, boat.position.z],
            partial,
        );
        data.yaw = crate::render::models::lerp_render_yaw(boat.prev_yaw, boat.yaw, partial);
        data
    }

    /// `Boat.getRowingTime(seat, partial)` : interpolation entre la position
    /// précédente (`−π/8`) et la position courante quand la rame est active.
    pub fn rowing_time(&self, seat: usize, partial: f32) -> f32 {
        if !self.paddle_state[seat.min(1)] {
            return 0.0;
        }
        let p = self.paddle_positions[seat.min(1)];
        crate::render::entity::models::boat::clamped_lerp(p - PI / 8.0, p, partial)
    }

    /// Radeau bambou (`Boat.Type.BAMBOO` → `RaftModel`).
    pub fn is_raft(&self) -> bool {
        self.kind == BoatKind::Bamboo
    }

    /// `BoatRenderer.getTextureLocation(type, chest)`.
    pub fn texture_name(&self) -> String {
        let name = boat_kind_name(self.kind);
        if self.chest {
            format!("minecraft_textures_entity_chest_boat_{name}")
        } else {
            format!("minecraft_textures_entity_boat_{name}")
        }
    }
}

/// `Boat.Type.getName()` (nom de fichier de texture).
pub fn boat_kind_name(kind: BoatKind) -> &'static str {
    match kind {
        BoatKind::Oak => "oak",
        BoatKind::Spruce => "spruce",
        BoatKind::Birch => "birch",
        BoatKind::Jungle => "jungle",
        BoatKind::Acacia => "acacia",
        BoatKind::DarkOak => "dark_oak",
        BoatKind::Mangrove => "mangrove",
        BoatKind::Cherry => "cherry",
        BoatKind::Bamboo => "bamboo",
    }
}

/// Données de rendu d'un wagonnet (`MinecartRenderer`).
#[derive(Clone, Debug, PartialEq)]
pub struct MinecartRenderData {
    pub kind: MinecartKind,
    /// `Entity.getId()` runtime : graine de la gigue `MinecartRenderer`.
    pub entity_id: i64,
    pub position: [f32; 3],
    /// Lacet de rendu : 0 = +X, 90 = +Z (dérivé du rail ou de la vitesse).
    pub yaw: f32,
    /// Tangage de rail en degrés (`MinecartRenderer` `f3`).
    pub pitch: f32,
    /// `Minecart.getHurtTime()`.
    pub hurt_time: f32,
    /// `Minecart.getHurtDir()`.
    pub hurt_dir: i32,
    /// `Minecart.getDamage()`.
    pub damage: f32,
    /// `MinecartTNT.getFuse()` (`None` = non amorcé).
    pub fuse: Option<u8>,
    /// `MinecartFurnace.hasFuel()` : fourneau allumé (`lit=true` sur le bloc
    /// de display, `MinecartFurnace.getDefaultDisplayBlockState`).
    pub lit: bool,
}

impl MinecartRenderData {
    /// État du moteur : lacet/tangage dérivés de la vitesse et du rail.
    pub fn from_minecart(cart: &Minecart) -> Self {
        Self {
            kind: cart.kind,
            entity_id: cart.entity_id,
            position: [cart.position.x, cart.position.y, cart.position.z],
            yaw: minecart_yaw(cart),
            pitch: minecart_pitch(cart),
            hurt_time: cart.hurt_time as f32,
            hurt_dir: cart.hurt_dir,
            damage: cart.damage,
            fuse: cart.fuse,
            lit: cart.has_fuel(),
        }
    }

    /// Pose interpolée par `partialTick` : position (`xOld` → position),
    /// lacet (`Mth.rotLerp`) et tangage (`Mth.lerp`) depuis le tick précédent.
    pub fn from_minecart_at(cart: &Minecart, partial: f32) -> Self {
        let mut data = Self::from_minecart(cart);
        data.position = crate::render::models::lerp_render_position(
            [
                cart.prev_position.x,
                cart.prev_position.y,
                cart.prev_position.z,
            ],
            [cart.position.x, cart.position.y, cart.position.z],
            partial,
        );
        data.yaw = crate::render::models::lerp_render_yaw(cart.prev_yaw, data.yaw, partial);
        let a = partial.clamp(0.0, 1.0);
        data.pitch = cart.prev_pitch + (data.pitch - cart.prev_pitch) * a;
        data
    }

    /// `true` si un bloc de display est rendu (`RenderShape != INVISIBLE`).
    pub fn display_block(&self) -> Option<u16> {
        default_display(self.kind)
    }

    /// État du bloc de display (`getDefaultDisplayBlockState`) : fourneau
    /// `lit=true` quand le wagonnet-fourneau a du carburant.
    pub fn display_state(&self) -> Option<u16> {
        let id = self.display_block()?;
        let base = crate::world::block::default_state(id);
        if self.kind == MinecartKind::Furnace && self.lit {
            crate::world::block::state_with_over(base, &[("lit", "true")]).or(Some(base))
        } else {
            Some(base)
        }
    }

    /// `getDisplayOffset()` (6 par défaut, 8 coffre, 1 entonnoir).
    pub fn display_offset(&self) -> i32 {
        match self.kind {
            MinecartKind::Chest => CHEST_DISPLAY_OFFSET,
            MinecartKind::Hopper => HOPPER_DISPLAY_OFFSET,
            _ => DEFAULT_DISPLAY_OFFSET,
        }
    }
}

/// Lacet d'un wagonnet : axe du rail, sinon direction de la vitesse.
///
/// Convention **moteur** 0 = +X, 90 = +Z (celle de `MinecartRenderer` quand il
/// lit `atan2(z, x)` sur les rails).
pub fn minecart_yaw(cart: &Minecart) -> f32 {
    let vx = cart.velocity.x;
    let vz = cart.velocity.z;
    if vx.abs() + vz.abs() > 1.0e-5 {
        return vz.atan2(vx).to_degrees().rem_euclid(360.0);
    }
    if let Some(rail) = &cart.rail {
        let shape = rail.shape;
        if shape.contains("east") {
            return 0.0;
        }
        if shape.contains("west") {
            return 180.0;
        }
        if shape.contains("south") {
            return 90.0;
        }
        if shape.contains("north") {
            return 270.0;
        }
        // `rail` (nord-sud par défaut de `RailShape`).
        if shape.contains("_x") {
            return 0.0;
        }
    }
    0.0
}

/// Tangage de rail. `MinecartRenderer` échantillonne deux positions à ±0.3 le
/// long du lacet puis `f3 = atan(Δy) · 73` (utilisé en degrés, `Rz(−f3)`).
/// Le moteur expose la vitesse verticale et l'axe du rail : on reprend la même
/// formule à partir de la pente de déplacement, sans valeur inventée.
pub fn minecart_pitch(cart: &Minecart) -> f32 {
    if !cart.on_rail {
        return 0.0;
    }
    let horizontal = (cart.velocity.x * cart.velocity.x + cart.velocity.z * cart.velocity.z)
        .sqrt();
    if horizontal < 1.0e-5 || cart.velocity.y.abs() < 1.0e-5 {
        return 0.0;
    }
    // Le signe place l'avant vers le haut en montée : `Rz(−f3)` avec
    // `f3 = −atan(pente) · 73`.
    let f3 = -(cart.velocity.y / horizontal).atan() * 73.0;
    f3
}

/// Bloc de display par défaut (`*Minecart.getDefaultDisplayBlockState`).
pub fn default_display(kind: MinecartKind) -> Option<u16> {
    let name = match kind {
        MinecartKind::Rideable => return None,
        MinecartKind::Chest => "chest",
        MinecartKind::Furnace => "furnace",
        MinecartKind::Hopper => "hopper",
        MinecartKind::Tnt => "tnt",
        MinecartKind::Spawner => "spawner",
        MinecartKind::CommandBlock => "command_block",
    };
    crate::minecraft_data::id_by_name(name)
}

/// Texture Vanilla du wagonnet (`MinecartRenderer.MINECART_LOCATION`).
pub const MINECART_TEXTURE: &str = "minecraft_textures_entity_minecart";

// ─────────────────────────── Géométrie bateau ───────────────────────────────

/// Transformée `BoatRenderer.render` (modèle → monde).
pub fn boat_transform(data: &BoatRenderData, partial: f32) -> Mat4 {
    // `Boat` moteur : lacet 0 = +X ; Vanilla `getYRot` : 0 = +Z.
    let vanilla_yaw = data.yaw - 90.0;
    let mut m = Matrix4::from_translation(Vector3::new(
        data.position[0],
        data.position[1] + BOAT_Y_OFFSET,
        data.position[2],
    ));
    m = m * Matrix4::from_angle_y(Rad((180.0 - vanilla_yaw) * DEG));
    let f = data.hurt_time - partial;
    let f1 = (data.damage - partial).max(0.0);
    if f > 0.0 {
        let angle = (f * DEG).sin() * f * f1 / 10.0 * data.hurt_dir as f32;
        m = m * Matrix4::from_angle_x(Rad(angle * DEG));
    }
    let bubble_angle =
        data.bubble_angle_o + (data.bubble_angle - data.bubble_angle_o) * partial;
    if bubble_angle.abs() > 1.0e-6 {
        let axis = Vector3::new(1.0, 0.0, 1.0).normalize();
        m = m * Matrix4::from_axis_angle(axis, Rad(bubble_angle * DEG));
    }
    m * Matrix4::from_nonuniform_scale(-1.0, -1.0, 1.0)
        * Matrix4::from_angle_y(Rad(90.0 * DEG))
}

/// Géométrie monde d'un bateau. `uv` est la région d'atlas de sa texture.
#[allow(clippy::too_many_arguments)]
pub fn boat_geometry(
    data: &BoatRenderData,
    partial: f32,
    uv: UvRect,
    light: u8,
    origin: [f32; 3],
    vertices: &mut Vec<GreedyVertex>,
    indices: &mut Vec<u32>,
) {
    let model = crate::render::entity::models::boat::template(data.is_raft(), data.chest);
    let tex_size = crate::render::entity::models::boat::tex_size(data.chest);
    let transform = boat_transform(data, partial);
    let rowing = [data.rowing_time(0, partial), data.rowing_time(1, partial)];
    let pose = |name: &str, base: [f32; 3]| -> [f32; 3] {
        match name {
            "left_paddle" => {
                crate::render::entity::models::boat::paddle_rotation(base, rowing[0], false)
            }
            "right_paddle" => {
                crate::render::entity::models::boat::paddle_rotation(base, rowing[1], true)
            }
            _ => base,
        }
    };
    emit_model(
        model,
        tex_size,
        transform,
        &pose,
        uv,
        light,
        origin,
        vertices,
        indices,
    );
}

// ────────────────────────── Géométrie wagonnet ──────────────────────────────

/// Gigue déterministe `MinecartRenderer` à partir de l'id d'entité.
pub fn minecart_jitter(id: i64) -> [f32; 3] {
    let mut i = id.wrapping_mul(493_286_711);
    i = i
        .wrapping_mul(i)
        .wrapping_mul(4_392_167_121)
        .wrapping_add(i.wrapping_mul(98_761));
    let axis = |shift: u32| -> f32 {
        (((i >> shift) & 7) as f32 + 0.5) / 8.0 * JITTER_SCALE - 0.5 * JITTER_SCALE
    };
    [axis(16), axis(20), axis(24)]
}

/// Transformée `MinecartRenderer.render` avant le bloc de display.
pub fn minecart_transform(data: &MinecartRenderData, jitter: [f32; 3]) -> Mat4 {
    let mut m = Matrix4::from_translation(Vector3::new(
        data.position[0] + jitter[0],
        data.position[1] + MINECART_Y_OFFSET + jitter[1],
        data.position[2] + jitter[2],
    ));
    // `MinecartRenderer` utilise directement le lacet `atan2(z, x)` (0 = +X)
    // pour les wagons sur rail.
    m = m * Matrix4::from_angle_y(Rad((180.0 - data.yaw) * DEG));
    m = m * Matrix4::from_angle_z(Rad(-data.pitch * DEG));
    m
}

/// Transformée du bloc de display (`MinecartRenderer` avant `renderSingleBlock`).
pub fn minecart_display_transform(
    data: &MinecartRenderData,
    jitter: [f32; 3],
    fuse_scale: f32,
) -> Mat4 {
    minecart_transform(data, jitter)
        * Matrix4::from_nonuniform_scale(
            DISPLAY_BLOCK_SCALE,
            DISPLAY_BLOCK_SCALE,
            DISPLAY_BLOCK_SCALE,
        )
        * Matrix4::from_translation(Vector3::new(
            -0.5,
            (data.display_offset() as f32 - 8.0) / 16.0,
            0.5,
        ))
        * Matrix4::from_angle_y(Rad(90.0 * DEG))
        * Matrix4::from_nonuniform_scale(fuse_scale, fuse_scale, fuse_scale)
}

/// Géométrie monde d'un wagonnet. `lookup` résout une clé d'atlas.
#[allow(clippy::too_many_arguments)]
pub fn minecart_geometry(
    data: &MinecartRenderData,
    partial: f32,
    lookup: &dyn Fn(&str) -> Option<UvRect>,
    light: u8,
    origin: [f32; 3],
    vertices: &mut Vec<GreedyVertex>,
    indices: &mut Vec<u32>,
) {
    // `MinecartRenderer` décale le modèle d'une gigue déterministe dérivée de
    // `Entity.getId()` (`Minecart::entity_id`, compteur runtime non persisté).
    let jitter = minecart_jitter(data.entity_id);
    let base = minecart_transform(data, jitter);

    // `MinecartRenderer` + `TntMinecartRenderer` : pulsation de la mèche.
    let (fuse_scale, flash) = match data.fuse {
        Some(fuse) => {
            let fuse = fuse as f32;
            let remaining = fuse - partial + 1.0;
            let scale = if remaining < 10.0 {
                let f = (1.0 - remaining / 10.0).clamp(0.0, 1.0);
                1.0 + f * f * f * f * 0.3
            } else {
                1.0
            };
            // `OverlayTexture.pack(u(1), 10)` : texel alpha 63/255.
            let flash = if (fuse as u32) / 5 % 2 == 0 {
                63.0 / 255.0
            } else {
                0.0
            };
            (scale, flash)
        }
        None => (1.0, 1.0),
    };

    if let Some(state) = data.display_state() {
        let display = minecart_display_transform(data, jitter, fuse_scale);
        append_display_block_state(
            vertices, indices, state, &display, flash, light, origin, lookup,
        );
    }

    // `scale(-1, -1, 1)` puis `MinecartModel` (`setupAnim` vide).
    let model_transform = base * Matrix4::from_nonuniform_scale(-1.0, -1.0, 1.0);
    if let Some(uv) = lookup(MINECART_TEXTURE) {
        emit_model(
            crate::render::entity::models::minecart::template(),
            crate::render::entity::models::minecart::tex_size(),
            model_transform,
            &|_, base| base,
            uv,
            light,
            origin,
            vertices,
            indices,
        );
    }
}

// ─────────────────────────── Émission de modèles ────────────────────────────

/// Émet un `ModelPart` (pivots/rotations/UV Vanilla) en `GreedyVertex` avec la
/// région d'atlas `uv`. Reproduit `ModelPart.render` (hiérarchie + `face_vertices`).
#[allow(clippy::too_many_arguments)]
fn emit_model(
    model: &ModelPart,
    tex_size: [u32; 2],
    transform: Mat4,
    pose: &dyn Fn(&str, [f32; 3]) -> [f32; 3],
    uv: UvRect,
    light: u8,
    origin: [f32; 3],
    vertices: &mut Vec<GreedyVertex>,
    indices: &mut Vec<u32>,
) {
    emit_model_named(
        model, tex_size, transform, pose, uv, light, origin, vertices, indices, "",
    );
}

#[allow(clippy::too_many_arguments)]
fn emit_model_named(
    model: &ModelPart,
    tex_size: [u32; 2],
    parent: Mat4,
    pose: &dyn Fn(&str, [f32; 3]) -> [f32; 3],
    uv: UvRect,
    light: u8,
    origin: [f32; 3],
    vertices: &mut Vec<GreedyVertex>,
    indices: &mut Vec<u32>,
    name: &str,
) {
    let base = model.rotation.map(f32::to_radians);
    let transform = model.local_transform_rotation(parent, pose(name, base));
    for cube in &model.cubes {
        for face in ModelFace::ALL {
            let base_index = vertices.len() as u32;
            for (position, tex_coords) in cube.face_vertices(face, tex_size) {
                let p = transform.transform_point(Point3::new(
                    position[0] / 16.0,
                    position[1] / 16.0,
                    position[2] / 16.0,
                ));
                vertices.push(quad_vertex(
                    origin,
                    [p.x, p.y, p.z],
                    tex_coords,
                    uv,
                    1.0,
                    light,
                    model_face_id(face),
                ));
            }
            indices.extend_from_slice(&[
                base_index,
                base_index + 1,
                base_index + 2,
                base_index,
                base_index + 2,
                base_index + 3,
            ]);
        }
    }
    for (child_name, child) in &model.children {
        emit_model_named(
            child, tex_size, transform, pose, uv, light, origin, vertices, indices, child_name,
        );
    }
}

/// Index de face `chunk::Face` (North=0..Up=5) depuis `model::Face`.
fn model_face_id(face: ModelFace) -> u8 {
    match face {
        ModelFace::North => 0,
        ModelFace::South => 1,
        ModelFace::West => 2,
        ModelFace::East => 3,
        ModelFace::Down => 4,
        ModelFace::Up => 5,
    }
}

/// Sommet texte/teinte d'un modèle (`GreedyVertex`).
#[allow(clippy::too_many_arguments)]
fn quad_vertex(
    origin: [f32; 3],
    position: [f32; 3],
    tex_coords: [f32; 2],
    uv: UvRect,
    tint: f32,
    light: u8,
    face_id: u8,
) -> GreedyVertex {
    GreedyVertex::new_packed_light_at(
        origin,
        position,
        tex_coords,
        [uv.u_min, uv.v_min],
        [uv.u_max, uv.v_max],
        [tint, tint, tint],
        1.0,
        light,
        0,
        face_id,
        [1, 1],
    )
}

// ───────────────────────────── Bloc de display ──────────────────────────────

/// Émet le bloc de display d'un wagonnet (équivalent
/// `BlockRenderDispatcher.renderSingleBlock`).
///
/// Les blocs non cubiques utilisent leur modèle résolu (`code_model` pour le
/// coffre, `block_model` pour l'entonnoir) ; les cubes pleins (fourneau, TNT,
/// spawner, bloc de commande) passent par `block_atlas_uv` top/side/bottom.
#[allow(clippy::too_many_arguments)]
pub fn append_display_block(
    vertices: &mut Vec<GreedyVertex>,
    indices: &mut Vec<u32>,
    block_id: u16,
    transform: &Mat4,
    flash: f32,
    light: u8,
    origin: [f32; 3],
    lookup: &dyn Fn(&str) -> Option<UvRect>,
) {
    let state = crate::world::block::default_state(block_id);
    append_display_block_state(
        vertices, indices, state, transform, flash, light, origin, lookup,
    );
}

/// Variante par **état** de bloc de [`append_display_block`] : résout la
/// variante de blockstate (`furnace[lit=true]` → `furnace_on`).
pub fn append_display_block_state(
    vertices: &mut Vec<GreedyVertex>,
    indices: &mut Vec<u32>,
    state: u16,
    transform: &Mat4,
    flash: f32,
    light: u8,
    origin: [f32; 3],
    lookup: &dyn Fn(&str) -> Option<UvRect>,
) {
    let block_id = crate::world::block::block_of_state(state);
    let block_name = crate::minecraft_data::block_by_id(block_id).map(|b| b.name.clone());
    let props = crate::world::block::state_properties(state);
    if let Some(name) = block_name.as_deref() {
        // Modèles rendus par un BlockEntityRenderer en Vanilla (coffre…).
        if let Some(model) = crate::world::block_model::code_model(name, props) {
            append_block_model(
                vertices,
                indices,
                &model,
                block_id,
                transform,
                flash,
                light,
                origin,
                lookup,
            );
            return;
        }
    }
    if let Some(variant) = crate::world::mesher::state_variant(block_id, state) {
        if variant.rot_x == 0.0 && variant.rot_y == 0.0 {
            append_block_model(
                vertices,
                indices,
                &variant.model,
                block_id,
                transform,
                flash,
                light,
                origin,
                lookup,
            );
            return;
        }
    }
    if let Some(model) = crate::world::block_model::block_model(block_id) {
        append_block_model(
            vertices,
            indices,
            model,
            block_id,
            transform,
            flash,
            light,
            origin,
            lookup,
        );
        return;
    }
    append_full_block(
        vertices, indices, block_id, transform, flash, light, origin,
    );
}

/// Modèle de bloc résolu (`ModelBox`/`ModelFace`, unités 0..16).
#[allow(clippy::too_many_arguments)]
fn append_block_model(
    vertices: &mut Vec<GreedyVertex>,
    indices: &mut Vec<u32>,
    model: &crate::world::block_model::ResolvedModel,
    block_id: u16,
    transform: &Mat4,
    flash: f32,
    light: u8,
    origin: [f32; 3],
    lookup: &dyn Fn(&str) -> Option<UvRect>,
) {
    use crate::world::chunk::Face;
    for b in &model.boxes {
        for face in &b.faces {
            let Some(uv) = lookup(&face.texture) else {
                continue;
            };
            let dir = face_from_index(face.dir);
            let mut corners = block_box_face_corners(b.from, b.to, dir);
            if let Some(rot) = &b.rotation {
                for c in corners.iter_mut() {
                    *c = apply_block_rotation(*c, rot);
                }
            }
            let u1 = face.uv[0];
            let v1 = face.uv[1];
            let u2 = face.uv[2];
            let v2 = face.uv[3];
            let base_uv = [
                [u1 / 16.0, v2 / 16.0],
                [u2 / 16.0, v2 / 16.0],
                [u2 / 16.0, v1 / 16.0],
                [u1 / 16.0, v1 / 16.0],
            ];
            let r = (face.rotation & 3) as usize;
            let corner_uv = [
                base_uv[r % 4],
                base_uv[(1 + r) % 4],
                base_uv[(2 + r) % 4],
                base_uv[(3 + r) % 4],
            ];
            let tint = crate::registry::tint(block_id, tint_index(dir));
            let w = flash.clamp(0.0, 1.0);
            let tint = [
                tint[0] * (1.0 - w) + w,
                tint[1] * (1.0 - w) + w,
                tint[2] * (1.0 - w) + w,
            ];
            push_block_quad(
                vertices,
                indices,
                corners.map(|c| [c[0] / 16.0 - 0.5, c[1] / 16.0 - 0.5, c[2] / 16.0 - 0.5]),
                corner_uv,
                uv,
                tint,
                light,
                origin,
                transform,
                dir as u8,
            );
        }
    }
}

/// Cube plein (blocs `cube_all`/`cube_bottom_top`/`orientable`).
#[allow(clippy::too_many_arguments)]
fn append_full_block(
    vertices: &mut Vec<GreedyVertex>,
    indices: &mut Vec<u32>,
    block_id: u16,
    transform: &Mat4,
    flash: f32,
    light: u8,
    origin: [f32; 3],
) {
    use crate::world::chunk::Face;
    let faces = [
        (Face::Up, "top"),
        (Face::Down, "bottom"),
        (Face::North, "side"),
        (Face::South, "side"),
        (Face::West, "side"),
        (Face::East, "side"),
    ];
    let quad_uv = [[0.0f32, 1.0], [1.0, 1.0], [1.0, 0.0], [0.0, 0.0]];
    for (face, name) in faces {
        let uv = crate::world::mesher::block_atlas_uv(block_id, name)
            .unwrap_or_else(|| UvRect::new(0, 0, 16, 16, 4096, 4096));
        let tint = crate::registry::tint(block_id, tint_index(face));
        let w = flash.clamp(0.0, 1.0);
        let tint = [
            tint[0] * (1.0 - w) + w,
            tint[1] * (1.0 - w) + w,
            tint[2] * (1.0 - w) + w,
        ];
        push_block_quad(
            vertices,
            indices,
            crate::render::models::hand_face_corners(face),
            quad_uv,
            uv,
            tint,
            light,
            origin,
            transform,
            face as u8,
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn push_block_quad(
    vertices: &mut Vec<GreedyVertex>,
    indices: &mut Vec<u32>,
    corners: [[f32; 3]; 4],
    tex_coords: [[f32; 2]; 4],
    uv: UvRect,
    tint: [f32; 3],
    light: u8,
    origin: [f32; 3],
    transform: &Mat4,
    face_id: u8,
) {
    let base = vertices.len() as u32;
    for k in 0..4 {
        let p = transform.transform_point(Point3::new(
            corners[k][0],
            corners[k][1],
            corners[k][2],
        ));
        vertices.push(GreedyVertex::new_packed_light_at(
            origin,
            [p.x, p.y, p.z],
            tex_coords[k],
            [uv.u_min, uv.v_min],
            [uv.u_max, uv.v_max],
            tint,
            1.0,
            light,
            0,
            face_id,
            [1, 1],
        ));
    }
    indices.extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
}

fn face_from_index(index: u8) -> crate::world::chunk::Face {
    use crate::world::chunk::Face;
    match index {
        0 => Face::North,
        1 => Face::South,
        2 => Face::West,
        3 => Face::East,
        4 => Face::Down,
        _ => Face::Up,
    }
}

fn tint_index(face: crate::world::chunk::Face) -> usize {
    use crate::world::chunk::Face;
    match face {
        Face::Up => 0,
        Face::Down => 2,
        _ => 1,
    }
}

/// Coins CCW d'une face de boîte `from`/`to` (unités 0..16), même ordre que le
/// mesher de blocs.
fn block_box_face_corners(
    from: [f32; 3],
    to: [f32; 3],
    face: crate::world::chunk::Face,
) -> [[f32; 3]; 4] {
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

/// `BlockModelRenderer` rotation d'élément (`ModelRotation`).
fn apply_block_rotation(
    p: [f32; 3],
    rot: &crate::world::block_model::ModelRotation,
) -> [f32; 3] {
    let o = rot.origin;
    let mut v = [p[0] - o[0], p[1] - o[1], p[2] - o[2]];
    let a = rot.angle.to_radians();
    let (s, c) = a.sin_cos();
    if rot.rescale {
        let f = 1.0 / c.abs().max(1e-4);
        v = [v[0] * f, v[1] * f, v[2] * f];
    }
    let r = match rot.axis {
        0 => [v[0], v[1] * c - v[2] * s, v[1] * s + v[2] * c],
        2 => [v[0] * c - v[1] * s, v[0] * s + v[1] * c, v[2]],
        _ => [v[0] * c + v[2] * s, v[1], -v[0] * s + v[2] * c],
    };
    [r[0] + o[0], r[1] + o[1], r[2] + o[2]]
}

// ─────────────────────────── Entrée du pass ─────────────────────────────────

/// Construit la géométrie monde de tous les bateaux et wagonnets.
#[allow(clippy::too_many_arguments)]
pub fn build_vehicle_geometry(
    boats: &[Boat],
    boat_lights: &[u8],
    minecarts: &[Minecart],
    minecart_lights: &[u8],
    partial: f32,
    lookup: &dyn Fn(&str) -> Option<UvRect>,
    origin: [f32; 3],
) -> (Vec<GreedyVertex>, Vec<u32>) {
    let mut vertices = Vec::new();
    let mut indices = Vec::new();
    let fallback_light = crate::world::chunk::light::FULL_SKY;

    for (index, boat) in boats.iter().enumerate() {
        let data = BoatRenderData::from_boat_at(boat, partial);
        let rx = data.position[0] - origin[0];
        let ry = data.position[1] - origin[1];
        let rz = data.position[2] - origin[2];
        if !((0.0..32.0).contains(&rx)
            && (0.0..512.0).contains(&ry)
            && (0.0..32.0).contains(&rz))
        {
            continue; // hors fenêtre de packing : serait écrêté sur la caméra
        }
        let Some(uv) = lookup(&data.texture_name()) else {
            continue;
        };
        let light = boat_lights.get(index).copied().unwrap_or(fallback_light);
        boat_geometry(
            &data,
            partial,
            uv,
            light,
            origin,
            &mut vertices,
            &mut indices,
        );
    }

    for (index, cart) in minecarts.iter().enumerate() {
        let data = MinecartRenderData::from_minecart_at(cart, partial);
        let rx = data.position[0] - origin[0];
        let ry = data.position[1] - origin[1];
        let rz = data.position[2] - origin[2];
        if !((0.0..32.0).contains(&rx)
            && (0.0..512.0).contains(&ry)
            && (0.0..32.0).contains(&rz))
        {
            continue;
        }
        let light = minecart_lights
            .get(index)
            .copied()
            .unwrap_or(fallback_light);
        minecart_geometry(
            &data,
            partial,
            lookup,
            light,
            origin,
            &mut vertices,
            &mut indices,
        );
    }

    (vertices, indices)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::vehicle::{BoatKind, MinecartKind};

    const O: [f32; 3] = [-16.0, -16.0, -16.0];

    fn uv() -> UvRect {
        UvRect::new(0, 0, 128, 64, 4096, 4096)
    }

    #[test]
    fn etat_degrade_et_rames_lus_depuis_le_vehicule() {
        let mut boat = Boat::new(BoatKind::Oak, Vector3::new(1.0, 2.0, 3.0));
        boat.hurt(2.0);
        boat.paddle_state = [true, false];
        boat.paddle_positions = [0.5, 0.0];
        let data = BoatRenderData::from_boat(&boat);
        assert_eq!(data.hurt_time, 10.0);
        assert_eq!(data.hurt_dir, -1);
        assert!((data.damage - 20.0).abs() < 1e-5);
        assert_eq!(data.paddle_state, [true, false]);
        assert!((data.paddle_positions[0] - 0.5).abs() < 1e-6);

        let mut cart = Minecart::new(MinecartKind::Rideable, Vector3::new(0.0, 1.0, 0.0));
        cart.hurt(1.5);
        let mdata = MinecartRenderData::from_minecart(&cart);
        assert_eq!(mdata.hurt_time, 10.0);
        assert_eq!(mdata.hurt_dir, -1);
        assert!((mdata.damage - 15.0).abs() < 1e-5);
    }

    fn boat_data(kind: BoatKind, yaw: f32) -> BoatRenderData {
        BoatRenderData {
            kind,
            chest: false,
            position: [0.0, 0.0, 0.0],
            yaw,
            paddle_state: [false, false],
            paddle_positions: [0.0, 0.0],
            hurt_time: 0.0,
            hurt_dir: 0,
            damage: 0.0,
            bubble_angle_o: 0.0,
            bubble_angle: 0.0,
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

    /// Le bateau est plus long (1.75 bloc) que large, et orienté par le lacet :
    /// lacet 0 (+X) → longueur en X ; lacet 90 (+Z) → longueur en Z.
    #[test]
    fn orientation_bateau_par_lacet() {
        let mut v = Vec::new();
        let mut i = Vec::new();
        boat_geometry(&boat_data(BoatKind::Oak, 0.0), 0.0, uv(), 0xF0, O, &mut v, &mut i);
        let (min, max) = bounds(&v, O);
        // Coque longue de 2 blocs en X (proue +X, poupe −X) ; les rames
        // débordent en Z (2.5 blocs au total).
        assert!((max[0] - min[0] - 2.0).abs() < 0.2, "longueur X {:?}", (min, max));
        // Modèle au-dessus de la position (translation 0.375).
        assert!(max[1] > 0.5, "hauteur {:?}", (min, max));
        let len_x = max[0] - min[0];
        let len_z = max[2] - min[2];

        v.clear();
        i.clear();
        boat_geometry(&boat_data(BoatKind::Oak, 90.0), 0.0, uv(), 0xF0, O, &mut v, &mut i);
        let (min, max) = bounds(&v, O);
        // Lacet 90 (+Z) : la longueur de coque passe en Z, la largeur en X.
        assert!((max[2] - min[2] - len_x).abs() < 0.2, "lacet 90 → longueur Z");
        assert!((max[0] - min[0] - len_z).abs() < 0.2, "lacet 90 → largeur X");
    }

    #[test]
    fn bateau_neuf_boites_et_indices() {
        let mut v = Vec::new();
        let mut i = Vec::new();
        boat_geometry(&boat_data(BoatKind::Oak, 0.0), 0.0, uv(), 0xF0, O, &mut v, &mut i);
        assert_eq!(v.len(), 9 * 24);
        assert_eq!(i.len(), 9 * 36);
        assert!(i.iter().all(|&k| (k as usize) < v.len()));
    }

    #[test]
    fn coffre_bateau_rajoute_3_boites_et_utilise_sa_texture() {
        let mut data = boat_data(BoatKind::Spruce, 0.0);
        data.chest = true;
        let mut v = Vec::new();
        let mut i = Vec::new();
        boat_geometry(&data, 0.0, uv(), 0xF0, O, &mut v, &mut i);
        assert_eq!(v.len(), 12 * 24);
        assert_eq!(
            data.texture_name(),
            "minecraft_textures_entity_chest_boat_spruce"
        );
        assert!(!boat_data(BoatKind::Spruce, 0.0).texture_name().contains("chest"));
    }

    #[test]
    fn radeau_et_coffre_radeau() {
        let mut v = Vec::new();
        let mut i = Vec::new();
        boat_geometry(
            &boat_data(BoatKind::Bamboo, 0.0),
            0.0,
            uv(),
            0xF0,
            O,
            &mut v,
            &mut i,
        );
        assert_eq!(v.len(), 6 * 24, "2 planches + 4 cubes de rames");
        let mut data = boat_data(BoatKind::Bamboo, 0.0);
        data.chest = true;
        v.clear();
        i.clear();
        boat_geometry(&data, 0.0, uv(), 0xF0, O, &mut v, &mut i);
        assert_eq!(v.len(), 9 * 24);
        assert_eq!(
            data.texture_name(),
            "minecraft_textures_entity_chest_boat_bamboo"
        );
    }

    #[test]
    fn les_9_essences_ont_leur_texture() {
        let noms = [
            "oak",
            "spruce",
            "birch",
            "jungle",
            "acacia",
            "dark_oak",
            "mangrove",
            "cherry",
            "bamboo",
        ];
        for (kind, nom) in BoatKind::ALL.into_iter().zip(noms) {
            let data = boat_data(kind, 0.0);
            assert_eq!(
                data.texture_name(),
                format!("minecraft_textures_entity_boat_{nom}")
            );
            assert_eq!(boat_kind_name(kind), nom);
        }
    }

    /// La rame animée modifie les sommets (seulement quand `paddleState`).
    #[test]
    fn animation_de_rame() {
        let mut data = boat_data(BoatKind::Oak, 0.0);
        let mut v = Vec::new();
        let mut i = Vec::new();
        boat_geometry(&data, 0.0, uv(), 0xF0, O, &mut v, &mut i);
        let (idle_min, idle_max) = bounds(&v, O);

        data.paddle_state = [true, true];
        data.paddle_positions = [PI, PI];
        v.clear();
        i.clear();
        boat_geometry(&data, 0.0, uv(), 0xF0, O, &mut v, &mut i);
        let (anim_min, anim_max) = bounds(&v, O);
        assert_ne!(
            (idle_min, idle_max),
            (anim_min, anim_max),
            "les rames bougent les sommets"
        );
        // `getRowingTime` non animé sans état de rame.
        let mut idle = boat_data(BoatKind::Oak, 0.0);
        idle.paddle_positions = [PI, PI];
        assert_eq!(idle.rowing_time(0, 0.5), 0.0);
    }

    #[test]
    fn minecart_5_boites_et_orientation() {
        let mut data = MinecartRenderData {
            kind: MinecartKind::Rideable,
            entity_id: 0,
            position: [0.0, 0.0, 0.0],
            yaw: 0.0,
            pitch: 0.0,
            hurt_time: 0.0,
            hurt_dir: 0,
            damage: 0.0,
            fuse: None,
            lit: false,
        };
        let lookup = |name: &str| (name == MINECART_TEXTURE).then(uv);
        let mut v = Vec::new();
        let mut i = Vec::new();
        minecart_geometry(&data, 0.0, &lookup, 0xF0, O, &mut v, &mut i);
        assert_eq!(v.len(), 5 * 24);
        assert_eq!(i.len(), 5 * 36);
        let (min, max) = bounds(&v, O);
        // 20 unités de long (1.25) × 16 de large (1.0) environ.
        assert!((max[0] - min[0] - 1.25).abs() < 0.15, "{:?}", (min, max));
        assert!((max[2] - min[2] - 1.0).abs() < 0.15, "{:?}", (min, max));
        assert!(max[1] > min[1]);

        data.yaw = 90.0;
        v.clear();
        i.clear();
        minecart_geometry(&data, 0.0, &lookup, 0xF0, O, &mut v, &mut i);
        let (min, max) = bounds(&v, O);
        assert!((max[2] - min[2] - 1.25).abs() < 0.15, "lacet 90 → long en Z");
    }

    /// La gigue `MinecartRenderer` est appliquée depuis `entity_id` runtime :
    /// `from_minecart` transporte l'id, et deux ids distincts donnent deux
    /// translations de transformée distinctes (la quantification 1/16 des
    /// sommets packés peut ensuite lisser l'écart, cf. en-tête).
    #[test]
    fn minecart_gigue_par_entity_id_runtime() {
        use crate::world::vehicle::Minecart;
        let cart = Minecart::new(MinecartKind::Rideable, Vector3::new(0.0, 0.0, 0.0));
        assert!(cart.entity_id > 0, "id runtime attribué");
        let data = MinecartRenderData::from_minecart(&cart);
        assert_eq!(data.entity_id, cart.entity_id);
        let other = Minecart::new(MinecartKind::Rideable, Vector3::new(0.0, 0.0, 0.0));
        assert_ne!(cart.entity_id, other.entity_id);
        let lookup = |name: &str| (name == MINECART_TEXTURE).then(uv);
        let mut base = MinecartRenderData {
            kind: MinecartKind::Rideable,
            entity_id: 42,
            position: [0.0; 3],
            yaw: 0.0,
            pitch: 0.0,
            hurt_time: 0.0,
            hurt_dir: 0,
            damage: 0.0,
            fuse: None,
            lit: false,
        };
        let m1 = minecart_transform(&base, minecart_jitter(base.entity_id));
        base.entity_id = 43;
        let m2 = minecart_transform(&base, minecart_jitter(base.entity_id));
        let t1 = m1.w.truncate();
        let t2 = m2.w.truncate();
        assert!(
            (t1.x - t2.x).abs() > 1e-6 || (t1.z - t2.z).abs() > 1e-6,
            "ids distincts → gigues distinctes : {:?} vs {:?}",
            t1,
            t2
        );
        let mut v1 = Vec::new();
        let mut i1 = Vec::new();
        minecart_geometry(&base, 0.0, &lookup, 0xF0, O, &mut v1, &mut i1);
        base.entity_id = 42;
        let mut v2 = Vec::new();
        let mut i2 = Vec::new();
        minecart_geometry(&base, 0.0, &lookup, 0xF0, O, &mut v2, &mut i2);
        assert_eq!(v1.len(), v2.len());
        assert_eq!(i1.len(), i2.len());
    }

    #[test]
    fn minecart_lacet_derive_du_rail_et_de_la_vitesse() {
        use crate::world::vehicle::{RailInfo, RailKind};

        let mut cart = Minecart::new(MinecartKind::Rideable, Vector3::new(0.0, 0.0, 0.0));
        assert_eq!(minecart_yaw(&cart), 0.0);
        cart.velocity = Vector3::new(0.0, 0.0, 0.2);
        assert!((minecart_yaw(&cart) - 90.0).abs() < 1e-4);
        cart.velocity = Vector3::new(-0.2, 0.0, 0.0);
        assert!((minecart_yaw(&cart) - 180.0).abs() < 1e-4);

        let mut cart = Minecart::new(MinecartKind::Rideable, Vector3::new(0.0, 0.0, 0.0));
        cart.rail = Some(RailInfo {
            kind: RailKind::Rail,
            powered: false,
            shape: "ascending_south",
        });
        assert!((minecart_yaw(&cart) - 90.0).abs() < 1e-4);
    }

    #[test]
    fn minecart_tangage_de_rail() {
        use crate::world::vehicle::RailInfo;

        let mut cart = Minecart::new(MinecartKind::Rideable, Vector3::new(0.0, 0.0, 0.0));
        cart.on_rail = true;
        cart.velocity = Vector3::new(0.2, 0.1, 0.0);        let pitch = minecart_pitch(&cart);
        assert!(pitch < 0.0, "montée → avant vers le haut (f3 < 0)");
        cart.velocity.y = -0.1;
        assert!(minecart_pitch(&cart) > 0.0);
        cart.on_rail = false;
        assert_eq!(minecart_pitch(&cart), 0.0);
    }

    #[test]
    fn offsets_de_display_vanilla() {
        assert!(crate::minecraft_data::init());
        let cart = |kind| MinecartRenderData {
            kind,
            entity_id: 0,
            position: [0.0; 3],
            yaw: 0.0,
            pitch: 0.0,
            hurt_time: 0.0,
            hurt_dir: 0,
            damage: 0.0,
            fuse: None,
            lit: false,
        };
        assert_eq!(cart(MinecartKind::Chest).display_offset(), 8);
        assert_eq!(cart(MinecartKind::Hopper).display_offset(), 1);
        assert_eq!(cart(MinecartKind::Tnt).display_offset(), 6);
        assert_eq!(cart(MinecartKind::Rideable).display_block(), None);
        assert!(cart(MinecartKind::Tnt).display_block().is_some());
        // Fourneau allumé : état `lit=true` ( modèle `furnace_on`).
        let mut furnace = Minecart::new(MinecartKind::Furnace, Vector3::new(0.0, 0.0, 0.0));
        assert_eq!(
            crate::world::block::property(furnace_render_state(&furnace), "lit"),
            Some("false")
        );
        furnace.fuel = 3;
        assert_eq!(
            crate::world::block::property(furnace_render_state(&furnace), "lit"),
            Some("true")
        );
    }

    fn furnace_render_state(cart: &Minecart) -> u16 {
        MinecartRenderData::from_minecart(cart)
            .display_state()
            .expect("état de display fourneau")
    }

    /// Le bloc de display est bien ajouté (le wagonnet vide n'a que 5 boîtes).
    #[test]
    fn bloc_de_display_ajoute_des_sommets() {
        if !crate::minecraft_data::init() {
            return;
        }
        let mut data = MinecartRenderData {
            kind: MinecartKind::Tnt,
            entity_id: 0,
            position: [0.0, 0.0, 0.0],
            yaw: 0.0,
            pitch: 0.0,
            hurt_time: 0.0,
            hurt_dir: 0,
            damage: 0.0,
            fuse: None,
            lit: false,
        };
        let lookup = |_: &str| Some(uv());
        let mut v = Vec::new();
        let mut i = Vec::new();
        minecart_geometry(&data, 0.0, &lookup, 0xF0, O, &mut v, &mut i);
        assert!(v.len() > 5 * 24, "cube TNT ajouté");
        // Mèche : la pulsation change l'échelle du bloc.
        let base_len = v.len();
        data.fuse = Some(0);
        v.clear();
        i.clear();
        minecart_geometry(&data, 0.0, &lookup, 0xF0, O, &mut v, &mut i);
        assert_eq!(v.len(), base_len);
        let (min_p, max_p) = bounds(&v, O);
        data.fuse = None;
        v.clear();
        i.clear();
        minecart_geometry(&data, 0.0, &lookup, 0xF0, O, &mut v, &mut i);
        let (min_n, max_n) = bounds(&v, O);
        assert!(max_p[1] - min_p[1] > max_n[1] - min_n[1], "pulsation TNT");
    }

    #[test]
    fn gigue_deterministe_et_bornee() {
        assert_eq!(minecart_jitter(42), minecart_jitter(42));
        assert_ne!(minecart_jitter(42), minecart_jitter(43));
        for id in 0..64 {
            for v in minecart_jitter(id) {
                assert!(v.abs() <= JITTER_SCALE * 0.5 + 1e-9);
            }
        }
        assert_eq!(minecart_jitter(0), minecart_jitter(0));
    }

    #[test]
    fn build_vehicle_geometry_omet_les_textures_absentes() {
        let boat = Boat::new(BoatKind::Oak, Vector3::new(0.0, 0.0, 0.0));
        let cart = Minecart::new(MinecartKind::Rideable, Vector3::new(0.0, 0.0, 0.0));
        let none = |_: &str| None;
        let (v, i) = build_vehicle_geometry(&[boat], &[0xF0], &[cart], &[0xF0], 0.0, &none, O);
        assert!(v.is_empty() && i.is_empty());

        let all = |_: &str| Some(uv());
        let (v, i) = build_vehicle_geometry(
            &[Boat::new(BoatKind::Oak, Vector3::new(0.0, 0.0, 0.0))],
            &[0xF0],
            &[Minecart::new(
                MinecartKind::Rideable,
                Vector3::new(1.0, 0.0, 0.0),
            )],
            &[0xF0],
            0.0,
            &all,
            O,
        );
        assert_eq!(v.len(), 9 * 24 + 5 * 24);
        assert_eq!(i.len(), 9 * 36 + 5 * 36);
    }

    #[test]
    fn determinisme_de_la_geometrie() {
        let data = boat_data(BoatKind::Cherry, 37.0);
        let mut a = Vec::new();
        let mut ai = Vec::new();
        boat_geometry(&data, 0.3, uv(), 0xF0, O, &mut a, &mut ai);
        let mut b = Vec::new();
        let mut bi = Vec::new();
        boat_geometry(&data, 0.3, uv(), 0xF0, O, &mut b, &mut bi);
        assert_eq!(a, b);
        assert_eq!(ai, bi);
    }

    #[test]
    fn secousse_de_degats_incline_le_bateau() {
        let mut data = boat_data(BoatKind::Oak, 0.0);
        let mut v = Vec::new();
        let mut i = Vec::new();
        boat_geometry(&data, 0.0, uv(), 0xF0, O, &mut v, &mut i);
        let (min_a, max_a) = bounds(&v, O);
        data.hurt_time = 10.0;
        data.damage = 40.0;
        data.hurt_dir = 1;
        v.clear();
        i.clear();
        boat_geometry(&data, 0.0, uv(), 0xF0, O, &mut v, &mut i);
        let (min_b, max_b) = bounds(&v, O);
        assert!(
            (max_b[1] - min_b[1]) > (max_a[1] - min_a[1]) + 1e-3,
            "la secousse incline la coque"
        );
    }

    /// Interpolation de rendu des véhicules (`LevelRenderer.renderEntity` :
    /// `Mth.lerp(partial, xOld, getX())`, `Mth.rotLerp(partial, yRotO,
    /// getYRot())`) : la position et le lacet d'un bateau, la position, le
    /// lacet et le tangage d'un wagonnet sont lissés entre deux ticks.
    #[test]
    fn vehicules_interpolent_position_et_rotation() {
        let mut boat = Boat::new(BoatKind::Oak, Vector3::new(0.0, 64.0, 0.0));
        boat.prev_position = Vector3::new(0.0, 64.0, 0.0);
        boat.position = Vector3::new(1.0, 64.0, 0.0);
        boat.prev_yaw = 350.0;
        boat.yaw = 10.0;
        let data = BoatRenderData::from_boat_at(&boat, 0.5);
        assert!((data.position[0] - 0.5).abs() < 1e-6);
        assert!((data.position[1] - 64.0).abs() < 1e-6);
        assert!(
            (crate::render::models::wrap_degrees(data.yaw) - 0.0).abs() < 1e-4,
            "lacet interpolé par le plus court chemin : {}",
            data.yaw
        );
        // `partial = 0` : pose du tick précédent ; `1` : pose courante.
        let before = BoatRenderData::from_boat_at(&boat, 0.0);
        assert_eq!(before.position, [0.0, 64.0, 0.0]);
        assert!((before.yaw - 350.0).abs() < 1e-4);
        let after = BoatRenderData::from_boat_at(&boat, 1.0);
        assert_eq!(after.position, [1.0, 64.0, 0.0]);
        assert_eq!(after.yaw, 10.0);

        let mut cart = Minecart::new(MinecartKind::Rideable, Vector3::new(0.0, 64.0, 0.0));
        cart.prev_position = Vector3::new(0.0, 64.0, 0.0);
        cart.position = Vector3::new(0.0, 64.0, 2.0);
        cart.prev_yaw = 0.0;
        cart.prev_pitch = 0.0;
        cart.on_rail = false;
        // Vitesse +Z : `minecart_yaw` = 90° (atan2(z, x)).
        cart.velocity = Vector3::new(0.0, 0.0, 1.0);
        let half = MinecartRenderData::from_minecart_at(&cart, 0.5);
        assert!((half.position[2] - 1.0).abs() < 1e-6);
        assert!((half.yaw - 45.0).abs() < 1e-3, "yaw = {}", half.yaw);
        let end = MinecartRenderData::from_minecart_at(&cart, 1.0);
        assert!((end.yaw - 90.0).abs() < 1e-3, "yaw = {}", end.yaw);
    }

    /// `Boat::tick` et `Minecart::tick` mémorisent la pose du tick précédent
    /// avant de déplacer le véhicule (sinon l'interpolation resterait figée).
    #[test]
    fn tick_des_vehicules_memorise_la_pose_precedente() {
        use crate::world::world::World;
        let world = World::with_seed(4);
        let mut boat = Boat::new(BoatKind::Oak, Vector3::new(8.5, 100.0, 8.5));
        boat.yaw = 30.0;
        let _ = boat.tick(&world);
        assert_eq!(boat.prev_position, Vector3::new(8.5, 100.0, 8.5));
        assert_eq!(boat.prev_yaw, 30.0);

        let mut cart = Minecart::new(MinecartKind::Rideable, Vector3::new(8.5, 100.0, 8.5));
        cart.velocity = Vector3::new(0.0, 0.0, 0.4);
        let _ = cart.tick(&world);
        assert_eq!(cart.prev_position, Vector3::new(8.5, 100.0, 8.5));
        assert!(cart.prev_yaw.is_finite());
    }
}
