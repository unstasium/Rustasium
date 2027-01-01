// render/entity/leash.rs — Rendu de la laisse (`MobRenderer.renderLeash`).
//
// Portage de `net.minecraft.client.renderer.entity.MobRenderer` 1.20.1 :
//   - `LEASH_RENDER_STEPS = 24` (MobRenderer.java:22) ;
//   - `renderLeash` (l. 49-85) : point d'attache `getLeashOffset(partial)` du
//     mob, point de corde `getRopeHoldPosition(partial)` du support, courbe
//     `addVertexPair` (l. 87-101) ;
//   - `addVertexPair` : `f1 = i / 24`, `y = f1 > 0 ? y·t² : y − y·(1−t)²`,
//     teinte alternée `0.7/1.0` × `(0.5, 0.4, 0.3)`, ruban vertical de 0.025
//     puis retour à largeur nulle (triangle strip double face) ;
//   - nœud (`LeashKnotRenderer` + `LeashKnotModel`) : boîte 6×8×6 px à
//     `(-3,-8,-3)` sur une texture 32×32, position `bloc + (0.5, 0.375, 0.5)`,
//     rendue avec `textures/entity/lead_knot.png`.
//
// `RenderType.leash()` est sans texture (`NO_TEXTURE`) : la couleur vient du
// vertex. Le pass des items du moteur échantillonne toujours une texture ; le
// ruban utilise donc `misc/white` teintée exactement des couleurs Vanilla.
// Le maillage suit `GreedyVertex` (atlas dynamique, lightmap, brouillard),
// comme `render/entity/projectile.rs`.
//
// Écarts documentés :
//   - l'éclairage du support est échantillonné une fois (pas de `LightLayer`
//     séparé) et interpolé le long de la corde ;
//   - le joueur n'a pas de préférence « main gauche » persistée dans le moteur :
//     `getMainArm()` est supposé `RIGHT` (`d0 = -0.22`), comme avant.

use crate::render::atlas_dynamic::UvRect;
use crate::render::entity::projectile::quad_vertex;
use crate::world::chunk::light;
use crate::world::mesher::greedy::GreedyVertex;

/// `MobRenderer.LEASH_RENDER_STEPS`.
pub const LEASH_RENDER_STEPS: usize = 24;
/// `renderLeash` : demi-épaisseur du ruban (`0.025F`).
pub const LEASH_RIBBON_HALF: f32 = 0.025;
/// Texture blanche 1×1 teintée pour le ruban (pas de texture Vanilla).
pub const LEASH_WHITE_TEXTURE: &str = "minecraft_textures_misc_white";
/// `LeashKnotRenderer.KNOT_LOCATION`.
pub const LEASH_KNOT_TEXTURE: &str = "minecraft_textures_entity_lead_knot";

/// Une corde de laisse à rendre.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LeashRenderData {
    /// Point d'attache sur le mob (`Entity.getLeashOffset` en monde).
    pub attached: [f32; 3],
    /// Point de corde du support (`getRopeHoldPosition`).
    pub holder: [f32; 3],
    /// Le support est un nœud de clôture (dessine `lead_knot.png`).
    pub knot: bool,
    /// Lightmap packée à l'entité / au support.
    pub light_attached: u8,
    pub light_holder: u8,
}

// ────────────────────── Calculs Vanilla des points de corde ─────────────────

/// `Vec3.xRot(angle)` (JOML/Minecraft, angle en degrés) : rotation autour de X.
pub fn vec_x_rot(v: [f32; 3], deg: f32) -> [f32; 3] {
    let (s, c) = deg.to_radians().sin_cos();
    [v[0], v[1] * c + v[2] * s, v[2] * c - v[1] * s]
}

/// `Vec3.yRot(angle)` (angle en degrés) : rotation autour de Y.
pub fn vec_y_rot(v: [f32; 3], deg: f32) -> [f32; 3] {
    let (s, c) = deg.to_radians().sin_cos();
    [v[0] * c + v[2] * s, v[1], v[2] * c - v[0] * s]
}

/// `Vec3.zRot(angle)` (angle en degrés) : rotation autour de Z.
pub fn vec_z_rot(v: [f32; 3], deg: f32) -> [f32; 3] {
    let (s, c) = deg.to_radians().sin_cos();
    [v[0] * c + v[1] * s, v[1] * c - v[0] * s, v[2]]
}

fn lerp3(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    [
        a[0] + (b[0] - a[0]) * t,
        a[1] + (b[1] - a[1]) * t,
        a[2] + (b[2] - a[2]) * t,
    ]
}

fn lerp_angle_deg(a: f32, b: f32, t: f32) -> f32 {
    crate::render::models::lerp_render_yaw(a, b, t)
}

fn add3(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

/// `MobRenderer.renderLeash` (l. 51-61) : point d'attache d'un mob, offset
/// local `getLeashOffset(partial)` tourné par `yBodyRot` interpolé et ajouté à
/// la position interpolée (`Mth.lerp(partial, xo, getX())`).
///
/// `body_yaw` est le lacet Java du corps (0 = +Z, 90 = −X), comme `Mob.yaw`.
pub fn mob_leash_attach(
    offset: [f32; 3],
    prev_position: [f32; 3],
    position: [f32; 3],
    prev_body_yaw: f32,
    body_yaw: f32,
    partial: f32,
) -> [f32; 3] {
    let a = partial.clamp(0.0, 1.0);
    let body = lerp_angle_deg(prev_body_yaw, body_yaw, a);
    // Java : `d0 = lerp(yBodyRotO, yBodyRot) * rad + PI/2`,
    // `d1 = cos(d0) * z + sin(d0) * x`, `d2 = sin(d0) * z - cos(d0) * x`.
    let d0 = body.to_radians() + std::f32::consts::FRAC_PI_2;
    let (s, c) = d0.sin_cos();
    let d1 = c * offset[2] + s * offset[0];
    let d2 = s * offset[2] - c * offset[0];
    let p = lerp3(prev_position, position, a);
    [p[0] + d1, p[1] + offset[1], p[2] + d2]
}

/// `AbstractVillager.getRopeHoldPosition(partial)` : point de corde d'un
/// support mobile villageois (`(0, bbHeight − 1, 0.2)` tourné par `yBodyRot`
/// interpolé).
pub fn villager_rope_hold(
    prev_position: [f32; 3],
    position: [f32; 3],
    prev_body_yaw: f32,
    body_yaw: f32,
    height: f32,
    partial: f32,
) -> [f32; 3] {
    let a = partial.clamp(0.0, 1.0);
    let body = lerp_angle_deg(prev_body_yaw, body_yaw, a);
    let p = lerp3(prev_position, position, a);
    let v = vec_y_rot([0.0, height - 1.0, 0.2], -body);
    add3(p, v)
}

/// Entrées de `Player.getRopeHoldPosition(partial)` / `LocalPlayer`.
///
/// Les lacets sont dans la convention du moteur (`0 = +X`, `90 = +Z`) : la
/// conversion Vanilla (`−90°`) est faite dans la fonction, comme le reste du
/// rendu (`body_yaw − 90`). `yaw`/`prev_yaw` sont ceux de la caméra (vue),
/// `body_yaw`/`prev_body_yaw` ceux du corps.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PlayerRopeInput {
    pub prev_position: [f32; 3],
    pub position: [f32; 3],
    pub prev_yaw: f32,
    pub yaw: f32,
    pub prev_pitch: f32,
    pub pitch: f32,
    pub prev_body_yaw: f32,
    pub body_yaw: f32,
    /// Hauteur d'AABB de la pose (`getBoundingBox().getYsize()`).
    pub height: f32,
    /// `getEyeHeight()` de la pose.
    pub eye_height: f32,
    pub crouching: bool,
    pub visually_swimming: bool,
    pub fall_flying: bool,
    pub auto_spin_attack: bool,
    pub velocity: [f32; 3],
    pub first_person: bool,
    pub partial: f32,
}

/// `Player.getRopeHoldPosition(partial)` (l. 1961-1980) avec la branche
/// `LocalPlayer` en première personne (l. 1039-1048) et le vol plané / la
/// nage visuelle / la riptide.
pub fn player_rope_hold(input: &PlayerRopeInput) -> [f32; 3] {
    let p = input.partial;
    let a = p.clamp(0.0, 1.0);
    // Java : `d0 = 0.22 * (getMainArm() == RIGHT ? -1 : 1)`.
    let d0 = -0.22f32;
    // `Mth.lerp(p * 0.5F, getXRot(), xRotO)` (tangage : courant → précédent).
    let f_half = input.pitch + (input.prev_pitch - input.pitch) * (p * 0.5);
    // `Mth.lerp(p, yRotO, getYRot())` pour la vue, `yBodyRot` pour le corps.
    let view_yaw = lerp_angle_deg(input.prev_yaw, input.yaw, a) - 90.0;
    let body_yaw = lerp_angle_deg(input.prev_body_yaw, input.body_yaw, a) - 90.0;
    let pos = lerp3(input.prev_position, input.position, a);
    if input.first_person {
        // `LocalPlayer.getRopeHoldPosition` :
        // `d0 = RIGHT ? -1 : 1`, `Vec3(0.39*d0, -0.6, 0.3).xRot(-f1).yRot(-f)`
        // où `f = lerp(p*0.5, getYRot(), yRotO)`, `f1 = lerp(p*0.5, xRot, xRotO)`.
        let yaw_cur = input.yaw - 90.0;
        let yaw_prev = input.prev_yaw - 90.0;
        let f = yaw_cur + (yaw_prev - yaw_cur) * (p * 0.5);
        let v = vec_x_rot([0.39 * d0, -0.6, 0.3], -f_half);
        let v = vec_y_rot(v, -f);
        let eye = [pos[0], pos[1] + input.eye_height, pos[2]];
        return add3(eye, v);
    }
    if !input.fall_flying && !input.auto_spin_attack {
        if input.visually_swimming {
            let v = vec_x_rot([d0, 0.2, -0.15], -f_half);
            let v = vec_y_rot(v, -body_yaw);
            return add3(pos, v);
        }
        let d5 = input.height - 1.0;
        let d6 = if input.crouching { -0.2 } else { 0.07 };
        let v = vec_y_rot([d0, d5, d6], -body_yaw);
        return add3(pos, v);
    }
    // Vol plané / riptide : `getViewVector(partial)` + `deltaMovement`.
    let view_pitch = input.prev_pitch + (input.pitch - input.prev_pitch) * a;
    let pr = view_pitch.to_radians();
    let yr = -view_yaw.to_radians();
    let (sy, cy) = yr.sin_cos();
    let (sp, cp) = pr.sin_cos();
    let view = [sy * cp, -sp, cy * cp];
    let delta = input.velocity;
    let d1 = delta[0] * delta[0] + delta[2] * delta[2];
    let d2 = view[0] * view[0] + view[2] * view[2];
    let f2 = if d1 > 0.0 && d2 > 0.0 {
        let d3 = (delta[0] * view[0] + delta[2] * view[2]) / (d1 * d2).sqrt();
        let d4 = delta[0] * view[2] - delta[2] * view[0];
        let sign = if d4 > 0.0 {
            1.0
        } else if d4 < 0.0 {
            -1.0
        } else {
            0.0
        };
        sign * d3.clamp(-1.0, 1.0).acos().to_degrees()
    } else {
        0.0
    };
    let v = vec_z_rot([d0, -0.11, 0.85], -f2);
    let v = vec_x_rot(v, -f_half);
    let v = vec_y_rot(v, -body_yaw);
    add3(pos, v)
}

/// Courbe Vanilla de `addVertexPair` (sans le ruban), `steps + 1` points.
pub fn leash_curve(start: [f32; 3], end: [f32; 3], steps: usize) -> Vec<[f32; 3]> {
    let f = [end[0] - start[0], end[1] - start[1], end[2] - start[2]];
    let mut points = Vec::with_capacity(steps + 1);
    for i in 0..=steps {
        let t = i as f32 / steps as f32;
        let y = if f[1] > 0.0 {
            start[1] + f[1] * t * t
        } else {
            start[1] + f[1] - f[1] * (1.0 - t) * (1.0 - t)
        };
        points.push([start[0] + f[0] * t, y, start[2] + f[2] * t]);
    }
    points
}

/// Construit la géométrie des cordes et des nœuds.
pub fn build_leash_geometry(
    leashes: &[LeashRenderData],
    lookup: &dyn Fn(&str) -> Option<UvRect>,
    origin: [f32; 3],
) -> (Vec<GreedyVertex>, Vec<u32>) {
    let mut vertices = Vec::new();
    let mut indices = Vec::new();
    // Aucune laisse : ne pas résoudre les textures (les tests de la frame
    // projectiles vérifient la liste exacte des textures demandées).
    if leashes.is_empty() {
        return (vertices, indices);
    }
    let white = lookup(LEASH_WHITE_TEXTURE);
    let knot_uv = lookup(LEASH_KNOT_TEXTURE);
    for rope in leashes {
        if let Some(uv) = white {
            append_rope(&mut vertices, &mut indices, rope, uv, origin);
        }
        if rope.knot {
            if let Some(uv) = knot_uv {
                let center = [rope.holder[0], rope.holder[1] - 0.2, rope.holder[2]];
                append_knot(
                    &mut vertices,
                    &mut indices,
                    center,
                    uv,
                    rope.light_holder,
                    origin,
                );
            }
        }
    }
    (vertices, indices)
}

fn append_rope(
    vertices: &mut Vec<GreedyVertex>,
    indices: &mut Vec<u32>,
    rope: &LeashRenderData,
    uv: UvRect,
    origin: [f32; 3],
) {
    let start = rope.attached;
    let end = rope.holder;
    let f = [end[0] - start[0], end[1] - start[1], end[2] - start[2]];
    let inv = 1.0 / (f[0] * f[0] + f[2] * f[2]).sqrt().max(1.0e-6);
    let nx = f[2] * inv * LEASH_RIBBON_HALF / 2.0;
    let nz = f[0] * inv * LEASH_RIBBON_HALF / 2.0;
    let points = leash_curve(start, end, LEASH_RENDER_STEPS);

    // Deux passes comme les deux boucles de `renderLeash` : la première
    // (largeur 0.025) puis le retour (largeur 0) ferment le ruban.
    for pass in 0..2 {
        let width = if pass == 0 { LEASH_RIBBON_HALF } else { 0.0 };
        let mut prev: Option<[u32; 2]> = None;
        // Java : première boucle `i1 = 0..=24`, seconde `j1 = 24..=0`.
        for k in 0..points.len() {
            let i = if pass == 0 { k } else { points.len() - 1 - k };
            let p = &points[i];
            let f1 = if i % 2 == pass { 0.7 } else { 1.0 };
            let tint = [0.5 * f1, 0.4 * f1, 0.3 * f1];
            let light = lerp_light(rope.light_attached, rope.light_holder, i as f32 / 24.0);
            let a = [p[0] - nx, p[1] + width, p[2] + nz];
            let b = [
                p[0] + nx,
                p[1] + LEASH_RIBBON_HALF - width,
                p[2] - nz,
            ];
            let base = vertices.len() as u32;
            // Ordre du triangle strip : `a` puis `b` à chaque pas. La seconde
            // passe parcourt les points à l'envers (`for j1 = 24; j1 >= 0`).
            vertices.push(quad_vertex(origin, a, [0.5, 0.5], uv, tint, light, 5));
            vertices.push(quad_vertex(origin, b, [0.5, 0.5], uv, tint, light, 5));
            if let Some([pa, pb]) = prev {
                indices.extend_from_slice(&[pa, pb, base + 1, pa, base + 1, base]);
            }
            prev = Some([base, base + 1]);
        }
    }
}

/// `LeashKnotModel` : `addBox(-3,-8,-3, 6,8,6)` à `texOffs(0,0)` sur 32×32,
/// puis `scale(-1,-1,1)` → boîte `(-0.1875..0.1875, 0..0.5)` autour du centre.
fn append_knot(
    vertices: &mut Vec<GreedyVertex>,
    indices: &mut Vec<u32>,
    center: [f32; 3],
    uv: UvRect,
    light: u8,
    origin: [f32; 3],
) {
    let h = 0.1875;
    let top = center[1] + 0.5;
    let bot = center[1];
    let (x0, x1, z0, z1) = (center[0] - h, center[0] + h, center[2] - h, center[2] + h);
    // UV du cube `CubeListBuilder` (texture 32×32) : u/d = 6 px, w = 6, h = 8.
    let face_uv = |u: f32, v: f32, w: f32, h: f32| UvRect {
        u_min: uv.u_min + (uv.u_max - uv.u_min) * (u / 32.0),
        v_min: uv.v_min + (uv.v_max - uv.v_min) * (v / 32.0),
        u_max: uv.u_min + (uv.u_max - uv.u_min) * ((u + w) / 32.0),
        v_max: uv.v_min + (uv.v_max - uv.v_min) * ((v + h) / 32.0),
    };
    let quads: [([ [f32; 3]; 4 ], UvRect); 6] = [
        // ouest (x−), nord (z−), est (x+), sud (z+), haut (y+), bas (y−)
        (
            [[x0, bot, z1], [x0, bot, z0], [x0, top, z0], [x0, top, z1]],
            face_uv(0.0, 6.0, 6.0, 8.0),
        ),
        (
            [[x1, bot, z0], [x0, bot, z0], [x0, top, z0], [x1, top, z0]],
            face_uv(6.0, 6.0, 6.0, 8.0),
        ),
        (
            [[x1, bot, z0], [x1, bot, z1], [x1, top, z1], [x1, top, z0]],
            face_uv(12.0, 6.0, 6.0, 8.0),
        ),
        (
            [[x0, bot, z1], [x1, bot, z1], [x1, top, z1], [x0, top, z1]],
            face_uv(18.0, 6.0, 6.0, 8.0),
        ),
        (
            [[x0, top, z1], [x1, top, z1], [x1, top, z0], [x0, top, z0]],
            face_uv(6.0, 0.0, 6.0, 6.0),
        ),
        (
            [[x0, bot, z0], [x1, bot, z0], [x1, bot, z1], [x0, bot, z1]],
            face_uv(12.0, 0.0, 6.0, 6.0),
        ),
    ];
    for (corners, face) in quads {
        let base = vertices.len() as u32;
        let uvs = [[0.0, 1.0], [1.0, 1.0], [1.0, 0.0], [0.0, 0.0]];
        for k in 0..4 {
            vertices.push(quad_vertex(
                origin,
                corners[k],
                uvs[k],
                face,
                1.0,
                light,
                5,
            ));
        }
        indices.extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
    }
}

/// Interpole deux lightmaps packées (`sky << 4 | block`) composante par
/// composante, comme les deux `Mth.lerp` de `addVertexPair`.
fn lerp_light(a: u8, b: u8, t: f32) -> u8 {
    let lerp = |x: u8, y: u8| {
        (x as f32 + (y as f32 - x as f32) * t).round().clamp(0.0, 15.0) as u8
    };
    let sky = lerp((a >> 4) & 0xF, (b >> 4) & 0xF) << 4;
    let block = lerp(a & 0xF, b & 0xF);
    sky | block
}

/// Lightmap pleine (utilisé quand aucune lumière n'est fournie).
pub const FULL_LIGHT: u8 = light::FULL_SKY;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rotations_vec3_vanilla() {
        // `Vec3.yRot(-90°)` : (x, y, z) → (-z, y, x).
        let r = vec_y_rot([1.0, 2.0, 3.0], -90.0);
        assert!((r[0] + 3.0).abs() < 1e-5, "{r:?}");
        assert!((r[1] - 2.0).abs() < 1e-5);
        assert!((r[2] - 1.0).abs() < 1e-5);
        // `Vec3.xRot(-90°)` : (x, y, z) → (x, -z, y).
        let r = vec_x_rot([1.0, 2.0, 3.0], -90.0);
        assert!((r[1] + 3.0).abs() < 1e-5, "{r:?}");
        assert!((r[2] - 2.0).abs() < 1e-5);
        // `Vec3.zRot(-90°)` : (x, y, z) → (-y, x, z).
        let r = vec_z_rot([1.0, 2.0, 3.0], -90.0);
        assert!((r[0] + 2.0).abs() < 1e-5, "{r:?}");
        assert!((r[1] - 1.0).abs() < 1e-5);
    }

    #[test]
    fn attache_mob_tourne_par_y_body_rot_et_interpole() {
        let off = [0.0, 1.0, 2.0];
        // yaw 0 (regarde +Z) : offset devant (+Z).
        let p = mob_leash_attach(off, [0.0; 3], [0.0; 3], 0.0, 0.0, 0.0);
        assert!((p[0]).abs() < 1e-5 && (p[1] - 1.0).abs() < 1e-5 && (p[2] - 2.0).abs() < 1e-5, "{p:?}");
        // yaw 90 (regarde -X) : offset devant = -X (et non +X).
        let p = mob_leash_attach(off, [0.0; 3], [0.0; 3], 90.0, 90.0, 0.0);
        assert!((p[0] + 2.0).abs() < 1e-5 && p[2].abs() < 1e-5, "{p:?}");
        // Interpolation position + yaw (0 → 90, moitié = 45°).
        let p = mob_leash_attach(
            off,
            [0.0, 0.0, 0.0],
            [4.0, 2.0, 0.0],
            0.0,
            90.0,
            0.5,
        );
        let d = 2.0 * std::f32::consts::FRAC_1_SQRT_2;
        assert!((p[0] - (2.0 - d)).abs() < 1e-4, "{p:?}");
        assert!((p[1] - 2.0).abs() < 1e-5);
        assert!((p[2] - d).abs() < 1e-4);
    }

    #[test]
    fn rope_hold_villageois_et_joueur_vanilla() {
        // Villageois yaw 90 : (0, h-1, 0.2).yRot(-90°) = (-0.2, h-1, 0).
        let p = villager_rope_hold(
            [0.0; 3],
            [1.0, 2.0, 3.0],
            90.0,
            90.0,
            2.0,
            1.0,
        );
        assert!((p[0] - (1.0 - 0.2)).abs() < 1e-5, "{p:?}");
        assert!((p[1] - 3.0).abs() < 1e-5);
        assert!((p[2] - 3.0).abs() < 1e-5);
        // Joueur debout main droite, body yaw Rust 90 (= Java 0, +Z) et
        // yaw caméra 90 : offset (d0=-0.22, d5=0.8, d6=0.07) yRot(0).
        let base = PlayerRopeInput {
            prev_position: [0.0; 3],
            position: [0.0; 3],
            prev_yaw: 90.0,
            yaw: 90.0,
            prev_pitch: 0.0,
            pitch: 0.0,
            prev_body_yaw: 90.0,
            body_yaw: 90.0,
            height: 1.8,
            eye_height: 1.62,
            crouching: false,
            visually_swimming: false,
            fall_flying: false,
            auto_spin_attack: false,
            velocity: [0.0; 3],
            first_person: false,
            partial: 0.0,
        };
        let p = player_rope_hold(&base);
        assert!((p[0] + 0.22).abs() < 1e-5, "{p:?}");
        assert!((p[1] - 0.8).abs() < 1e-5);
        assert!((p[2] - 0.07).abs() < 1e-5);
        // Body yaw Rust 180 (= Java 90, regarde -X) : droite = -Z.
        let rot = PlayerRopeInput {
            body_yaw: 180.0,
            prev_body_yaw: 180.0,
            ..base
        };
        let p = player_rope_hold(&rot);
        // (d0, 0.8, d6).yRot(-90°) = (−d6, 0.8, d0) = (−0.07, 0.8, −0.22).
        assert!((p[0] + 0.07).abs() < 1e-5, "{p:?}");
        assert!((p[2] + 0.22).abs() < 1e-5);
        // Nage visuelle : (d0, 0.2, -0.15).yRot(-90°) = (-0.15, 0.2, -d0?).
        let swim = PlayerRopeInput {
            prev_body_yaw: 180.0,
            body_yaw: 180.0,
            visually_swimming: true,
            ..base
        };
        let p = player_rope_hold(&swim);
        // yRot(-90°): x' = z*(-1) = 0.15 ; z' = -x*(-1)? calcul direct :
        // x' = x*0 + z*(-1) = 0.15, z' = z*0 - x*(-1) = -0.22.
        assert!((p[0] - 0.15).abs() < 1e-5, "{p:?}");
        assert!((p[1] - 0.2).abs() < 1e-5);
        assert!((p[2] + 0.22).abs() < 1e-5);
    }

    #[test]
    fn curve_matches_add_vertex_pair() {
        let start = [1.0, 2.0, 3.0];
        let end = [13.0, 6.0, -9.0];
        let pts = leash_curve(start, end, 24);
        assert_eq!(pts.len(), 25);
        assert_eq!(pts[0], start);
        assert!((pts[24][0] - end[0]).abs() < 1e-5);
        assert!((pts[24][1] - end[1]).abs() < 1e-5);
        assert!((pts[24][2] - end[2]).abs() < 1e-5);
        // f1 = 4 > 0 : y(t) = 2 + 4·t².
        assert!((pts[12][1] - (2.0 + 4.0 * 0.25)).abs() < 1e-5);
        // x/z linéaires.
        assert!((pts[12][0] - 7.0).abs() < 1e-5);
        assert!((pts[12][2] + 3.0).abs() < 1e-5);
    }

    #[test]
    fn curve_negative_y_uses_quadratic_falloff() {
        let start = [0.0, 10.0, 0.0];
        let end = [0.0, 6.0, 0.0];
        let pts = leash_curve(start, end, 24);
        // y(t) = 10 − 4 + 4·(1−t)² = 6 + 4(1−t)² ; à t=1/2 → 7.
        assert!((pts[12][1] - 7.0).abs() < 1e-5);
        assert!((pts[0][1] - 10.0).abs() < 1e-5);
        assert!((pts[24][1] - 6.0).abs() < 1e-5);
    }

    #[test]
    fn light_interpolation_is_componentwise() {
        assert_eq!(lerp_light(0xF0, 0x0F, 0.0), 0xF0);
        assert_eq!(lerp_light(0xF0, 0x0F, 1.0), 0x0F);
        assert_eq!(lerp_light(0x00, 0xFF, 0.5), 0x88);
    }

    #[test]
    fn geometry_is_deterministic_and_non_empty() {
        let uv = UvRect {
            u_min: 0.0,
            v_min: 0.0,
            u_max: 1.0,
            v_max: 1.0,
        };
        let lookup = |_key: &str| Some(uv);
        let ropes = [LeashRenderData {
            attached: [0.0, 1.0, 0.0],
            holder: [3.0, 2.0, 1.0],
            knot: true,
            light_attached: 0xF0,
            light_holder: 0x0F,
        }];
        let (v1, i1) = build_leash_geometry(&ropes, &lookup, [0.0; 3]);
        let (v2, i2) = build_leash_geometry(&ropes, &lookup, [0.0; 3]);
        assert_eq!(v1, v2);
        assert_eq!(i1, i2);
        assert!(!v1.is_empty() && !i1.is_empty());
    }
}
