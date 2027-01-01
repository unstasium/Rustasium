// world/mesher/mod.rs - Façade du mesher : greedy meshing, modèles JSON et atlas de textures
pub mod atlas;
pub mod biome_color;
pub mod fluid;
pub mod greedy;
pub mod models;

pub use atlas::{block_atlas_uv, set_block_atlas, set_texture_atlas, texture_uv, BlockAtlas};
pub use biome_color::{
    biome_blend_radius, color_tint, set_biome_blend_radius, tint_class, ChunkBiomeTints,
    JavaBiomeNeighborhood, TintClass,
};
pub use greedy::{GreedyMesh, GreedyMesher, GreedyVertex, MeshCtx};
pub use models::{state_face_uv, state_variant};

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use crate::render::atlas_dynamic::UvRect;
use crate::world::block::{block_of_state, default_state};
use crate::world::chunk::{
    is_cross, is_non_cube, Chunk, Face, CHUNK_SIZE_X, CHUNK_SIZE_Y, CHUNK_SIZE_Z,
};
use crate::world::world::{NeighborBorders, SECTION_SIZE};

/// Nombre de sections (16³) sur lesquelles un run vertical peut être fusionné.
/// Fenêtre alignée de `RUN_SECTIONS × 16` blocs : deux sections différentes
/// d'une même fenêtre calculent exactement les mêmes runs, et une section ne
/// dépend jamais d'une fenêtre voisine (pas de duplication, coût borné).
pub const RUN_SECTIONS: usize = 4;

/// Plage verticale analysée par le maillage d'une section : la fenêtre de
/// [`RUN_SECTIONS`] sections qui la contient.
fn section_scan_range(sy: usize) -> (usize, usize) {
    let first = sy / RUN_SECTIONS * RUN_SECTIONS;
    let start = first * SECTION_SIZE;
    let end = (start + RUN_SECTIONS * SECTION_SIZE).min(CHUNK_SIZE_Y);
    (start, end)
}

/// Borne verticale **serrée** des sections non vides dans `first_sy..first_sy+count`.
///
/// Un run vertical fusionné ne peut pas traverser une section entièrement vide
/// (la grille y est partout de l'air, donc aucun masque de face). Restreindre
/// le balayage à cette plage ne change donc pas les quads émis, mais évite de
/// construire la grille 18 × 66 × 18 et d'extraire les 6 faces sur les
/// sections vides d'une fenêtre partiellement occupée (typiquement 1–2
/// sections de terrain sur les 4 d'une fenêtre de run). Renvoie `(start_sy,
/// end_sy_exclusif)`, ou `None` si toute la plage est vide. La grille
/// `MeshGrid` et l'extraction des 6 faces ne couvrent alors que cette plage,
/// sans changer les quads émis.
fn non_empty_section_span(
    chunk: &Chunk,
    first_sy: usize,
    count: usize,
) -> Option<(usize, usize)> {
    let mut first = None;
    let mut last = 0usize;
    for sy in first_sy..(first_sy + count).min(CHUNK_SIZE_Y / SECTION_SIZE) {
        if !chunk.section_is_empty(sy) {
            if first.is_none() {
                first = Some(sy);
            }
            last = sy;
        }
    }
    first.map(|f| (f, last + 1))
}

/// Graine du monde courante pour les teintes de biome (`u64::MAX` = pas de
/// monde : le maillage garde alors les teintes du registre).
///
/// Les chunks ne stockent pas leur graine et les appels de maillage
/// (`mesh_chunk*`) n'en reçoivent pas : `World::with_seed` et
/// `AsyncMesher::new` la publient ici (un seul monde à la fois, comme le
/// générateur worldgen partagé).
static WORLD_SEED: AtomicU64 = AtomicU64::new(u64::MAX);

/// Publie la graine du monde utilisée par le maillage (teintes de biome par
/// colonne). Appelée à la création du monde et de l'`AsyncMesher`.
pub fn set_world_seed(seed: u64) {
    WORLD_SEED.store(seed, Ordering::Relaxed);
}

/// Graine publiée par [`set_world_seed`], `None` tant qu'aucun monde n'est créé.
pub fn world_seed() -> Option<u64> {
    match WORLD_SEED.load(Ordering::Relaxed) {
        u64::MAX => None,
        seed => Some(seed),
    }
}

/// Mode graphique Vanilla (`Options.graphicsMode`, `GraphicsStatus`).
///
/// `ItemBlockRenderTypes.setFancy(Minecraft.useFancyGraphics())` est appelé
/// dans `LevelRenderer.allChanged` (1.20.1) : le **routeur de couche** des
/// feuilles bascule entre `cutout_mipped` (Fancy/Fabulous, défaut) et `solid`
/// (Fast). Les autres blocs de `ItemBlockRenderTypes` ne dépendent pas de
/// l'option (`getChunkRenderType` ne teste `renderCutout` que pour
/// `LeavesBlock`).
static FANCY_GRAPHICS: AtomicBool = AtomicBool::new(true);

/// Publie le mode graphique (`true` = Fancy ou Fabulous, `false` = Fast).
///
/// Le prochain maillage applique la couche ; comme `LevelRenderer.allChanged`,
/// l'appelant doit invalider les sections déjà maillées (cf.
/// `App::apply_graphics_mode`).
pub fn set_fancy_graphics(fancy: bool) {
    FANCY_GRAPHICS.store(fancy, Ordering::Relaxed);
}

/// Mode graphique courant (`Minecraft.useFancyGraphics()` : `>= FANCY`).
pub fn fancy_graphics() -> bool {
    FANCY_GRAPHICS.load(Ordering::Relaxed)
}

/// `ItemBlockRenderTypes.getChunkRenderType` (1.20.1) pour un nom Prismarine.
///
/// Seul `LeavesBlock` est concerné par `renderCutout` :
/// `Fancy` → `cutout_mipped`, `Fast` → `solid`. Tous les autres blocs gardent
/// leur couche de la table (`ItemBlockRenderTypes.java:320-328`).
pub fn render_layer_for_name(name: &str, fancy: bool) -> crate::registry::RenderLayer {
    use crate::registry::RenderLayer;
    if name.ends_with("_leaves") {
        return if fancy {
            RenderLayer::CutoutMipped
        } else {
            RenderLayer::Solid
        };
    }
    crate::registry::layer_for_name(name)
}

/// Table dense `bloc -> feuilles ?`, construite une fois les données chargées :
/// le mesher appelle `render_layer` à chaque quad ; tester le suffixe du nom
/// (`block_name(...).ends_with("_leaves")`) à chaque quad coûtait une
/// recherche de chaîne inutile.
fn is_leaves_block(id: u16) -> bool {
    static TABLE: std::sync::OnceLock<Vec<bool>> = std::sync::OnceLock::new();
    let count = crate::minecraft_data::block_count();
    if count == 0 {
        return false;
    }
    let table = TABLE.get_or_init(|| {
        (0..count)
            .map(|block| crate::minecraft_data::block_name(block as u16).ends_with("_leaves"))
            .collect()
    });
    table.get(id as usize).copied().unwrap_or(false)
}

/// Couche Vanilla effective d'un bloc, mode graphique courant inclus.
///
/// Remplace `registry::block_layer` dans le mesher : la table du registre
/// décrit l'état Fancy, et `Fast` abaisse uniquement les feuilles en `solid`.
pub fn render_layer(id: u16) -> crate::registry::RenderLayer {
    let layer = crate::registry::block_layer(id);
    if crate::minecraft_data::block_count() == 0 || fancy_graphics() {
        return layer;
    }
    if is_leaves_block(id) {
        crate::registry::RenderLayer::Solid
    } else {
        layer
    }
}

/// Mapping des faces pour les UVs d'atlas
fn face_to_atlas_name(face: Face) -> &'static str {
    match face {
        Face::Up => "top",
        Face::Down => "bottom",
        Face::North | Face::South | Face::West | Face::East => "side",
    }
}

impl GreedyMesher {
    /// Génère un mesh greedy pour un chunk avec UVs d'atlas et Ambient Occlusion
    /// Sépare les blocs opaques et transparents pour le rendu.
    ///
    /// Sans bordures voisines : un bloc hors du chunk compte comme de l'air,
    /// donc les faces de bordure sont toutes émises (comportement historique,
    /// utilisé par les tests et les appels qui n'ont pas de voisins sous la main).
    /// La graine courante ([`set_world_seed`]) teinte les blocs par biome.
    pub fn mesh_chunk(chunk: &Chunk) -> GreedyMesh {
        Self::mesh_chunk_with_seed(chunk, &NeighborBorders::default(), world_seed())
    }

    /// Greedy meshing conscient des 4 voisins horizontaux : les faces de
    /// bordure masquées par un bloc du chunk voisin ne sont pas générées et
    /// l'AO est correcte jusqu'aux jointures.
    pub fn mesh_chunk_with_borders(chunk: &Chunk, nb: &NeighborBorders) -> GreedyMesh {
        Self::mesh_chunk_with_seed(chunk, nb, world_seed())
    }

    /// Comme [`Self::mesh_chunk_with_borders`], avec une graine explicite
    /// (`None` : aucune teinte de biome, repli sur le registre). Utilisé par
    /// les tests pour un résultat déterministe sans état global.
    pub fn mesh_chunk_with_seed(
        chunk: &Chunk,
        nb: &NeighborBorders,
        seed: Option<u64>,
    ) -> GreedyMesh {
        Self::mesh_range_with_seed(chunk, nb, seed, 0, CHUNK_SIZE_Y, 0, CHUNK_SIZE_Y)
    }

    /// Maille **une section verticale** de 16 blocs (`sy * 16 .. sy * 16 + 16`).
    /// Les bordures horizontales viennent de `nb` ; les voisins verticaux sont
    /// lus directement dans la colonne `chunk` (les sections restent stockées
    /// dans la colonne, seule la sortie de mesh est sectionnée).
    ///
    /// Les faces verticales sont fusionnées à travers les bordures de sections
    /// à l'intérieur d'une fenêtre de [`RUN_SECTIONS`] sections (64 blocs) :
    /// la section qui contient le début du run l'émet en entier, les autres le
    /// sautent. Les quads peuvent donc dépasser la section (le renderer cull
    /// avec les bornes `y_min`/`y_max` réelles des sommets).
    pub fn mesh_section_with_borders(chunk: &Chunk, nb: &NeighborBorders, sy: u8) -> GreedyMesh {
        Self::mesh_section_with_seed(chunk, nb, sy, world_seed())
    }

    fn mesh_section_with_seed(
        chunk: &Chunk,
        nb: &NeighborBorders,
        sy: u8,
        seed: Option<u64>,
    ) -> GreedyMesh {
        let tints = ChunkBiomeTints::new(chunk, seed.map(|s| s as i64));
        Self::mesh_section_with_tints(chunk, nb, sy, &tints)
    }

    /// Maille une section avec des teintes de biome déjà résolues (partagées
    /// entre plusieurs sections d'une même colonne par l'`AsyncMesher`).
    pub fn mesh_section_with_borders_and_tints(
        chunk: &Chunk,
        nb: &NeighborBorders,
        sy: u8,
        tints: &ChunkBiomeTints,
    ) -> GreedyMesh {
        Self::mesh_section_with_tints(chunk, nb, sy, tints)
    }

    fn mesh_section_with_tints(
        chunk: &Chunk,
        nb: &NeighborBorders,
        sy: u8,
        tints: &ChunkBiomeTints,
    ) -> GreedyMesh {
        let start = sy as usize * SECTION_SIZE;
        let end = (start + SECTION_SIZE).min(CHUNK_SIZE_Y);
        let origin = [
            chunk.chunk_x as f32 * CHUNK_SIZE_X as f32,
            start as f32,
            chunk.chunk_z as f32 * CHUNK_SIZE_Z as f32,
        ];
        // Section vide : aucun quad ne peut démarrer dans sa plage (les runs
        // verticaux sont émis par la section de leur `y` de départ) et les
        // extras n'y trouvent rien — inutile de construire la grille de la
        // fenêtre de [`RUN_SECTIONS`] sections (64 blocs) pour rien.
        if (start / SECTION_SIZE..end.div_ceil(SECTION_SIZE))
            .all(|section| chunk.section_is_empty(section))
        {
            return MeshBuffers::new(origin).finish();
        }
        let (scan_start, scan_end) = section_scan_range(sy as usize);
        Self::mesh_range_with_tints(
            chunk, nb, scan_start, scan_end, start, end, tints,
        )
    }

    /// Référence de bench (tests uniquement) : maillage d'une section **sans**
    /// fusion inter-sections, c'est-à-dire l'ancien découpage (chaque section
    /// analyse et possède sa seule plage de 16 blocs).
    #[cfg(test)]
    pub(crate) fn mesh_section_naive_with_seed(
        chunk: &Chunk,
        nb: &NeighborBorders,
        sy: u8,
        seed: Option<u64>,
    ) -> GreedyMesh {
        let start = sy as usize * SECTION_SIZE;
        let end = (start + SECTION_SIZE).min(CHUNK_SIZE_Y);
        Self::mesh_range_with_seed(chunk, nb, seed, start, end, start, end)
    }

    /// Maille toutes les sections d'une colonne en résolvant les teintes de
    /// biome **une seule fois** (au lieu d'une fois par section).
    ///
    /// Les sections sont traitées par **fenêtre** de [`RUN_SECTIONS`] (celle
    /// qui définit la fusion des runs verticaux) : la fenêtre de 64 blocs est
    /// scannée **une seule fois** par face (les quads sont répartis vers la
    /// section de leur `y` de départ) au lieu d'être rescannée pour chacune
    /// des [`RUN_SECTIONS`] sections. Le résultat par section est identique
    /// octet pour octet à `mesh_section_with_borders` appelé section par
    /// section (même ordre de quads, même origine, mêmes fluides/modèles).
    pub fn mesh_column_sections(
        chunk: &Chunk,
        nb: &NeighborBorders,
    ) -> Vec<(u8, Option<GreedyMesh>)> {
        let tints = ChunkBiomeTints::new(chunk, world_seed().map(|s| s as i64));
        Self::mesh_column_sections_with_tints(chunk, nb, &tints)
    }

    /// Comme [`Self::mesh_column_sections`], avec les palettes de biomes des
    /// 3×3 chunks voisins (mélange `biomeBlendRadius` fidèle sur les chunks
    /// importés de Java).
    pub fn mesh_column_sections_with_java(
        chunk: &Chunk,
        nb: &NeighborBorders,
        java_neighborhood: JavaBiomeNeighborhood,
    ) -> Vec<(u8, Option<GreedyMesh>)> {
        let tints = ChunkBiomeTints::with_java_neighborhood(
            chunk,
            world_seed().map(|s| s as i64),
            java_neighborhood,
        );
        Self::mesh_column_sections_with_tints(chunk, nb, &tints)
    }

    /// Variante interne/partagée de [`Self::mesh_column_sections`] avec des
    /// teintes de biome déjà résolues (réutilisées par l'`AsyncMesher`).
    pub fn mesh_column_sections_with_tints(
        chunk: &Chunk,
        nb: &NeighborBorders,
        tints: &ChunkBiomeTints,
    ) -> Vec<(u8, Option<GreedyMesh>)> {
        let total_sections = CHUNK_SIZE_Y / SECTION_SIZE;
        let mut out = Vec::with_capacity(total_sections);
        let mut sy_first = 0usize;
        while sy_first < total_sections {
            let count = RUN_SECTIONS.min(total_sections - sy_first);
            // Fenêtre entièrement vide (ciel, sous-sol hors terrain) : aucune
            // face ne peut être émise ni fusionnée à travers elle ; inutile de
            // construire la grille dense 18 × 66 × 18 et d'extraire 6 faces.
            if (sy_first..sy_first + count).all(|sy| chunk.section_is_empty(sy)) {
                for i in 0..count {
                    out.push(((sy_first + i) as u8, None));
                }
            } else {
                out.extend(Self::mesh_window_sections(
                    chunk, nb, sy_first, count, tints,
                ));
            }
            sy_first += RUN_SECTIONS;
        }
        out
    }

    /// Maille une **fenêtre de runs** (`RUN_SECTIONS` sections alignées à
    /// partir de `sy_first`) en un seul balayage, teintes de biome calculées
    /// une seule fois, et renvoie un mesh pour chaque section de la fenêtre
    /// (les sections vides reçoivent un mesh vide à leur origine exacte).
    ///
    /// Utilisé par l'`AsyncMesher` : un lot contenant plusieurs sections d'une
    /// même fenêtre ne scanne plus `RUN_SECTIONS` fois les 64 blocs.
    pub fn mesh_window_with_borders(
        chunk: &Chunk,
        nb: &NeighborBorders,
        sy_first: usize,
    ) -> Vec<(u8, GreedyMesh)> {
        let tints = ChunkBiomeTints::new(chunk, world_seed().map(|s| s as i64));
        Self::mesh_window_with_borders_and_tints(chunk, nb, sy_first, &tints)
    }

    /// Comme [`Self::mesh_window_with_borders`], avec des teintes de biome
    /// déjà créées pour la colonne : l'`AsyncMesher` en construit **une** par
    /// chunk et la partage entre toutes ses fenêtres de runs (au lieu de
    /// recréer un `ChunkBiomeTints` par fenêtre, qui refaisait les palettes
    /// Java et les résolutions de colonnes à chaque fois).
    pub fn mesh_window_with_borders_and_tints(
        chunk: &Chunk,
        nb: &NeighborBorders,
        sy_first: usize,
        tints: &ChunkBiomeTints,
    ) -> Vec<(u8, GreedyMesh)> {
        let total_sections = CHUNK_SIZE_Y / SECTION_SIZE;
        if sy_first >= total_sections {
            return Vec::new();
        }
        let count = RUN_SECTIONS.min(total_sections - sy_first);
        let origin_of = |sy: usize| -> [f32; 3] {
            [
                chunk.chunk_x as f32 * CHUNK_SIZE_X as f32,
                (sy * SECTION_SIZE) as f32,
                chunk.chunk_z as f32 * CHUNK_SIZE_Z as f32,
            ]
        };
        if (sy_first..sy_first + count).all(|sy| chunk.section_is_empty(sy)) {
            return (sy_first..sy_first + count)
                .map(|sy| (sy as u8, MeshBuffers::new(origin_of(sy)).finish()))
                .collect();
        }
        Self::mesh_window_sections(chunk, nb, sy_first, count, tints)
            .into_iter()
            .map(|(sy, mesh)| {
                let mesh = mesh.unwrap_or_else(|| {
                    MeshBuffers::new(origin_of(sy as usize)).finish()
                });
                (sy, mesh)
            })
            .collect()
    }

    /// Maille `count` sections consécutives à partir de `sy_first` en un
    /// unique balayage de la fenêtre (voir [`Self::mesh_column_sections`]).
    fn mesh_window_sections(
        chunk: &Chunk,
        nb: &NeighborBorders,
        sy_first: usize,
        count: usize,
        tints: &ChunkBiomeTints,
    ) -> Vec<(u8, Option<GreedyMesh>)> {
        let Some((span_first, span_end)) = non_empty_section_span(chunk, sy_first, count) else {
            return (0..count)
                .map(|i| ((sy_first + i) as u8, None))
                .collect();
        };
        let scan_start = span_first * SECTION_SIZE;
        let scan_end = (span_end * SECTION_SIZE).min(CHUNK_SIZE_Y);
        let mut bufs: Vec<Option<MeshBuffers>> = (0..count)
            .map(|i| {
                if chunk.section_is_empty(sy_first + i) {
                    None
                } else {
                    let y_start = (sy_first + i) * SECTION_SIZE;
                    Some(MeshBuffers::new([
                        chunk.chunk_x as f32 * CHUNK_SIZE_X as f32,
                        y_start as f32,
                        chunk.chunk_z as f32 * CHUNK_SIZE_Z as f32,
                    ]))
                }
            })
            .collect();
        let ctx = MeshCtx {
            chunk,
            nb,
            origin: [
                chunk.chunk_x as f32 * CHUNK_SIZE_X as f32,
                scan_start as f32,
                chunk.chunk_z as f32 * CHUNK_SIZE_Z as f32,
            ],
        };
        let mut quads = greedy::take_quads_scratch();
        let grid = greedy::MeshGrid::build(&ctx, scan_start, scan_end);
        let mut appearance_cache = [QuadAppearance::EMPTY; QUAD_APPEARANCE_SLOTS];
        for &face in &Face::ALL {
            Self::extract_quads(
                &grid, face, tints, &mut quads, scan_start, scan_end, scan_start, scan_end,
            );
            for quad in &quads {
                let qy = quad.1;
                let section = qy / SECTION_SIZE;
                if qy >= scan_start && qy < scan_end && section >= sy_first {
                    let rel = section - sy_first;
                    if let Some(b) = bufs.get_mut(rel).and_then(|b| b.as_mut()) {
                        b.push_greedy_quad(chunk, face, quad, &mut appearance_cache);
                    }
                }
            }
        }
        greedy::return_quads_scratch(quads);

        let mut out = Vec::with_capacity(count);
        for (i, buf) in bufs.iter_mut().enumerate() {
            let sy = sy_first + i;
            let Some(b) = buf.as_mut() else {
                out.push((sy as u8, None));
                continue;
            };
            let y_start = sy * SECTION_SIZE;
            let y_end = (y_start + SECTION_SIZE).min(CHUNK_SIZE_Y);
            let sec_ctx = MeshCtx {
                chunk,
                nb,
                origin: b.origin,
            };
            Self::emit_section_extras(&sec_ctx, &grid, tints, y_start, y_end, b);
            let finished = std::mem::take(b).finish();
            out.push((sy as u8, Some(finished)));
        }
        out
    }

    /// Fluides et blocs non cubiques d'une section (après les quads greedy).
    ///
    /// Un seul balayage de la grille sert aux deux émissions (au lieu de deux
    /// passes complètes de 16³ cellules) : chaque cellule lit son état une fois,
    /// émet son fluide éventuel dans la liste transparente puis son modèle
    /// non cubique dans sa couche. L'ordre exact de l'ancien code est conservé :
    /// les modèles translucides sont différés après les fluides (même liste
    /// `transparent_vertices`/`transparent_indices`).
    fn emit_section_extras(
        ctx: &MeshCtx,
        grid: &greedy::MeshGrid,
        tints: &ChunkBiomeTints,
        y_start: usize,
        y_end: usize,
        b: &mut MeshBuffers,
    ) {
        use crate::world::fluid::fluid_of_state_or_waterlogged;
        let mut translucent: Vec<(usize, usize, usize, u16)> = Vec::new();
        for y in y_start..y_end {
            let gy = grid.grid_row(y);
            for z in 0..CHUNK_SIZE_Z {
                // La grille de fenêtre a déjà lu palette + bordures et porte un
                // masque par rangée des seules cellules non cubiques/fluides :
                // un cube plein (immense majorité du terrain) n'est jamais
                // visité ici (au lieu de tester les 16×16 cellules de la section).
                let mut mask = grid.extras_row_mask(gy, z);
                while mask != 0 {
                    let x = mask.trailing_zeros() as usize;
                    mask &= mask - 1;
                    let (state, id) = grid.state_block(x, y, z);
                    if state == 0 {
                        continue;
                    }
                    if let Some(kind) = fluid_of_state_or_waterlogged(state) {
                        Self::emit_fluid_block(
                            ctx,
                            x,
                            y,
                            z,
                            state,
                            kind,
                            tints,
                            &mut b.transparent_vertices,
                            &mut b.transparent_indices,
                        );
                    }
                    if is_non_cube(id) {
                        let mut layer = render_layer(id);
                        if layer == crate::registry::RenderLayer::Solid && is_cross(id) {
                            layer = crate::registry::RenderLayer::Cutout;
                        }
                        let alpha_test = !matches!(
                            layer,
                            crate::registry::RenderLayer::Solid
                                | crate::registry::RenderLayer::Translucent
                        );
                        match layer {
                            crate::registry::RenderLayer::Translucent => {
                                translucent.push((x, y, z, state));
                            }
                            crate::registry::RenderLayer::Cutout => {
                                let first = b.cutout_vertices.len();
                                Self::emit_model_block(
                                    ctx,
                                    x,
                                    y,
                                    z,
                                    state,
                                    tints,
                                    &mut b.cutout_vertices,
                                    &mut b.cutout_indices,
                                );
                                for v in &mut b.cutout_vertices[first..] {
                                    v.set_alpha_test(alpha_test);
                                }
                            }
                            _ => {
                                let first = b.opaque_vertices.len();
                                Self::emit_model_block(
                                    ctx,
                                    x,
                                    y,
                                    z,
                                    state,
                                    tints,
                                    &mut b.opaque_vertices,
                                    &mut b.opaque_indices,
                                );
                                for v in &mut b.opaque_vertices[first..] {
                                    v.set_alpha_test(alpha_test);
                                }
                            }
                        }
                    }
                }
            }
        }
        for (x, y, z, state) in translucent {
            let first = b.transparent_vertices.len();
            Self::emit_model_block(
                ctx,
                x,
                y,
                z,
                state,
                tints,
                &mut b.transparent_vertices,
                &mut b.transparent_indices,
            );
            for v in &mut b.transparent_vertices[first..] {
                v.set_alpha_test(false);
            }
        }
    }

    fn mesh_range_with_seed(
        chunk: &Chunk,
        nb: &NeighborBorders,
        seed: Option<u64>,
        scan_start: usize,
        scan_end: usize,
        emit_start: usize,
        emit_end: usize,
    ) -> GreedyMesh {
        let origin = [
            chunk.chunk_x as f32 * CHUNK_SIZE_X as f32,
            emit_start as f32,
            chunk.chunk_z as f32 * CHUNK_SIZE_Z as f32,
        ];
        let first_sy = scan_start / SECTION_SIZE;
        let last_sy_excl = (scan_end + SECTION_SIZE - 1) / SECTION_SIZE;
        let Some((span_first, span_end)) =
            non_empty_section_span(chunk, first_sy, last_sy_excl - first_sy)
        else {
            return MeshBuffers::new(origin).finish();
        };
        let tints = ChunkBiomeTints::new(chunk, seed.map(|s| s as i64));
        Self::mesh_range_with_tints(
            chunk,
            nb,
            span_first * SECTION_SIZE,
            (span_end * SECTION_SIZE).min(scan_end),
            emit_start,
            emit_end,
            &tints,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn mesh_range_with_tints(
        chunk: &Chunk,
        nb: &NeighborBorders,
        scan_start: usize,
        scan_end: usize,
        y_start: usize,
        y_end: usize,
        tints: &ChunkBiomeTints,
    ) -> GreedyMesh {
        let origin = [
            chunk.chunk_x as f32 * CHUNK_SIZE_X as f32,
            y_start as f32,
            chunk.chunk_z as f32 * CHUNK_SIZE_Z as f32,
        ];
        let ctx = MeshCtx { chunk, nb, origin };
        let mut buffers = MeshBuffers::new(origin);
        // La grille ne couvre que `scan_start..scan_end` (plage serrée des
        // sections non vides) : la plage d'émission effective est bornée par
        // cette grille (les sections hors plage sont vides, rien à émettre).
        let emit_start = y_start.max(scan_start);
        let emit_end = y_end.min(scan_end);

        // Les quads temporaires sont repris au scratch du thread puis rendus à
        // la fin de la boucle : leur capacité est conservée d'un chunk à l'autre.
        let mut quads = greedy::take_quads_scratch();
        let grid = greedy::MeshGrid::build(&ctx, scan_start, scan_end);
        let mut appearance_cache = [QuadAppearance::EMPTY; QUAD_APPEARANCE_SLOTS];
        for &face in &Face::ALL {
            Self::extract_quads(
                &grid, face, &tints, &mut quads, scan_start, scan_end, emit_start, emit_end,
            );
            for quad in &quads {
                buffers.push_greedy_quad(chunk, face, quad, &mut appearance_cache);
            }
        }
        greedy::return_quads_scratch(quads);
        if emit_start < emit_end {
            Self::emit_section_extras(&ctx, &grid, tints, emit_start, emit_end, &mut buffers);
        }
        buffers.finish()
    }
}

/// Cache direct-mappé par appel de maillage de l'apparence d'un quad
/// `(état, face)` : couche de rendu, UV d'atlas, couche GPU déjà enregistrée et
/// test d'alpha. Toutes ces résolutions (registre, variantes tournées, atlas,
/// `register_atlas_layer` TLS) étaient refaites par quad ; un même état/face
/// revient des centaines de fois par fenêtre (pierre, terre, herbe…).
#[derive(Clone, Copy)]
struct QuadAppearance {
    state: u16,
    face: u8,
    layer: crate::registry::RenderLayer,
    uv_min: [f32; 2],
    uv_max: [f32; 2],
    vertex_layer: u16,
    alpha_test: bool,
}

impl QuadAppearance {
    const EMPTY: Self = Self {
        state: u16::MAX,
        face: 0,
        layer: crate::registry::RenderLayer::Solid,
        uv_min: [0.0; 2],
        uv_max: [0.0; 2],
        vertex_layer: 0,
        alpha_test: false,
    };
}

/// Taille du cache d'apparence par appel de maillage (puissance de deux).
const QUAD_APPEARANCE_SLOTS: usize = 64;

#[inline]
fn quad_appearance_slot(state: u16, face: Face) -> usize {
    let h = (state as u32)
        .wrapping_mul(0x9E37_79B1)
        ^ ((face as u32 + 1).wrapping_mul(0x85EB_CA6B));
    (h ^ (h >> 16)) as usize & (QUAD_APPEARANCE_SLOTS - 1)
}

/// Tampons de sortie d'**une** section (`origin` = coin monde de la section).
struct MeshBuffers {
    origin: [f32; 3],
    opaque_vertices: Vec<GreedyVertex>,
    opaque_indices: Vec<u32>,
    cutout_vertices: Vec<GreedyVertex>,
    cutout_indices: Vec<u32>,
    transparent_vertices: Vec<GreedyVertex>,
    transparent_indices: Vec<u32>,
    quad_count: usize,
}

impl Default for MeshBuffers {
    fn default() -> Self {
        Self::new([0.0; 3])
    }
}

impl MeshBuffers {
    fn new(origin: [f32; 3]) -> Self {
        Self {
            origin,
            opaque_vertices: Vec::new(),
            opaque_indices: Vec::new(),
            cutout_vertices: Vec::new(),
            cutout_indices: Vec::new(),
            transparent_vertices: Vec::new(),
            transparent_indices: Vec::new(),
            quad_count: 0,
        }
    }

    fn finish(mut self) -> GreedyMesh {
        let opaque_triangle_count = self.opaque_indices.len() / 3;
        let cutout_triangle_count = self.cutout_indices.len() / 3;
        let transparent_triangle_count = self.transparent_indices.len() / 3;
        let vertex_count = self.opaque_vertices.len()
            + self.cutout_vertices.len()
            + self.transparent_vertices.len();
        GreedyMesh {
            origin: self.origin,
            opaque_vertex_count: self.opaque_vertices.len(),
            opaque_triangle_count,
            cutout_vertex_count: self.cutout_vertices.len(),
            cutout_triangle_count,
            transparent_vertex_count: self.transparent_vertices.len(),
            transparent_triangle_count,
            vertex_count,
            triangle_count: opaque_triangle_count
                + cutout_triangle_count
                + transparent_triangle_count,
            quad_count: self.quad_count,
            opaque_indices: std::mem::take(&mut self.opaque_indices),
            cutout_indices: std::mem::take(&mut self.cutout_indices),
            transparent_indices: std::mem::take(&mut self.transparent_indices),
            opaque_vertices: std::mem::take(&mut self.opaque_vertices),
            cutout_vertices: std::mem::take(&mut self.cutout_vertices),
            transparent_vertices: std::mem::take(&mut self.transparent_vertices),
        }
    }

    /// Convertit un quad greedy (face + état/teinte/AO/lumière) en 4 sommets
    /// et 6 indices dans la couche Vanilla appropriée.
    fn push_greedy_quad(
        &mut self,
        chunk: &Chunk,
        face: Face,
        quad: &greedy::GreedyQuad,
        appearance_cache: &mut [QuadAppearance; QUAD_APPEARANCE_SLOTS],
    ) {
        let (x, y, z, w, h, state, block_id, tint, ao_corners, light_corners) = *quad;

        let slot = quad_appearance_slot(state, face);
        let cached = &mut appearance_cache[slot];
        let (layer, atlas_uv_min, atlas_uv_max, vertex_layer, alpha_test) =
            if cached.state == state && cached.face == face as u8 {
                (
                    cached.layer,
                    cached.uv_min,
                    cached.uv_max,
                    cached.vertex_layer,
                    cached.alpha_test,
                )
            } else {
                // Couche Vanilla (`ItemBlockRenderTypes`) : cutout sans mips,
                // cutout mipped/opaque avec mips, translucide trié.
                let layer = render_layer(block_id);

                // Obtenir les UVs pour ce bloc et cette face (vraies textures
                // depuis l'atlas). Les blocs dont les variantes sont
                // **tournées** (bûches `axis=x/z`, fourneaux `facing`…)
                // remappent leurs textures par état ; les autres gardent
                // strictement les faces du bloc (aucun changement).
                let face_name = face_to_atlas_name(face);
                let uvs = if state != default_state(block_id)
                    && models::block_has_rotated_variants(block_id)
                {
                    state_face_uv(state, face).or_else(|| block_atlas_uv(block_id, face_name))
                } else {
                    block_atlas_uv(block_id, face_name)
                }
                .unwrap_or_else(|| UvRect::new(0, 0, 16, 16, 4096, 4096));
                let atlas_uv_min = [uvs.u_min, uvs.v_min];
                let atlas_uv_max = [uvs.u_max, uvs.v_max];
                let alpha_test = !matches!(
                    layer,
                    crate::registry::RenderLayer::Solid
                        | crate::registry::RenderLayer::Translucent
                );
                let vertex_layer =
                    greedy::register_atlas_layer(block_id, atlas_uv_min, atlas_uv_max);
                *cached = QuadAppearance {
                    state,
                    face: face as u8,
                    layer,
                    uv_min: atlas_uv_min,
                    uv_max: atlas_uv_max,
                    vertex_layer,
                    alpha_test,
                };
                (layer, atlas_uv_min, atlas_uv_max, vertex_layer, alpha_test)
            };

        // Calculer les 4 coins du quad selon la face avec offset monde du chunk
        let (v0, v1, v2, v3) = GreedyMesher::quad_corners(chunk, face, x, y, z, w, h);

        // UVs LOCALES du quad (0..1), le shader se charge du tiling via quad_size
        let quad_uvs: [[f32; 2]; 4] = [
            [0.0, 1.0], // v0 - coin bas-gauche
            [1.0, 1.0], // v1 - coin bas-droit
            [1.0, 0.0], // v2 - coin haut-droit
            [0.0, 0.0], // v3 - coin haut-gauche
        ];

        // Choix de la diagonale de triangulation pour éviter l'anisotropie de l'AO
        let (tri_a, tri_b, tri_c, tri_d) =
            if ao_corners[0] + ao_corners[2] > ao_corners[1] + ao_corners[3] {
                // Diagonale 0-2
                (0, 1, 2, 3)
            } else {
                // Diagonale 1-3
                (1, 2, 3, 0)
            };

        let corners = [v0, v1, v2, v3];
        let tint_bits = greedy::pack_tint_rgb(tint);
        let add_quad = |vertices: &mut Vec<GreedyVertex>, indices: &mut Vec<u32>, base: u32| {
            for (k, corner) in corners.iter().enumerate() {
                let mut v = GreedyVertex::new_packed_light_layer_packed_tint_at(
                    self.origin,
                    *corner,
                    quad_uvs[k],
                    tint_bits,
                    ao_corners[k],
                    light_corners[k],
                    face as u8,
                    [w, h],
                    vertex_layer,
                );
                v.set_alpha_test(alpha_test);
                vertices.push(v);
            }

            indices.extend_from_slice(&[
                base + tri_a,
                base + tri_b,
                base + tri_c,
                base + tri_a,
                base + tri_c,
                base + tri_d,
            ]);
        };

        match layer {
            crate::registry::RenderLayer::Translucent => {
                let base = self.transparent_vertices.len() as u32;
                add_quad(
                    &mut self.transparent_vertices,
                    &mut self.transparent_indices,
                    base,
                );
            }
            crate::registry::RenderLayer::Cutout => {
                let base = self.cutout_vertices.len() as u32;
                add_quad(&mut self.cutout_vertices, &mut self.cutout_indices, base);
            }
            // Solid + CutoutMipped partagent la passe opaque (mips).
            _ => {
                let base = self.opaque_vertices.len() as u32;
                add_quad(&mut self.opaque_vertices, &mut self.opaque_indices, base);
            }
        }

        self.quad_count += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::biome_color::{color_tint, ChunkBiomeTints};
    use super::greedy::pack_tint;
    use super::*;
    use crate::world::chunk::{Face, BLOCK_AIR, BLOCK_GRASS_BLOCK, CHUNK_SIZE_X, CHUNK_SIZE_Z};
    use crate::world::world::World;
    use std::collections::HashSet;

    fn data() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        crate::world::mesher::greedy::init_test_registry();
    }

    /// Quantifie une teinte comme `GreedyVertex` (7 bits × `TINT_SCALE`).
    fn quantize(tint: [f32; 3]) -> [u8; 3] {
        [pack_tint(tint[0]), pack_tint(tint[1]), pack_tint(tint[2])]
    }

    /// **Teinte par colonne** : seed 3, chunk (0,0) chevauche `dark_forest`
    /// (0x507A32) et `old_growth_birch_forest` (0x88BB66). Chaque quad de
    /// dessus d'herbe doit porter la couleur de **toutes les colonnes qu'il
    /// couvre** : les quads ne fusionnent pas à travers la frontière de biome.
    #[test]
    fn teinte_par_colonne_deux_biomes_dans_un_chunk() {
        data();
        let mut world = World::with_seed(3);
        let arc = world.get_or_create_chunk(0, 0);
        let chunk = arc.lock().unwrap();
        let mesh = GreedyMesher::mesh_chunk_with_seed(&chunk, &NeighborBorders::default(), Some(3));
        let tints = ChunkBiomeTints::new(&chunk, Some(3));

        // Le greedy pousse exactement 4 sommets par quad (ordre conservé).
        let mut quads = 0usize;
        for quad in mesh.opaque_vertices.chunks_exact(4) {
            if quad
                .iter()
                .any(|v| v.block_id() != BLOCK_GRASS_BLOCK || v.face_id() != Face::Up as u8)
            {
                continue;
            }
            quads += 1;
            let tint = quad[0].tint_bytes();
            let origin_x = quad
                .iter()
                .map(|v| v.world_position(mesh.origin)[0] as i32)
                .min()
                .unwrap();
            let origin_z = quad
                .iter()
                .map(|v| v.world_position(mesh.origin)[2] as i32)
                .min()
                .unwrap();
            let (w, h) = quad[0].quad_size();
            // Toutes les colonnes couvertes portent la couleur du quad.
            for cx in origin_x..origin_x + w as i32 {
                for cz in origin_z..origin_z + h as i32 {
                    let (x, z) = (
                        cx.rem_euclid(CHUNK_SIZE_X as i32) as usize,
                        cz.rem_euclid(CHUNK_SIZE_Z as i32) as usize,
                    );
                    if let Some(want) = tints.column(x, z).and_then(|c| c.grass).map(quantize) {
                        assert_eq!(
                            tint, want,
                            "quad ({origin_x}, {origin_z}) {w}×{h} couvre la colonne ({x}, {z})"
                        );
                    }
                }
            }
        }
        assert!(quads > 0, "le chunk doit contenir de l'herbe");

        // Les deux biomes de la colonne produisent bien deux teintes distinctes.
        let observed: HashSet<[u8; 3]> = mesh
            .opaque_vertices
            .chunks_exact(4)
            .filter(|q| {
                q.iter()
                    .all(|v| v.block_id() == BLOCK_GRASS_BLOCK && v.face_id() == Face::Up as u8)
            })
            .map(|q| q[0].tint_bytes())
            .collect();
        assert!(
            observed.len() >= 2,
            "deux biomes dans le chunk → deux teintes d'herbe : {observed:?}"
        );
        assert!(
            observed.contains(&quantize(color_tint(0x507A32))),
            "teinte forêt sombre attendue : {observed:?}"
        );
        assert!(
            observed.contains(&quantize(color_tint(0x88BB66))),
            "teinte forêt de bouleaux ancienne attendue : {observed:?}"
        );
    }

    /// Sans graine (ou registre seul), le mesher garde la teinte du registre
    /// (repli documenté : `render::init::tint_for`).
    #[test]
    fn teinte_de_repli_sans_graine() {
        data();
        let mut world = World::with_seed(42);
        let arc = world.get_or_create_chunk(0, 0);
        let chunk = arc.lock().unwrap();
        let mesh = GreedyMesher::mesh_chunk_with_seed(&chunk, &NeighborBorders::default(), None);
        let fallback = crate::registry::tint(BLOCK_GRASS_BLOCK, 0);
        for v in mesh
            .opaque_vertices
            .iter()
            .filter(|v| v.block_id() == BLOCK_GRASS_BLOCK && v.face_id() == Face::Up as u8)
        {
            assert_eq!(
                v.tint_bytes(),
                quantize(fallback),
                "sans graine : teinte du registre"
            );
        }
    }

    /// **Bench (ignoré par défaut)** : 32 colonnes générées, comparaison
    /// sections fusionnées (fenêtre 4 sections) / sections naïves (16 blocs) /
    /// colonne entière. À lancer avec
    /// `cargo test -p minecraft_rs bench_gain_32_colonnes -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn bench_gain_32_colonnes() {
        use std::time::Instant;
        data();
        let mut world = World::with_seed(42);
        let nb = NeighborBorders::default();
        let (mut total_sections, mut total_naive, mut total_full) = (0usize, 0usize, 0usize);
        // Estimation de l'ancien mesher : chaque section non vide ré-émettait
        // toutes les faces Up/Down de la colonne (scan `0..CHUNK_SIZE_Y`).
        let mut total_legacy = 0usize;
        let (mut t_sections, mut t_naive, mut t_full) = (
            std::time::Duration::ZERO,
            std::time::Duration::ZERO,
            std::time::Duration::ZERO,
        );
        let mut columns = 0;
        for cx in -4..4 {
            for cz in -2..2 {
                let arc = world.get_or_create_chunk(cx, cz);
                let chunk = arc.lock().unwrap();
                if chunk.section_is_empty(0) && chunk.section_is_empty(20) {
                    continue;
                }
                columns += 1;
                let t = Instant::now();
                let full = GreedyMesher::mesh_chunk_with_seed(&chunk, &nb, Some(42));
                let horizontal = full
                    .opaque_vertices
                    .iter()
                    .chain(full.transparent_vertices.iter())
                    .filter(|v| v.face_id() >= Face::Down as u8)
                    .count();
                let nonempty = (0..24u8)
                    .filter(|&sy| !chunk.section_is_empty(sy as usize))
                    .count();
                total_full += full.vertex_count;
                t_full += t.elapsed();
                let mut naive_col = 0usize;
                for sy in 0..24u8 {
                    let t = Instant::now();
                    total_sections +=
                        GreedyMesher::mesh_section_with_seed(&chunk, &nb, sy, Some(42))
                            .vertex_count;
                    t_sections += t.elapsed();
                    let t = Instant::now();
                    let naive =
                        GreedyMesher::mesh_section_naive_with_seed(&chunk, &nb, sy, Some(42))
                            .vertex_count;
                    total_naive += naive;
                    naive_col += naive;
                    t_naive += t.elapsed();
                }
                // Duplication Up/Down de l'ancien code sur les sections 2..n.
                total_legacy += naive_col + horizontal * nonempty.saturating_sub(1);
            }
        }
        let pct = |a: usize, b: usize| 100.0 * (1.0 - a as f64 / b.max(1) as f64);
        println!(
            "bench {columns} colonnes : sections={total_sections} naive={total_naive} \
             colonne={total_full} legacy~={total_legacy} | gain vs naive {:.1}%, legacy {:.1}%, \
             écart à la colonne {:.1}% | temps sections={t_sections:?} naive={t_naive:?} \
             colonne={t_full:?}",
            pct(total_sections, total_naive),
            pct(total_sections, total_legacy),
            pct(total_sections, total_full),
        );
        assert!(
            total_sections <= total_naive,
            "la fusion inter-sections ne doit pas augmenter les sommets"
        );
        assert!(
            total_full <= total_sections,
            "la colonne entière reste la borne basse"
        );
    }

    /// **Bench (ignoré par défaut)** : coût réel du maillage streamé
    /// (`GreedyMesher::mesh_column_sections`) sur 16 colonnes 4×4 déjà
    /// générées (3 passes, meilleure moyenne retenue). À lancer avec
    /// `cargo test --bin minecraft_rs --profile test bench_mesh_column_sections_16 -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn bench_mesh_column_sections_16() {
        use std::time::Instant;
        data();
        let mut world = World::with_seed(42);
        let nb = NeighborBorders::default();
        let mut chunks = Vec::new();
        for cx in -2..2 {
            for cz in -2..2 {
                let arc = world.get_or_create_chunk(cx, cz);
                chunks.push(arc);
            }
        }
        let guards: Vec<_> = chunks.iter().map(|arc| arc.lock().unwrap()).collect();
        let mut best = std::time::Duration::MAX;
        let mut best_quads = 0usize;
        for _ in 0..3 {
            let t = Instant::now();
            let mut quads = 0usize;
            for chunk in &guards {
                for (_, mesh) in GreedyMesher::mesh_column_sections(chunk, &nb) {
                    if let Some(mesh) = mesh {
                        quads += mesh.quad_count;
                    }
                }
            }
            let elapsed = t.elapsed();
            if elapsed < best {
                best = elapsed;
                best_quads = quads;
            }
            std::hint::black_box(quads);
        }
        println!(
            "bench mesh_column_sections : 16 colonnes en {best:?} ({:.2} ms/colonne, {best_quads} quads)",
            best.as_secs_f64() * 1000.0 / 16.0
        );
        assert!(best_quads > 0, "colonnes non vides");
    }

    /// `mesh_window_with_borders` (groupement par fenêtre de 4 sections utilisé
    /// par l'`AsyncMesher`) produit les mêmes meshes que
    /// `mesh_section_with_borders`, section par section, y compris pour une
    /// fenêtre partielle et des sections vides.
    #[test]
    fn mesh_window_with_borders_identique_aux_sections_isolees() {
        data();
        let mut world = World::with_seed(123);
        let arc = world.get_or_create_chunk(0, 0);
        let mut chunk = arc.lock().unwrap();
        for y in 20..100 {
            chunk.set_block(3, y, 4, crate::world::chunk::BLOCK_STONE);
        }
        chunk.set_block(4, 64, 4, crate::world::chunk::BLOCK_OAK_LOG);
        chunk.set_block(5, 70, 4, crate::world::chunk::BLOCK_DANDELION);
        chunk.set_block(6, 70, 4, crate::world::chunk::BLOCK_WATER);
        let nb = NeighborBorders::default();
        let mut checked = 0usize;
        // Teintes explicites partagées : `mesh_*_with_borders` lit la graine
        // globale `WORLD_SEED`, qu'un test parallèle peut modifier entre les
        // deux appels (comparaison déterministe indépendante du thread).
        let tints = ChunkBiomeTints::new(&chunk, Some(123));
        for first in (0..CHUNK_SIZE_Y / SECTION_SIZE).step_by(RUN_SECTIONS) {
            let window =
                GreedyMesher::mesh_window_with_borders_and_tints(&chunk, &nb, first, &tints);
            assert_eq!(window.len(), RUN_SECTIONS.min(CHUNK_SIZE_Y / SECTION_SIZE - first));
            for (sy, a) in window {
                let b = GreedyMesher::mesh_section_with_tints(&chunk, &nb, sy, &tints);
                assert_eq!(a.origin, b.origin, "origine section {sy}");
                assert_eq!(a.opaque_vertices, b.opaque_vertices, "sommets opaques {sy}");
                assert_eq!(a.opaque_indices, b.opaque_indices, "indices opaques {sy}");
                assert_eq!(a.cutout_vertices, b.cutout_vertices, "sommets cutout {sy}");
                assert_eq!(a.cutout_indices, b.cutout_indices, "indices cutout {sy}");
                assert_eq!(
                    a.transparent_vertices, b.transparent_vertices,
                    "sommets transparents {sy}"
                );
                assert_eq!(a.transparent_indices, b.transparent_indices, "indices transparents {sy}");
                checked += 1;
            }
        }
        assert_eq!(checked, CHUNK_SIZE_Y / SECTION_SIZE);
        // Fenêtre au-delà de la hauteur : vide.
        assert!(GreedyMesher::mesh_window_with_borders(&chunk, &nb, 999).is_empty());
    }

    /// Les teintes partagées (`mesh_window_with_borders_and_tints`) donnent
    /// exactement les mêmes meshes que des teintes recréées par fenêtre, y
    /// compris avec des surcharges `/fillbiome` (cache global court-circuité).
    #[test]
    fn fenetres_avec_teintes_partagees_identiques_par_fenetre() {
        data();
        let mut world = World::with_seed(123);
        let arc = world.get_or_create_chunk(0, 0);
        let mut chunk = arc.lock().unwrap();
        for y in 20..100 {
            chunk.set_block(3, y, 4, crate::world::chunk::BLOCK_STONE);
        }
        chunk.set_block(4, 64, 4, crate::world::chunk::BLOCK_OAK_LOG);
        chunk.set_block(5, 70, 4, crate::world::chunk::BLOCK_WATER);
        chunk.set_biome_override_local(0, 0, 0, Some(crate::world::gen::biome::BiomeId(1)));
        let nb = NeighborBorders::default();
        let tints = ChunkBiomeTints::new(&chunk, Some(123));
        // Graine explicite des deux côtés : `mesh_window_with_borders` lit la
        // graine globale `WORLD_SEED`, qu'un test parallèle peut modifier.
        let fresh_tints = ChunkBiomeTints::new(&chunk, Some(123));
        for first in (0..CHUNK_SIZE_Y / SECTION_SIZE).step_by(RUN_SECTIONS) {
            let shared =
                GreedyMesher::mesh_window_with_borders_and_tints(&chunk, &nb, first, &tints);
            let fresh = GreedyMesher::mesh_window_with_borders_and_tints(
                &chunk, &nb, first, &fresh_tints,
            );
            assert_eq!(shared.len(), fresh.len());
            for ((sy_a, a), (sy_b, b)) in shared.into_iter().zip(fresh) {
                assert_eq!(sy_a, sy_b);
                assert_eq!(a.opaque_vertices, b.opaque_vertices, "sommets {sy_a}");
                assert_eq!(a.opaque_indices, b.opaque_indices, "indices {sy_a}");
                assert_eq!(a.transparent_vertices, b.transparent_vertices, "eau {sy_a}");
                assert_eq!(a.transparent_indices, b.transparent_indices, "indices eau {sy_a}");
            }
        }
    }

    /// **Mesure reproductible** (`#[ignore]`) : teintes recréées par fenêtre
    /// contre une seule instance de teintes partagée par colonne (chemin
    /// `AsyncMesher`), sur 16 chunks avec surcharge de biome (cache global
    /// désactivé).
    /// `cargo test --bin minecraft_rs --profile test bench_fenetres_teintes_partagees -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn bench_fenetres_teintes_partagees() {
        use std::time::Instant;
        data();
        let mut world = World::with_seed(42);
        let nb = NeighborBorders::default();
        let mut chunks = Vec::new();
        for cx in -2..2 {
            for cz in -2..2 {
                let arc = world.get_or_create_chunk(cx, cz);
                {
                    let mut c = arc.lock().unwrap();
                    c.set_biome_override_local(
                        0,
                        0,
                        0,
                        Some(crate::world::gen::biome::BiomeId(1)),
                    );
                }
                chunks.push(arc);
            }
        }
        let guards: Vec<_> = chunks.iter().map(|arc| arc.lock().unwrap()).collect();
        let mut best_old = std::time::Duration::MAX;
        let mut best_new = std::time::Duration::MAX;
        for _ in 0..3 {
            let t = Instant::now();
            let mut q_old = 0usize;
            for chunk in &guards {
                for first in (0..CHUNK_SIZE_Y / SECTION_SIZE).step_by(RUN_SECTIONS) {
                    for (_, mesh) in GreedyMesher::mesh_window_with_borders(chunk, &nb, first) {
                        q_old += mesh.quad_count;
                    }
                }
            }
            let e = t.elapsed();
            if e < best_old {
                best_old = e;
            }
            let t = Instant::now();
            let mut q_new = 0usize;
            let seed = crate::world::mesher::world_seed().map(|s| s as i64);
            for chunk in &guards {
                let tints = ChunkBiomeTints::new(chunk, seed);
                for first in (0..CHUNK_SIZE_Y / SECTION_SIZE).step_by(RUN_SECTIONS) {
                    for (_, mesh) in GreedyMesher::mesh_window_with_borders_and_tints(
                        chunk, &nb, first, &tints,
                    ) {
                        q_new += mesh.quad_count;
                    }
                }
            }
            let e = t.elapsed();
            if e < best_new {
                best_new = e;
            }
            assert_eq!(q_old, q_new);
        }
        println!(
            "bench fenetres teintes : 16 colonnes — par fenêtre {best_old:?}, partagées {best_new:?}, gain ×{:.2}",
            best_old.as_secs_f64() / best_new.as_secs_f64().max(1e-9)
        );
    }

    /// **Mesure reproductible** (`#[ignore]`) : maillage des 24 sections de 16
    /// colonnes par appels isolés (`mesh_section_with_borders`) contre le
    /// groupement par fenêtres de 4 sections (`mesh_window_with_borders`,
    /// chemin de l'`AsyncMesher`).
    /// `cargo test --bin minecraft_rs --profile test bench_mesh_window_vs_sections -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn bench_mesh_window_vs_sections() {
        use std::time::Instant;
        data();
        let mut world = World::with_seed(42);
        let nb = NeighborBorders::default();
        let mut chunks = Vec::new();
        for cx in -2..2 {
            for cz in -2..2 {
                chunks.push(world.get_or_create_chunk(cx, cz));
            }
        }
        let guards: Vec<_> = chunks.iter().map(|arc| arc.lock().unwrap()).collect();
        let sections = (CHUNK_SIZE_Y / SECTION_SIZE) as u8;
        let mut best_single = std::time::Duration::MAX;
        let mut best_window = std::time::Duration::MAX;
        let mut quads_single = 0usize;
        let mut quads_window = 0usize;
        for _ in 0..3 {
            let t = Instant::now();
            let mut q = 0usize;
            for chunk in &guards {
                for sy in 0..sections {
                    q += GreedyMesher::mesh_section_with_borders(chunk, &nb, sy).quad_count;
                }
            }
            let elapsed = t.elapsed();
            if elapsed < best_single {
                best_single = elapsed;
                quads_single = q;
            }
            let t = Instant::now();
            let mut q = 0usize;
            for chunk in &guards {
                for first in (0..CHUNK_SIZE_Y / SECTION_SIZE).step_by(RUN_SECTIONS) {
                    for (_, mesh) in GreedyMesher::mesh_window_with_borders(chunk, &nb, first) {
                        q += mesh.quad_count;
                    }
                }
            }
            let elapsed = t.elapsed();
            if elapsed < best_window {
                best_window = elapsed;
                quads_window = q;
            }
        }
        assert_eq!(quads_single, quads_window);
        println!(
            "bench mesh_window_vs_sections : 16 colonnes — sections isolées {best_single:?}, fenêtres groupées {best_window:?}, gain ×{:.2}",
            best_single.as_secs_f64() / best_window.as_secs_f64().max(1e-9)
        );
    }

    /// La plage serrée des sections non vides (`non_empty_section_span`) ne
    /// perd aucune face aux extrêmes du monde (y=0 et y=383) : la fenêtre
    /// produit exactement les mêmes meshes que les sections isolées.
    #[test]
    fn fenetre_serree_garde_les_faces_extremes() {
        data();
        let mut chunk = crate::world::chunk::Chunk::new(0, 0);
        // Sol et plafond isolés dans des fenêtres différentes (sections 0 et 23).
        chunk.set_block(5, 0, 7, crate::world::chunk::BLOCK_STONE);
        chunk.set_block(8, 383, 2, crate::world::chunk::BLOCK_STONE);
        let nb = NeighborBorders::default();
        let mut vus = std::collections::HashSet::new();
        for first in (0..CHUNK_SIZE_Y / SECTION_SIZE).step_by(RUN_SECTIONS) {
            let window = GreedyMesher::mesh_window_with_borders(&chunk, &nb, first);
            for (sy, a) in window {
                let b = GreedyMesher::mesh_section_with_borders(&chunk, &nb, sy);
                assert_eq!(a.opaque_vertices, b.opaque_vertices, "sommets section {sy}");
                assert_eq!(a.opaque_indices, b.opaque_indices, "indices section {sy}");
                assert_eq!(a.cutout_vertices, b.cutout_vertices, "cutout section {sy}");
                assert_eq!(a.transparent_vertices, b.transparent_vertices, "eau section {sy}");
                if a.quad_count > 0 {
                    vus.insert(sy);
                }
            }
        }
        assert!(vus.contains(&0), "section basse (y=0) maillée");
        assert!(vus.contains(&23), "section haute (y=383) maillée");
        // Colonne entière : la plage serrée (section 23 seule pour un bloc
        // isolé en haut) émet bien son cube complet (6 quads).
        let mut top_chunk = crate::world::chunk::Chunk::new(2, 2);
        top_chunk.set_block(1, 383, 1, crate::world::chunk::BLOCK_STONE);
        let mesh = GreedyMesher::mesh_chunk_with_seed(&top_chunk, &nb, None);
        assert_eq!(mesh.quad_count, 6, "cube isolé au sommet du monde");
    }

    /// Une section vide ne construit pas la grille de sa fenêtre : mesh vide
    /// avec l'origine exacte de la section (même résultat que le maillage
    /// complet, sans scan).
    #[test]
    fn section_vide_maillage_vide_sans_scan() {
        data();
        let mut chunk = crate::world::chunk::Chunk::new(0, 0);
        // Une seule section non vide (sy = 2) : les 23 autres sont vides.
        chunk.set_block(3, 2 * 16 + 4, 5, crate::world::gen::blocks::BLOCK_STONE);
        let nb = NeighborBorders::default();
        for sy in 0..(CHUNK_SIZE_Y / 16) as u8 {
            let mesh = GreedyMesher::mesh_section_with_borders(&chunk, &nb, sy);
            assert_eq!(
                mesh.origin,
                [0.0, f32::from(sy) * 16.0, 0.0],
                "origine de la section {sy}"
            );
            if sy == 2 {
                assert!(mesh.quad_count > 0, "une face visible dans la section 2");
            } else {
                assert_eq!(mesh.quad_count, 0, "section {sy} vide");
                assert!(mesh.opaque_vertices.is_empty());
                assert!(mesh.cutout_vertices.is_empty());
                assert!(mesh.transparent_vertices.is_empty());
            }
        }
    }

    /// `mesh_column_sections` (fenêtres scannées une seule fois) produit
    /// exactement les mêmes meshes par section que `mesh_section_with_borders`
    /// appelé section par section : mêmes sommets, indices, compteurs et
    /// origines (runs verticaux à cheval sur plusieurs sections compris).
    #[test]
    fn mesh_column_sections_identique_aux_sections_isolees() {
        data();
        let mut world = World::with_seed(42);
        let arc = world.get_or_create_chunk(0, 0);
        let mut chunk = arc.lock().unwrap();
        // Tour de pierre sur 4 sections pour garantir des runs verticaux
        // fusionnés à cheval sur les fenêtres, et de l'eau/plantes/bois pour
        // couvrir fluides et blocs non cubiques.
        for y in 20..84 {
            chunk.set_block(4, y, 4, crate::world::chunk::BLOCK_STONE);
        }
        chunk.set_block(5, 64, 4, crate::world::chunk::BLOCK_OAK_LOG);
        chunk.set_block(6, 64, 4, crate::world::chunk::BLOCK_DANDELION);
        chunk.set_block(7, 64, 4, crate::world::chunk::BLOCK_WATER);
        let nb = NeighborBorders::default();
        let column = GreedyMesher::mesh_column_sections(&chunk, &nb);
        assert_eq!(column.len(), CHUNK_SIZE_Y / SECTION_SIZE);
        let mut non_empty = 0usize;
        for (sy, mesh) in column {
            let single = if chunk.section_is_empty(sy as usize) {
                None
            } else {
                Some(GreedyMesher::mesh_section_with_borders(&chunk, &nb, sy))
            };
            match (mesh, single) {
                (None, None) => {}
                (Some(a), Some(b)) => {
                    non_empty += 1;
                    assert_eq!(a.origin, b.origin, "origine section {sy}");
                    assert_eq!(
                        a.opaque_vertices, b.opaque_vertices,
                        "sommets opaques section {sy}"
                    );
                    assert_eq!(a.opaque_indices, b.opaque_indices, "indices opaques {sy}");
                    assert_eq!(a.cutout_vertices, b.cutout_vertices, "sommets cutout {sy}");
                    assert_eq!(a.cutout_indices, b.cutout_indices, "indices cutout {sy}");
                    assert_eq!(
                        a.transparent_vertices, b.transparent_vertices,
                        "sommets transparents {sy}"
                    );
                    assert_eq!(
                        a.transparent_indices, b.transparent_indices,
                        "indices transparents {sy}"
                    );
                    assert_eq!(a.quad_count, b.quad_count, "quads section {sy}");
                    assert_eq!(a.vertex_count, b.vertex_count);
                    assert_eq!(a.triangle_count, b.triangle_count);
                }
                (a, b) => panic!(
                    "section {sy} : column_sections vide={} / section isolée vide={}",
                    a.is_none(),
                    b.is_none()
                ),
            }
        }
        assert!(non_empty >= 3, "plusieurs sections non vides attendues : {non_empty}");
    }

    /// Les surcharges `/fillbiome` d'un chunk remplacent le biome du générateur
    /// dans les teintes du mesher (herbe/feuillage/eau).
    #[test]
    fn surcharge_fillbiome_change_la_teinte_du_mesher() {
        data();
        let mut world = World::with_seed(42);
        let arc = world.get_or_create_chunk(0, 0);
        let mut chunk = arc.lock().unwrap();
        let surface_y = (0..CHUNK_SIZE_Y)
            .rev()
            .find(|&y| chunk.get_block(8, y, 8) != BLOCK_AIR)
            .expect("surface");
        let before = ChunkBiomeTints::new(&chunk, Some(42))
            .column(8, 8)
            .expect("teinte avant")
            .grass;
        let desert = crate::world::gen::biome::biome_registry()
            .unwrap()
            .id("minecraft:desert")
            .unwrap();
        assert!(chunk.set_biome_override_local(
            8 / 4,
            surface_y / 4,
            8 / 4,
            Some(desert)
        ));
        let tints = ChunkBiomeTints::new(&chunk, Some(42));
        let column = tints.column(8, 8).expect("teinte après");
        assert_eq!(column.biome, "minecraft:desert");
        assert_ne!(column.grass, before, "la teinte d'herbe change");
    }

    /// Déterminisme : même chunk + même graine ⇒ sommets identiques ; une
    /// autre graine change les teintes (biome résolu par colonne).
    #[test]
    fn determinisme_des_teintes_par_graine() {
        data();
        let mut world = World::with_seed(3);
        let arc = world.get_or_create_chunk(0, 0);
        let chunk = arc.lock().unwrap();
        let nb = NeighborBorders::default();
        let a = GreedyMesher::mesh_chunk_with_seed(&chunk, &nb, Some(3));
        let b = GreedyMesher::mesh_chunk_with_seed(&chunk, &nb, Some(3));
        assert_eq!(a.opaque_vertices, b.opaque_vertices, "déterminisme");
        assert_eq!(a.transparent_vertices, b.transparent_vertices);

        let tints_of = |mesh: &GreedyMesh| -> Vec<[u8; 3]> {
            mesh.opaque_vertices
                .iter()
                .filter(|v| v.block_id() == BLOCK_GRASS_BLOCK)
                .map(|v| v.tint_bytes())
                .collect()
        };
        // La graine 42 (plaines uniformes autour de l'origine) donne une autre
        // palette que la graine 3 (forêt sombre + bouleaux).
        let arc42 = {
            let mut w = World::with_seed(42);
            w.get_or_create_chunk(0, 0)
        };
        let chunk42 = arc42.lock().unwrap();
        let c = GreedyMesher::mesh_chunk_with_seed(&chunk42, &nb, Some(42));
        assert_ne!(
            tints_of(&a),
            tints_of(&c),
            "la graine doit changer les teintes de biome"
        );
    }

    /// `ItemBlockRenderTypes.getChunkRenderType` (1.20.1) : seules les feuilles
    /// (`LeavesBlock`) suivent `setFancy`. Fancy → `cutout_mipped`, Fast →
    /// `solid` ; `grass_block`, `mangrove_roots` (cutoutMipped de la table) et
    /// le verre (`cutout`) ne changent pas.
    #[test]
    fn routeur_de_couche_des_feuilles_fancy_vs_fast() {
        use crate::registry::RenderLayer::*;

        for nom in [
            "oak_leaves",
            "spruce_leaves",
            "birch_leaves",
            "jungle_leaves",
            "acacia_leaves",
            "dark_oak_leaves",
            "mangrove_leaves",
            "cherry_leaves",
            "azalea_leaves",
            "flowering_azalea_leaves",
        ] {
            assert_eq!(
                render_layer_for_name(nom, true),
                CutoutMipped,
                "{nom} : Fancy = cutout_mipped (ItemBlockRenderTypes.java:322)"
            );
            assert_eq!(
                render_layer_for_name(nom, false),
                Solid,
                "{nom} : Fast = solid (ItemBlockRenderTypes.java:323)"
            );
        }

        // Blocs `cutoutMipped` de la table mais **pas** `LeavesBlock` : jamais
        // affectés par l'option.
        for nom in ["grass_block", "iron_bars", "glass_pane", "chain", "mangrove_roots"] {
            assert_eq!(render_layer_for_name(nom, true), CutoutMipped);
            assert_eq!(render_layer_for_name(nom, false), CutoutMipped);
        }
        assert_eq!(render_layer_for_name("glass", false), Cutout);
        assert_eq!(render_layer_for_name("stone", false), Solid);
        assert_eq!(render_layer_for_name("water", false), Translucent);
    }

    /// Les extras d'une section (fluides + modèles non cubiques) sont émis en
    /// un seul balayage sans changer le contenu ni l'ordre des couches : une
    /// dalle waterloggée produit son eau en transparent et son modèle dans la
    /// couche opaque/cutout, une fleur croisée part en cutout avec alpha test.
    #[test]
    fn extras_fluides_et_modeles_en_un_seul_balayage() {
        data();
        let mut chunk = Chunk::new(0, 0);
        let wet_slab = crate::world::block::state_with(
            crate::world::chunk::BLOCK_OAK_SLAB,
            &[("waterlogged", "true")],
        )
        .unwrap();
        chunk.set_state(4, 64, 4, wet_slab);
        chunk.set_state(
            5,
            64,
            4,
            crate::world::block::default_state(crate::world::chunk::BLOCK_DANDELION),
        );
        let mesh = GreedyMesher::mesh_chunk_with_seed(&chunk, &NeighborBorders::default(), Some(1));
        assert!(!mesh.transparent_vertices.is_empty(), "eau waterloggée émise");
        assert!(
            mesh.transparent_vertices
                .iter()
                .all(|v| v.block_id() == crate::world::chunk::BLOCK_WATER),
            "la couche transparente ne reçoit que l'eau"
        );
        assert!(mesh.cutout_vertices.iter().any(|v| {
            v.block_id() == crate::world::chunk::BLOCK_DANDELION && v.alpha_test()
        }), "fleur croisée en cutout avec alpha test");
        assert!(!mesh.transparent_indices.is_empty());
    }

    /// Herbes, fougères et lichen lumineux : le mesher émet bien des quads
    /// non vides dans la couche `cutout` avec le bit `alpha_test` (la couche
    /// est ensuite dessinée avec le test d'alpha, cf. `shader.wgsl`).
    /// Avant le correctif de bind group (`cutout_bind_group` lié aux origines
    /// auxiliaires), ces quads existaient mais étaient dessinés à l'origine du
    /// monde, donc invisibles en jeu.
    #[test]
    fn plantes_et_lichen_emettent_des_quads_cutout_non_vides() {
        data();
        use crate::world::block::{block_of_state, default_state, state_with};
        let id = |name: &str| crate::minecraft_data::id_by_name(name).expect(name);
        let grass = default_state(id("grass"));
        let tall = id("tall_grass");
        let tall_low = default_state(tall);
        let tall_up = state_with(tall, &[("half", "upper")]).unwrap();
        let lichen = state_with(id("glow_lichen"), &[("north", "true")]).unwrap();
        let mut chunk = Chunk::new(0, 0);
        chunk.set_state(2, 64, 2, grass);
        chunk.set_state(4, 64, 4, tall_low);
        chunk.set_state(4, 65, 4, tall_up);
        chunk.set_state(6, 64, 6, lichen);
        let mesh = GreedyMesher::mesh_chunk_with_seed(&chunk, &NeighborBorders::default(), Some(1));
        assert!(!mesh.cutout_indices.is_empty(), "indices cutout émis");
        assert_eq!(mesh.cutout_indices.len() % 6, 0, "quads complets");
        assert!(
            mesh.opaque_vertices.is_empty() && mesh.transparent_vertices.is_empty(),
            "aucun quad plante dans une autre couche"
        );
        for (name, state) in [
            ("grass", grass),
            ("tall_grass bas", tall_low),
            ("tall_grass haut", tall_up),
            ("glow_lichen", lichen),
        ] {
            let block = block_of_state(state);
            let verts: Vec<_> = mesh
                .cutout_vertices
                .iter()
                .filter(|v| v.block_id() == block)
                .collect();
            assert!(!verts.is_empty(), "{name} : aucun sommet cutout");
            assert!(
                verts.iter().all(|v| v.alpha_test()),
                "{name} : bit alpha_test requis pour cutout"
            );
            // UV de modèle dans [0,1] (les coins haut/droit valent 255).
            let spans_u = verts.iter().any(|v| v.tex_coords()[0] == 0.0)
                && verts.iter().any(|v| v.tex_coords()[0] == 1.0);
            let spans_v = verts.iter().any(|v| v.tex_coords()[1] == 0.0)
                && verts.iter().any(|v| v.tex_coords()[1] == 1.0);
            assert!(spans_u && spans_v, "{name} : UV du quad incomplets");
        }
        // Toutes les arêtes référencées sont dans les sommets cutout.
        assert!(mesh
            .cutout_indices
            .iter()
            .all(|&i| (i as usize) < mesh.cutout_vertices.len()));
    }

    /// Une torche dans une grotte (lumière stockée nulle) ne doit pas
    /// injecter de `skylight` plein jour sur les faces voisines : le mesher
    /// garde sky=0 et clampe seulement le blocklight à l'émission (14), comme
    /// `LevelRenderer.getLightColor`. Avant ce correctif, toute cellule
    /// émissive devenait `FULL_BRIGHT` (sky 15) et les blocs voisins
    /// s'affichaient en plein jour.
    #[test]
    fn torche_en_grotte_garde_skylight_nul_sur_les_faces_voisines() {
        data();
        use crate::world::block::default_state;
        use crate::world::chunk::light::FULL_SKY;
        let stone = crate::world::chunk::BLOCK_STONE;
        let torch = crate::world::chunk::BLOCK_TORCH;
        let mut chunk = Chunk::new(0, 0);
        for x in 7..=9 {
            for y in 63..=66 {
                for z in 7..=9 {
                    chunk.set_light(x, y, z, 0);
                }
            }
        }
        chunk.set_state(8, 64, 8, default_state(torch));
        chunk.set_state(9, 64, 8, default_state(stone));
        let mesh = GreedyMesher::mesh_chunk_with_seed(&chunk, &NeighborBorders::default(), Some(1));
        let west = Face::West as u8;
        let face: Vec<_> = mesh
            .opaque_vertices
            .iter()
            .filter(|v| v.face_id() == west && v.block_id() == stone)
            .collect();
        assert_eq!(face.len(), 4, "une face ouest de pierre");
        for v in face {
            assert_eq!(v.sky_light(), 0, "aucun skylight dans la grotte");
            assert_eq!(v.block_light(), 14, "lumière de torche clampée à 14");
            assert_ne!(v.light(), FULL_SKY, "jamais FULL_BRIGHT ici");
        }
    }

    /// Un cube plein waterloggé (`oak_leaves` waterlogged, traité comme cube
    /// plein par le greedy) garde son eau dans la passe extras : le drapeau
    /// `needs_extras` de la grille ne repose pas que sur `is_non_cube`.
    #[test]
    fn cube_plein_waterlogge_emet_quand_meme_son_eau() {
        data();
        let leaves = crate::minecraft_data::id_by_name("oak_leaves").expect("leaves");
        let wet = crate::world::block::state_with(leaves, &[("waterlogged", "true")])
            .expect("état waterlogged");
        assert_ne!(wet, crate::world::block::default_state(leaves));
        let mut chunk = Chunk::new(0, 0);
        chunk.set_state(4, 64, 4, wet);
        let mesh = GreedyMesher::mesh_chunk_with_seed(&chunk, &NeighborBorders::default(), Some(1));
        assert!(
            mesh.transparent_vertices
                .iter()
                .any(|v| v.block_id() == crate::world::chunk::BLOCK_WATER),
            "l'eau du cube waterloggé doit être émise"
        );
        assert!(
            !mesh.opaque_vertices.is_empty(),
            "le cube hôte reste maillé par le greedy"
        );
    }

    /// **Feuillages** (`LeavesBlock` 1.20.1) : `skipRendering` n'est pas
    /// surchargé → les faces entre deux blocs de feuilles sont rendues (la
    /// canopée Fancy `cutout_mipped` garde ainsi ses faces internes visibles à
    /// travers les trous). Le verre (`HalfTransparentBlock`), lui, saute bien
    /// ses faces internes entre deux blocs identiques.
    #[test]
    fn feuilles_gardent_leurs_faces_internes_verre_non() {
        data();
        let leaves = crate::world::block::default_state(
            crate::minecraft_data::id_by_name("oak_leaves").expect("oak_leaves"),
        );
        let glass = crate::world::block::default_state(crate::world::chunk::BLOCK_GLASS);
        let mut chunk = Chunk::new(0, 0);
        chunk.set_state(4, 64, 4, leaves);
        chunk.set_state(5, 64, 4, leaves);
        let mesh = GreedyMesher::mesh_chunk_with_seed(&chunk, &NeighborBorders::default(), Some(1));
        let quads: Vec<&[GreedyVertex]> = mesh.opaque_vertices.chunks_exact(4).collect();
        let internal_east = quads.iter().any(|q| {
            q.iter().all(|v| v.face_id() == Face::East as u8)
                && q.iter()
                    .all(|v| (v.world_position([0.0; 3])[0] - 5.0).abs() < 1e-4)
        });
        let internal_west = quads.iter().any(|q| {
            q.iter().all(|v| v.face_id() == Face::West as u8)
                && q.iter()
                    .all(|v| (v.world_position([0.0; 3])[0] - 5.0).abs() < 1e-4)
        });
        assert!(
            internal_east && internal_west,
            "feuilles : les deux faces internes x=5 doivent être émises ({} quads)",
            quads.len()
        );
        assert!(quads.len() > 6, "plus que les 6 faces externes fusionnées");

        let mut chunk = Chunk::new(0, 0);
        chunk.set_state(4, 64, 4, glass);
        chunk.set_state(5, 64, 4, glass);
        let mesh = GreedyMesher::mesh_chunk_with_seed(&chunk, &NeighborBorders::default(), Some(1));
        let all_glass: Vec<_> = mesh
            .opaque_vertices
            .iter()
            .filter(|v| v.block_id() == crate::world::chunk::BLOCK_GLASS)
            .chain(
                mesh.cutout_vertices
                    .iter()
                    .filter(|v| v.block_id() == crate::world::chunk::BLOCK_GLASS),
            )
            .collect();
        assert!(!all_glass.is_empty(), "verre maillé");
        let internal = all_glass.iter().any(|v| {
            (v.world_position([0.0; 3])[0] - 5.0).abs() < 1e-4
        });
        assert!(
            !internal,
            "verre : aucune face interne entre deux blocs identiques"
        );
    }

    /// `Chunk::should_render_face` (utilisé par le LOD/rendu) suit la même
    /// règle `Block.shouldRenderFace` : feuilles→feuilles visibles, verre→verre
    /// et pierre→pierre cachés.
    #[test]
    fn chunk_should_render_face_feuilles_vs_verre() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let id = |n: &str| crate::minecraft_data::id_by_name(n).unwrap();
        let mut chunk = Chunk::new(0, 0);
        let leaves = crate::world::block::default_state(id("oak_leaves"));
        chunk.set_state(4, 64, 4, leaves);
        chunk.set_state(5, 64, 4, leaves);
        assert!(
            chunk.should_render_face(4, 64, 4, Face::East),
            "feuille → feuille : face rendue"
        );
        let glass = crate::world::block::default_state(crate::world::chunk::BLOCK_GLASS);
        let mut chunk = Chunk::new(0, 0);
        chunk.set_state(4, 64, 4, glass);
        chunk.set_state(5, 64, 4, glass);
        assert!(
            !chunk.should_render_face(4, 64, 4, Face::East),
            "verre → verre : face sautée"
        );
    }

    /// Le shader ne jette l'alpha que lorsque la couche l'exige (bit 6 du
    /// vertex) : le chemin `solid` des feuilles en Fast n'a **aucun** seuil,
    /// et le seuil cutout reste 0.1 comme `RenderType.CUTOUT` (Java).
    #[test]
    fn shader_alpha_test_conditionnel_et_valide() {
        let src = include_str!("../../shader.wgsl");
        assert!(
            src.contains("if (input.alpha_test >= 0.5 && tex_color.a < 0.1)"),
            "le discard doit être conditionné par le RenderType"
        );
        assert!(
            src.contains("let alpha_test = f32((model.uv_ao.z >> 6u) & 1u);"),
            "bit 6 = alpha_test (cf. GreedyVertex)"
        );
        let module = naga::front::wgsl::parse_str(src).expect("parse WGSL");
        let mut validator = naga::valid::Validator::new(
            naga::valid::ValidationFlags::all(),
            naga::valid::Capabilities::default(),
        );
        validator.validate(&module).expect("validation WGSL");
    }


    /// Le masque d'extras par rangée de `MeshGrid` est exactement
    /// `needs_extras(x, y, z)` pour chaque cellule de la fenêtre (toutes les
    /// fenêtres d'un chunk généré réel : air, pierre, eau, plantes...).
    #[test]
    fn masque_extras_equivaut_a_needs_extras_sur_chunk_genere() {
        data();
        let mut world = crate::world::world::World::with_seed(42);
        let arc = world.get_or_create_chunk(0, 0);
        let chunk = arc.lock().unwrap();
        let nb = NeighborBorders::default();
        let mut checked = 0usize;
        for sy_first in (0..24usize).step_by(RUN_SECTIONS) {
            let count = RUN_SECTIONS.min(24 - sy_first);
            let span = non_empty_section_span(&chunk, sy_first, count);
            let (scan_start, scan_end) = match span {
                Some((f, l)) => (f * SECTION_SIZE, l * SECTION_SIZE),
                None => continue,
            };
            let ctx = MeshCtx {
                chunk: &chunk,
                nb: &nb,
                origin: [0.0; 3],
            };
            let grid = greedy::MeshGrid::build(&ctx, scan_start, scan_end);
            for y in scan_start..scan_end {
                let gy = grid.grid_row(y);
                for z in 0..CHUNK_SIZE_Z {
                    let mask = grid.extras_row_mask(gy, z);
                    for x in 0..CHUNK_SIZE_X {
                        assert_eq!(
                            mask & (1 << x) != 0,
                            grid.needs_extras(x, y, z),
                            "masque extras ({x}, {y}, {z})"
                        );
                        checked += 1;
                    }
                }
            }
        }
        assert!(checked > 0, "chunk généré non vide");
    }

    /// **Mesure reproductible** (`#[ignore]`) : parcours des cellules extras
    /// d'une section (balayage complet 16×16×16 contre masque par rangée) sur
    /// un chunk généré réel. Lancer avec
    /// `cargo test --bin minecraft_rs --profile test bench_extras_masque -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn bench_extras_masque_par_rangee() {
        data();
        let mut world = crate::world::world::World::with_seed(42);
        let arc = world.get_or_create_chunk(0, 0);
        let chunk = arc.lock().unwrap();
        let nb = NeighborBorders::default();
        // Fenêtre 4 sections (64 blocs) du terrain généré (0..64).
        let ctx = MeshCtx {
            chunk: &chunk,
            nb: &nb,
            origin: [0.0; 3],
        };
        let grid = greedy::MeshGrid::build(&ctx, 0, 64);
        let (y_start, y_end) = (0usize, 64usize);
        let scan = || -> u64 {
            let mut acc = 0u64;
            for y in y_start..y_end {
                for z in 0..CHUNK_SIZE_Z {
                    for x in 0..CHUNK_SIZE_X {
                        if grid.needs_extras(x, y, z) {
                            acc += 1;
                        }
                    }
                }
            }
            std::hint::black_box(acc)
        };
        let masked = || -> u64 {
            let mut acc = 0u64;
            for y in y_start..y_end {
                let gy = grid.grid_row(y);
                for z in 0..CHUNK_SIZE_Z {
                    let mut m = grid.extras_row_mask(gy, z);
                    while m != 0 {
                        m &= m - 1;
                        acc += 1;
                    }
                }
            }
            std::hint::black_box(acc)
        };
        assert_eq!(scan(), masked());
        let iterations = 200usize;
        let measure = |f: &dyn Fn() -> u64| -> f64 {
            let mut best = f64::MAX;
            for _ in 0..5 {
                let t = std::time::Instant::now();
                for _ in 0..iterations {
                    f();
                }
                best = best.min(t.elapsed().as_secs_f64() * 1000.0);
            }
            best
        };
        let old = measure(&scan);
        let new = measure(&masked);
        println!(
            "[MESHER-EXTRAS] {iterations} fenêtres : balayage {old:.3} ms → masque {new:.3} ms (×{:.2})",
            old / new.max(1e-9)
        );
        assert!(new < old);
    }

    /// **Kelp sous l'eau** : `kelp`/`kelp_plant` sont des `LiquidBlockContainer`
    /// Vanilla (`getFluidState = Fluids.WATER.getSource(false)`) rendus en
    /// `cutout` (alpha test). Dans un bassin d'eau clos autour d'une colonne
    /// de kelp, l'eau de la case kelp est le même fluide que les voisins :
    /// aucune face d'eau translucide n'est émise autour du kelp (sinon des
    /// voiles bleus semi-transparents recouvrent les algues), et le kelp
    /// émet ses quads cutout avec UV de frame 16×16.
    #[test]
    fn kelp_cutout_sans_faces_deau_translucide_autour() {
        data();
        use crate::world::block::{default_state, state_with};
        use crate::world::chunk::BLOCK_STONE;
        use crate::world::fluid::{fluid_source_state, FluidKind};
        let id = |name: &str| crate::minecraft_data::id_by_name(name).expect(name);
        let kelp = state_with(id("kelp"), &[("age", "20")]).unwrap();
        let kelp_plant = default_state(id("kelp_plant"));

        let mut chunk = Chunk::new(0, 0);
        // Bassin clos : coque de pierre et intérieur 3×3×3 rempli d'eau source,
        // avec une colonne kelp_plant (y=10) + kelp (y=11) au centre.
        for x in 6..=10usize {
            for z in 6..=10usize {
                chunk.set_block(x, 9, z, BLOCK_STONE);
                chunk.set_block(x, 13, z, BLOCK_STONE);
                for y in 10..=12usize {
                    if x == 6 || x == 10 || z == 6 || z == 10 {
                        chunk.set_block(x, y, z, BLOCK_STONE);
                    } else {
                        chunk.set_state(x, y, z, fluid_source_state(FluidKind::Water));
                    }
                }
            }
        }
        chunk.set_state(8, 10, 8, kelp_plant);
        chunk.set_state(8, 11, 8, kelp);
        chunk.dirty = false;
        let mesh = GreedyMesher::mesh_chunk_with_seed(&chunk, &NeighborBorders::default(), Some(1));

        // Aucune face **latérale** d'eau translucide autour du kelp : l'eau des
        // cases de kelp est le même fluide que les voisins (Vanilla
        // `getFluidState`). Seules les faces du dessus de la nappe (y=12,
        // hauteur 8/9 sous le plafond de pierre, non occultée par
        // `Shapes.blockOccudes` à h < 1) subsistent.
        let side_water: Vec<_> = mesh
            .transparent_vertices
            .iter()
            .filter(|v| {
                v.block_id() == crate::world::chunk::BLOCK_WATER
                    && v.face_id() != Face::Up as u8
                    && v.face_id() != Face::Down as u8
            })
            .collect();
        assert!(
            side_water.is_empty(),
            "aucune face latérale d'eau translucide autour du kelp, {} sommets",
            side_water.len()
        );
        assert!(
            mesh.transparent_vertices.iter().all(|v| {
                v.block_id() == crate::world::chunk::BLOCK_WATER && v.face_id() == Face::Up as u8
            }),
            "seule la surface de la nappe reste en translucide"
        );

        // Kelp et kelp_plant sont émis en cutout avec alpha test et UV 16×16.
        for (name, state) in [("kelp", kelp), ("kelp_plant", kelp_plant)] {
            let block = block_of_state(state);
            let verts: Vec<_> = mesh
                .cutout_vertices
                .iter()
                .filter(|v| v.block_id() == block)
                .collect();
            assert!(!verts.is_empty(), "{name}: aucun quad cutout");
            assert!(verts.iter().all(|v| v.alpha_test()), "{name}: alpha test");
            assert!(
                verts.iter().all(|v| {
                    let (min, max) = v.atlas_uv();
                    ((max[0] - min[0]) - 16.0 / 4096.0).abs() < 1e-6
                        && ((max[1] - min[1]) - 16.0 / 4096.0).abs() < 1e-6
                }),
                "{name}: région d'atlas d'une frame 16×16"
            );
            let spans_u = verts.iter().any(|v| v.tex_coords()[0] == 0.0)
                && verts.iter().any(|v| v.tex_coords()[0] == 1.0);
            let spans_v = verts.iter().any(|v| v.tex_coords()[1] == 0.0)
                && verts.iter().any(|v| v.tex_coords()[1] == 1.0);
            assert!(spans_u && spans_v, "{name}: UV locales 0..1 de la frame");
            assert!(
                mesh.opaque_vertices.iter().all(|v| v.block_id() != block)
                    && mesh.transparent_vertices.iter().all(|v| v.block_id() != block),
                "{name}: jamais en opaque/translucide"
            );
        }
        // Tout kelp est en cutout, aucun quad dupliqué dans les autres couches.
        assert!(mesh.cutout_indices.len() % 6 == 0);
        assert!(mesh
            .cutout_indices
            .iter()
            .all(|&i| (i as usize) < mesh.cutout_vertices.len()));
    }

}
