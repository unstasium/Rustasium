// world/mesher/fluid.rs - Rendu des fluides à hauteur variable (Vanilla
// `LiquidBlockRenderer.tesselate`, 1.20.1).
//
// Le greedy meshing ne rend plus l'eau/la lave comme des cubes pleins (elles
// sont exclues de `extract_quads`) : chaque bloc fluide émet ici ses faces
// **visibles** avec la géométrie et les UVs Vanilla :
//
//   - hauteur propre : source (level 0) et chute (level ≥ 8) → 8/9,
//     `level` n (1..7) → `(8 - n) / 9` ; si le **même fluide** est au-dessus,
//     la surface du bloc vaut 1.0 (colonne pleine, aucune face du dessus) ;
//   - **moyennage aux coins** : chaque coin est une moyenne pondérée (Vanilla
//     `getHeight` / `calculateAverageHeight` / `addWeightedHeight`) de la
//     hauteur du bloc et de ses 2 voisins horizontaux adjacents + la diagonale
//     (uniquement si un voisin latéral est plus haut que 0 ; `isSolid` d'un
//     voisin non fluide → -1, ignoré ; non solide → 0) ;
//   - **dessus** : texture « still » et UV droits si `getFlow` est nul en
//     x/z, sinon texture « flow » tournée de `atan2(flow.z, flow.x) - π/2`
//     (rayon 0.25 autour du centre) ; `uvShrinkRatio` = 4/4096 appliqué aux
//     4 UVs comme `TextureAtlasSprite.uvShrinkRatio` ; si le dessus est rendu,
//     les 4 hauteurs de coin sont abaissées de 0.001 (elles servent aussi aux
//     côtés, comme Java) ; une face arrière inversée est émise si
//     `FluidState.shouldRenderBackwardUpFace` est vrai ;
//   - **dessous** : émis si `shouldRenderFace` (auto-occultation + même fluide)
//     et `!isFaceOccludedByNeighbor(DOWN, 8/9, voisin)` ; décalé de +0.001
//     (`f17`), UV « still » (u0/u1, v0/v1) ;
//   - **côtés** : `shouldRenderFace` (auto-occultation + même fluide) puis
//     `!isFaceOccludedByNeighbor(dir, max(hauteurs arête), voisin)` ; plan
//     rentré de 0.001 dans le bloc ; UV « flow » : u ∈ [0, 1/2],
//     v ∈ [(1-h)/2, 1/2] selon les hauteurs des coins ; double face inversée
//     (sauf devant `HalfTransparentBlock`/`LeavesBlock` en eau, où
//     `water_overlay` est utilisé à la place, une seule face) ;
//   - **occultation** : port de `isFaceOccludedBySelf` / `ByNeighbor` /
//     `ByState` (`Shapes.blockOccudes`) : `canOcclude` du voisin puis
//     recouvrement de la boîte du fluide `[0,0,0,1,h,1]` par la forme
//     d'occlusion du voisin (bornes + projection de la tranche au contact) ;
//   - **blocs waterloggés** : leur source d'eau est rendue comme l'eau normale
//     (hauteur 8/9, texture/couleur de l'eau) ; le bloc hôte reste rendu par
//     la passe de blocs (le greedy n'exclut que les vrais blocs liquides).
//
// Écarts documentés :
//   - les données Prismarine n'exposent pas `getOcclusionShape` ni
//     `canOcclude` : les formes d'occlusion sont approchées par les boîtes de
//     collision **par état** (`blockCollisionShapes.json`, écrêtées à
//     [0,1]³) et `canOcclude` par `!blocks.json.transparent` ; les blocs
//     dynamiques (barrières/murets connectés) gardent la forme de leur état
//     stocké ; `isSolid()` des voisins est reconstruit depuis les boîtes de
//     collision + les motifs `forceSolidOn`/`forceSolidOff` de `Blocks.java`
//     (pas de drapeau par bloc dans Prismarine) ;
//   - `water_overlay` est puisé dans l'atlas global par son nom
//     (`minecraft_textures_block_water_overlay`) ; s'il est absent (tests
//     sans atlas), la texture « flow » est réutilisée ;
//   - la lumière reste `MeshCtx::light_color` (max cellule/cellule au-dessus
//     ou en dessous, comme `LiquidBlockRenderer.getLightColor`) ;
//   - les états de bordure de chunk proviennent des snapshots **par état** de
//     `NeighborBorders` (`MeshCtx::state`) : niveaux d'eau, waterlogged et
//     orientations en bordure sont exacts ; une diagonale de coin ou un état
//     sans snapshot retombe sur l'état par défaut du bloc voisin.

use super::atlas::{block_atlas_uv, texture_uv};
use super::biome_color::ChunkBiomeTints;
use super::greedy::{GreedyMesher, GreedyVertex, MeshCtx};
use crate::render::atlas_dynamic::UvRect;
use crate::world::block::block_of_state;
use crate::world::chunk::{Face, BLOCK_WATER, CHUNK_SIZE_X, CHUNK_SIZE_Y, CHUNK_SIZE_Z};
use crate::world::fluid::{
    fluid_of_state_or_waterlogged, fluid_own_height_or_waterlogged, FluidKind, MAX_FLUID_HEIGHT,
};

/// Marge des faces latérales/du dessous (Vanilla `0.001F`).
const SIDE_INSET: f32 = 0.001;
/// `TextureAtlasSprite.uvShrinkRatio()` : `4 / atlasSize`, avec l'atlas
/// dynamique du moteur fixé à 4096² (cf. `render::mod` et `ATLAS_SIZE` shader).
const UV_SHRINK_RATIO: f32 = 4.0 / 4096.0;
/// Tolérance des comparaisons de formes (`Shapes.EPSILON` ≈ 1e-7).
const SHAPE_EPS: f32 = 1.0e-6;

/// Fallback d'UV si l'atlas n'est pas encore construit (tests).
fn fallback_uv() -> UvRect {
    UvRect::new(0, 0, 16, 16, 4096, 4096)
}

impl GreedyMesher {
    /// `FlowingFluid.getFlow` (1.20.1), partagé avec la physique :
    /// [`crate::world::fluid::get_flow`] sur l'accès d'état du mesher (bordures
    /// de chunks comprises). Renvoie `[x, z]` normalisé, `[0, 0]` = immobile.
    fn fluid_flow(ctx: &MeshCtx, kind: FluidKind, bx: i32, by: i32, bz: i32, state: u16) -> [f32; 2] {
        let flow = crate::world::fluid::get_flow(
            |x, y, z| ctx.state(x, y, z),
            (bx, by, bz),
            kind,
            state,
        );
        [flow[0] as f32, flow[2] as f32]
    }

    /// Émet les faces visibles d'un bloc fluide à `(x, y, z)` (local chunk).
    pub(super) fn emit_fluid_block(
        ctx: &MeshCtx,
        x: usize,
        y: usize,
        z: usize,
        state: u16,
        kind: FluidKind,
        tints: &ChunkBiomeTints,
        vertices: &mut Vec<GreedyVertex>,
        indices: &mut Vec<u32>,
    ) {
        let bx = x as i32;
        let by = y as i32;
        let bz = z as i32;
        let wx = (ctx.chunk.chunk_x * CHUNK_SIZE_X as i32 + bx) as f32;
        let wy = by as f32;
        let wz = (ctx.chunk.chunk_z * CHUNK_SIZE_Z as i32 + bz) as f32;
        let is_lava = kind == FluidKind::Lava;
        // Le fluide porte toujours la texture/l'identifiant du fluide
        // (`LiquidBlockRenderer` : sprites eau/lave), même si l'état hôte est
        // un bloc waterloggé ou un `LiquidBlockContainer` (`kelp`, `seagrass`…,
        // rendu lui-même par sa couche de bloc).
        let id = kind.block();

        // États et fluides des 6 voisins (comme `LiquidBlockRenderer.tesselate`).
        let state_above = ctx.state(bx, by + 1, bz);
        let state_below = ctx.state(bx, by - 1, bz);
        let state_north = ctx.state(bx, by, bz - 1);
        let state_south = ctx.state(bx, by, bz + 1);
        let state_west = ctx.state(bx - 1, by, bz);
        let state_east = ctx.state(bx + 1, by, bz);
        let above_same = fluid_of_state_or_waterlogged(state_above) == Some(kind);
        let below_same = fluid_of_state_or_waterlogged(state_below) == Some(kind);
        let north_same = fluid_of_state_or_waterlogged(state_north) == Some(kind);
        let south_same = fluid_of_state_or_waterlogged(state_south) == Some(kind);
        let west_same = fluid_of_state_or_waterlogged(state_west) == Some(kind);
        let east_same = fluid_of_state_or_waterlogged(state_east) == Some(kind);

        // `isNeighborSameFluid` + `shouldRenderFace` (`isFaceOccludedBySelf`
        // et non-même-fluide), calculés avant la mutation des hauteurs.
        let flag1 = !above_same;
        let should_render = |face: Face, neighbor_same: bool| {
            !is_face_occluded_by_self(state, face) && !neighbor_same
        };
        // Dessous : `shouldRenderFace(DOWN)` puis `!isFaceOccludedByNeighbor`
        // avec la constante `0.8888889F` (MAX_FLUID_HEIGHT).
        let flag2 = should_render(Face::Down, below_same)
            && !is_face_occluded_by_neighbor(state_below, Face::Down, MAX_FLUID_HEIGHT);
        let flag3 = should_render(Face::North, north_same);
        let flag4 = should_render(Face::South, south_same);
        let flag5 = should_render(Face::West, west_same);
        let flag6 = should_render(Face::East, east_same);

        // Hauteurs des 4 coins (Vanilla `calculateAverageHeight`) :
        // nw = f8, ne = f7, sw = f10, se = f9.
        let self_h = surface_height(ctx, kind, bx, by, bz, state);
        let (mut h_nw, mut h_ne, mut h_sw, mut h_se) = if self_h >= 1.0 {
            (1.0, 1.0, 1.0, 1.0)
        } else {
            let h_n = neighbor_height(ctx, kind, bx, by, bz - 1);
            let h_s = neighbor_height(ctx, kind, bx, by, bz + 1);
            let h_e = neighbor_height(ctx, kind, bx + 1, by, bz);
            let h_w = neighbor_height(ctx, kind, bx - 1, by, bz);
            (
                average_height(
                    self_h,
                    h_n,
                    h_w,
                    neighbor_height(ctx, kind, bx - 1, by, bz - 1),
                ),
                average_height(
                    self_h,
                    h_n,
                    h_e,
                    neighbor_height(ctx, kind, bx + 1, by, bz - 1),
                ),
                average_height(
                    self_h,
                    h_s,
                    h_w,
                    neighbor_height(ctx, kind, bx - 1, by, bz + 1),
                ),
                average_height(
                    self_h,
                    h_s,
                    h_e,
                    neighbor_height(ctx, kind, bx + 1, by, bz + 1),
                ),
            )
        };

        // Dessus : `flag1 && !isFaceOccludedByNeighbor(UP, min(coins), above)`
        // (pas de `shouldRenderFace`/auto-occultation pour le dessus, comme
        // Java). Le test utilise les hauteurs AVANT le -0.001.
        let min_corner = h_nw.min(h_ne).min(h_sw).min(h_se);
        let render_top =
            flag1 && !is_face_occluded_by_neighbor(state_above, Face::Up, min_corner);

        // Couleur d'eau du biome de la colonne (`BiomeColors`), lave blanche
        // (`flag ? 16777215 : getAverageWaterColor`, Vanilla).
        let tint = if is_lava {
            [1.0, 1.0, 1.0]
        } else {
            tints
                .face_tint(id, x, z, Face::Up)
                .unwrap_or_else(|| crate::registry::tint(id, 1))
        };
        let uv_top = block_atlas_uv(id, "top").unwrap_or_else(fallback_uv);
        let uv_bottom = block_atlas_uv(id, "bottom").unwrap_or_else(fallback_uv);
        let uv_side = block_atlas_uv(id, "side").unwrap_or_else(fallback_uv);
        let uv_water_overlay = texture_uv("minecraft_textures_block_water_overlay");

        // Lumière (Vanilla `LiquidBlockRenderer.getLightColor`) : maximum par
        // composante entre la cellule du fluide et la cellule voisine
        // (au-dessus pour le dessus/les côtés, en dessous pour le fond).
        let light_top_side =
            max_light(ctx.light_color(bx, by, bz), ctx.light_color(bx, by + 1, bz));
        let light_bottom = max_light(ctx.light_color(bx, by, bz), ctx.light_color(bx, by - 1, bz));

        // Dessus (Vanilla lignes 126-191). Si rendu, les 4 coins sont abaissés
        // de 0.001 (et ces valeurs mutées servent aussi aux côtés !).
        if render_top {
            h_nw -= SIDE_INSET;
            h_ne -= SIDE_INSET;
            h_sw -= SIDE_INSET;
            h_se -= SIDE_INSET;

            let flow = Self::fluid_flow(ctx, kind, bx, by, bz, state);
            let (uv, mut quad_uvs) = if flow[0] == 0.0 && flow[1] == 0.0 {
                (
                    uv_top,
                    [[0.0, 1.0], [1.0, 1.0], [1.0, 0.0], [0.0, 0.0]],
                )
            } else {
                (uv_side, rotated_top_uvs(flow[0], flow[1]))
            };
            // `TextureAtlasSprite.uvShrinkRatio()` (sprite « still »).
            shrink_uvs(&mut quad_uvs, UV_SHRINK_RATIO);

            // Ordre SW, SE, NE, NW (comme `GreedyVertex`, normale +Y).
            let top_corners = [
                [wx, wy + h_sw, wz + 1.0],
                [wx + 1.0, wy + h_se, wz + 1.0],
                [wx + 1.0, wy + h_ne, wz],
                [wx, wy + h_nw, wz],
            ];
            push_fluid_quad(
                ctx,
                vertices,
                indices,
                top_corners,
                uv,
                Face::Up,
                light_top_side,
                quad_uvs,
                tint,
                id,
            );
            // `FluidState.shouldRenderBackwardUpFace` : face arrière inversée.
            if should_render_backward_up_face(ctx, kind, bx, by + 1, bz) {
                let back_corners = [
                    top_corners[0],
                    top_corners[3],
                    top_corners[2],
                    top_corners[1],
                ];
                let back_uvs = [quad_uvs[0], quad_uvs[3], quad_uvs[2], quad_uvs[1]];
                push_fluid_quad(
                    ctx,
                    vertices,
                    indices,
                    back_corners,
                    uv,
                    Face::Up,
                    light_top_side,
                    back_uvs,
                    tint,
                    id,
                );
            }
        }

        // Dessous (Vanilla lignes 193-206) : f17 = +0.001 si rendu.
        let f17 = if flag2 { SIDE_INSET } else { 0.0 };
        if flag2 {
            let bottom_y = wy + f17;
            push_fluid_quad(
                ctx,
                vertices,
                indices,
                [
                    [wx, bottom_y, wz],
                    [wx + 1.0, bottom_y, wz],
                    [wx + 1.0, bottom_y, wz + 1.0],
                    [wx, bottom_y, wz + 1.0],
                ],
                uv_bottom,
                Face::Down,
                light_bottom,
                [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]],
                tint,
                id,
            );
        }

        // Côtés (Vanilla lignes 210-286). Coordonnées x/z rentrées de 0.001
        // dans le bloc ; hauteurs mutées si le dessus est rendu.
        let sides: [(Face, u16, bool, f32, f32, [f32; 2], [f32; 2]); 4] = [
            (
                Face::North,
                state_north,
                flag3,
                h_nw,
                h_ne,
                [wx, wz + SIDE_INSET],
                [wx + 1.0, wz + SIDE_INSET],
            ),
            (
                Face::South,
                state_south,
                flag4,
                h_se,
                h_sw,
                [wx + 1.0, wz + 1.0 - SIDE_INSET],
                [wx, wz + 1.0 - SIDE_INSET],
            ),
            (
                Face::West,
                state_west,
                flag5,
                h_sw,
                h_nw,
                [wx + SIDE_INSET, wz + 1.0],
                [wx + SIDE_INSET, wz],
            ),
            (
                Face::East,
                state_east,
                flag6,
                h_ne,
                h_se,
                [wx + 1.0 - SIDE_INSET, wz],
                [wx + 1.0 - SIDE_INSET, wz + 1.0],
            ),
        ];
        for (face, neighbor_state, enabled, h_a, h_b, pa, pb) in sides {
            if !enabled {
                continue;
            }
            // `!isFaceOccludedByNeighbor(level, pos, direction,
            // Math.max(f44, f45), neighborState)`.
            if is_face_occluded_by_neighbor(neighbor_state, face, h_a.max(h_b)) {
                continue;
            }
            let overlay = !is_lava && neighbor_uses_water_overlay(neighbor_state);
            let uv = if overlay {
                uv_water_overlay.unwrap_or(uv_side)
            } else {
                uv_side
            };
            // f33/f34 = getV((1-h)*16*0.5), f35 = getV(8) → local 0..0.5.
            let v_a = (1.0 - h_a) * 0.5;
            let v_b = (1.0 - h_b) * 0.5;
            let top_a = [pa[0], wy + h_a, pa[1]];
            let top_b = [pb[0], wy + h_b, pb[1]];
            let bot_a = [pa[0], wy + f17, pa[1]];
            let bot_b = [pb[0], wy + f17, pb[1]];
            // Face avant (vers l'extérieur).
            push_fluid_quad(
                ctx,
                vertices,
                indices,
                [top_a, top_b, bot_b, bot_a],
                uv,
                face,
                light_top_side,
                [[0.0, v_a], [0.5, v_b], [0.5, 0.5], [0.0, 0.5]],
                tint,
                id,
            );
            // Seconde face inversée, sauf avec `water_overlay`.
            if !overlay {
                push_fluid_quad(
                    ctx,
                    vertices,
                    indices,
                    [bot_a, bot_b, top_b, top_a],
                    uv,
                    face,
                    light_top_side,
                    [[0.0, 0.5], [0.5, 0.5], [0.5, v_b], [0.0, v_a]],
                    tint,
                    id,
                );
            }
        }
    }
}

/// `LiquidBlockRenderer.vertex` pour une face de fluide (AO = 1.0, normale
/// d'éclairage portée par `face`).
#[allow(clippy::too_many_arguments)]
fn push_fluid_quad(
    ctx: &MeshCtx,
    vertices: &mut Vec<GreedyVertex>,
    indices: &mut Vec<u32>,
    corners: [[f32; 3]; 4],
    uv: UvRect,
    face: Face,
    light: u8,
    quad_uvs: [[f32; 2]; 4],
    tint: [f32; 3],
    id: u16,
) {
    let base = vertices.len() as u32;
    for (i, corner) in corners.iter().enumerate() {
        vertices.push(GreedyVertex::new_packed_light_at(
            ctx.origin,
            *corner,
            quad_uvs[i],
            [uv.u_min, uv.v_min],
            [uv.u_max, uv.v_max],
            tint,
            1.0, // pas d'AO sur les fluides (Vanilla : éclairage directionnel seul)
            light,
            id,
            face as u8,
            [1, 1],
        ));
    }
    indices.extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
}

/// UV du dessus quand `getFlow` est non nul (Vanilla lignes 150-164) :
/// `angle = atan2(z, x) - π/2`, `s = sin(angle)·0.25`, `c = cos(angle)·0.25`.
/// Retourne les 4 UV locales dans l'ordre des sommets **SW, SE, NE, NW**
/// (respectivement v2, v3, v4, v1 de Java).
fn rotated_top_uvs(flow_x: f32, flow_z: f32) -> [[f32; 2]; 4] {
    let angle = flow_z.atan2(flow_x) - std::f32::consts::FRAC_PI_2;
    let (sin, cos) = angle.sin_cos();
    let s = sin * 0.25;
    let c = cos * 0.25;
    [
        [0.5 + (-c + s), 0.5 + (c + s)],  // SW (v2)
        [0.5 + (c + s), 0.5 + (c - s)],   // SE (v3)
        [0.5 + (c - s), 0.5 + (-c - s)],  // NE (v4)
        [0.5 + (-c - s), 0.5 + (-c + s)], // NW (v1)
    ]
}

/// `Mth.lerp(f, uv, centre)` appliqué aux 4 UVs du dessus
/// (`TextureAtlasSprite.uvShrinkRatio`).
fn shrink_uvs(uvs: &mut [[f32; 2]; 4], ratio: f32) {
    let avg_u = (uvs[0][0] + uvs[1][0] + uvs[2][0] + uvs[3][0]) * 0.25;
    let avg_v = (uvs[0][1] + uvs[1][1] + uvs[2][1] + uvs[3][1]) * 0.25;
    for uv in uvs.iter_mut() {
        uv[0] += (avg_u - uv[0]) * ratio;
        uv[1] += (avg_v - uv[1]) * ratio;
    }
}

/// `FluidState.shouldRenderBackwardUpFace(level, pos.above())` : vrai si dans
/// la grille 3×3 au-dessus, une cellule n'est pas le même fluide et n'est pas
/// `isSolidRender` (`canOcclude && isShapeFullBlock`).
fn should_render_backward_up_face(ctx: &MeshCtx, kind: FluidKind, x: i32, y: i32, z: i32) -> bool {
    for dz in -1..=1 {
        for dx in -1..=1 {
            let state = ctx.state(x + dx, y, z + dz);
            if fluid_of_state_or_waterlogged(state) != Some(kind) && !is_solid_render(state) {
                return true;
            }
        }
    }
    false
}

/// `BlockState.isSolidRender` : `canOcclude() && isShapeFullBlock(occlusion)`.
fn is_solid_render(state: u16) -> bool {
    state_can_occlude(state) && state_shape_is_full_block(state)
}

/// Drapeaux d'état précalculés pour l'occlusion des fluides (un octet par
/// état, construit une seule fois) : les prédicats ne dépendent que de l'état
/// et rejouer `block_name` + `matches!` + les boîtes à chaque face de fluide
/// coûtait cher.
const FLAG_CAN_OCCLUDE: u8 = 1;
const FLAG_SHAPE_FULL: u8 = 2;
const FLAG_WATER_OVERLAY: u8 = 4;
const FLAG_LEGACY_SOLID: u8 = 8;

static FLUID_STATE_FLAGS: std::sync::OnceLock<Box<[u8]>> = std::sync::OnceLock::new();

fn state_can_occlude_raw(state: u16) -> bool {
    let block = block_of_state(state);
    if crate::minecraft_data::block_count() != 0 {
        crate::minecraft_data::block_by_id(block)
            .map(|info| !info.transparent)
            .unwrap_or(false)
    } else {
        crate::world::chunk::is_occluding(block)
    }
}

fn state_shape_is_full_block_raw(state: u16) -> bool {
    let boxes = state_shape(state);
    boxes.iter().any(|b| {
        b[0] <= SHAPE_EPS
            && b[1] <= SHAPE_EPS
            && b[2] <= SHAPE_EPS
            && b[3] >= 1.0 - SHAPE_EPS
            && b[4] >= 1.0 - SHAPE_EPS
            && b[5] >= 1.0 - SHAPE_EPS
    })
}

fn neighbor_uses_water_overlay_raw(state: u16) -> bool {
    let block = block_of_state(state);
    let name = crate::minecraft_data::block_name(block);
    if name.ends_with("_leaves") {
        return true;
    }
    matches!(
        name,
        "glass"
            | "tinted_glass"
            | "ice"
            | "frosted_ice"
            | "blue_ice"
            | "slime_block"
            | "honey_block"
    ) || name.ends_with("_stained_glass")
}

fn is_legacy_solid_raw(state: u16) -> bool {
    let name = crate::minecraft_data::block_name(block_of_state(state));
    if matches!(
        name,
        "ladder"
            | "snow"
            | "end_rod"
            | "chorus_plant"
            | "chorus_flower"
            | "azalea"
            | "flowering_azalea"
            | "big_dripleaf"
    ) {
        return false;
    }
    if matches!(
        name,
        "cobweb"
            | "moving_piston"
            | "cake"
            | "chain"
            | "bell"
            | "lantern"
            | "soul_lantern"
            | "lightning_rod"
            | "pointed_dripstone"
            | "sculk_vein"
            | "amethyst_cluster"
            | "small_amethyst_bud"
            | "medium_amethyst_bud"
            | "large_amethyst_bud"
    ) || name.ends_with("_sign")
        || name.ends_with("_banner")
        || name.ends_with("_pressure_plate")
        || name.ends_with("_fence")
        || name.ends_with("_fence_gate")
        || name.ends_with("_wall")
        || name.ends_with("_shulker_box")
    {
        return true;
    }
    let boxes = state_shape(state);
    if boxes.is_empty() {
        return false;
    }
    let mut min = [f32::INFINITY; 3];
    let mut max = [f32::NEG_INFINITY; 3];
    for b in boxes {
        for a in 0..3 {
            min[a] = min[a].min(b[a]);
            max[a] = max[a].max(b[3 + a]);
        }
    }
    let size = ((max[0] - min[0]) as f64
        + (max[1] - min[1]) as f64
        + (max[2] - min[2]) as f64)
        / 3.0;
    size >= 0.7291666666666666 || (max[1] - min[1]) as f64 >= 1.0
}

/// Table dense des drapeaux d'état si le registre de blocs et les données
/// Prismarine sont installés ; `None` avant chargement (tests purs).
#[inline]
fn fluid_state_flags(state: u16) -> Option<u8> {
    if let Some(table) = FLUID_STATE_FLAGS.get() {
        return table.get(state as usize).copied();
    }
    let count = crate::world::block::state_count();
    if count == 0
        || !crate::world::block::is_installed()
        || crate::minecraft_data::block_count() == 0
    {
        return None;
    }
    let table = FLUID_STATE_FLAGS.get_or_init(|| {
        (0..count)
            .map(|s| {
                let s = s as u16;
                let mut flags = 0u8;
                if state_can_occlude_raw(s) {
                    flags |= FLAG_CAN_OCCLUDE;
                }
                if state_shape_is_full_block_raw(s) {
                    flags |= FLAG_SHAPE_FULL;
                }
                if neighbor_uses_water_overlay_raw(s) {
                    flags |= FLAG_WATER_OVERLAY;
                }
                if is_legacy_solid_raw(s) {
                    flags |= FLAG_LEGACY_SOLID;
                }
                flags
            })
            .collect()
    });
    table.get(state as usize).copied()
}

/// `BlockState.canOcclude()` approché par `!transparent` de `blocks.json`
/// (Prismarine n'expose pas le drapeau `canOcclude`).
#[inline]
fn state_can_occlude(state: u16) -> bool {
    match fluid_state_flags(state) {
        Some(flags) => flags & FLAG_CAN_OCCLUDE != 0,
        None => state_can_occlude_raw(state),
    }
}

/// Vrai si la forme (boîtes de collision de l'état) couvre le cube entier.
#[inline]
fn state_shape_is_full_block(state: u16) -> bool {
    match fluid_state_flags(state) {
        Some(flags) => flags & FLAG_SHAPE_FULL != 0,
        None => state_shape_is_full_block_raw(state),
    }
}

/// Forme d'occlusion approchée par les boîtes de collision par état
/// (`blockCollisionShapes.json`).
#[inline]
fn state_shape(state: u16) -> &'static [[f32; 6]] {
    crate::physics::collision::block_collision_boxes_for_state(state)
}

/// `LiquidBlockRenderer.isFaceOccludedByNeighbor(level, pos, direction,
/// height, neighborState)` → `isFaceOccludedByState` : `canOcclude` puis
/// `Shapes.blockOccudes(box(0,0,0,1,height,1), occlusion(neighbor), dir)`.
fn is_face_occluded_by_neighbor(state_neighbor: u16, direction: Face, height: f32) -> bool {
    face_occluded_by_state(state_neighbor, direction, height)
}

/// `LiquidBlockRenderer.isFaceOccludedBySelf(level, pos, blockState, face)` :
/// `isFaceOccludedByState(level, face.getOpposite(), 1.0F, pos, blockState)`.
fn is_face_occluded_by_self(state: u16, face: Face) -> bool {
    face_occluded_by_state(state, opposite_face(face), 1.0)
}

#[inline]
fn opposite_face(face: Face) -> Face {
    match face {
        Face::North => Face::South,
        Face::South => Face::North,
        Face::West => Face::East,
        Face::East => Face::West,
        Face::Down => Face::Up,
        Face::Up => Face::Down,
    }
}

fn face_occluded_by_state(state: u16, direction: Face, height: f32) -> bool {
    if !state_can_occlude(state) {
        return false;
    }
    block_occudes(height, state_shape(state), direction)
}

#[derive(Clone, Copy, Debug)]
struct ShapeRect {
    u0: f32,
    v0: f32,
    u1: f32,
    v1: f32,
}

/// `Shapes.blockOccudes(box(0,0,0,1,h,1), neighborShape, dir)`.
///
/// `neighborShape` est une union de boîtes (coordonnées 0..1) :
///  - `h < eps` : la boîte du fluide est vide (`Shapes.box` → `empty()`) ;
///  - conditions de bord : `fluide.max(axe) ≈ 1` (direction positive) ou
///    `voisin.min(axe) ≈ 0`, et `voisin.max(axe) ≈ 1` (négative) ou
///    `voisin.min(axe) ≈ 0` ;
///  - la tranche de la forme du fluide au contact est couverte par l'union des
///    tranches des boîtes du voisin qui touchent cette face (équivalent 2D de
///    `SliceShape` + `joinIsNotEmpty(ONLY_FIRST/ONLY_SECOND)`).
fn block_occudes(fluid_h: f32, neighbor_boxes: &[[f32; 6]], direction: Face) -> bool {
    if neighbor_boxes.is_empty() || fluid_h < 1.0e-7 {
        return false;
    }
    let (axis, positive) = match direction {
        Face::East => (0usize, true),
        Face::West => (0, false),
        Face::Up => (1, true),
        Face::Down => (1, false),
        Face::South => (2, true),
        Face::North => (2, false),
    };

    // Chemin rapide : un voisin cube plein occulte toutes les faces
    // latérales et le dessous ; le dessus seulement si h ≈ 1.
    if neighbor_boxes.len() == 1 {
        let b = neighbor_boxes[0];
        if b[0] <= SHAPE_EPS
            && b[1] <= SHAPE_EPS
            && b[2] <= SHAPE_EPS
            && b[3] >= 1.0 - SHAPE_EPS
            && b[4] >= 1.0 - SHAPE_EPS
            && b[5] >= 1.0 - SHAPE_EPS
        {
            return match direction {
                Face::Up => fluid_h >= 1.0 - SHAPE_EPS,
                Face::Down | Face::North | Face::South | Face::West | Face::East => true,
            };
        }
    }

    // Formes de collision Vanilla : au plus 15 boîtes (pc 1.20), donc tout
    // tient sur la pile sans allocation dans le cas courant ; repli tas
    // au-delà de 16.
    const STACK_BOXES: usize = 16;
    let mut shape_min = f32::INFINITY;
    let mut shape_max = f32::NEG_INFINITY;
    let mut valid = 0usize;
    for b in neighbor_boxes {
        let clipped = [
            b[0].clamp(0.0, 1.0),
            b[1].clamp(0.0, 1.0),
            b[2].clamp(0.0, 1.0),
            b[3].clamp(0.0, 1.0),
            b[4].clamp(0.0, 1.0),
            b[5].clamp(0.0, 1.0),
        ];
        if clipped[3] - clipped[0] < 1.0e-7
            || clipped[4] - clipped[1] < 1.0e-7
            || clipped[5] - clipped[2] < 1.0e-7
        {
            continue;
        }
        shape_min = shape_min.min(clipped[axis]);
        shape_max = shape_max.max(clipped[3 + axis]);
        valid += 1;
    }
    if valid == 0 {
        return false;
    }

    // Conditions de bord de `Shapes.blockOccudes`.
    let fluid_max = if axis == 1 { fluid_h } else { 1.0 };
    let fluid_min = 0.0f32;
    if positive {
        if (fluid_max - 1.0).abs() > SHAPE_EPS || shape_min.abs() > SHAPE_EPS {
            return false;
        }
    } else if (shape_max - 1.0).abs() > SHAPE_EPS || fluid_min.abs() > SHAPE_EPS {
        return false;
    }

    // Tranche de la boîte du fluide au contact, projetée sur les 2 autres axes.
    let (u_axis, v_axis) = match axis {
        0 => (1usize, 2usize),
        1 => (0, 2),
        _ => (0, 1),
    };
    let (u1, v1) = match axis {
        0 => (fluid_h, 1.0),
        1 => (1.0, 1.0),
        _ => (1.0, fluid_h),
    };
    let target = ShapeRect {
        u0: 0.0,
        v0: 0.0,
        u1,
        v1,
    };

    let zero = ShapeRect {
        u0: 0.0,
        v0: 0.0,
        u1: 0.0,
        v1: 0.0,
    };
    let mut rect_buf = [zero; STACK_BOXES];
    let mut rect_count = 0usize;
    let mut heap_rects: Option<Vec<ShapeRect>> = if neighbor_boxes.len() > STACK_BOXES {
        Some(Vec::with_capacity(neighbor_boxes.len()))
    } else {
        None
    };

    // Boîtes du voisin qui occupent la tranche au contact :
    // positive → première tranche (min ≈ 0) ; négative → dernière (max ≈ 1).
    for b in neighbor_boxes {
        let clipped = [
            b[0].clamp(0.0, 1.0),
            b[1].clamp(0.0, 1.0),
            b[2].clamp(0.0, 1.0),
            b[3].clamp(0.0, 1.0),
            b[4].clamp(0.0, 1.0),
            b[5].clamp(0.0, 1.0),
        ];
        if clipped[3] - clipped[0] < 1.0e-7
            || clipped[4] - clipped[1] < 1.0e-7
            || clipped[5] - clipped[2] < 1.0e-7
        {
            continue;
        }
        let touches = if positive {
            clipped[axis] <= SHAPE_EPS
        } else {
            clipped[3 + axis] >= 1.0 - SHAPE_EPS
        };
        if !touches {
            continue;
        }
        let rect = ShapeRect {
            u0: clipped[u_axis],
            v0: clipped[v_axis],
            u1: clipped[3 + u_axis],
            v1: clipped[3 + v_axis],
        };
        if let Some(vec) = heap_rects.as_mut() {
            vec.push(rect);
        } else {
            rect_buf[rect_count] = rect;
            rect_count += 1;
        }
    }
    let rects: &[ShapeRect] = match heap_rects.as_ref() {
        Some(vec) => vec.as_slice(),
        None => &rect_buf[..rect_count],
    };
    rects_cover_rect(target, rects)
}

/// Vrai si l'union des `rects` couvre entièrement `target` (balayage sur u
/// avec fusion d'intervalles sur v) — variante sans allocation tas pour les
/// formes usuelles (≤ 16 rectangles projetés).
fn rects_cover_rect(target: ShapeRect, rects: &[ShapeRect]) -> bool {
    const MAX_RECTS: usize = 16;
    let zero = ShapeRect {
        u0: 0.0,
        v0: 0.0,
        u1: 0.0,
        v1: 0.0,
    };
    let mut clipped_buf = [zero; MAX_RECTS];
    let mut heap_clipped: Option<Vec<ShapeRect>> = if rects.len() > MAX_RECTS {
        Some(Vec::with_capacity(rects.len()))
    } else {
        None
    };
    let mut n = 0usize;
    for r in rects {
        let c = ShapeRect {
            u0: r.u0.max(target.u0),
            v0: r.v0.max(target.v0),
            u1: r.u1.min(target.u1),
            v1: r.v1.min(target.v1),
        };
        if c.u1 - c.u0 < 1.0e-7 || c.v1 - c.v0 < 1.0e-7 {
            continue;
        }
        if c.u0 <= target.u0 + SHAPE_EPS
            && c.u1 >= target.u1 - SHAPE_EPS
            && c.v0 <= target.v0 + SHAPE_EPS
            && c.v1 >= target.v1 - SHAPE_EPS
        {
            return true;
        }
        if let Some(vec) = heap_clipped.as_mut() {
            vec.push(c);
        } else {
            clipped_buf[n] = c;
            n += 1;
        }
    }
    if let Some(vec) = heap_clipped.as_ref() {
        if vec.is_empty() {
            return false;
        }
        return rects_cover_rect_generic(target, vec);
    }
    if n == 0 {
        return false;
    }
    let clipped = &clipped_buf[..n];
    let mut cuts = [0.0f32; MAX_RECTS * 2 + 2];
    cuts[0] = target.u0;
    cuts[1] = target.u1;
    let mut cn = 2usize;
    for r in clipped {
        cuts[cn] = r.u0;
        cuts[cn + 1] = r.u1;
        cn += 2;
    }
    cuts[..cn].sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    // Dédoublonnage en place (tolérance `SHAPE_EPS`).
    let mut uniq = 0usize;
    for i in 0..cn {
        if uniq == 0 || (cuts[i] - cuts[uniq - 1]).abs() >= 1.0e-7 {
            cuts[uniq] = cuts[i];
            uniq += 1;
        }
    }
    let mut spans = [(0.0f32, 0.0f32); MAX_RECTS];
    for w in 0..uniq.saturating_sub(1) {
        let a = cuts[w];
        let b = cuts[w + 1];
        if b - a < 1.0e-7 {
            continue;
        }
        let mid = (a + b) * 0.5;
        let mut sn = 0usize;
        for r in clipped {
            if r.u0 <= mid && mid <= r.u1 {
                spans[sn] = (r.v0, r.v1);
                sn += 1;
            }
        }
        spans[..sn].sort_by(|x, y| {
            x.0.partial_cmp(&y.0)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| x.1.partial_cmp(&y.1).unwrap_or(std::cmp::Ordering::Equal))
        });
        let mut covered = target.v0;
        for &(v0, v1) in &spans[..sn] {
            if v0 > covered + SHAPE_EPS {
                return false;
            }
            if v1 > covered {
                covered = v1;
            }
            if covered >= target.v1 - SHAPE_EPS {
                break;
            }
        }
        if covered < target.v1 - SHAPE_EPS {
            return false;
        }
    }
    true
}

/// Repli avec allocation pour un nombre inhabituel de rectangles (> 16).
fn rects_cover_rect_generic(target: ShapeRect, clipped: &[ShapeRect]) -> bool {
    let mut cuts: Vec<f32> = Vec::with_capacity(clipped.len() * 2 + 2);
    cuts.push(target.u0);
    cuts.push(target.u1);
    for r in clipped {
        cuts.push(r.u0);
        cuts.push(r.u1);
    }
    cuts.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    cuts.dedup_by(|a, b| (*a - *b).abs() < 1.0e-7);
    for pair in cuts.windows(2) {
        let (a, b) = (pair[0], pair[1]);
        if b - a < 1.0e-7 {
            continue;
        }
        let mid = (a + b) * 0.5;
        let mut spans: Vec<(f32, f32)> = clipped
            .iter()
            .filter(|r| r.u0 <= mid && mid <= r.u1)
            .map(|r| (r.v0, r.v1))
            .collect();
        spans.sort_by(|x, y| {
            x.0.partial_cmp(&y.0)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| x.1.partial_cmp(&y.1).unwrap_or(std::cmp::Ordering::Equal))
        });
        let mut covered = target.v0;
        for (v0, v1) in spans {
            if v0 > covered + SHAPE_EPS {
                return false;
            }
            if v1 > covered {
                covered = v1;
            }
            if covered >= target.v1 - SHAPE_EPS {
                break;
            }
        }
        if covered < target.v1 - SHAPE_EPS {
            return false;
        }
    }
    true
}

/// `HalfTransparentBlock` / `LeavesBlock` (Vanilla `LiquidBlockRenderer` :
/// `waterOverlay` remplace la texture « flow » sur les faces latérales de
/// l'eau adjacentes à ces blocs).
fn neighbor_uses_water_overlay(state: u16) -> bool {
    match fluid_state_flags(state) {
        Some(flags) => flags & FLAG_WATER_OVERLAY != 0,
        None => neighbor_uses_water_overlay_raw(state),
    }
}

/// Maximum **par composante** (skylight, blocklight) de deux lumières packées
/// (Vanilla `LiquidBlockRenderer.getLightColor` : `k > l ? k : l` par nibble).
#[inline]
fn max_light(a: u8, b: u8) -> u8 {
    use crate::world::chunk::light::{block_light_of, pack_light, sky_light_of};
    pack_light(
        sky_light_of(a).max(sky_light_of(b)),
        block_light_of(a).max(block_light_of(b)),
    )
}

/// Vanilla `LiquidBlockRenderer.getHeight` : hauteur visible d'un fluide
/// (1.0 si le même fluide est au-dessus, sinon hauteur propre). Le waterlogging
/// est une source (`getOwnHeight` = 8/9).
fn surface_height(ctx: &MeshCtx, kind: FluidKind, x: i32, y: i32, z: i32, state: u16) -> f32 {
    if fluid_of_state_or_waterlogged(ctx.state(x, y + 1, z)) == Some(kind) {
        1.0
    } else {
        fluid_own_height_or_waterlogged(state)
    }
}

/// `BlockState.isSolid()` (`BlockBehaviour.BlockStateBase.calculateSolid`) :
/// `forceSolidOn` → vrai, `forceSolidOff` → faux, sinon forme de collision non
/// vide et (`bounds.getSize() >= 0.7291666666666666` ou hauteur ≥ 1).
///
/// Les listes `forceSolidOn`/`forceSolidOff` reprennent `Blocks.java`
/// (motifs pour les familles : panneaux, bannières, plaques de pression,
/// clôtures, murets, boîtes de shulker, améthyste).
fn is_legacy_solid(state: u16) -> bool {
    match fluid_state_flags(state) {
        Some(flags) => flags & FLAG_LEGACY_SOLID != 0,
        None => is_legacy_solid_raw(state),
    }
}

/// Hauteur d'un **voisin** pour le moyennage des coins :
/// `-1.0` si le bloc est solide (`BlockState.isSolid()`, ignoré par la moyenne
/// pondérée), `0.0` sinon, ou la hauteur du fluide s'il est du même type (bloc
/// waterloggé compris).
fn neighbor_height(ctx: &MeshCtx, kind: FluidKind, x: i32, y: i32, z: i32) -> f32 {
    let state = ctx.state(x, y, z);
    if fluid_of_state_or_waterlogged(state) == Some(kind) {
        return surface_height(ctx, kind, x, y, z, state);
    }
    if is_legacy_solid(state) {
        -1.0
    } else {
        0.0
    }
}

/// Vanilla `LiquidBlockRenderer.addWeightedHeight` : une hauteur ≥ 0.8 pèse 10,
/// une hauteur ≥ 0 pèse 1, une hauteur négative (solide) est ignorée.
fn add_weighted(sum: &mut f32, weight: &mut f32, h: f32) {
    if h >= 0.8 {
        *sum += h * 10.0;
        *weight += 10.0;
    } else if h >= 0.0 {
        *sum += h;
        *weight += 1.0;
    }
}

/// Vanilla `LiquidBlockRenderer.calculateAverageHeight` : moyenne pondérée de
/// la hauteur du bloc, de ses 2 voisins adjacents (`side_a`, `side_b`) et de la
/// diagonale (uniquement si un des deux voisins est plus haut que 0).
fn average_height(self_h: f32, side_a: f32, side_b: f32, diagonal: f32) -> f32 {
    if side_a >= 1.0 || side_b >= 1.0 {
        return 1.0;
    }
    let (mut sum, mut weight) = (0.0f32, 0.0f32);
    if side_a > 0.0 || side_b > 0.0 {
        if diagonal >= 1.0 {
            return 1.0;
        }
        add_weighted(&mut sum, &mut weight, diagonal);
    }
    add_weighted(&mut sum, &mut weight, self_h);
    add_weighted(&mut sum, &mut weight, side_a);
    add_weighted(&mut sum, &mut weight, side_b);
    if weight > 0.0 {
        sum / weight
    } else {
        self_h
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::block::{default_state, state_with};
    use crate::world::chunk::{Chunk, BLOCK_GLASS, BLOCK_OAK_LEAVES, BLOCK_OAK_SLAB, BLOCK_STONE, BLOCK_WATER};
    use crate::world::fluid::{fluid_of_state, fluid_source_state, state_level};

    fn data() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        // Registre de rendu (occlusion) : sans lui, aucun bloc n'est opaque et
        // les faces du dessous ne seraient jamais masquées.
        crate::world::mesher::greedy::init_test_registry();
    }

    /// Vertices de la face du dessus au coin (x, z) monde.
    fn top_ys_at(mesh: &crate::world::mesher::GreedyMesh, x: f32, z: f32) -> Vec<f32> {
        let mut ys: Vec<f32> = mesh
            .transparent_vertices
            .iter()
            .filter(|v| {
                v.face_id() == Face::Up as u8
                    && (v.world_position(mesh.origin)[0] - x).abs() < 0.02
                    && (v.world_position(mesh.origin)[2] - z).abs() < 0.02
            })
            .map(|v| v.world_position(mesh.origin)[1])
            .collect();
        ys.sort_by(|a, b| a.partial_cmp(b).unwrap());
        ys
    }

    /// Une source d'eau isolée sur un sol : la surface est à 8/9 - 0.001 au
    /// centre d'un bassin 3×3 (tous les voisins sont de l'eau).
    #[test]
    fn surface_source_a_0875() {
        data();
        let mut chunk = Chunk::new(0, 0);
        for x in 6..=10 {
            for z in 6..=10 {
                chunk.set_block(x, 9, z, BLOCK_STONE);
                chunk.set_block(x, 10, z, BLOCK_WATER);
            }
        }
        chunk.dirty = false;
        let mesh = GreedyMesher::mesh_chunk(&chunk);

        // Bloc central (8, 10, 8) : les 4 coins sont à 8/9. Chaque coin est
        // partagé par 4 blocs du bassin et chaque dessus est émis recto+verso
        // (`shouldRenderBackwardUpFace`) → 8 sommets.
        for (x, z) in [(8.0, 8.0), (8.0, 9.0), (9.0, 8.0), (9.0, 9.0)] {
            let ys = top_ys_at(&mesh, x, z);
            assert_eq!(ys.len(), 8, "8 sommets du coin ({x}, {z})");
            for y in &ys {
                assert!(
                    (y - (10.0 + 8.0 / 9.0 - 0.001)).abs() < 0.02,
                    "hauteur de source en ({x}, {z}) : {y} (attendu 10.874)"
                );
            }
        }
        // Aucun cube plein : pas de sommet à y = 11 (ancien rendu).
        assert!(
            mesh.transparent_vertices
                .iter()
                .all(|v| v.world_position(mesh.origin)[1] < 11.0),
            "plus de cube plein pour l'eau"
        );
        // Le chunk ne contient plus de quads d'eau dans l'opaque.
        assert!(mesh
            .opaque_vertices
            .iter()
            .all(|v| v.block_id() != BLOCK_WATER));
    }

    /// Hauteurs de rendu par niveau (0..7) : source 8/9, level n → (8-n)/9,
    /// avec la moyenne pondérée Vanilla d'un bloc isolé (voisins air → 0).
    #[test]
    fn hauteurs_par_niveau_dans_le_mesh() {
        data();
        let mut chunk = Chunk::new(0, 0);
        // Un bloc tous les 2 en x : isolé (voisins air).
        for level in 0..=7u8 {
            let x = 2 * level as usize + 1;
            chunk.set_block(x, 9, 8, BLOCK_STONE);
            let state = if level == 0 {
                fluid_source_state(FluidKind::Water)
            } else {
                state_with(BLOCK_WATER, &[("level", &level.to_string())]).unwrap()
            };
            chunk.set_state(x, 10, 8, state);
            assert_eq!(state_level(state), level);
        }
        chunk.dirty = false;
        let mesh = GreedyMesher::mesh_chunk(&chunk);

        for level in 0..=7u8 {
            let x = (2 * level as usize + 1) as f32;
            let west = top_ys_at(&mesh, x, 8.0);
            let east = top_ys_at(&mesh, x + 1.0, 8.0);
            assert_eq!(west.len(), 2, "2 sommets (recto/verso) du bord ouest pour level {level}");
            assert_eq!(east.len(), 2, "2 sommets (recto/verso) du bord est pour level {level}");
            let own = if level == 0 {
                8.0 / 9.0
            } else {
                (8 - level) as f32 / 9.0
            };
            // Bloc isolé : moyenne pondérée avec deux voisins à 0.
            let corner = if own >= 0.8 {
                own * 10.0 / 12.0
            } else {
                own / 3.0
            };
            for y in west.iter().chain(east.iter()) {
                assert!(
                    (y - (10.0 + corner - 0.001)).abs() < 0.02,
                    "level {level} : {y} vs {}",
                    10.0 + corner - 0.001
                );
            }
        }
    }

    /// **Pente** entre deux niveaux adjacents : la surface descend vers le
    /// niveau le plus bas et les deux blocs se raccordent sur l'arête commune.
    #[test]
    fn pente_entre_deux_niveaux() {
        data();
        let mut chunk = Chunk::new(0, 0);
        // Sol sous les deux blocs.
        chunk.set_block(8, 9, 8, BLOCK_STONE);
        chunk.set_block(9, 9, 8, BLOCK_STONE);
        // Source (level 0) à l'ouest, level 3 à l'est.
        chunk.set_state(8, 10, 8, fluid_source_state(FluidKind::Water));
        chunk.set_state(
            9,
            10,
            8,
            state_with(BLOCK_WATER, &[("level", "3")]).unwrap(),
        );
        chunk.dirty = false;
        let mesh = GreedyMesher::mesh_chunk(&chunk);

        let west_nw = top_ys_at(&mesh, 8.0, 8.0); // coin NW de la source
        let west_sw = top_ys_at(&mesh, 8.0, 9.0); // coin SW de la source
        let joint_n = top_ys_at(&mesh, 9.0, 8.0); // arête nord commune
        let joint_s = top_ys_at(&mesh, 9.0, 9.0); // arête sud commune
        let east_ne = top_ys_at(&mesh, 10.0, 8.0); // coin NE du level 3
        let east_se = top_ys_at(&mesh, 10.0, 9.0); // coin SE du level 3
        // Chaque dessus est émis recto+verso : 2 sommets par coin/arête.
        assert_eq!(west_nw.len(), 2);
        assert_eq!(west_sw.len(), 2);
        assert_eq!(joint_n.len(), 4, "2 blocs × 2 faces se touchent sur l'arête commune");
        assert_eq!(joint_s.len(), 4);
        assert_eq!(east_ne.len(), 2);
        assert_eq!(east_se.len(), 2);

        // La surface descend d'ouest en est.
        assert!(
            west_nw[0] > joint_n[0],
            "pente ouest → arête : {west_nw:?} vs {joint_n:?}"
        );
        assert!(
            joint_n[0] > east_ne[0],
            "pente arête → est : {joint_n:?} vs {east_ne:?}"
        );
        // Raccord continu sur l'arête commune (les deux blocs donnent la même
        // hauteur, au nord comme au sud).
        assert!(
            (joint_n[1] - joint_n[0]).abs() < 0.02,
            "raccord source/level 3 au nord : {joint_n:?}"
        );
        assert!(
            (joint_s[1] - joint_s[0]).abs() < 0.02,
            "raccord source/level 3 au sud : {joint_s:?}"
        );
        assert!((joint_n[0] - joint_s[0]).abs() < 0.02);
        // Le coin est du level 3 vaut sa hauteur propre (5/9) : la moyenne avec
        // l'air voisin à l'est donne 5/27 ≈ 0.185 (décalée de -0.001).
        assert!(
            (east_ne[0] - (10.0 + 0.1852 - 0.001)).abs() < 0.02,
            "coin est : {east_ne:?}"
        );
        assert!((east_ne[0] - east_se[0]).abs() < 0.02);
    }

    /// **Pas de fusion entre niveaux différents** : deux blocs d'eau adjacents
    /// de niveaux distincts produisent deux quads du dessus (8 sommets), avec
    /// des hauteurs différentes.
    #[test]
    fn pas_de_fusion_entre_niveaux() {
        data();
        let mut chunk = Chunk::new(0, 0);
        for x in 8..=9 {
            chunk.set_block(x, 9, 8, BLOCK_STONE);
        }
        chunk.set_state(
            8,
            10,
            8,
            state_with(BLOCK_WATER, &[("level", "1")]).unwrap(),
        );
        chunk.set_state(
            9,
            10,
            8,
            state_with(BLOCK_WATER, &[("level", "5")]).unwrap(),
        );
        chunk.dirty = false;
        let mesh = GreedyMesher::mesh_chunk(&chunk);

        let top: Vec<&GreedyVertex> = mesh
            .transparent_vertices
            .iter()
            .filter(|v| v.face_id() == Face::Up as u8)
            .collect();
        assert_eq!(top.len(), 16, "2 blocs × 2 faces (recto/verso) distincts (pas de fusion)");
        let ys: Vec<f32> = top.iter().map(|v| v.world_position(mesh.origin)[1]).collect();
        let min = ys.iter().cloned().fold(f32::INFINITY, f32::min);
        let max = ys.iter().cloned().fold(f32::NEG_INFINITY, f32::max);
        assert!(max - min > 0.1, "hauteurs différentes : {ys:?}");
        // Niveau 1 : coin ouest isolé (moyenne avec l'air) ≈ 0.259 - 0.001 ;
        // niveau 5 : coin est isolé ≈ 0.111 - 0.001.
        assert!(
            top.iter()
                .any(|v| v.world_position(mesh.origin)[0] == 8.0 && (v.world_position(mesh.origin)[1] - 10.2583).abs() < 0.02),
            "niveau 1 haut : {ys:?}"
        );
        assert!(
            top.iter()
                .any(|v| v.world_position(mesh.origin)[0] == 10.0 && (v.world_position(mesh.origin)[1] - 10.1101).abs() < 0.02),
            "niveau 5 bas : {ys:?}"
        );
    }

    /// Une colonne d'eau couverte (même fluide au-dessus) ne rend ni face du
    /// dessus ni faces latérales internes : seuls les côtés exposés restent.
    #[test]
    fn colonne_deau_pleine() {
        data();
        let mut chunk = Chunk::new(0, 0);
        chunk.set_block(8, 8, 8, BLOCK_STONE);
        chunk.set_block(8, 9, 8, BLOCK_WATER);
        chunk.set_block(8, 10, 8, BLOCK_WATER);
        chunk.dirty = false;
        let mesh = GreedyMesher::mesh_chunk(&chunk);
        let top: Vec<&GreedyVertex> = mesh
            .transparent_vertices
            .iter()
            .filter(|v| v.face_id() == Face::Up as u8)
            .collect();
        // Un seul dessus (émis recto+verso = 8 sommets) : celui du bloc du
        // haut (le bas est couvert).
        assert_eq!(top.len(), 8, "un seul dessus (2 faces) pour la colonne");
        // Bloc du haut isolé : coins moyennés avec l'air (8/9 × 10/12).
        let corner = (8.0 / 9.0) * 10.0 / 12.0;
        assert!(
            top.iter()
                .all(|v| (v.world_position(mesh.origin)[1] - (10.0 + corner - 0.001)).abs() < 0.02),
            "dessus à la hauteur moyennée : {:?}",
            top.iter().map(|v| v.world_position(mesh.origin)[1]).collect::<Vec<_>>()
        );
        // Les faces est/ouest/nord/sud du bloc du bas ne sont pas masquées par
        // le bloc du haut (même fluide) : chaque bloc a ses 4 côtés exposés,
        // chacun émis recto+verso (texture flow).
        for face in [Face::North, Face::South, Face::West, Face::East] {
            let count = mesh
                .transparent_vertices
                .iter()
                .filter(|v| v.face_id() == face as u8)
                .count();
            assert_eq!(count, 16, "2 blocs × 2 faces (recto/verso) × 4 sommets pour {face:?}");
        }
    }

    /// **Bloc waterloggé** : la source d'eau du bloc hôte est rendue à la
    /// hauteur `getHeight` (8/9, moyennée comme l'eau normale), avec la texture
    /// de l'eau, et les faces couvertes par la forme du bloc hôte (ici le
    /// dessous d'une trappe fermée) ne sont pas émises.
    #[test]
    fn surface_eau_waterloggee() {
        data();
        let mut chunk = Chunk::new(0, 0);
        let trapdoor = crate::minecraft_data::id_by_name("oak_trapdoor").unwrap();
        let wet = state_with(trapdoor, &[("waterlogged", "true")]).unwrap();
        chunk.set_block(8, 9, 8, BLOCK_STONE);
        chunk.set_state(8, 10, 8, wet);
        chunk.dirty = false;
        let mesh = GreedyMesher::mesh_chunk(&chunk);

        // La surface d'eau est émise (identifiant/texture de l'eau), pas le
        // bloc hôte.
        let water: Vec<&GreedyVertex> = mesh
            .transparent_vertices
            .iter()
            .filter(|v| v.block_id() == BLOCK_WATER)
            .collect();
        assert!(!water.is_empty(), "la source waterloggée doit être rendue");
        assert!(
            water.iter().any(|v| v.face_id() == Face::Up as u8),
            "face du dessus rendue"
        );
        // Hauteur : source isolée → 8/9 moyenné avec l'air (10/12), sous 11.
        let top: Vec<f32> = water
            .iter()
            .filter(|v| v.face_id() == Face::Up as u8)
            .map(|v| v.world_position(mesh.origin)[1])
            .collect();
        assert!(
            top.iter().all(|y| *y > 10.5 && *y < 11.0),
            "surface d'eau waterloggée à ~10.74 : {top:?}"
        );
        // Le dessous est couvert par la trappe (face interne) : pas de face
        // Down d'eau.
        assert!(
            !water.iter().any(|v| v.face_id() == Face::Down as u8),
            "pas de face du dessous dans le bloc hôte"
        );
    }

    /// La lave est rendue à hauteur variable elle aussi, et le sol bloque la
    /// face du dessous.
    #[test]
    fn lave_a_hauteur_variable() {
        data();
        let mut chunk = Chunk::new(0, 0);
        chunk.set_block(8, 9, 8, BLOCK_STONE);
        chunk.set_state(8, 10, 8, fluid_source_state(FluidKind::Lava));
        chunk.dirty = false;
        let mesh = GreedyMesher::mesh_chunk(&chunk);
        assert!(
            mesh.transparent_vertices
                .iter()
                .any(|v| v.block_id() == crate::world::chunk::BLOCK_LAVA),
            "lave émise dans le buffer transparent"
        );
        // La face du dessous est masquée par la pierre.
        assert!(
            !mesh
                .transparent_vertices
                .iter()
                .any(|v| v.face_id() == Face::Down as u8),
            "pas de dessous sur un sol plein"
        );
        // Aucun sommet au-dessus de la surface de la source (10 + 8/9).
        assert!(
            mesh.transparent_vertices
                .iter()
                .all(|v| v.world_position(mesh.origin)[1] <= 10.0 + 8.0 / 9.0),
            "pas de cube plein"
        );
    }

    /// **Intégration simulation + mesher** : une source étalée par
    /// `tick_fluids` produit une surface qui descend à chaque niveau (les
    /// arêtes communes entre niveaux sont strictement décroissantes).
    #[test]
    fn integration_simulation_puis_mesh() {
        data();
        let mut world = crate::world::world::World::with_seed(21);
        world.get_or_create_chunk(0, 0);
        // Sol à y=299 (au-dessus du terrain généré, comme les tests de sim).
        for x in 0..CHUNK_SIZE_X as i32 {
            for z in 0..CHUNK_SIZE_Z as i32 {
                world.set_block_world(x, 299, z, BLOCK_STONE);
            }
        }
        world.set_state_world(8, 300, 8, fluid_source_state(FluidKind::Water));
        for _ in 0..100 {
            world.tick_fluids();
        }

        let arc = world.get_chunk(0, 0).unwrap();
        let mesh = {
            let chunk = arc.lock().unwrap();
            GreedyMesher::mesh_chunk(&chunk)
        };
        // Hauteur de l'arête commune au plan x (max des sommets du coin nord),
        // en ne gardant que la nappe de test (l'océan généré est à y≈126).
        let joint = |x: f32| -> f32 {
            top_ys_at(&mesh, x, 8.0)
                .into_iter()
                .filter(|y| (300.0..302.0).contains(y))
                .fold(f32::NEG_INFINITY, f32::max)
        };
        let heights: Vec<f32> = (9..=12).map(|x| joint(x as f32)).collect();
        for w in heights.windows(2) {
            assert!(
                w[0] > w[1] + 0.01,
                "la surface descend à chaque niveau : {heights:?}"
            );
        }
        assert!(joint(9.0) > 300.8, "premier joint haut : {}", joint(9.0));
        assert!(joint(12.0) < 300.5, "dernier joint bas : {}", joint(12.0));
    }

    /// **Couleur d'eau par biome** : un océan réel (graine 42, chunk
    /// (-375, -349) = `warm_ocean`) teinte ses quads d'eau avec
    /// `effects.water_color` (0x43D5EE) — chaque colonne garde sa couleur.
    #[test]
    fn eau_teintee_par_le_biome() {
        data();
        let mut world = crate::world::world::World::with_seed(42);
        let arc = world.get_or_create_chunk(-375, -349);
        let chunk = arc.lock().unwrap();
        let mesh = GreedyMesher::mesh_chunk_with_seed(
            &chunk,
            &crate::world::world::NeighborBorders::default(),
            Some(42),
        );
        let tints = crate::world::mesher::biome_color::ChunkBiomeTints::new(&chunk, Some(42));
        let quantize = |tint: [f32; 3]| {
            [
                crate::world::mesher::greedy::pack_tint(tint[0]),
                crate::world::mesher::greedy::pack_tint(tint[1]),
                crate::world::mesher::greedy::pack_tint(tint[2]),
            ]
        };
        let warm = quantize(crate::world::mesher::biome_color::color_tint(0x43D5EE));

        let mut tops = 0usize;
        let mut warm_tops = 0usize;
        for quad in mesh.transparent_vertices.chunks_exact(4) {
            if quad
                .iter()
                .any(|v| v.block_id() != BLOCK_WATER || v.face_id() != Face::Up as u8)
            {
                continue;
            }
            tops += 1;
            // Origine = coin min (les quads d'eau couvrent exactement 1 bloc).
            let ox = quad.iter().map(|v| v.world_position(mesh.origin)[0] as i32).min().unwrap();
            let oz = quad.iter().map(|v| v.world_position(mesh.origin)[2] as i32).min().unwrap();
            let col = tints
                .column((ox & 15) as usize, (oz & 15) as usize)
                .expect("colonne océan résolue");
            let got = quad[0].tint_bytes();
            assert_eq!(
                got,
                quantize(col.water),
                "eau ({ox}, {oz}) : couleur du biome"
            );
            if got == warm {
                warm_tops += 1;
            }
        }
        assert!(tops > 0, "l'océan doit produire des dessus d'eau");
        assert!(
            warm_tops > 0,
            "graine 42, chunk (-375, -349) : l'océan tiède (warm_ocean, 0x43D5EE) \
             doit teinter une partie de l'eau ({warm_tops}/{tops} quads)"
        );
    }

    /// Le registre de rendu n'est pas requis : les états d'eau/`lava` suffisent
    /// (détection par bloc Prismarine), et le mesher ne panique pas sans atlas.
    #[test]
    fn rendu_sans_atlas() {
        data();
        let mut chunk = Chunk::new(0, 0);
        chunk.set_state(3, 10, 3, fluid_source_state(FluidKind::Water));
        chunk.set_state(4, 10, 3, default_state(BLOCK_WATER));
        chunk.dirty = false;
        let mesh = GreedyMesher::mesh_chunk(&chunk);
        assert!(!mesh.transparent_vertices.is_empty());
    }

    /// **Intégration worldgen** : un chunk d'océan réel (graine 42, coordonnées
    /// du test `biome_specific_materials` : `warm_ocean` en (-375, -349)) a ses
    /// surfaces d'eau à 8/9 et ne contient plus aucun cube plein d'eau.
    #[test]
    fn ocean_genere_surface_a_0875() {
        data();
        let mut world = crate::world::world::World::with_seed(42);
        let arc = world.get_or_create_chunk(-375, -349);

        // Bloc d'eau de surface : source avec de l'**air** au-dessus (une
        // poche d'aquifère sous la pierre n'émet pas de face du dessus).
        let is_source_surface = |chunk: &Chunk, xx: usize, zz: usize, y: usize| {
            let s = chunk.get_state(xx, y, zz);
            fluid_of_state(s) == Some(FluidKind::Water)
                && crate::world::fluid::state_level(s) == 0
                && crate::world::block::is_air_state(chunk.get_state(xx, y + 1, zz))
        };
        let found = {
            let chunk = arc.lock().unwrap();
            let mut found = None;
            'search: for y in 1..CHUNK_SIZE_Y - 1 {
                for x in 1..CHUNK_SIZE_X - 1 {
                    for z in 1..CHUNK_SIZE_Z - 1 {
                        // Voisinage 3×3 complet : tous des sources de surface →
                        // les coins des 4 blocs partageant (x, z) valent 8/9.
                        let ok = (-1..=1).all(|dx: i32| {
                            (-1..=1).all(|dz: i32| {
                                is_source_surface(
                                    &chunk,
                                    (x as i32 + dx) as usize,
                                    (z as i32 + dz) as usize,
                                    y,
                                )
                            })
                        });
                        if ok {
                            found = Some((x, y, z));
                            break 'search;
                        }
                    }
                }
            }
            found
        };
        let (x, y, z) = found.expect("l'océan généré doit contenir une colonne d'eau de surface");
        let (chunk_x, chunk_z) = {
            let chunk = arc.lock().unwrap();
            (chunk.chunk_x, chunk.chunk_z)
        };

        let mesh = {
            let chunk = arc.lock().unwrap();
            GreedyMesher::mesh_chunk(&chunk)
        };
        let wx = (chunk_x * CHUNK_SIZE_X as i32 + x as i32) as f32;
        let wz = (chunk_z * CHUNK_SIZE_Z as i32 + z as i32) as f32;
        // D'autres surfaces d'eau peuvent exister à une autre hauteur au même
        // (x, z) (aquifères) : on ne garde que celles de la surface trouvée.
        let expected = y as f32 + 8.0 / 9.0 - 0.001;
        let ys: Vec<f32> = top_ys_at(&mesh, wx, wz)
            .into_iter()
            .filter(|v| (v - expected).abs() < 0.02)
            .collect();
        assert_eq!(ys.len(), 8, "4 blocs × 2 faces (recto/verso) partagent le coin ({wx}, {wz})");
        for v in &ys {
            assert!(
                (v - expected).abs() < 0.02,
                "surface d'océan : {v} (attendu {expected})"
            );
        }
        // Plus aucun cube plein sur la surface trouvée : aucun sommet de
        // dessus d'eau à une hauteur entière (l'ancien rendu en cube plein
        // émettait y + 1.0 exactement, alors que le nouveau est toujours
        // abaissé de 0.001). On se limite à la surface trouvée : d'autres
        // faces (aquifères, dessus cachés sous plafond) peuvent exister à
        // d'autres hauteurs sur la même colonne.
        assert!(
            mesh.transparent_vertices
                .iter()
                .filter(|v| {
                    let p = v.world_position(mesh.origin);
                    v.face_id() == Face::Up as u8
                        && p[0] == wx
                        && p[2] == wz
                        && (p[1] - expected).abs() < 0.1
                })
                .all(|v| (v.world_position(mesh.origin)[1]
                    - v.world_position(mesh.origin)[1].round())
                .abs()
                    > 1e-4),
            "cube plein sur la colonne de surface ({wx}, {wz})"
        );
    }

    /// Le fluide en bordure de chunk lit le snapshot **par état** du voisin :
    /// un voisin `water[level=1]` en +x crée une pente [1, 0] depuis la source
    /// x=15 (et non un état par défaut source qui donnerait un flux nul).
    #[test]
    fn flux_utilise_etat_de_bordure_exact() {
        data();
        let source = fluid_source_state(FluidKind::Water);
        let level1 = crate::world::block::state_with(BLOCK_WATER, &[("level", "1")]).unwrap();
        let mut chunk = Chunk::new(0, 0);
        chunk.set_state(15, 10, 8, source);
        chunk.dirty = false;
        // Snapshot bloc seul (+x `BLOCK_WATER` partout, y=10, z=8) : l'état
        // retombe sur la source par défaut -> aucun flux.
        let mut nb_bloc = crate::world::world::NeighborBorders::default();
        let mut col: Vec<u16> = vec![crate::world::chunk::BLOCK_AIR; crate::world::chunk::CHUNK_SIZE_Y * crate::world::chunk::CHUNK_SIZE_Z];
        for z in 0..crate::world::chunk::CHUNK_SIZE_Z {
            col[z * crate::world::chunk::CHUNK_SIZE_Y + 10] = BLOCK_WATER;
        }
        nb_bloc.pos_x = Some(col.clone().into_boxed_slice());
        let ctx = MeshCtx { chunk: &chunk, nb: &nb_bloc, origin: [0.0; 3] };
        assert_eq!(
            GreedyMesher::fluid_flow(&ctx, FluidKind::Water, 15, 10, 8, source),
            [0.0, 0.0],
            "snapshot bloc seul : état par défaut source"
        );
        // Même bloc avec snapshot d'état exact level=1 : pente vers +x.
        let mut nb = nb_bloc.clone();
        let mut states: Vec<u16> = vec![crate::world::chunk::BLOCK_AIR; crate::world::chunk::CHUNK_SIZE_Y * crate::world::chunk::CHUNK_SIZE_Z];
        states[8 * crate::world::chunk::CHUNK_SIZE_Y + 10] = level1;
        nb.pos_x_state = Some(states.into_boxed_slice());
        let ctx = MeshCtx { chunk: &chunk, nb: &nb, origin: [0.0; 3] };
        assert_eq!(
            GreedyMesher::fluid_flow(&ctx, FluidKind::Water, 15, 10, 8, source),
            [1.0, 0.0],
            "snapshot par état : pente +X"
        );
    }

    /// `FlowingFluid.getFlow` + UV animées : une pente vers l'est fait tourner
    /// les UV du dessus (texture « flow », `atan2(z, x) - π/2`) ; l'eau plate
    /// garde les coins (0,0)-(1,1).
    #[test]
    fn uv_animees_selon_get_flow() {
        data();
        let water_level1 =
            crate::world::block::state_with(BLOCK_WATER, &[("level", "1")]).unwrap();
        let nb = crate::world::world::NeighborBorders::default();
        let source = fluid_source_state(FluidKind::Water);
        // Eau plate : source entourée de même niveau → UV droits.
        let mut flat = Chunk::new(0, 0);
        for x in 7..=9 {
            for z in 7..=9 {
                flat.set_state(x, 10, z, source);
            }
        }
        flat.dirty = false;
        let ctx = MeshCtx {
            chunk: &flat,
            nb: &nb,
            origin: [0.0, 0.0, 0.0],
        };
        let flow = GreedyMesher::fluid_flow(&ctx, FluidKind::Water, 8, 10, 8, source);
        assert_eq!(flow, [0.0, 0.0], "eau plate : flow nul");

        // Pente vers l'est : source (8,10,8) + voisin `level=1` (9,10,8).
        let mut sloped = Chunk::new(0, 0);
        let source = fluid_source_state(FluidKind::Water);
        sloped.set_state(8, 10, 8, source);
        sloped.set_state(9, 10, 8, water_level1);
        sloped.dirty = false;
        let ctx = MeshCtx {
            chunk: &sloped,
            nb: &nb,
            origin: [0.0, 0.0, 0.0],
        };
        let flow = GreedyMesher::fluid_flow(&ctx, FluidKind::Water, 8, 10, 8, source);
        assert_eq!(flow, [1.0, 0.0], "pente +X");

        // Le quad du dessus des cellules d'eau utilise les UV tournés
        // (0.25/0.75) et non les coins (0/1) de la texture « still ».
        let mesh = GreedyMesher::mesh_chunk(&sloped);
        let uvs: Vec<[f32; 2]> = mesh
            .transparent_vertices
            .iter()
            .filter(|v| v.face_id() == Face::Up as u8 && v.block_id() == BLOCK_WATER)
            .map(|v| v.tex_coords())
            .collect();
        assert!(!uvs.is_empty(), "des sommets de dessus d'eau");
        for uv in &uvs {
            assert!(
                (uv[0] - 0.25).abs() < 0.01 || (uv[0] - 0.75).abs() < 0.01,
                "u tourné : {uv:?}"
            );
            assert!(
                (uv[1] - 0.25).abs() < 0.01 || (uv[1] - 0.75).abs() < 0.01,
                "v tourné : {uv:?}"
            );
        }
    }

    /// Rotation UV Vanilla pour les 4 directions de courant : formules
    /// `s = sin(atan2(z,x)-π/2)·0.25`, `c = cos(...)·0.25` ; ordre SW, SE, NE,
    /// NW (= v2, v3, v4, v1 de `LiquidBlockRenderer.tesselate`).
    #[test]
    fn rotation_uv_quatre_directions_de_courant() {
        let cases: [((f32, f32), [[f32; 2]; 4]); 4] = [
            // +X
            (
                (1.0, 0.0),
                [[0.25, 0.25], [0.25, 0.75], [0.75, 0.75], [0.75, 0.25]],
            ),
            // -X
            (
                (-1.0, 0.0),
                [[0.75, 0.75], [0.75, 0.25], [0.25, 0.25], [0.25, 0.75]],
            ),
            // +Z
            (
                (0.0, 1.0),
                [[0.25, 0.75], [0.75, 0.75], [0.75, 0.25], [0.25, 0.25]],
            ),
            // -Z
            (
                (0.0, -1.0),
                [[0.75, 0.25], [0.25, 0.25], [0.25, 0.75], [0.75, 0.75]],
            ),
        ];
        for ((fx, fz), expected) in cases {
            let got = rotated_top_uvs(fx, fz);
            for corner in 0..4 {
                assert!(
                    (got[corner][0] - expected[corner][0]).abs() < 1e-5
                        && (got[corner][1] - expected[corner][1]).abs() < 1e-5,
                    "flow ({fx}, {fz}) coin {corner} : {:?} vs {:?}",
                    got[corner], expected[corner]
                );
            }
        }
    }

    /// Intégration : le dessus de la source tourne selon la direction du
    /// courant (`getFlow`), pour les 4 pentes cardinales ; chaque coin du quad
    /// reçoit l'UV de la table Vanilla (au shrink `uvShrinkRatio` près).
    #[test]
    fn uv_dessus_source_quatre_directions() {
        data();
        let source = fluid_source_state(FluidKind::Water);
        let level1 = crate::world::block::state_with(BLOCK_WATER, &[("level", "1")]).unwrap();
        // (voisin level=1, table attendue dans l'ordre SW, SE, NE, NW)
        let cases: [((usize, usize), [[f32; 2]; 4]); 4] = [
            (
                (9, 8),
                [[0.25, 0.25], [0.25, 0.75], [0.75, 0.75], [0.75, 0.25]],
            ),
            (
                (7, 8),
                [[0.75, 0.75], [0.75, 0.25], [0.25, 0.25], [0.25, 0.75]],
            ),
            (
                (8, 9),
                [[0.25, 0.75], [0.75, 0.75], [0.75, 0.25], [0.25, 0.25]],
            ),
            (
                (8, 7),
                [[0.75, 0.25], [0.25, 0.25], [0.25, 0.75], [0.75, 0.75]],
            ),
        ];
        for ((nx, nz), expected) in cases {
            let mut chunk = Chunk::new(0, 0);
            chunk.set_state(8, 10, 8, source);
            chunk.set_state(nx, 10, nz, level1);
            chunk.dirty = false;
            let mesh = GreedyMesher::mesh_chunk(&chunk);
            let mut seen = [0usize; 4];
            for quad in mesh.transparent_vertices.chunks_exact(4) {
                if !quad
                    .iter()
                    .all(|v| v.face_id() == Face::Up as u8 && v.block_id() == BLOCK_WATER)
                {
                    continue;
                }
                let bounds = |i: usize| -> (f32, f32) {
                    let vals: Vec<f32> = quad
                        .iter()
                        .map(|v| v.world_position(mesh.origin)[i])
                        .collect();
                    (
                        vals.iter().cloned().fold(f32::INFINITY, f32::min),
                        vals.iter().cloned().fold(f32::NEG_INFINITY, f32::max),
                    )
                };
                let (xmin, xmax) = bounds(0);
                let (zmin, zmax) = bounds(2);
                if (xmin - 8.0).abs() > 0.01
                    || (xmax - 9.0).abs() > 0.01
                    || (zmin - 8.0).abs() > 0.01
                    || (zmax - 9.0).abs() > 0.01
                {
                    continue;
                }
                for v in quad {
                    let p = v.world_position(mesh.origin);
                    let ix = if p[0] > 8.5 { 1 } else { 0 };
                    let iz = if p[2] > 8.5 { 1 } else { 0 };
                    let corner = match (ix, iz) {
                        (0, 1) => 0, // SW
                        (1, 1) => 1, // SE
                        (1, 0) => 2, // NE
                        _ => 3,      // NW
                    };
                    seen[corner] += 1;
                    let uv = v.tex_coords();
                    assert!(
                        (uv[0] - expected[corner][0]).abs() < 0.01
                            && (uv[1] - expected[corner][1]).abs() < 0.01,
                        "voisin ({nx},{nz}) coin {corner} : {uv:?} vs {:?}",
                        expected[corner]
                    );
                }
            }
            // Recto + verso : chaque coin apparaît 2 fois.
            assert_eq!(seen, [2, 2, 2, 2], "voisin ({nx},{nz}) : 4 coins × 2 faces");
        }
    }

    /// UV latérales Vanilla : u ∈ {0, 1/2}, v du haut = (1-h)/2, v du bas =
    /// 1/2 ; plan latéral rentré de 0.001 ; hauteurs mutées de -0.001 quand le
    /// dessus est rendu ; double face inversée.
    #[test]
    fn uv_laterales_et_hauteurs_mutees() {
        data();
        let mut chunk = Chunk::new(0, 0);
        chunk.set_state(8, 10, 8, fluid_source_state(FluidKind::Water));
        chunk.dirty = false;
        let mesh = GreedyMesher::mesh_chunk(&chunk);
        // Source isolée : coin = (8/9 · 10) / 12 = 20/27, puis -0.001 (dessus rendu).
        let h_top = 20.0 / 27.0 - 0.001;
        let quads: Vec<&[GreedyVertex]> = mesh
            .transparent_vertices
            .chunks_exact(4)
            .filter(|q| {
                q.iter()
                    .all(|v| v.face_id() == Face::North as u8 && v.block_id() == BLOCK_WATER)
            })
            .collect();
        assert_eq!(quads.len(), 2, "face nord recto + verso");
        for quad in quads {
            let mut v_seen = Vec::new();
            for v in quad {
                let p = v.world_position(mesh.origin);
                assert!((p[2] - 8.001).abs() < 0.002, "plan nord rentré : {p:?}");
                let uv = v.tex_coords();
                assert!(
                    uv[0].abs() < 0.01 || (uv[0] - 0.5).abs() < 0.01,
                    "u latéral dans {{0, 0.5}} : {uv:?}"
                );
                v_seen.push(uv[1]);
                // Sommet haut : y = 10 + h_top ; sommet bas : 10 + f17 (0.001).
                if (p[1] - (10.0 + h_top)).abs() < 0.01 {
                    let v_want = (1.0 - h_top) * 0.5;
                    assert!(
                        (uv[1] - v_want).abs() < 0.01,
                        "v du haut : {uv:?} (attendu {v_want})"
                    );
                } else if (p[1] - 10.001).abs() < 0.01 {
                    assert!(
                        (uv[1] - 0.5).abs() < 0.01,
                        "v du bas : {uv:?} (attendu 0.5)"
                    );
                } else {
                    panic!("y latéral inattendu : {:?}", p[1]);
                }
            }
            assert_eq!(v_seen.len(), 4);
            assert!(v_seen.iter().filter(|v| (**v - 0.5).abs() < 0.01).count() == 2);
        }
    }

    /// Moyennage des coins Vanilla (`addWeightedHeight` / `calculateAverageHeight`).
    #[test]
    fn moyenne_des_coins_vanilla() {
        // Bloc isolé : diagonale ignorée si les deux côtés sont à 0.
        let isolated = average_height(8.0 / 9.0, 0.0, 0.0, 1.0);
        assert!((isolated - 20.0 / 27.0).abs() < 1e-6, "{isolated}");
        // Côté ≥ 1 → 1.0 direct.
        assert_eq!(average_height(0.5, 1.0, 0.0, 0.0), 1.0);
        assert_eq!(average_height(0.5, 0.2, 1.0, 0.0), 1.0);
        // Diagonale ≥ 1 avec un côté > 0 → 1.0.
        assert_eq!(average_height(0.5, 0.1, 0.0, 1.0), 1.0);
        // Poids : ≥ 0.8 → 10, ≥ 0 → 1, < 0 ignoré.
        let mixed = average_height(0.5, 0.9, 0.0, 0.3);
        let want = (0.3 + 0.5 + 0.9 * 10.0 + 0.0) / (1.0 + 1.0 + 10.0 + 1.0);
        assert!((mixed - want).abs() < 1e-6, "{mixed} vs {want}");
        // Voisins solides : -1 ignoré, le bloc reste seul.
        assert_eq!(average_height(0.5, -1.0, -1.0, -1.0), 0.5);
        // 0 compte comme poids 1 (pas ignoré).
        assert!((average_height(0.6, 0.0, 0.0, 0.0) - 0.2).abs() < 1e-6);
    }

    /// `Shapes.blockOccudes` / `isFaceOccludedByState` : canOcclude, formes
    /// partielles (dalles) et auto-occultation (bloc waterloggé).
    #[test]
    fn occultation_par_forme_et_can_occlude() {
        data();
        let stone = default_state(BLOCK_STONE);
        let glass = default_state(BLOCK_GLASS);
        let leaves = default_state(BLOCK_OAK_LEAVES);
        let slab_bottom = state_with(BLOCK_OAK_SLAB, &[("type", "bottom")]).unwrap();
        let slab_top = state_with(BLOCK_OAK_SLAB, &[("type", "top")]).unwrap();
        let trapdoor = default_state(crate::minecraft_data::id_by_name("oak_trapdoor").unwrap());

        // Cube plein : toutes les faces, sauf le dessus qui exige h ≈ 1.
        assert!(face_occluded_by_state(stone, Face::Down, 8.0 / 9.0));
        assert!(face_occluded_by_state(stone, Face::East, 0.7));
        assert!(face_occluded_by_state(stone, Face::North, 0.1));
        assert!(!face_occluded_by_state(stone, Face::Up, 0.7));
        assert!(face_occluded_by_state(stone, Face::Up, 1.0));

        // `canOcclude` faux : verre et feuilles (transparent) n'occultent rien.
        assert!(!face_occluded_by_state(glass, Face::East, 0.7));
        assert!(!face_occluded_by_state(glass, Face::Down, 8.0 / 9.0));
        assert!(!face_occluded_by_state(leaves, Face::East, 0.7));
        // Trappe : noOcclusion.
        assert!(!face_occluded_by_state(trapdoor, Face::East, 0.1));

        // Dalle basse : couvre les côtés jusqu'à y = 0.5, pas le dessous.
        assert!(face_occluded_by_state(slab_bottom, Face::East, 0.4));
        assert!(!face_occluded_by_state(slab_bottom, Face::East, 0.7));
        assert!(!face_occluded_by_state(slab_bottom, Face::Down, 8.0 / 9.0));
        // Dalle haute : couvre le dessous (touche y = 1 du bloc inférieur),
        // pas les côtés bas.
        assert!(face_occluded_by_state(slab_top, Face::Down, 0.2));
        assert!(!face_occluded_by_state(slab_top, Face::East, 0.7));
        assert!(!face_occluded_by_state(slab_top, Face::Up, 0.7));

        // Auto-occultation d'une dalle basse waterloggée : le dessous est
        // couvert par la dalle, pas le dessus.
        let wet_slab =
            state_with(BLOCK_OAK_SLAB, &[("type", "bottom"), ("waterlogged", "true")]).unwrap();
        assert!(is_face_occluded_by_self(wet_slab, Face::Down));
        assert!(!is_face_occluded_by_self(wet_slab, Face::Up));
        assert!(!is_face_occluded_by_self(wet_slab, Face::East));
    }

    /// Intégration de l'occultation des faces de fluide par le voisin réel et
    /// par le bloc hôte waterloggé.
    #[test]
    fn faces_occultees_par_voisin_et_bloc_hote() {
        data();
        let water5 = state_with(BLOCK_WATER, &[("level", "5")]).unwrap();
        let slab_bottom = state_with(BLOCK_OAK_SLAB, &[("type", "bottom")]).unwrap();
        let count_face = |mesh: &crate::world::mesher::GreedyMesh, face: Face| -> usize {
            mesh.transparent_vertices
                .iter()
                .filter(|v| v.face_id() == face as u8 && v.block_id() == BLOCK_WATER)
                .count()
        };
        let mesh_with_east = |east: Option<u16>| {
            let mut chunk = Chunk::new(0, 0);
            chunk.set_state(8, 10, 8, water5);
            if let Some(s) = east {
                chunk.set_state(9, 10, 8, s);
            }
            chunk.dirty = false;
            GreedyMesher::mesh_chunk(&chunk)
        };

        // Face est visible dans l'air (recto+verso = 8 sommets).
        assert_eq!(count_face(&mesh_with_east(None), Face::East), 8);
        // Pierre : cube plein → occultée.
        assert_eq!(
            count_face(&mesh_with_east(Some(default_state(BLOCK_STONE))), Face::East),
            0
        );
        // Dalle basse : hauteur d'arête (~0.16) entièrement couverte → occultée.
        assert_eq!(count_face(&mesh_with_east(Some(slab_bottom)), Face::East), 0);
        // Verre (`HalfTransparentBlock`) : canOcclude faux malgré une collision
        // pleine → visible, avec `water_overlay` (une seule face, pas de verso).
        assert_eq!(
            count_face(&mesh_with_east(Some(default_state(BLOCK_GLASS))), Face::East),
            4
        );

        // Eau waterloggée dans une dalle basse (air autour) : le dessous est
        // auto-occulté par la dalle hôte, les côtés et le dessus restent.
        let mut chunk = Chunk::new(0, 0);
        let wet_slab =
            state_with(BLOCK_OAK_SLAB, &[("type", "bottom"), ("waterlogged", "true")]).unwrap();
        chunk.set_state(8, 10, 8, wet_slab);
        chunk.dirty = false;
        let mesh = GreedyMesher::mesh_chunk(&chunk);
        assert_eq!(count_face(&mesh, Face::Down), 0, "dessous couvert par la dalle");
        assert_eq!(count_face(&mesh, Face::Up), 8, "dessus rendu (recto/verso)");
        assert_eq!(count_face(&mesh, Face::East), 8, "côté hors volume de la dalle");

        // Trappe waterloggée (`noOcclusion`) : l'auto-occultation ne masque
        // rien, le dessous est rendu (air en dessous).
        let mut chunk = Chunk::new(0, 0);
        let trapdoor = crate::minecraft_data::id_by_name("oak_trapdoor").unwrap();
        let wet_trapdoor = state_with(trapdoor, &[("waterlogged", "true")]).unwrap();
        chunk.set_state(8, 10, 8, wet_trapdoor);
        chunk.dirty = false;
        let mesh = GreedyMesher::mesh_chunk(&chunk);
        assert_eq!(count_face(&mesh, Face::Down), 4, "dessous émis (une seule face)");
    }

    /// `shouldRenderBackwardUpFace` : la face arrière du dessus n'est pas
    /// émise quand la grille 3×3 au-dessus est un plafond de cubes pleins.
    #[test]
    fn face_arriere_dessus_sous_plafond() {
        data();
        let count_top = |roof: bool| -> usize {
            let mut chunk = Chunk::new(0, 0);
            chunk.set_state(8, 10, 8, fluid_source_state(FluidKind::Water));
            if roof {
                for x in 7..=9 {
                    for z in 7..=9 {
                        chunk.set_block(x, 11, z, BLOCK_STONE);
                    }
                }
            }
            chunk.dirty = false;
            let mesh = GreedyMesher::mesh_chunk(&chunk);
            mesh.transparent_vertices
                .iter()
                .filter(|v| v.face_id() == Face::Up as u8 && v.block_id() == BLOCK_WATER)
                .count()
        };
        assert_eq!(count_top(false), 8, "ciel dégagé : recto + verso");
        assert_eq!(count_top(true), 4, "plafond 3×3 plein : recto seul");
    }

    /// Détection `HalfTransparentBlock` / `LeavesBlock` (water overlay).
    #[test]
    fn water_overlay_pour_verre_glace_et_feuilles() {
        data();
        let id = |n: &str| default_state(crate::minecraft_data::id_by_name(n).unwrap());
        for name in [
            "glass",
            "white_stained_glass",
            "tinted_glass",
            "ice",
            "frosted_ice",
            "blue_ice",
            "slime_block",
            "honey_block",
            "oak_leaves",
            "mangrove_leaves",
        ] {
            assert!(
                neighbor_uses_water_overlay(id(name)),
                "{name} doit utiliser water_overlay"
            );
        }
        for name in ["stone", "oak_slab", "packed_ice", "glass_pane", "water"] {
            assert!(
                !neighbor_uses_water_overlay(id(name)),
                "{name} ne doit pas utiliser water_overlay"
            );
        }
    }

    /// La table dense d'état (`FLUID_STATE_FLAGS`) donne exactement les mêmes
    /// prédicats que les calculs directs pour **tous** les états du registre.
    #[test]
    fn table_dense_fluide_egale_le_calcul_direct() {
        data();
        let count = crate::world::block::state_count();
        assert!(count > 1000, "registre d'états trop petit : {count}");
        let mut checked_occlude = 0usize;
        for s in 0..count as u16 {
            let flags = fluid_state_flags(s).expect("table construite avec les données");
            assert_eq!(
                flags & FLAG_CAN_OCCLUDE != 0,
                state_can_occlude_raw(s),
                "can_occlude état {s}"
            );
            assert_eq!(
                flags & FLAG_SHAPE_FULL != 0,
                state_shape_is_full_block_raw(s),
                "shape_full état {s}"
            );
            assert_eq!(
                flags & FLAG_WATER_OVERLAY != 0,
                neighbor_uses_water_overlay_raw(s),
                "water_overlay état {s}"
            );
            assert_eq!(
                flags & FLAG_LEGACY_SOLID != 0,
                is_legacy_solid_raw(s),
                "legacy_solid état {s}"
            );
            if flags & FLAG_CAN_OCCLUDE != 0 {
                checked_occlude += 1;
            }
        }
        assert!(checked_occlude > 50);
    }

    /// Ancienne implémentation de `block_occudes` (allocations par face), gardée
    /// uniquement pour la mesure avant/après du banc.
    fn block_occudes_avant(fluid_h: f32, neighbor_boxes: &[[f32; 6]], direction: Face) -> bool {
        if neighbor_boxes.is_empty() || fluid_h < 1.0e-7 {
            return false;
        }
        let (axis, positive) = match direction {
            Face::East => (0usize, true),
            Face::West => (0, false),
            Face::Up => (1, true),
            Face::Down => (1, false),
            Face::South => (2, true),
            Face::North => (2, false),
        };
        if neighbor_boxes.len() == 1 {
            let b = neighbor_boxes[0];
            if b[0] <= SHAPE_EPS
                && b[1] <= SHAPE_EPS
                && b[2] <= SHAPE_EPS
                && b[3] >= 1.0 - SHAPE_EPS
                && b[4] >= 1.0 - SHAPE_EPS
                && b[5] >= 1.0 - SHAPE_EPS
            {
                return match direction {
                    Face::Up => fluid_h >= 1.0 - SHAPE_EPS,
                    Face::Down | Face::North | Face::South | Face::West | Face::East => true,
                };
            }
        }
        let mut boxes: Vec<[f32; 6]> = Vec::with_capacity(neighbor_boxes.len());
        let mut shape_min = f32::INFINITY;
        let mut shape_max = f32::NEG_INFINITY;
        for b in neighbor_boxes {
            let clipped = [
                b[0].clamp(0.0, 1.0),
                b[1].clamp(0.0, 1.0),
                b[2].clamp(0.0, 1.0),
                b[3].clamp(0.0, 1.0),
                b[4].clamp(0.0, 1.0),
                b[5].clamp(0.0, 1.0),
            ];
            if clipped[3] - clipped[0] < 1.0e-7
                || clipped[4] - clipped[1] < 1.0e-7
                || clipped[5] - clipped[2] < 1.0e-7
            {
                continue;
            }
            shape_min = shape_min.min(clipped[axis]);
            shape_max = shape_max.max(clipped[3 + axis]);
            boxes.push(clipped);
        }
        if boxes.is_empty() {
            return false;
        }
        let fluid_max = if axis == 1 { fluid_h } else { 1.0 };
        if positive {
            if (fluid_max - 1.0).abs() > SHAPE_EPS || shape_min.abs() > SHAPE_EPS {
                return false;
            }
        } else if (shape_max - 1.0).abs() > SHAPE_EPS {
            return false;
        }
        let (u_axis, v_axis) = match axis {
            0 => (1usize, 2usize),
            1 => (0, 2),
            _ => (0, 1),
        };
        let (u1, v1) = match axis {
            0 => (fluid_h, 1.0),
            1 => (1.0, 1.0),
            _ => (1.0, fluid_h),
        };
        let target = ShapeRect {
            u0: 0.0,
            v0: 0.0,
            u1,
            v1,
        };
        let mut rects: Vec<ShapeRect> = Vec::with_capacity(boxes.len());
        for b in &boxes {
            let touches = if positive {
                b[axis] <= SHAPE_EPS
            } else {
                b[3 + axis] >= 1.0 - SHAPE_EPS
            };
            if !touches {
                continue;
            }
            rects.push(ShapeRect {
                u0: b[u_axis],
                v0: b[v_axis],
                u1: b[3 + u_axis],
                v1: b[3 + v_axis],
            });
        }
        let mut clipped: Vec<ShapeRect> = Vec::new();
        for r in &rects {
            let c = ShapeRect {
                u0: r.u0.max(target.u0),
                v0: r.v0.max(target.v0),
                u1: r.u1.min(target.u1),
                v1: r.v1.min(target.v1),
            };
            if c.u1 - c.u0 < 1.0e-7 || c.v1 - c.v0 < 1.0e-7 {
                continue;
            }
            if c.u0 <= target.u0 + SHAPE_EPS
                && c.u1 >= target.u1 - SHAPE_EPS
                && c.v0 <= target.v0 + SHAPE_EPS
                && c.v1 >= target.v1 - SHAPE_EPS
            {
                return true;
            }
            clipped.push(c);
        }
        if clipped.is_empty() {
            return false;
        }
        let mut cuts: Vec<f32> = Vec::with_capacity(clipped.len() * 2 + 2);
        cuts.push(target.u0);
        cuts.push(target.u1);
        for r in &clipped {
            cuts.push(r.u0);
            cuts.push(r.u1);
        }
        cuts.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        cuts.dedup_by(|a, b| (*a - *b).abs() < 1.0e-7);
        for pair in cuts.windows(2) {
            let (a, b) = (pair[0], pair[1]);
            if b - a < 1.0e-7 {
                continue;
            }
            let mid = (a + b) * 0.5;
            let mut spans: Vec<(f32, f32)> = clipped
                .iter()
                .filter(|r| r.u0 <= mid && mid <= r.u1)
                .map(|r| (r.v0, r.v1))
                .collect();
            spans.sort_by(|x, y| {
                x.0.partial_cmp(&y.0)
                    .unwrap_or(std::cmp::Ordering::Equal)
                    .then_with(|| x.1.partial_cmp(&y.1).unwrap_or(std::cmp::Ordering::Equal))
            });
            let mut covered = target.v0;
            for (v0, v1) in spans {
                if v0 > covered + SHAPE_EPS {
                    return false;
                }
                if v1 > covered {
                    covered = v1;
                }
                if covered >= target.v1 - SHAPE_EPS {
                    break;
                }
            }
            if covered < target.v1 - SHAPE_EPS {
                return false;
            }
        }
        true
    }

    /// Mesure reproductible de l'occlusion des fluides :
    /// `cargo test --bin minecraft_rs --profile test bench_occlusion_fluide -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn bench_occlusion_fluide() {
        data();
        let state_of = |name: &str, props: &[(&str, &str)]| {
            let id = crate::minecraft_data::id_by_name(name).unwrap();
            if props.is_empty() {
                default_state(id)
            } else {
                state_with(id, props).unwrap()
            }
        };
        let slab = state_shape(state_of("oak_slab", &[("type", "bottom")]));
        let fence = state_shape(state_of("oak_fence", &[]));
        let stairs = state_shape(state_of("oak_stairs", &[("facing", "north")]));
        let shapes: [&[[f32; 6]]; 3] = [slab, fence, stairs];
        for sh in shapes {
            for dir in [Face::North, Face::South, Face::Up, Face::Down, Face::East] {
                assert_eq!(
                    block_occudes(0.9, sh, dir),
                    block_occudes_avant(0.9, sh, dir),
                    "équivalence occlusion"
                );
            }
        }
        let probe_states = [
            state_of("stone", &[]),
            state_of("oak_slab", &[("type", "bottom")]),
            state_of("oak_fence", &[]),
            state_of("oak_leaves", &[]),
            state_of("glass", &[]),
            state_of("water", &[]),
        ];
        let rounds = 80_000usize;
        let mut best_old = f64::MAX;
        let mut best_new = f64::MAX;
        for _ in 0..5 {
            let t0 = std::time::Instant::now();
            let mut acc = 0usize;
            for i in 0..rounds {
                let sh = shapes[i % shapes.len()];
                for dir in [Face::North, Face::South, Face::Up, Face::Down, Face::East] {
                    if block_occudes_avant(0.9, sh, dir) {
                        acc += 1;
                    }
                }
                let s = probe_states[i % probe_states.len()];
                acc += usize::from(state_can_occlude_raw(s))
                    + usize::from(state_shape_is_full_block_raw(s))
                    + usize::from(neighbor_uses_water_overlay_raw(s))
                    + usize::from(is_legacy_solid_raw(s));
            }
            std::hint::black_box(acc);
            best_old = best_old.min(t0.elapsed().as_secs_f64() * 1000.0);

            let t1 = std::time::Instant::now();
            let mut acc = 0usize;
            for i in 0..rounds {
                let sh = shapes[i % shapes.len()];
                for dir in [Face::North, Face::South, Face::Up, Face::Down, Face::East] {
                    if block_occudes(0.9, sh, dir) {
                        acc += 1;
                    }
                }
                let s = probe_states[i % probe_states.len()];
                acc += usize::from(state_can_occlude(s))
                    + usize::from(state_shape_is_full_block(s))
                    + usize::from(neighbor_uses_water_overlay(s))
                    + usize::from(is_legacy_solid(s));
            }
            std::hint::black_box(acc);
            best_new = best_new.min(t1.elapsed().as_secs_f64() * 1000.0);
        }
        println!(
            "[bench_occlusion_fluide] {rounds} blocs : allocations {:.3} ms → table dense + pile {:.3} ms (×{:.2})",
            best_old,
            best_new,
            best_old / best_new.max(1.0e-9)
        );
    }
}
