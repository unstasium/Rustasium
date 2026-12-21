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
//   - les positions des mobs ne sont pas interpolées (le registre ne conserve
//     pas la position du tick précédent) ; `partial` sert au point de corde du
//     joueur ;
//   - l'éclairage du support est échantillonné une fois (pas de `LightLayer`
//     séparé) et interpolé le long de la corde.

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
