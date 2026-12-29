// render/destroy.rs - Overlay de progression de minage Vanilla (destroy_stage_0..9)
//
// Vanilla (`LevelRenderer.renderBreakingTexture`, `MultiPlayerGameMode.getDestroyStage`)
// tesselate le modèle visuel du blockstate avec la texture de fissures du stade
// courant (`RenderType.crumbling`) ; on ajoute un gonflement de 0.002 en plus du
// `polygonOffset(-1, -10)` Vanilla. Ce module contient tout ce qui est
// indépendant du GPU :
//   - l'assemblage de l'atlas 160x16 (10 tuiles 16x16 côte à côte) ;
//   - la géométrie monde des faces du modèle (repli collision/cube) ;
//   - le calcul pur du stade depuis la progression de minage ;
//   - la clé (position, ID) qui décide du ré-upload du vertex buffer.
use image::RgbaImage;
use std::path::Path;

/// Nombre de stades de destruction Vanilla (`destroy_stage_0` … `destroy_stage_9`).
pub const DESTROY_STAGE_COUNT: u32 = 10;

/// Taille d'une tuile de fissures (textures Vanilla 16x16).
pub const DESTROY_TILE: u32 = 16;

/// Atlas des fissures : les 10 tuiles 16x16 côte à côte (160x16).
pub const DESTROY_ATLAS_WIDTH: u32 = DESTROY_STAGE_COUNT * DESTROY_TILE;
pub const DESTROY_ATLAS_HEIGHT: u32 = DESTROY_TILE;

/// Gonflement de l'overlay du bloc miné (`+0.002` par axe) pour éviter le
/// z-fighting avec la surface du bloc, en complément du `polygonOffset(-1,-10)`
/// Vanilla de `RenderType.crumbling` (même epsilon que le contour).
pub const DESTROY_INFLATE: f32 = 0.002;

/// Sommet de l'overlay : position **monde** + UV 0..1 sur la face.
#[repr(C)]
#[derive(Copy, Clone, Debug, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct DestroyVertex {
    pub position: [f32; 3], // offset 0  — position monde
    pub uv: [f32; 2],       // offset 12 — UV decal locale au bloc (répétée)
}

impl DestroyVertex {
    /// Disposition des attributs — `offset_of!` garantit que le layout décrit
    /// est bien celui de la struct.
    pub fn desc() -> wgpu::VertexBufferLayout<'static> {
        wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<DestroyVertex>() as wgpu::BufferAddress,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &[
                wgpu::VertexAttribute {
                    offset: std::mem::offset_of!(DestroyVertex, position) as wgpu::BufferAddress,
                    shader_location: 0,
                    format: wgpu::VertexFormat::Float32x3,
                },
                wgpu::VertexAttribute {
                    offset: std::mem::offset_of!(DestroyVertex, uv) as wgpu::BufferAddress,
                    shader_location: 1,
                    format: wgpu::VertexFormat::Float32x2,
                },
            ],
        }
    }
}

/// Uniform de l'overlay : MVP caméra + `uv_min` (bord gauche du stade dans
/// l'atlas). Aligné à 16 octets → 80 octets, identique au struct WGSL de
/// `destroy.wgsl`.
#[repr(C, align(16))]
#[derive(Copy, Clone, bytemuck::Pod, bytemuck::Zeroable)]
pub struct DestroyUniforms {
    pub mvp: [[f32; 4]; 4],
    pub uv_min: [f32; 2],
    pub _pad: [f32; 2],
}

/// Stade de destruction pour une progression de minage (`0.0` = aucun overlay).
///
/// Vanilla (`MultiPlayerGameMode.getDestroyStage`) : `stage = floor(progress * 10)`
/// écrêté à `0..=9`. `progress <= 0` (ou NaN) → aucun stade.
pub fn destroy_stage(progress: f32) -> Option<u32> {
    if !(progress > 0.0) {
        return None; // ≤ 0 ou NaN : pas d'overlay
    }
    let stage = (progress * DESTROY_STAGE_COUNT as f32)
        .floor()
        .clamp(0.0, (DESTROY_STAGE_COUNT - 1) as f32);
    Some(stage as u32)
}

/// Bord gauche (u) du stade dans l'atlas 160x16 : `stage / 10`.
pub fn destroy_uv_min(stage: u32) -> f32 {
    stage.min(DESTROY_STAGE_COUNT - 1) as f32 / DESTROY_STAGE_COUNT as f32
}

/// Clé de la géométrie de l'overlay : `Some((position, block_id))` si l'overlay
/// doit être dessiné, `None` sinon (cible absente ou progression nulle).
///
/// Le vertex buffer n'est réécrit que lorsque cette clé change : le stade, lui,
/// ne modifie pas la géométrie (il vit dans l'UBO).
pub fn destroy_geometry_key(
    target: Option<(i32, i32, i32, u16)>,
    progress: f32,
) -> Option<((i32, i32, i32), u16)> {
    match (target, destroy_stage(progress)) {
        (Some((x, y, z, id)), Some(_)) => Some(((x, y, z), id)),
        _ => None,
    }
}

/// Sommets de l'overlay de minage d'un bloc, en **coordonnées monde**.
///
/// Vanilla (`BlockRenderDispatcher.renderBreakingTexture`) tesselate le
/// **modèle visuel** du blockstate (`getBlockModel`), pas sa boîte de
/// collision. On utilise donc les boîtes d'éléments du modèle résolu
/// (`minecraft_data`/`block_model::block_model`, unités 0..16) et leurs faces
/// déclarées, gonflées de [`DESTROY_INFLATE`] le long de la normale. Repli sur
/// les boîtes de collision (puis le cube plein) quand le bloc est un cube plein
/// (pas de modèle résolu : greedy meshing) ou que le modèle est vide.
///
/// Limite connue : `destroy_vertices` ne reçoit que l'**ID** de bloc (pas
/// l'état), donc le modèle utilisé est celui du bloc (variante par défaut) ;
/// les variantes d'état (orientation d'escalier, `layers` de neige…) ne sont
/// pas distinguées ici.
///
/// **4 sommets par quad** (6 quads = **24 sommets par cube**) : cube → 24,
/// dalle → 24, escalier (2 boîtes) → 48. UV = projection « decal » Vanilla
/// (`SheetedDecalTextureGenerator`) : coordonnées locales du bloc (0..1), la
/// texture se répétant tous les 1 bloc (voir `decal_uv`, `fract` côté WGSL).
pub fn destroy_vertices(block_id: u16, block_pos: (i32, i32, i32)) -> Vec<DestroyVertex> {
    let mut out = Vec::new();
    if let Some(model) = crate::world::block_model::block_model(block_id) {
        for b in &model.boxes {
            push_model_box(b, block_pos, &mut out);
        }
        if !out.is_empty() {
            return out;
        }
    }

    let boxes = crate::physics::collision::block_collision_boxes(block_id);
    out.reserve(boxes.len().max(1) * 24);
    if boxes.is_empty() {
        push_box_quads(&[0.0, 0.0, 0.0, 1.0, 1.0, 1.0], block_pos, &mut out);
    } else {
        for b in boxes {
            push_box_quads(b, block_pos, &mut out);
        }
    }
    out
}

/// Indices des quads pour `vertex_count` sommets (4 sommets par quad) :
/// deux triangles `0-1-2` et `0-2-3` par quad, soit 6 indices par quad
/// (24 sommets → 36 indices).
pub fn destroy_indices(vertex_count: usize) -> Vec<u32> {
    let quads = vertex_count / 4;
    let mut out = Vec::with_capacity(quads * 6);
    for q in 0..quads {
        let base = (q * 4) as u32;
        out.extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
    }
    out
}

/// Coins (CCW vue de l'extérieur) de la face `dir` d'une boîte de modèle en
/// unités 0..16. Même ordre/table que `mesher::models::box_face_corners`.
fn box_face_corners(from: [f32; 3], to: [f32; 3], dir: u8) -> [[f32; 3]; 4] {
    let (fx, fy, fz) = (from[0], from[1], from[2]);
    let (tx, ty, tz) = (to[0], to[1], to[2]);
    match dir {
        0 => [[tx, fy, fz], [fx, fy, fz], [fx, ty, fz], [tx, ty, fz]], // North
        1 => [[fx, fy, tz], [tx, fy, tz], [tx, ty, tz], [fx, ty, tz]], // South
        2 => [[fx, fy, fz], [fx, fy, tz], [fx, ty, tz], [fx, ty, fz]], // West
        3 => [[tx, fy, tz], [tx, fy, fz], [tx, ty, fz], [tx, ty, tz]], // East
        4 => [[fx, fy, fz], [tx, fy, fz], [tx, fy, tz], [fx, fy, tz]], // Down
        _ => [[fx, ty, tz], [tx, ty, tz], [tx, ty, fz], [fx, ty, fz]], // Up
    }
}

/// Rotation d'un élément de modèle (axe X/Y/Z, rescale optionnel), identique à
/// `mesher::models::apply_rotation`.
fn apply_model_rotation(p: [f32; 3], rot: &crate::world::block_model::ModelRotation) -> [f32; 3] {
    let o = rot.origin;
    let mut v = [p[0] - o[0], p[1] - o[1], p[2] - o[2]];
    let a = rot.angle.to_radians();
    let (s, c) = a.sin_cos();
    if rot.rescale {
        let f = 1.0 / c.abs().max(1e-4);
        v = [v[0] * f, v[1] * f, v[2] * f];
    }
    let r = match rot.axis {
        0 => [v[0], v[1] * c - v[2] * s, v[1] * s + v[2] * c], // X
        2 => [v[0] * c - v[1] * s, v[0] * s + v[1] * c, v[2]], // Z
        _ => [v[0] * c + v[2] * s, v[1], -v[0] * s + v[2] * c], // Y
    };
    [r[0] + o[0], r[1] + o[1], r[2] + o[2]]
}

/// Normale (non normalisée) d'un quad CCW, produit des diagonales.
fn quad_normal(p: &[[f32; 3]; 4]) -> [f32; 3] {
    let d1 = [p[2][0] - p[0][0], p[2][1] - p[0][1], p[2][2] - p[0][2]];
    let d2 = [p[3][0] - p[1][0], p[3][1] - p[1][1], p[3][2] - p[1][2]];
    [
        d1[1] * d2[2] - d1[2] * d2[1],
        d1[2] * d2[0] - d1[0] * d2[2],
        d1[0] * d2[1] - d1[1] * d2[0],
    ]
}

/// Direction cardinale (index `Face`, North=0…) la plus proche d'une normale,
/// comme `Direction.getNearest` (`SheetedDecalTextureGenerator`).
fn dir_of_normal(v: [f32; 3]) -> u8 {
    let (ax, ay, az) = (v[0].abs(), v[1].abs(), v[2].abs());
    if ax >= ay && ax >= az {
        if v[0] > 0.0 {
            3
        } else {
            2
        }
    } else if ay >= az {
        if v[1] > 0.0 {
            5
        } else {
            4
        }
    } else if v[2] > 0.0 {
        1
    } else {
        0
    }
}

/// UV « decal » Vanilla d'un sommet local (0..1), projeté sur la face `dir`.
///
/// `SheetedDecalTextureGenerator.endVertex` : inverse de la pose du bloc,
/// `rotateY(π)`, `rotateX(−π/2)`, puis `rotate(direction.getRotation())`,
/// enfin `(-x, -y)`. Les rotations JOML `rotationXYZ` se composent
/// `Rz·Ry·Rx` ; on obtient exactement :
///   - Up    → (x, z)
///   - Down  → (x, −z)
///   - North → (−x, y)
///   - South → (x, −y)
///   - West  → (y, x)
///   - East  → (−y, −x)
///
/// La texture 16×16 se répète chaque bloc : côté WGSL, `fract` replie l'UV dans
/// la tuile du stade (équivalent du `GL_REPEAT` Vanilla).
fn decal_uv(dir: u8, local: [f32; 3]) -> [f32; 2] {
    let (x, y, z) = (local[0], local[1], local[2]);
    match dir {
        0 => [-x, y],  // North (-Z)
        1 => [x, -y],  // South (+Z)
        2 => [y, x],   // West (-X)
        3 => [-y, -x], // East (+X)
        4 => [x, -z],  // Down (-Y)
        _ => [x, z],   // Up (+Y)
    }
}

/// Émet les faces déclarées d'une boîte de modèle (unités 0..16), rotation
/// d'élément comprise, gonflées de [`DESTROY_INFLATE`] le long de leur normale.
fn push_model_box(
    b: &crate::world::block_model::ModelBox,
    block_pos: (i32, i32, i32),
    out: &mut Vec<DestroyVertex>,
) {
    let (bx, by, bz) = (block_pos.0 as f32, block_pos.1 as f32, block_pos.2 as f32);
    for face in &b.faces {
        let mut corners = box_face_corners(b.from, b.to, face.dir);
        if let Some(rot) = &b.rotation {
            for c in corners.iter_mut() {
                *c = apply_model_rotation(*c, rot);
            }
        }
        let n = quad_normal(&corners);
        let len = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
        let normal = if len > 1e-9 {
            [n[0] / len, n[1] / len, n[2] / len]
        } else {
            [0.0, 1.0, 0.0]
        };
        let dir = dir_of_normal(normal);

        for corner in corners {
            let local = [corner[0] / 16.0, corner[1] / 16.0, corner[2] / 16.0];
            out.push(DestroyVertex {
                position: [
                    bx + local[0] + normal[0] * DESTROY_INFLATE,
                    by + local[1] + normal[1] * DESTROY_INFLATE,
                    bz + local[2] + normal[2] * DESTROY_INFLATE,
                ],
                // UV calculée sur la position **non gonflée** du modèle.
                uv: decal_uv(dir, local),
            });
        }
    }
}

/// Émet les 6 faces (24 sommets) d'une boîte locale `[min_x,min_y,min_z,
/// max_x,max_y,max_z]` translatée à `block_pos` et gonflée de [`DESTROY_INFLATE`].
fn push_box_quads(b: &[f32; 6], block_pos: (i32, i32, i32), out: &mut Vec<DestroyVertex>) {
    let (bx, by, bz) = (block_pos.0 as f32, block_pos.1 as f32, block_pos.2 as f32);
    // Coins **non gonflés** (UV decal) et gonflés de 0.002 (positions).
    let q0 = [bx + b[0], by + b[1], bz + b[2]];
    let q1 = [bx + b[3], by + b[1], bz + b[2]];
    let q2 = [bx + b[3], by + b[4], bz + b[2]];
    let q3 = [bx + b[0], by + b[4], bz + b[2]];
    let q4 = [bx + b[0], by + b[1], bz + b[5]];
    let q5 = [bx + b[3], by + b[1], bz + b[5]];
    let q6 = [bx + b[3], by + b[4], bz + b[5]];
    let q7 = [bx + b[0], by + b[4], bz + b[5]];
    let c = [
        [q0[0] - DESTROY_INFLATE, q0[1] - DESTROY_INFLATE, q0[2] - DESTROY_INFLATE],
        [q1[0] + DESTROY_INFLATE, q1[1] - DESTROY_INFLATE, q1[2] - DESTROY_INFLATE],
        [q2[0] + DESTROY_INFLATE, q2[1] + DESTROY_INFLATE, q2[2] - DESTROY_INFLATE],
        [q3[0] - DESTROY_INFLATE, q3[1] + DESTROY_INFLATE, q3[2] - DESTROY_INFLATE],
        [q4[0] - DESTROY_INFLATE, q4[1] - DESTROY_INFLATE, q4[2] + DESTROY_INFLATE],
        [q5[0] + DESTROY_INFLATE, q5[1] - DESTROY_INFLATE, q5[2] + DESTROY_INFLATE],
        [q6[0] + DESTROY_INFLATE, q6[1] + DESTROY_INFLATE, q6[2] + DESTROY_INFLATE],
        [q7[0] - DESTROY_INFLATE, q7[1] + DESTROY_INFLATE, q7[2] + DESTROY_INFLATE],
    ];
    let u = [q0, q1, q2, q3, q4, q5, q6, q7];

    // Faces en CCW vue de l'extérieur (normale sortante). UV « decal » Vanilla
    // calculées sur les coordonnées locales non gonflées du bloc.
    push_decal_face(out, [c[1], c[0], c[3], c[2]], [u[1], u[0], u[3], u[2]], 0, block_pos); // -Z
    push_decal_face(out, [c[4], c[5], c[6], c[7]], [u[4], u[5], u[6], u[7]], 1, block_pos); // +Z
    push_decal_face(out, [c[0], c[4], c[7], c[3]], [u[0], u[4], u[7], u[3]], 2, block_pos); // -X
    push_decal_face(out, [c[5], c[1], c[2], c[6]], [u[5], u[1], u[2], u[6]], 3, block_pos); // +X
    push_decal_face(out, [c[3], c[7], c[6], c[2]], [u[3], u[7], u[6], u[2]], 5, block_pos); // +Y
    push_decal_face(out, [c[4], c[0], c[1], c[5]], [u[4], u[0], u[1], u[5]], 4, block_pos); // -Y
}


/// Émet un quad (4 sommets) avec la projection decal Vanilla, à partir des
/// coordonnées monde des coins et de la position du bloc.
fn push_decal_face(
    out: &mut Vec<DestroyVertex>,
    corners: [[f32; 3]; 4],
    uv_corners: [[f32; 3]; 4],
    dir: u8,
    block_pos: (i32, i32, i32),
) {
    let (bx, by, bz) = (block_pos.0 as f32, block_pos.1 as f32, block_pos.2 as f32);
    for (corner, uv_corner) in corners.into_iter().zip(uv_corners) {
        // L'UV se projette sur la position **non gonflée** (Vanilla
        // `SheetedDecalTextureGenerator` lit le sommet réel, pas l'AABB
        // gonflée de `tesselateBlock`).
        let local = [
            uv_corner[0] - bx,
            uv_corner[1] - by,
            uv_corner[2] - bz,
        ];
        out.push(DestroyVertex {
            position: corner,
            uv: decal_uv(dir, local),
        });
    }
}

/// Assemble l'atlas des fissures (160x16, 10 tuiles de 16x16 côte à côte) depuis
/// `assets/minecraft/textures/block/destroy_stage_{0..9}.png`.
///
/// Repli si un PNG manque : la tuile reste **blanche opaque**, c'est-à-dire
/// neutre pour la transparence multiplicative `CRUMBLING_TRANSPARENCY`
/// (`DST_COLOR, SRC_COLOR`) — un noir transparent rendrait le bloc noir. Un
/// avertissement est émis, jamais de panic. (`assets.rs` génère des textures de
/// secours si le JAR Vanilla est absent.)
pub fn build_destroy_atlas_image(assets_root: &Path) -> RgbaImage {
    // Fond neutre multiplicatif : blanc opaque (`src * dst = dst`).
    let mut atlas = RgbaImage::from_pixel(
        DESTROY_ATLAS_WIDTH,
        DESTROY_ATLAS_HEIGHT,
        image::Rgba([255, 255, 255, 255]),
    );
    let dir = assets_root.join("minecraft/textures/block");

    for stage in 0..DESTROY_STAGE_COUNT {
        let path = dir.join(format!("destroy_stage_{}.png", stage));
        match image::open(&path) {
            Ok(img) => {
                let tile = img.to_rgba8();
                // Les textures Vanilla font 16x16 ; redimensionnement défensif sinon.
                let tile = if tile.dimensions() == (DESTROY_TILE, DESTROY_TILE) {
                    tile
                } else {
                    image::imageops::resize(
                        &tile,
                        DESTROY_TILE,
                        DESTROY_TILE,
                        image::imageops::FilterType::Nearest,
                    )
                };
                image::imageops::replace(&mut atlas, &tile, (stage * DESTROY_TILE) as i64, 0);
            }
            Err(_) => {
                eprintln!(
                    "[DESTROY] {} introuvable : tuile {} vide (repli)",
                    path.display(),
                    stage
                );
            }
        }
    }
    atlas
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::chunk::{BLOCK_AIR, BLOCK_OAK_SLAB, BLOCK_OAK_STAIRS, BLOCK_STONE};

    /// Cube → 24 sommets (6 quads) ; dalle → 24 (1 boîte) ;
    /// escalier → 48 (2 boîtes) ; shape vide → repli cube plein.
    #[test]
    fn destroy_vertices_cube_dalle_escalier() {
        assert_eq!(destroy_vertices(BLOCK_STONE, (10, 64, -3)).len(), 24);
        assert_eq!(destroy_vertices(BLOCK_OAK_SLAB, (0, 0, 0)).len(), 24);
        assert_eq!(destroy_vertices(BLOCK_OAK_STAIRS, (0, 0, 0)).len(), 48);
        assert_eq!(destroy_vertices(BLOCK_AIR, (0, 0, 0)).len(), 24);
        assert_eq!(destroy_vertices(u16::MAX, (0, 0, 0)).len(), 24);
    }

    /// Les sommets sont en coordonnées monde (translatés à `block_pos`) et la
    /// shape est gonflée de 0.002 comme Vanilla (anti z-fighting).
    #[test]
    fn destroy_vertices_monde_et_epsilon() {
        let v = destroy_vertices(BLOCK_OAK_SLAB, (2, 3, 4));
        assert_eq!(v.len(), 24);
        let min = |axis: usize| {
            v.iter()
                .map(|p| p.position[axis])
                .fold(f32::INFINITY, f32::min)
        };
        let max = |axis: usize| {
            v.iter()
                .map(|p| p.position[axis])
                .fold(f32::NEG_INFINITY, f32::max)
        };
        // Dalle basse : y ∈ [0, 0.5] → [3 - ε, 3.5 + ε] après translation.
        assert!((min(1) - (3.0 - DESTROY_INFLATE)).abs() < 1e-6);
        assert!((max(1) - (3.5 + DESTROY_INFLATE)).abs() < 1e-6);
        assert!((min(0) - (2.0 - DESTROY_INFLATE)).abs() < 1e-6);
        assert!((max(0) - (3.0 + DESTROY_INFLATE)).abs() < 1e-6);
        assert!((min(2) - (4.0 - DESTROY_INFLATE)).abs() < 1e-6);
        assert!((max(2) - (5.0 + DESTROY_INFLATE)).abs() < 1e-6);
        // UV « decal » : coordonnées locales du bloc, donc bornes [-1, 1] pour
        // une dalle (la face du dessous projette (x, −z)).
        let uv_min = v.iter().flat_map(|p| p.uv).fold(f32::INFINITY, f32::min);
        let uv_max = v
            .iter()
            .flat_map(|p| p.uv)
            .fold(f32::NEG_INFINITY, f32::max);
        assert!((uv_min + 1.0).abs() < 1e-6);
        assert!((uv_max - 1.0).abs() < 1e-6);
    }

    /// Le chemin « modèle visuel » émet uniquement les faces déclarées de
    /// l'élément (pas les 6 faces de la boîte de collision) et projette les UV
    /// « decal » Vanilla : dessus → (x, z) locaux, marbre de 0.002 le long de
    /// la normale.
    #[test]
    fn modele_visuel_faces_et_uv_decal() {
        use crate::world::block_model::{ModelBox, ModelFace};
        let face = |dir: u8| ModelFace {
            dir,
            uv: [0.0, 0.0, 16.0, 16.0],
            texture: "minecraft_textures_block_stone".to_string(),
            rotation: 0,
            cached_uv: std::sync::OnceLock::new(),
        };
        // Dalle visuelle : boîte 0..16 × 0..8 × 0..16, face Up seulement.
        let b = ModelBox {
            from: [0.0, 0.0, 0.0],
            to: [16.0, 8.0, 16.0],
            rotation: None,
            faces: vec![face(5)],
            shade: true,
        };
        let mut out = Vec::new();
        push_model_box(&b, (2, 3, 4), &mut out);
        assert_eq!(out.len(), 4);
        for v in &out {
            assert!((v.position[1] - (3.0 + 0.5 + DESTROY_INFLATE)).abs() < 1e-6);
            // Up → (x, z) locaux : toutes les combinaisons {0,1}².
            assert!(v.uv[0] == 0.0 || v.uv[0] == 1.0);
            assert!(v.uv[1] == 0.0 || v.uv[1] == 1.0);
        }

        // Les 6 faces d'une boîte pleine → 24 sommets, UV repliées par face.
        let mut cube = Vec::new();
        let full = ModelBox {
            from: [0.0, 0.0, 0.0],
            to: [16.0, 16.0, 16.0],
            rotation: None,
            faces: (0..6).map(face).collect(),
            shade: true,
        };
        push_model_box(&full, (0, 0, 0), &mut cube);
        assert_eq!(cube.len(), 24);
        // Normales sortantes : l'inflation ne fait que éloigner chaque face.
        let min = |axis: usize| {
            cube.iter()
                .map(|p| p.position[axis])
                .fold(f32::INFINITY, f32::min)
        };
        let max = |axis: usize| {
            cube.iter()
                .map(|p| p.position[axis])
                .fold(f32::NEG_INFINITY, f32::max)
        };
        for axis in 0..3 {
            assert!((min(axis) - (0.0 - DESTROY_INFLATE)).abs() < 1e-6);
            assert!((max(axis) - (1.0 + DESTROY_INFLATE)).abs() < 1e-6);
        }
    }

    /// La projection decal suit exactement `SheetedDecalTextureGenerator`
    /// (rotations `Rz·Ry·Rx` de JOML) pour les 6 directions.
    #[test]
    fn uv_decal_par_direction() {
        let p = [0.25, 0.5, 0.75];
        assert_eq!(decal_uv(5, p), [0.25, 0.75]); // Up
        assert_eq!(decal_uv(4, p), [0.25, -0.75]); // Down
        assert_eq!(decal_uv(0, p), [-0.25, 0.5]); // North
        assert_eq!(decal_uv(1, p), [0.25, -0.5]); // South
        assert_eq!(decal_uv(2, p), [0.5, 0.25]); // West
        assert_eq!(decal_uv(3, p), [-0.5, -0.25]); // East
    }

    /// 4 sommets par quad → 6 indices par quad (24 sommets → 36 indices),
    /// tous dans les bornes du buffer.
    #[test]
    fn destroy_indices_par_quad() {
        let v = destroy_vertices(BLOCK_STONE, (0, 0, 0));
        let idx = destroy_indices(v.len());
        assert_eq!(idx.len(), 36);
        assert!(idx.iter().all(|&i| (i as usize) < v.len()));
        assert_eq!(&idx[..6], &[0, 1, 2, 0, 2, 3]);
        // Escalier : 48 sommets (2 boîtes) → 72 indices.
        let v = destroy_vertices(BLOCK_OAK_STAIRS, (0, 0, 0));
        assert_eq!(destroy_indices(v.len()).len(), 72);
    }

    /// `stage = floor(progress * 10)` écrêté à 0..=9 ; 0 (ou moins / NaN) → aucun.
    #[test]
    fn stage_depuis_progression() {
        assert_eq!(destroy_stage(0.0), None);
        assert_eq!(destroy_stage(-0.25), None);
        assert_eq!(destroy_stage(f32::NAN), None);
        assert_eq!(destroy_stage(0.05), Some(0));
        assert_eq!(destroy_stage(0.15), Some(1));
        assert_eq!(destroy_stage(0.95), Some(9));
        assert_eq!(destroy_stage(1.0), Some(9));
        // Bornes de chaque décade.
        assert_eq!(destroy_stage(0.099), Some(0));
        assert_eq!(destroy_stage(0.1), Some(1));
        assert_eq!(destroy_stage(0.999), Some(9));
    }

    /// `uv_min.x = stage / 10` : chaque tuile commence sur un dixième exact.
    #[test]
    fn uv_min_par_stade() {
        for stage in 0..DESTROY_STAGE_COUNT {
            assert!((destroy_uv_min(stage) - stage as f32 / 10.0).abs() < 1e-6);
        }
        assert!((destroy_uv_min(9) - 0.9).abs() < 1e-6);
        // Écrêtage défensif au-delà du dernier stade.
        assert!((destroy_uv_min(42) - 0.9).abs() < 1e-6);
    }

    /// Clé de géométrie : identique tant que (position, ID) ne change pas
    /// (buffer réutilisé) ; `None` sans cible ou sans progression.
    #[test]
    fn cle_geometrie_reutilisee() {
        let a = destroy_geometry_key(Some((1, 2, 3, BLOCK_STONE)), 0.5);
        assert_eq!(a, Some(((1, 2, 3), BLOCK_STONE)));
        // Même cible, stade différent → même clé (pas de ré-upload).
        assert_eq!(destroy_geometry_key(Some((1, 2, 3, BLOCK_STONE)), 0.9), a);
        // Position ou ID différent → clé différente (ré-upload).
        assert_ne!(destroy_geometry_key(Some((1, 2, 4, BLOCK_STONE)), 0.5), a);
        assert_ne!(
            destroy_geometry_key(Some((1, 2, 3, BLOCK_OAK_SLAB)), 0.5),
            a
        );
        // Progression nulle ou cible absente → aucune géométrie.
        assert_eq!(
            destroy_geometry_key(Some((1, 2, 3, BLOCK_STONE)), 0.0),
            None
        );
        assert_eq!(destroy_geometry_key(None, 0.5), None);
    }

    /// Repli sans panic : dossier absent → atlas 160x16 de tuiles blanches
    /// opaques (neutres pour le blending multiplicatif).
    #[test]
    fn atlas_repli_dossier_absent() {
        let atlas = build_destroy_atlas_image(Path::new("/inexistant/minecraft_rs_test"));
        assert_eq!(
            atlas.dimensions(),
            (DESTROY_ATLAS_WIDTH, DESTROY_ATLAS_HEIGHT)
        );
        assert!(atlas.pixels().all(|p| p.0 == [255, 255, 255, 255]));
    }
}
