// render/mod.rs - Pipeline de rendu WGPU complet avec Texture Atlas dynamique et Multi-Chunks
pub mod atlas;
pub mod atlas_dynamic;
pub mod block_entity;
pub mod clouds;
pub mod debug;
pub mod destroy;
pub mod draw;
pub mod entity;
pub mod gui;
pub mod hand;
pub mod init;
pub mod item_atlas;
pub mod item_properties;
pub mod item_tint;
pub mod lod_render;
pub mod lightmap;
pub mod lightning;
pub mod models;
pub mod overlay;
pub mod panorama;
pub mod particles;
pub mod piston;
pub mod profiler;
pub mod particles_ambient;
pub mod passes;
pub mod pipelines;
pub mod resources;
pub mod shadows;
pub mod sky;
pub mod weather;
pub mod world_border;
pub use models::*;

use crate::render::atlas_dynamic::DynamicTextureAtlas;
use crate::render::entity::ModelKind;
use crate::render::gui::{AtlasRegion, GuiRenderer};
use crate::render::panorama::Panorama;
use crate::world::world::{ChunkKey, SectionValueMap};
use std::sync::Arc;

/// Densité et gradient **historiques** du brouillard exponentiel. Conservés
/// pour les tests/documentation ; le rendu utilise désormais le brouillard
/// linéaire Vanilla (`FogRenderer`) : `[render_distance·16 − 51,
/// render_distance·16]`, calculé dans `draw::update_uniforms`.
pub const FOG_DENSITY: f32 = 0.0025;
pub const FOG_GRADIENT: f32 = 1.6;

/// Marge du brouillard linéaire Vanilla avant la fin de la distance de rendu
/// (`FogRenderer` : `fogStart = renderDistance·16 − 51`).
pub const FOG_TERRAIN_MARGIN: f32 = 51.0;

/// `mvp · T(offset)` (translation pré-multipliée), accumulé en `f64` pour
/// limiter la perte de précision des grandes coordonnées monde. Les passes
/// « camera-relative » (nuages, particules) envoient des positions locales et
/// cette matrice : l'immense translation caméra n'est plus cuite dans les
/// sommets (qui restent de petite magnitude).
/// Produit `a · b` de deux matrices 4×4 **colonne-majeure** (même disposition
/// que cgmath / WGSL) : `out[col][row]`.
pub(crate) fn mat4_mul(a: &[[f32; 4]; 4], b: &[[f32; 4]; 4]) -> [[f32; 4]; 4] {
    let mut out = [[0.0f32; 4]; 4];
    for col in 0..4 {
        for row in 0..4 {
            let mut sum = 0.0f32;
            for k in 0..4 {
                sum += a[k][row] * b[col][k];
            }
            out[col][row] = sum;
        }
    }
    out
}

/// Matrice identité 4×4 colonne-majeure.
pub(crate) const MAT4_IDENTITY: [[f32; 4]; 4] = [
    [1.0, 0.0, 0.0, 0.0],
    [0.0, 1.0, 0.0, 0.0],
    [0.0, 0.0, 1.0, 0.0],
    [0.0, 0.0, 0.0, 1.0],
];

pub(crate) fn mvp_relative_to(mvp: &[[f32; 4]; 4], offset: [f32; 3]) -> [[f32; 4]; 4] {
    let mut out = *mvp;
    for row in 0..4 {
        let mut sum = mvp[3][row] as f64;
        for col in 0..3 {
            sum += mvp[col][row] as f64 * offset[col] as f64;
        }
        out[3][row] = sum as f32;
    }
    out
}

/// Nom de l'adaptateur GPU (F3 `getSystemInformation` : `GPU: ...`).
static GPU_NAME: std::sync::OnceLock<String> = std::sync::OnceLock::new();

/// Publie le nom de l'adaptateur (une fois, à l'init wgpu).
pub fn set_gpu_name(name: String) {
    let _ = GPU_NAME.set(name);
}

/// Nom de l'adaptateur GPU (`None` si l'init n'a pas encore eu lieu).
pub fn gpu_name() -> Option<&'static str> {
    GPU_NAME.get().map(String::as_str)
}

/// Environnement de la caméra (overlays et brouillard de fluides), calqué sur
/// `FogRenderer.setupColor` / `GameRenderer.renderScreenEffect`.
#[derive(Copy, Clone, Debug, Default, PartialEq)]
pub struct EnvironmentOverlay {
    /// Yeux dans l'eau (`FogType.WATER`).
    pub underwater: bool,
    /// Yeux dans la lave (`FogType.LAVA`). **Pas d'overlay** : Vanilla n'en
    /// dessine pas (seul `FogRenderer` teinte le brouillard).
    pub lava: bool,
    /// Yeux dans la poudre de neige (`FogType.POWDER_SNOW`) : brouillard.
    /// L'overlay (`Gui.renderTextureOverlay(POWDER_SNOW_OUTLINE, percentFrozen)`)
    /// est piloté par [`Self::ticks_frozen`], pas par ce booléen.
    pub powder_snow: bool,
    /// `Entity.getTicksFrozen()` (0..140) : `Gui.render` ne dessine l'overlay
    /// poudreuse que si `> 0`, avec `alpha = min(ticks, 140) / 140`.
    pub ticks_frozen: i32,
    /// `Mth.lerp(partialTick, oSpinningEffectIntensity, spinningEffectIntensity)`
    /// (0 = pas d'overlay). `Gui.render` ajoute `!hasEffect(CONFUSION)` :
    /// l'app met 0 quand la nausée est active.
    pub portal_intensity: f32,
    /// `ScreenEffectRenderer.getViewBlockingState` : id du bloc dont la
    /// `isViewBlocking` est vraie dans la tête du joueur (`renderTex`).
    pub head_block: Option<u16>,
    /// `Entity.isOnFire()` (`displayFireAnimation`) : deux quads de feu
    /// croisés (`ScreenEffectRenderer.renderFire`), 1ʳᵉ personne seulement.
    pub on_fire: bool,
    /// `GameRenderer.getFov(camera, partialTick, false)` : projection des
    /// overlays `ScreenEffectRenderer` (bloc dans la tête, feu) — base fixe 70°.
    pub effect_fov: f32,
    /// `Gui.render` : `player.isScoping()` (longue-vue, 1ʳᵉ personne).
    pub scoping: bool,
    /// `Gui.render` : citrouille sculptée en armure de tête, hors longue-vue,
    /// en 1ʳᵉ personne → `renderTextureOverlay(PUMPKIN_BLUR, 1.0F)`.
    pub pumpkin_blur: bool,
    /// `Minecraft.getDeltaFrameTime()` (secondes) : rampe de `scopeScale`.
    pub frame_dt: f32,
    /// Vignette (`Gui.renderVignette`) : luminosité locale 0..1 (blending
    /// multiplicatif), 0 = pas de vignette.
    pub vignette: f32,
    /// `ScreenEffectRenderer.renderWater` : `f7 = -yaw/64`, `f8 = pitch/64`.
    pub underwater_scroll: [f32; 2],
    /// `LightTexture.getBrightness(...)` à l'œil (facteur de `setShaderColor`).
    pub underwater_light: f32,
}

impl EnvironmentOverlay {
    /// Environnement « sec » : aucun fluide, aucune vignette.
    pub const NONE: Self = Self {
        underwater: false,
        lava: false,
        powder_snow: false,
        ticks_frozen: 0,
        portal_intensity: 0.0,
        head_block: None,
        on_fire: false,
        effect_fov: 70.0,
        scoping: false,
        pumpkin_blur: false,
        frame_dt: 0.0,
        vignette: 0.0,
        underwater_scroll: [0.0; 2],
        underwater_light: 1.0,
    };
}

/// Durée d'une journée complète en mode démo `MC_SKY_DEMO=1` (secondes).
pub const SKY_DEMO_DAY_SECONDS: f32 = 120.0;

/// Mode démo du ciel, activé par l'environnement (outil de test, aucun câblage
/// dans `src/app/**`) :
/// - `MC_SKY_DEMO=1` (ou vide) → l'heure avance (journée en 120 s) ;
/// - `MC_SKY_DEMO=0.25` → heure fixe (`t = dayTime / 24000`) ;
/// - `MC_SKY_DEMO_WEATHER=0|1|2` → météo forcée ;
/// - `MC_SKY_DEMO_CLOUDS=0|1|2` → option nuages forcée ;
/// - `MC_SKY_DEMO_SEED=<graine>` → graine du monde (biome : couleurs de ciel et
///   brouillard, pluie/neige).
#[derive(Copy, Clone, Debug, PartialEq)]
pub enum SkyDemo {
    /// L'heure avance d'elle-même (journée complète en `SKY_DEMO_DAY_SECONDS`).
    Auto,
    /// Heure fixe (fraction de journée 0..1).
    Fixed(f32),
}

/// Données d'un chunk pour le rendu.
///
/// La géométrie **opaque** vit dans l'arène partagée `Renderer::opaque_arena`
/// (un seul vertex/index buffer pour tous les chunks, cf. `draw::OpaqueArena`) :
/// un chunk ne stocke que sa plage d'indices et ses allocations. Cela permet de
/// dessiner tous les chunks opaques avec **une seule liaison de buffers** et de
/// fusionner les plages contiguës en un petit nombre de `draw_indexed`.
///
/// La géométrie **transparente** (eau, verre) reste par chunk (ordre
/// arrière→avant obligatoire) mais ses buffers sont **persistants** : réutilisés
/// et remplis via le staging ring (`Arc<Buffer>` partagé avec l'upload en vol).
struct ChunkRenderData {
    /// Premier indice (dans l'arène u16) du sous-mesh opaque.
    opaque_first_index: u32,
    opaque_index_count: u32,
    /// Base vertex (premier sommet de la section dans l'arène), passée en
    /// `base_vertex` du draw indirect : les indices restent locaux `u16`.
    opaque_base_vertex: i32,
    /// Plages supplémentaires pour une section de plus de 65 536 sommets :
    /// la section est découpée en fenêtres rebasées u16 (cf.
    /// `draw::rebase_opaque_indices`). Vide dans le cas normal (une seule
    /// plage décrite par `opaque_first_index`/`opaque_index_count`.
    opaque_extra_ranges: Vec<draw::OpaqueDrawRange>,
    /// Allocation du vertex buffer opaque dans l'arène (octets).
    opaque_vertex_alloc: draw::ArenaAlloc,
    /// Allocation de l'index buffer opaque dans l'arène (octets, indices u16).
    opaque_index_alloc: draw::ArenaAlloc,
    /// Couche `cutout` (LOD 0) : buffers persistants par section (comme le
    /// transparent), dessinés avec le sampler GUI sans mip.
    cutout_vertex_buffer: Option<std::sync::Arc<wgpu::Buffer>>,
    cutout_vertex_capacity: u64,
    cutout_index_buffer: Option<std::sync::Arc<wgpu::Buffer>>,
    cutout_index_capacity: u64,
    cutout_index_count: u32,
    cutout_index_format: wgpu::IndexFormat,
    transparent_vertex_buffer: Option<std::sync::Arc<wgpu::Buffer>>,
    transparent_vertex_capacity: u64,
    transparent_index_buffer: Option<std::sync::Arc<wgpu::Buffer>>,
    transparent_index_capacity: u64,
    transparent_index_count: u32,
    transparent_index_format: wgpu::IndexFormat,
    /// Quads translucides : centroïdes monde + indices d'origine (6 par quad),
    /// conservés pour le tri back-to-front par quad des sections proches.
    transparent_quad_centroids: Option<Vec<[f32; 3]>>,
    transparent_quad_indices: Option<Vec<u32>>,
    chunk_pos: crate::world::world::SectionKey,
    /// Révision du mesh au moment de l'upload (cf. `World::mesh_revisions`) :
    /// tant qu'elle est à jour, les buffers n'ont pas besoin d'être recréés.
    revision: u64,
    /// Bornes verticales réelles des sommets du mesh (culling resserré : un
    /// chunk de surface ne teste plus la plage `[-64, 384]` complète).
    y_min: f32,
    y_max: f32,
}

/// Résultat d'une passe de synchronisation des buffers GPU de chunks
/// (`Renderer::sync_chunk_meshes`/`rebuild_chunk_meshes`).
#[derive(Default, Debug, PartialEq, Eq)]
pub struct ChunkSync {
    /// Chunks dont les buffers GPU viennent d'être (re)créés. Leur mesh CPU
    /// est désormais inutile : il est libéré (`World::release_cpu_mesh`).
    pub uploaded: Vec<crate::world::world::SectionKey>,
    /// Chunks dont la révision annonce un mesh mais dont le mesh CPU a été
    /// libéré : à (re)mailler (`World::prepare_remesh` + `AsyncMesher::
    /// request_mesh`), sinon ils resteraient invisibles au lieu « de rendre du
    /// vide ».
    pub needs_mesh: Vec<crate::world::world::SectionKey>,
}

/// Valeurs de diagnostic exposées à l'écran F3.
#[derive(Clone, Copy, Debug, Default)]
pub struct RenderDebugStats {
    pub visible_chunks: usize,
    pub drawn_chunks: usize,
    pub culled_chunks: usize,
    pub pending_uploads: usize,
    pub uploads_last_frame: usize,
    pub entities: usize,
    pub culled_entities: usize,
    pub particles: usize,
    pub opaque_draws: usize,
    pub transparent_draws: usize,
    pub gpu_ms: f32,
}

/// Une plage de la passe « équipement joueur » : indices contigus dans le
/// buffer combiné et texture à lier.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlayerLayerSegment {
    pub first_index: u32,
    pub index_count: u32,
    pub texture_path: String,
    pub item_atlas: bool,
}

pub struct Renderer {
    surface: wgpu::Surface<'static>,
    device: wgpu::Device,
    // `Arc` : permet un clone local (`Arc::clone`) pour appeler
    // `tick_animated_textures(&queue, …)` pendant que `self` est emprunté
    // mutuellement (`wgpu::Queue` n'est pas `Clone`).
    queue: std::sync::Arc<wgpu::Queue>,
    config: wgpu::SurfaceConfiguration,
    size: winit::dpi::PhysicalSize<u32>,
    render_pipeline: wgpu::RenderPipeline,
    transparent_pipeline: wgpu::RenderPipeline,
    // Couche LOD de rendu lointain (`world::lod` → buffers wgpu).
    lod_pipeline: wgpu::RenderPipeline,
    lod_bind_group: wgpu::BindGroup,
    lod_origins_buffer: wgpu::Buffer,
    lod_layer: lod_render::LodLayer,
    uniform_buffer: wgpu::Buffer,
    uniform_bind_group: wgpu::BindGroup,
    /// Bind group du monde avec le sampler **GUI** (nearest, LOD 0) pour la
    /// couche `cutout` Vanilla (verre, rails, portes, plantes).
    cutout_bind_group: wgpu::BindGroup,
    bind_group_layout: wgpu::BindGroupLayout,
    depth_texture: std::sync::Arc<wgpu::TextureView>,
    // Dynamic Texture Atlas (1024x1024)
    atlas: DynamicTextureAtlas,
    // Lightmap 16×16 (`LightTexture`) : table de lumière échantillonnée par
    // `shader.wgsl` (groupe 1) et régénérée quand le ciel/gamma change.
    lightmap: lightmap::Lightmap,
    /// Option `Brightness` (gamma 0..1) — poussée par l'app via
    /// [`Renderer::set_brightness`].
    brightness: f32,
    /// `f5` de `LightTexture.updateLightTexture` (0..1) : vision nocturne ou
    /// Conduit Power, publié par l'app.
    night_vision: f32,
    /// `LocalPlayer.getWaterVision()` (0..1) : éclaircit aussi le brouillard
    /// sous l'eau (`FogRenderer.setupColor`).
    water_vision: f32,
    /// `GameRenderer.darkenWorldAmount` / `darkenWorldAmountO` (barres de boss).
    darken_world_amount: f32,
    darken_world_amount_o: f32,
    /// `darkenWorldAmount` interpolé à la dernière lightmap (`partialTick`).
    darken_world_frame: f32,
    /// `partialTick` de la frame courante (interpolation des barres de boss).
    partial_tick: f32,
    /// `FogRenderer` : durée restante de l'effet Blindness en ticks
    /// (`-1` = infinie) ; `None` = pas de cécité.
    blindness_duration: Option<i32>,
    /// `DarknessFogFunction` : facteur Darkness interpolé (0..1). 0 = aucun.
    darkness_factor: f32,
    /// `getDarknessGamma` × option `darknessEffectScale` (`f3` Vanilla).
    darkness_gamma: f32,
    /// `calculateDarknessScale` × option (`f4` Vanilla) : pulsation d'écran.
    darkness_scale: f32,
    // Chunks render data
    chunk_data: Vec<ChunkRenderData>,
    /// Index `SectionKey → position` dans `chunk_data`, tenu à jour par les
    /// helpers de `draw.rs` : recherche/retrait en O(1) au lieu d'un parcours
    /// linéaire par clé (streaming/téléport/mises à jour de blocs).
    chunk_index: SectionValueMap<usize>,
    // Arène GPU partagée par la géométrie opaque de tous les chunks (buffers
    // persistants, réutilisés via `queue.write_buffer`).
    opaque_arena: draw::OpaqueArena,
    // Staging ring persistant : les meshes d'une frame sont copiés dans des
    // pages CPU puis envoyés en une écriture par page + copies GPU groupées.
    staging: draw::GpuStagingRing,
    // Métadonnées du vertex 16 o (cf. shader.wgsl) : table des rectangles
    // d'atlas, origine de chaque section et origines auxiliaires (main/items).
    atlas_layers_buffer: wgpu::Buffer,
    section_origins_buffer: wgpu::Buffer,
    aux_origins_buffer: wgpu::Buffer,
    atlas_layers_scratch: Vec<[f32; 4]>,
    atlas_layers_generation: u64,
    origin_scratch: Vec<[f32; 4]>,
    origins_revision: u64,
    item_origin: [f32; 3],
    // Scratch des draws opaques (premier indice, nombre, base_vertex, origine).
    opaque_draw_scratch: Vec<(u32, u32, i32, u32)>,
    // Draw indirect (multi-draw si `MULTI_DRAW_INDIRECT` est disponible).
    multi_draw_indirect: bool,
    opaque_indirect_buffer: wgpu::Buffer,
    opaque_indirect_args: Vec<[u32; 5]>,
    // Arguments indirects de la couche LOD (arène unique, un draw groupé).
    lod_indirect_buffer: wgpu::Buffer,
    lod_indirect_args: Vec<[u32; 5]>,
    // Nombre de draw calls LOD émis à la dernière frame (1 en multi-draw).
    lod_draws_last_frame: usize,
    // Scratch de compactage des indices opaques (u32 mesher → u16 section).
    opaque_index_scratch: Vec<u16>,
    // Scratch des plages de draw opaques (une seule sauf section > 65 536 sommets).
    opaque_range_scratch: Vec<draw::OpaqueDrawRange>,
    // Scratch réutilisé par `sync_chunk_meshes` : couples (clé, révision) triés
    // par clé, pour décider des ajouts/mises à jour/retraits sans allouer.
    sync_scratch: Vec<(crate::world::world::SectionKey, u64)>,
    // File des uploads différés par le budget par frame (temps ~4 ms, octets,
    // nombre de chunks, cf. `DEFAULT_UPLOAD_BUDGET`).
    pending_uploads: Vec<crate::world::world::SectionKey>,
    // Scratch réutilisé pour construire la liste des candidats d'upload.
    upload_scratch: Vec<crate::world::world::SectionKey>,
    // Ensemble de déduplication des candidats d'upload (capacité conservée).
    upload_queued: crate::world::world::SectionSet,
    // Tampons réutilisés par le plan de synchronisation des chunks (add/update/
    // remove) : aucune allocation par frame de streaming.
    sync_add: Vec<crate::world::world::SectionKey>,
    sync_update: Vec<crate::world::world::SectionKey>,
    sync_remove: Vec<crate::world::world::SectionKey>,
    // Génération de `chunk_data` : invalide le cache d'ordre et de culling.
    chunk_data_revision: u64,
    // Génération de la **disposition** de `chunk_data` (ajout/retrait de clé,
    // pas un remplacement en place) : seule elle invalide `chunk_order`.
    chunk_layout_revision: u64,
    // Ordre de dessin (distance décroissante) mis en cache entre les frames.
    chunk_order: draw::ChunkOrderCache,
    /// Section caméra du dernier tri des quads translucides proches
    /// (`LevelRenderer.resortTransparency`) : évite de re-trier chaque frame.
    translucent_sort_center: Option<(i32, i32, i32)>,
    /// Tampons réutilisés par `resort_nearby_translucent` : clés
    /// `(distance², index)` triées, ordre des quads et indices réordonnés
    /// (aucune allocation à chaque déplacement de section caméra).
    translucent_sort_keys: Vec<(f32, usize)>,
    translucent_sort_order: Vec<usize>,
    translucent_sort_indices: Vec<u32>,
    // Diagnostic PERF du dernier `sync_chunk_meshes`.
    uploads_last_frame: usize,
    upload_bytes_last_frame: u64,
    // Chunks écartés au dernier culling (brouillard/frustum/vides).
    culled_chunks_last_frame: usize,
    // Clés uploadées sur le GPU en attente de libération de leur mesh CPU
    // (avec la **révision** uploadée : un mesh plus récent, pas encore uploadé,
    // ne doit pas être libéré). `rebuild_chunk_meshes` ne reçoit qu'un `&World`
    // (appelé au démarrage) : il empile ses clés ici, `sync_chunk_meshes` (qui
    // a `&mut World`) les vide.
    pending_cpu_release: Vec<(crate::world::world::SectionKey, u64)>,
    // Nombre total d'entrées de chunk (re)créées sur le GPU (diagnostic PERF).
    mesh_upload_count: u64,
    // Octets d'index économisés par le passage en u16 + nombre de buffers
    // u16/u32 (diagnostic PERF) : chaque index `Uint16` économise 2 octets.
    index_stats: draw::IndexPackingStats,
    // Frustum culling : indices des chunks visibles au dernier frame (triés arrière→avant)
    visible_chunks: Vec<usize>,
    // Frustum de la dernière frame (extrait de la MVP dans `update_uniforms`) :
    // sert au culling spatial des entités / block entities *avant* leur upload.
    view_frustum: Option<draw::Frustum>,
    // Scratch du culling entités/BE (aucune allocation par frame). Le culling
    // entités ne recopie que des indices : les données/visuels (gros structs)
    // restent empruntés à l'appelant.
    entity_cull_indices: Vec<usize>,
    block_entity_cull_scratch: Vec<crate::render::block_entity::BlockEntityRenderData>,
    // Nombre de chunks/entités/BE écartés au dernier culling (stats F3/PERF).
    culled_entities_last_frame: usize,
    culled_block_entities_last_frame: usize,
    // Nombre de `draw_indexed` opaques après fusion des plages contiguës.
    opaque_draws_last_frame: usize,
    // Nombre de draws transparents et de sections avec des transparents.
    transparent_draws_last_frame: usize,
    transparent_sections_last_frame: usize,
    // Timings CPU de la dernière frame (ms) : pas de requêtes timestamp wgpu
    // disponibles (la feature `TIMESTAMP_QUERY` n'est pas demandée à la
    // création du device) → repli documenté sur les mesures CPU.
    cull_ms_last_frame: f32,
    terrain_ms_last_frame: f32,
    entity_ms_last_frame: f32,
    upload_ms_last_frame: f32,
    last_section_mesh_generation: u64,
    acquire_ms_last_frame: f32,
    drawlists_ms_last_frame: f32,
    encode_ms_last_frame: f32,
    submit_ms_last_frame: f32,
    present_ms_last_frame: f32,
    gpu_ms_last_frame: f32,
    gpu_query: Option<wgpu::QuerySet>,
    gpu_resolve: Option<wgpu::Buffer>,
    gpu_readback: Option<wgpu::Buffer>,
    atlas_ms_last_frame: f32,
    // Nombre de chunks effectivement dessinés au dernier frame (stats F3)
    chunks_drawn_last_frame: usize,
    // Position caméra du dernier `update_uniforms` (pour le tri par distance)
    camera_pos: [f32; 3],
    // Lacet/tangage caméra du dernier frame (degrés, convention Vanilla) :
    // billboard de l'œil de conduit (`Camera.getYRot`/`getXRot`).
    camera_view_yaw: f32,
    camera_view_pitch: f32,
    // Crosshair
    crosshair_pipeline: wgpu::RenderPipeline,
    crosshair_vertex_buffer: wgpu::Buffer,
    // Outline (wireframe bloc visé)
    outline_pipeline: wgpu::RenderPipeline,
    outline_vertex_buffer: wgpu::Buffer,
    // Contour : sommets **monde** (arêtes de la shape de l'**état** visé),
    // capacité du buffer et clé (position, état) pour ne le réécrire qu'en cas
    // de changement.
    outline_vertex_capacity: usize,
    outline_vertex_count: u32,
    outline_shape_key: Option<((i32, i32, i32), u16)>,
    outline_bind_group_layout: wgpu::BindGroupLayout,
    outline_bind_group: wgpu::BindGroup,
    // Buffers uniformes dédiés (évitent le conflit d'un buffer partagé entre passes)
    outline_ubo: wgpu::Buffer,
    hand_ubo: wgpu::Buffer,
    player_hand_ubo: wgpu::Buffer,
    player_bind_group: wgpu::BindGroup,
    player_hand_bind_group: wgpu::BindGroup,
    hand_bind_group: wgpu::BindGroup,
    // Bloc actuellement ciblé pour le contour
    targeted_block: Option<(i32, i32, i32)>,
    // Overlay de minage Vanilla (destroy_stage_0..9) : cible (position, block_id)
    // et progression fournies par `app/frame.rs` à chaque frame.
    destroy_pipeline: wgpu::RenderPipeline,
    destroy_bind_group: wgpu::BindGroup,
    destroy_ubo: wgpu::Buffer,
    destroy_vertex_buffer: wgpu::Buffer,
    destroy_vertex_capacity: usize,
    destroy_vertex_count: u32,
    destroy_index_buffer: wgpu::Buffer,
    destroy_index_capacity: usize,
    destroy_index_count: u32,
    // Clé (position, ID) de la géométrie actuellement uploadée : le vertex
    // buffer n'est réécrit que lorsqu'elle change (le stade vit dans l'UBO).
    destroy_key: Option<((i32, i32, i32), u16)>,
    destroy_target: Option<(i32, i32, i32, u16)>,
    destroy_progress: f32,
    // Interface 2D (menus, HUD, texte)
    pub gui: GuiRenderer,
    // Afficher le viseur ?
    pub crosshair_visible: bool,
    // Modèle de joueur (3ème personne)
    player_pipeline: wgpu::RenderPipeline,
    player_vertex_buffer: wgpu::Buffer,
    player_index_buffer: wgpu::Buffer,
    player_index_count: u32,
    /// Objet tenu en 3ᵉ personne (quad monde attaché à la main droite).
    player_held_vertex_buffer: Option<wgpu::Buffer>,
    player_held_index_buffer: Option<wgpu::Buffer>,
    player_held_vertex_capacity: usize,
    player_held_index_capacity: usize,
    /// Couches d'équipement du joueur (armure + objets tenus) : une plage
    /// d'indices par texture, dessinée après le corps.
    player_held_segments: Vec<PlayerLayerSegment>,
    // Modèle du joueur visible (3ème personne) ; la pose est écrite par
    // `Renderer::set_player_pose` (géométrie monde, comme les entités).
    player_visible: bool,
    // La pose courante est le bras 1ʳᵉ personne (espace caméra, dessiné dans
    // la passe « main » à FOV fixe 70° au lieu de la passe monde).
    player_first_person: bool,
    // Vue 1ère personne : bloc tenu en main
    hand_vertex_buffer: wgpu::Buffer,
    hand_index_buffer: wgpu::Buffer,
    hand_index_count: u32,
    hand_visible: bool,
    hand_block: u16,
    hand_item: u16,
    /// Clé d'atlas réellement utilisée par le mesh d'item en main (les
    /// overrides d'arbalète/arc changent de texture sans changer d'id).
    hand_item_key: Option<String>,
    /// `ItemStack.hasFoil()` de l'item tenu (passe `RenderType.glintDirect`).
    hand_foil: bool,
    /// Empreinte de la décoration de bouclier (`Base` + `Patterns`) du mesh
    /// courant ; `0` = item ordinaire.
    hand_shield_key: u64,
    /// Lumière packée (`sky << 4 | blocklight`) du mesh de la main : la
    /// lightmap échantillonne la position du joueur (Vanilla ne met pas la main
    /// en plein bright).
    hand_light: u8,
    /// La main courante est une carte remplie (`set_hand_map`) : la pose
    /// appliquée est `hand_map_matrix`, pas la pose d'icône.
    hand_map_active: bool,
    /// Empreinte (FNV-1a) de la dernière carte uploadée.
    hand_map_fingerprint: u64,
    hand_mvp: [[f32; 4]; 4],
    /// Pose d'animation de la main (swing/équipement/utilisation), appliquée
    /// avant `hand_mvp` (projection FOV 70° + bob).
    hand_transform: [[f32; 4]; 4],
    /// Objet d'activation (totem) : `GameRenderer.displayItemActivation`
    /// (40 ticks). Buffers du quad d'icône, heure de départ (secondes) et
    /// jitter `itemActivationOffX/OffY`.
    activation_vertex_buffer: Option<wgpu::Buffer>,
    activation_index_buffer: Option<wgpu::Buffer>,
    activation_index_count: u32,
    activation_start_time: f32,
    activation_off: [f32; 2],
    // Entités d'items au sol (drops) — cubes texturés en espace monde
    item_ubo: wgpu::Buffer,
    item_bind_group: wgpu::BindGroup,
    item_vertex_buffer: wgpu::Buffer,
    item_vertex_capacity: usize,
    item_index_buffer: wgpu::Buffer,
    item_index_capacity: usize,
    item_index_count: u32,
    // Empreinte (FNV-1a) de la dernière liste d'items uploadée : évite les
    // reconstructions/uploads inutiles quand rien n'a bougé.
    item_fingerprint: u64,
    /// Tampons réutilisés de la géométrie des items au sol (sommets/indices
    /// et reflet), capacité conservée d'une mise à jour à l'autre.
    item_vertex_scratch: Vec<crate::world::mesher::GreedyVertex>,
    item_index_scratch: Vec<u32>,
    item_glint_vertex_scratch: Vec<crate::render::entity::glint::GlintVertex>,
    item_glint_index_scratch: Vec<u32>,
    /// Reflet d'enchantement (`RenderType.glint*`) : seconde passe additive
    /// des items au sol et de l'armure enchantée.
    glint: crate::render::entity::glint::GlintRenderer,
    /// `Options.glintStrength` (uniforme `GlintAlpha`, défaut 0.75).
    glint_strength: f32,
    /// `Options.glintSpeed` (défilement `TextureMat`, défaut 0.5).
    glint_speed: f32,
    // Entités non-vivantes : projectiles (`ArrowRenderer`/`ThrownItemRenderer`),
    // TNT amorcé (`TntRenderer`) et blocs tombants (`FallingBlockRenderer`).
    // Même pipeline/UBO que les items, buffers dédiés (aux origine slot 2).
    projectile_vertex_buffer: wgpu::Buffer,
    projectile_vertex_capacity: usize,
    projectile_index_buffer: wgpu::Buffer,
    projectile_index_capacity: usize,
    projectile_index_count: u32,
    // Entités articulées (modèles Vanilla) : pipeline, un seul vertex/index
    // buffer réutilisé. Les textures sont dans `entity_texture_cache` (une
    // entrée par chemin : familles, variantes, overlays, armures).
    entity_pipeline: wgpu::RenderPipeline,
    entity_alpha_pipeline: wgpu::RenderPipeline,
    entity_decal_pipeline: wgpu::RenderPipeline,
    /// Couches émissives (Warden) : pipeline translucide sans éclairage.
    entity_emissive_pipeline: wgpu::RenderPipeline,
    /// Couches « énergie swirl » (creeper chargé, armure du Wither) :
    /// pipeline additif `ONE/ONE`, sans culling, sans lightmap.
    entity_swirl_pipeline: wgpu::RenderPipeline,
    entity_vertex_buffer: wgpu::Buffer,
    entity_vertex_capacity: usize,
    entity_index_buffer: wgpu::Buffer,
    entity_index_capacity: usize,
    /// `(premier index, nombre d'index)` par `ModelKind::ALL[k]` (0 = rien).
    entity_draw_ranges: [(u32, u32); ModelKind::COUNT],
    /// Empreinte de la dernière liste d'entités uploadée (pas de ré-upload si
    /// la liste et les poses n'ont pas changé).
    entity_fingerprint: u64,
    /// Plages GPU **par texture** (variantes + overlays + équipement) : remplace
    /// le bind group unique par famille pour le chemin multi-couches.
    entity_layer_batches: Vec<crate::render::entity::EntityTextureBatch>,
    /// Tampons réutilisés de la construction des lots d'entités (aucune
    /// allocation de slab/clés/sorties par reconstruction).
    entity_batch_scratch: crate::render::entity::EntityBatchScratch,
    /// Silhouette lumineuse (`Glowing`) : pipeline dédié (couleur d'équipe,
    /// profondeur `Always`), buffers et lots des seules entités lumineuses.
    entity_glow_pipeline: wgpu::RenderPipeline,
    entity_glow_vertex_buffer: wgpu::Buffer,
    entity_glow_vertex_capacity: usize,
    entity_glow_index_buffer: wgpu::Buffer,
    entity_glow_index_capacity: usize,
    entity_glow_batches: Vec<crate::render::entity::EntityTextureBatch>,
    entity_glow_scratch: crate::render::entity::EntityBatchScratch,
    /// Empreinte du chemin multi-couches (indépendante de `entity_fingerprint`
    /// pour ne pas perturber l'ancien `set_entities_with_visuals`).
    entity_layer_fingerprint: u64,
    /// Armor stands de la frame (couches construites avec le chemin entités).
    armor_stands: Vec<crate::render::entity::armor_stand::ArmorStandRenderData>,
    /// Vrai si la dernière frame a dessiné des armor stands (permet de vider
    /// les buffers quand le dernier stand disparaît).
    armor_stands_rendered: bool,
    /// Cache des textures de couches (variantes/armures) par chemin `assets/`.
    entity_texture_cache: crate::render::atlas_dynamic::FastStringMap<wgpu::BindGroup>,
    // Aperçu du joueur dans l'inventaire (`InventoryScreen.renderBg`) :
    // rectangle GUI, UBO de projection dédié, buffers et équipement porté.
    player_preview_rect: Option<[f32; 4]>,
    /// Frontière de sommet GUI (fond → slots/items/textes) sous l'aperçu.
    player_preview_gui_split: Option<usize>,
    player_preview_equipment: crate::render::entity::EntityEquipment,
    /// Perroquets sur les épaules pour l'aperçu d'inventaire.
    player_preview_shoulders: (
        Option<crate::render::entity::variants::ParrotVariant>,
        Option<crate::render::entity::variants::ParrotVariant>,
    ),
    /// Position souris (pixels physiques) pour l'orientation Vanilla de
    /// `InventoryScreen.renderEntityInInventoryFollowsMouse`.
    player_preview_mouse: Option<(f32, f32)>,
    player_preview_ubo: wgpu::Buffer,
    player_preview_bind_group: wgpu::BindGroup,
    player_preview_vertex_buffer: wgpu::Buffer,
    player_preview_index_buffer: wgpu::Buffer,
    player_preview_vertex_capacity: usize,
    player_preview_index_capacity: usize,
    player_preview_index_count: u32,
    // Block entities dynamiques (coffres, panneaux, bannières, beacon…) :
    // pipeline + buffers dédiés, UV puisées dans l'atlas dynamique partagé.
    block_entities: block_entity::BlockEntityRenderer,
    // Panorama (fond cubemap du menu principal)
    panorama: Panorama,
    panorama_visible: bool,
    // Ciel : cycle jour/nuit, soleil/lune, étoiles, bande d'horizon
    sky: sky::SkyRenderer,
    // Nuages (option Off/Fast/Fancy)
    clouds: clouds::CloudRenderer,
    // Pluie / neige (colonnes autour de la caméra)
    weather: weather::WeatherRenderer,
    // Bordure du monde (parois `forcefield.png`)
    world_border: world_border::WorldBorderRenderer,
    // Aides de débogage F3 (F3+B hitboxes, F3+G bordures de chunks, F3+2 FPS)
    debug_toggles: debug::DebugToggles,
    debug_lines: debug::DebugLineRenderer,
    debug_fps: debug::FpsChart,
    // Éclairs (`LightningBoltRenderer`) : quads procéduraux additifs
    lightning: lightning::LightningRenderer,
    // Particules (simulation pure + pass GPU instancié)
    particles: particles::ParticleSystem,
    particle_renderer: particles::ParticleRenderer,
    /// Tampon réutilisé entre frames pour l'extraction des particules
    /// (`ParticleSystem::render_data_into`), évite une allocation par frame.
    particle_scratch: Vec<particles::ParticleRenderData>,
    // Ombres portées des entités (quad `misc/shadow.png` au sol)
    shadows: shadows::ShadowRenderer,
    /// Option `entityShadows` (activée par défaut, Vanilla `Options`).
    entity_shadows: bool,
    // Overlays plein écran (eau, lave, poudre de neige, portail, vignette)
    overlay: overlay::OverlayRenderer,
    /// Distance de rendu en chunks (fin du brouillard linéaire).
    render_distance: i32,
    /// Dimension courante (ciel/fog/nuages spécifiques).
    dimension: crate::world::gen::dimension::Dimension,
    /// Environnement caméra (fluides, vignette).
    environment: EnvironmentOverlay,
    /// Horloge d'animation (secondes) : défilement des nuages et de la pluie.
    animation_time: f32,
    /// Instant de la frame précédente (dt de l'animation).
    last_frame_instant: std::time::Instant,
    /// Instant du dernier tick des textures animées de l'atlas (horloge interne
    /// de `tick_animated_textures`, cf. `passes::render`).
    last_atlas_tick_instant: std::time::Instant,
    /// Mode démo `MC_SKY_DEMO` (outil de test).
    sky_demo: Option<SkyDemo>,
}

impl Renderer {
    pub async fn new(window: Arc<winit::window::Window>) -> Self {
        let (surface, device, queue, config, size, surface_format) =
            init::create_gpu(&window).await;
        let (shader, crosshair_shader, outline_shader, player_shader, destroy_shader) =
            pipelines::create_shaders(&device);
        let (bind_group_layout, lightmap_bind_group_layout, pipeline_layout) =
            init::create_layouts(&device);
        // Lightmap 16×16 (`LightTexture`) : table de lumière uploadée à chaque
        // changement d'heure/météo/dimension/gamma (`passes::render`).
        let mut lightmap = lightmap::Lightmap::new(&device, &queue, &lightmap_bind_group_layout);

        // Depth texture
        let depth_texture = Self::create_depth_texture(&device, &config, "Depth Texture");
        let depth_texture_view = depth_texture.create_view(&wgpu::TextureViewDescriptor::default());

        // (le 3e retour est l'ancien pipeline panorama « atlas » : le fond est
        // désormais une vraie cubemap gérée par `render::panorama`)
        let (render_pipeline, transparent_pipeline, _) =
            pipelines::create_chunk_pipelines(&device, &pipeline_layout, config.format, &shader);
        let (crosshair_pipeline, crosshair_vertex_buffer) =
            pipelines::create_crosshair_resources(&device, &crosshair_shader, config.format);
        let (
            outline_pipeline,
            outline_pipeline_layout,
            outline_bind_group_layout,
            outline_vertex_buffer,
        ) = pipelines::create_outline_resources(&device, &outline_shader, config.format);

        // Overlay de minage Vanilla (destroy_stage_0..9) : atlas 160x16 + pipeline dédié.
        let (
            destroy_pipeline,
            destroy_bind_group,
            destroy_ubo,
            destroy_vertex_buffer,
            destroy_index_buffer,
        ) = pipelines::create_destroy_resources(&device, &queue, &destroy_shader, config.format);

        // Dynamic Texture Atlas (4096x4096) - charge TOUTES les textures depuis assets/
        let mut atlas = DynamicTextureAtlas::new(&device, &queue, 4096);
        let assets_root = std::path::Path::new("./assets");
        atlas
            .load_all_textures(&device, &queue, assets_root)
            .expect("Impossible de charger les textures dans l'atlas dynamique");

        // Pipeline joueur : même layout que les entités (texture + sampler +
        // UBO caméra/brouillard partagé) ; le skin est dans un bind group dédié.
        let player_pipeline = pipelines::create_player_pipeline(
            &device,
            &pipeline_layout,
            config.format,
            &player_shader,
        );

        let (player_vertex_buffer, player_index_buffer, player_index_count) =
            init::create_player_resources(&device);

        // Bloc tenu en main (vue 1ère personne) — buffers initiaux
        let (hand_vertex_buffer, hand_index_buffer, hand_index_count) =
            init::create_hand_resources(&device);

        // Construire la carte des régions pour le GUI (nom -> bornes UV + taille)
        let mut gui_regions: crate::render::atlas_dynamic::FastStringMap<AtlasRegion> =
            crate::render::atlas_dynamic::FastStringMap::default();
        for (name, entry) in &atlas.entries {
            gui_regions.insert(
                name.clone(),
                AtlasRegion {
                    uv_min: [entry.uv.u_min, entry.uv.v_min],
                    uv_max: [entry.uv.u_max, entry.uv.v_max],
                    tex_w: entry.width as f32,
                    tex_h: entry.height as f32,
                },
            );
        }

        // Atlas de textures par nom (utilisé par le parseur de modèles JSON)
        {
            let mut tex_atlas: crate::render::atlas_dynamic::UvMap =
                crate::render::atlas_dynamic::UvMap::default();
            for (name, entry) in &atlas.entries {
                tex_atlas.insert(name.clone(), entry.uv);
            }
            crate::world::mesher::set_texture_atlas(tex_atlas);
        }

        // ===== Registre universel des blocs (IDs officiels Prismarine) =====
        init::setup_registry(&atlas);

        // Interface 2D
        // GUI : sampler **nearest dédié** (pas de mipmaps) pour garantir un
        // rendu identique à avant l'ajout des mipmaps du monde.
        let mut gui = GuiRenderer::new(
            &device,
            &gui_regions,
            &atlas.view,
            &atlas.gui_sampler,
            surface_format,
        );
        gui.set_screen(&queue, size.width, size.height);

        let (atlas_layers_buffer, section_origins_buffer, aux_origins_buffer) =
            init::create_vertex_metadata_buffers(&device);

        let (
            uniform_buffer,
            uniform_bind_group,
            outline_ubo,
            hand_ubo,
            player_hand_ubo,
            outline_bind_group,
            player_bind_group,
            player_hand_bind_group,
            hand_bind_group,
        ) = resources::create_uniform_resources(
            &device,
            &queue,
            &bind_group_layout,
            &outline_bind_group_layout,
            &atlas.view,
            &atlas.sampler,
            &atlas_layers_buffer,
            &section_origins_buffer,
            &aux_origins_buffer,
            assets_root,
        );

        // Couche LOD de rendu lointain : pipeline opaque dédié, uniforme de
        // scène partagé et buffer d'origines de colonnes.
        let lod_bind_group_layout = lod_render::create_bind_group_layout(&device);
        let lod_pipeline = lod_render::create_pipeline(
            &device,
            &lod_bind_group_layout,
            &lightmap_bind_group_layout,
            config.format,
        );
        let lod_origins_buffer = lod_render::create_origins_buffer(&device);
        let lod_bind_group = lod_render::create_bind_group(
            &device,
            &lod_bind_group_layout,
            &uniform_buffer,
            &lod_origins_buffer,
        );
        let lod_layer = lod_render::LodLayer::new();

        // Entités d'items au sol (drops) : réutilise le pipeline de chunks texturé.
        let (
            item_ubo,
            item_bind_group,
            item_vertex_buffer,
            item_index_buffer,
            projectile_vertex_buffer,
            projectile_index_buffer,
        ) = resources::create_item_resources(
            &device,
            &bind_group_layout,
            &atlas.view,
            &atlas.sampler,
            &atlas_layers_buffer,
            &aux_origins_buffer,
        );

        // Reflet d'enchantement : pipeline additif dédié (texture `misc/
        // enchanted_glint_{item,entity}.png` de l'atlas dynamique).
        let glint = crate::render::entity::glint::GlintRenderer::new(
            &device,
            &bind_group_layout,
            &pipeline_layout,
            config.format,
            &atlas.view,
            &atlas.sampler,
            &atlas_layers_buffer,
            &aux_origins_buffer,
        );

        // Entités articulées : shader/pipeline dédiés + une texture par famille
        // (bind group partageant l'UBO caméra + brouillard des chunks).
        let entity_shader = pipelines::create_entity_shader(&device);
        let entity_pipeline = pipelines::create_entity_pipeline(
            &device,
            &pipeline_layout,
            config.format,
            &entity_shader,
        );
        let entity_emissive_shader = pipelines::create_entity_emissive_shader(&device);
        let entity_alpha_shader = pipelines::create_entity_alpha_shader(&device);
        let entity_alpha_pipeline = pipelines::create_entity_alpha_pipeline(
            &device,
            &pipeline_layout,
            config.format,
            &entity_alpha_shader,
        );
        let entity_decal_shader = pipelines::create_entity_decal_shader(&device);
        let entity_decal_pipeline = pipelines::create_entity_decal_pipeline(
            &device,
            &pipeline_layout,
            config.format,
            &entity_decal_shader,
        );
        let entity_emissive_pipeline = pipelines::create_entity_emissive_pipeline(
            &device,
            &pipeline_layout,
            config.format,
            &entity_emissive_shader,
        );
        let entity_swirl_shader = pipelines::create_entity_swirl_shader(&device);
        let entity_swirl_pipeline = pipelines::create_entity_swirl_pipeline(
            &device,
            &pipeline_layout,
            config.format,
            &entity_swirl_shader,
        );
        let entity_glow_shader = pipelines::create_entity_glow_shader(&device);
        let entity_glow_pipeline = pipelines::create_entity_glow_pipeline(
            &device,
            &pipeline_layout,
            config.format,
            &entity_glow_shader,
        );
        let entity_glow_vertex_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Entity Glow Vertex Buffer"),
            size: (pipelines::ENTITY_INITIAL_VERTEX_CAPACITY
                * std::mem::size_of::<crate::render::entity::EntityVertex>())
                as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let entity_glow_index_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Entity Glow Index Buffer"),
            size: (pipelines::ENTITY_INITIAL_INDEX_CAPACITY
                * std::mem::size_of::<u32>()) as u64,
            usage: wgpu::BufferUsages::INDEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let (entity_bind_groups, entity_vertex_buffer, entity_index_buffer) =
            resources::create_entity_resources(
                &device,
                &queue,
                &bind_group_layout,
                &uniform_buffer,
                &atlas_layers_buffer,
                &aux_origins_buffer,
                assets_root,
            );

        // Cache des textures de couches : les 77 textures de famille sont déjà
        // chargées ; les variantes/armures sont ajoutées à la demande. Les bind
        // groups sont **déplacés** (wgpu ne les clone pas) dans le cache.
        let entity_texture_cache: crate::render::atlas_dynamic::FastStringMap<wgpu::BindGroup> =
            ModelKind::ALL
                .into_iter()
                .zip(entity_bind_groups)
                .map(|(kind, bind_group)| (kind.texture_path().to_string(), bind_group))
                .collect();

        // Aperçu du joueur : projection GUI dédiée (l'UBO caméra ne peut pas
        // être réécrit dans la même frame, cf. les writes regroupés) + skin
        // existant `steve.png`.
        let player_preview_ubo = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Player Preview MVP Buffer"),
            size: 256,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let preview_texture = crate::render::entity::texture::create_entity_texture_path(
            &device,
            &queue,
            assets_root,
            crate::render::models::player_skin_texture_path(),
            [255, 255, 255, 255],
        );
        let preview_view = preview_texture.create_view(&wgpu::TextureViewDescriptor::default());
        let preview_sampler = crate::render::entity::texture::create_entity_sampler(&device);
        let player_preview_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Player Preview Bind Group"),
            layout: &bind_group_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&preview_view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&preview_sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: player_preview_ubo.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: atlas_layers_buffer.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: aux_origins_buffer.as_entire_binding(),
                },
            ],
        });
        let player_preview_vertex_capacity: usize = 16384;
        let player_preview_index_capacity: usize = 24576;
        let player_preview_vertex_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Player Preview Vertex Buffer"),
            size: (player_preview_vertex_capacity
                * std::mem::size_of::<crate::render::entity::EntityVertex>())
                as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let player_preview_index_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Player Preview Index Buffer"),
            size: (player_preview_index_capacity * std::mem::size_of::<u32>()) as u64,
            usage: wgpu::BufferUsages::INDEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        // Couche `cutout` (LOD 0) : même texture d'atlas + UBO partagé, mais
        // sampler GUI nearest sans mip (Vanilla `RenderType.cutout`).
        //
        // Important : c'est une **couche de terrain** (comme la passe opaque).
        // Ses sommets portent une position locale à la section et le shader
        // ajoute `section_origins[instance_index]`. Utiliser
        // `aux_origins_buffer` (réservé main/items, 4 slots) envoyait tous les
        // cutouts (herbes, fougères, lichens, vitres, torches…) aux origines
        // [-2,0,…] au lieu de leur section : ils étaient dessinés empilés au
        // pied du monde, donc invisibles en jeu.
        let cutout_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Cutout Bind Group"),
            layout: &bind_group_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&atlas.view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&atlas.gui_sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: uniform_buffer.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: atlas_layers_buffer.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: section_origins_buffer.as_entire_binding(),
                },
            ],
        });

        // Block entities : pipeline dédié, UV puisées dans l'atlas dynamique
        // (aucune texture/bind group supplémentaire).
        let block_entities = block_entity::BlockEntityRenderer::new(
            &device,
            &pipeline_layout,
            config.format,
            &atlas.entries,
        );

        // Panorama (fond du menu) : vraie cubemap 6 faces, triangle plein écran
        let panorama = Panorama::new(&device, &queue, config.format);

        // Ciel (disques, soleil/lune, étoiles), nuages et météo : ressources
        // autonomes (pipelines + UBO dédiés), pilotées par les setters du
        // `Renderer` (aucun câblage dans `src/app/**`).
        let sky = sky::SkyRenderer::new(&device, &queue, config.format, assets_root);
        let clouds = clouds::CloudRenderer::new(&device, &queue, config.format, assets_root);
        let weather = weather::WeatherRenderer::new(
            &device,
            &queue,
            config.format,
            assets_root,
            &lightmap_bind_group_layout,
        );
        let world_border =
            world_border::WorldBorderRenderer::new(&device, &queue, config.format, assets_root);
        let debug_lines = debug::DebugLineRenderer::new(&device, config.format);
        let lightning = lightning::LightningRenderer::new(&device, config.format);
        let particles = particles::ParticleSystem::default();
        let particle_renderer = particles::ParticleRenderer::new(
            &device,
            &queue,
            config.format,
            assets_root,
            &atlas,
            &lightmap_bind_group_layout,
        );
        let shadows = shadows::ShadowRenderer::new(&device, &queue, config.format, assets_root);
        let overlay = overlay::OverlayRenderer::new(
            &device,
            &queue,
            assets_root,
            config.format,
            &atlas.view,
            &atlas.sampler,
            &atlas.entries,
        );

        // Arène GPU des chunks opaques (buffers persistants partagés).
        let opaque_arena = draw::OpaqueArena::new(&device);
        let staging = draw::GpuStagingRing::new(&device);
        let multi_draw_indirect = device
            .features()
            .contains(wgpu::Features::MULTI_DRAW_INDIRECT)
            && device
                .features()
                .contains(wgpu::Features::INDIRECT_FIRST_INSTANCE)
           ;
        let opaque_indirect_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Opaque Indirect Args"),
            size: 20 * 1024,
            usage: wgpu::BufferUsages::INDIRECT | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let lod_indirect_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("LOD Indirect Args"),
            size: 20 * 1024,
            usage: wgpu::BufferUsages::INDIRECT | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let gpu_query = if std::env::var("MC_GPU_TIMER").is_ok()
            && device.features().contains(wgpu::Features::TIMESTAMP_QUERY)
        {
            Some(device.create_query_set(&wgpu::QuerySetDescriptor {
                label: Some("GPU Frame Timestamps"),
                ty: wgpu::QueryType::Timestamp,
                count: 2,
            }))
        } else {
            None
        };
        let gpu_resolve = gpu_query.as_ref().map(|_| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("GPU Frame Timestamp Resolve"),
                size: 16,
                usage: wgpu::BufferUsages::QUERY_RESOLVE
                    | wgpu::BufferUsages::COPY_DST
                    | wgpu::BufferUsages::COPY_SRC,
                mapped_at_creation: false,
            })
        });
        let gpu_readback = gpu_query.as_ref().map(|_| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("GPU Frame Timestamp Readback"),
                size: 16,
                usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            })
        });
        let mut renderer = Self {
            surface,
            device,
            queue: Arc::new(queue),
            config,
            size,
            render_pipeline,
            transparent_pipeline,
            lod_pipeline,
            lod_bind_group,
            lod_origins_buffer,
            lod_layer,
            uniform_buffer,
            uniform_bind_group,
            cutout_bind_group,
            bind_group_layout,
            depth_texture: std::sync::Arc::new(depth_texture_view),
            atlas,
            lightmap,
            brightness: 0.5,
            night_vision: 0.0,
            water_vision: 0.0,
            darken_world_amount: 0.0,
            darken_world_amount_o: 0.0,
            darken_world_frame: 0.0,
            partial_tick: 0.0,
            blindness_duration: None,
            darkness_factor: 0.0,
            darkness_gamma: 0.0,
            darkness_scale: 0.0,
            chunk_data: Vec::new(),
            chunk_index: SectionValueMap::default(),
            opaque_arena,
            staging,
            atlas_layers_buffer,
            section_origins_buffer,
            aux_origins_buffer,
            atlas_layers_scratch: Vec::new(),
            atlas_layers_generation: u64::MAX,
            origin_scratch: Vec::new(),
            origins_revision: u64::MAX,
            item_origin: [0.0; 3],
            opaque_draw_scratch: Vec::new(),
            multi_draw_indirect,
            opaque_indirect_buffer,
            opaque_indirect_args: Vec::new(),
            lod_indirect_buffer,
            lod_indirect_args: Vec::new(),
            lod_draws_last_frame: 0,
            opaque_index_scratch: Vec::new(),
            opaque_range_scratch: Vec::new(),
            sync_scratch: Vec::new(),
            pending_uploads: Vec::new(),
            upload_scratch: Vec::new(),
            upload_queued: crate::world::world::SectionSet::default(),
            sync_add: Vec::new(),
            sync_update: Vec::new(),
            sync_remove: Vec::new(),
            chunk_data_revision: 0,
            chunk_layout_revision: 0,
            chunk_order: draw::ChunkOrderCache::default(),
            translucent_sort_center: None,
            translucent_sort_keys: Vec::new(),
            translucent_sort_order: Vec::new(),
            translucent_sort_indices: Vec::new(),
            uploads_last_frame: 0,
            upload_bytes_last_frame: 0,
            culled_chunks_last_frame: 0,
            pending_cpu_release: Vec::new(),
            mesh_upload_count: 0,
            index_stats: draw::IndexPackingStats::default(),
            visible_chunks: Vec::new(),
            view_frustum: None,
            entity_cull_indices: Vec::new(),
            block_entity_cull_scratch: Vec::new(),
            culled_entities_last_frame: 0,
            culled_block_entities_last_frame: 0,
            opaque_draws_last_frame: 0,
            transparent_draws_last_frame: 0,
            transparent_sections_last_frame: 0,
            cull_ms_last_frame: 0.0,
            terrain_ms_last_frame: 0.0,
            entity_ms_last_frame: 0.0,
            upload_ms_last_frame: 0.0,
            last_section_mesh_generation: u64::MAX,
            acquire_ms_last_frame: 0.0,
            drawlists_ms_last_frame: 0.0,
            encode_ms_last_frame: 0.0,
            submit_ms_last_frame: 0.0,
            present_ms_last_frame: 0.0,
            gpu_ms_last_frame: 0.0,
            gpu_query,
            gpu_resolve,
            gpu_readback,
            atlas_ms_last_frame: 0.0,
            chunks_drawn_last_frame: 0,
            camera_pos: [0.0, 0.0, 0.0],
            camera_view_yaw: 0.0,
            camera_view_pitch: 0.0,
            crosshair_pipeline,
            crosshair_vertex_buffer,
            outline_pipeline,
            outline_vertex_buffer,
            outline_vertex_capacity: pipelines::OUTLINE_INITIAL_VERTEX_CAPACITY,
            outline_vertex_count: 0,
            outline_shape_key: None,
            outline_bind_group_layout,
            outline_bind_group,
            outline_ubo,
            hand_ubo,
            player_hand_ubo,
            player_bind_group,
            player_hand_bind_group,
            hand_bind_group,
            targeted_block: None,
            destroy_pipeline,
            destroy_bind_group,
            destroy_ubo,
            destroy_vertex_buffer,
            destroy_vertex_capacity: pipelines::DESTROY_INITIAL_VERTEX_CAPACITY,
            destroy_vertex_count: 0,
            destroy_index_buffer,
            destroy_index_capacity: pipelines::DESTROY_INITIAL_INDEX_CAPACITY,
            destroy_index_count: 0,
            destroy_key: None,
            destroy_target: None,
            destroy_progress: 0.0,
            gui,
            crosshair_visible: true,
            player_pipeline,
            player_vertex_buffer,
            player_index_buffer,
            player_index_count,
            player_held_vertex_buffer: None,
            player_held_index_buffer: None,
            player_held_vertex_capacity: 0,
            player_held_index_capacity: 0,
            player_held_segments: Vec::new(),
            player_visible: false,
            player_first_person: false,
            hand_vertex_buffer,
            hand_index_buffer,
            hand_index_count,
            hand_visible: true,
            // 0 = aucun mesh de bloc valide : `create_hand_resources` construit
            // un cube **avant** `setup_registry`, donc avec des UV de repli
            // (0,0,16,16). Initialiser à 1 ferait croire à `set_hand` que le
            // mesh de la pierre est déjà bon et garderait ce cube blanc.
            hand_block: 0,
            hand_item: 0,
            hand_item_key: None,
            hand_shield_key: 0,
            hand_foil: false,
            hand_light: crate::world::chunk::light::FULL_SKY,
            hand_map_active: false,
            hand_map_fingerprint: 0,
            hand_mvp: [[0.0; 4]; 4],
            hand_transform: MAT4_IDENTITY,
            activation_vertex_buffer: None,
            activation_index_buffer: None,
            activation_index_count: 0,
            activation_start_time: -1.0,
            activation_off: [0.0, 0.0],
            item_ubo,
            item_bind_group,
            item_vertex_buffer,
            item_vertex_capacity: 256,
            item_index_buffer,
            item_index_capacity: 384,
            item_index_count: 0,
            item_fingerprint: 0,
            item_vertex_scratch: Vec::new(),
            item_index_scratch: Vec::new(),
            item_glint_vertex_scratch: Vec::new(),
            item_glint_index_scratch: Vec::new(),
            glint,
            glint_strength: crate::render::entity::glint::GLINT_STRENGTH_DEFAULT,
            glint_speed: crate::render::entity::glint::GLINT_SPEED_DEFAULT,
            projectile_vertex_buffer,
            projectile_vertex_capacity: 256,
            projectile_index_buffer,
            projectile_index_capacity: 384,
            projectile_index_count: 0,
            entity_pipeline,
            entity_alpha_pipeline,
            entity_decal_pipeline,
            entity_emissive_pipeline,
            entity_swirl_pipeline,
            entity_vertex_buffer,
            entity_vertex_capacity: pipelines::ENTITY_INITIAL_VERTEX_CAPACITY,
            entity_index_buffer,
            entity_index_capacity: pipelines::ENTITY_INITIAL_INDEX_CAPACITY,
            entity_draw_ranges: [(0, 0); ModelKind::COUNT],
            entity_fingerprint: 0,
            entity_layer_batches: Vec::new(),
            entity_batch_scratch: crate::render::entity::EntityBatchScratch::default(),
            entity_glow_pipeline,
            entity_glow_vertex_buffer,
            entity_glow_vertex_capacity: pipelines::ENTITY_INITIAL_VERTEX_CAPACITY,
            entity_glow_index_buffer,
            entity_glow_index_capacity: pipelines::ENTITY_INITIAL_INDEX_CAPACITY,
            entity_glow_batches: Vec::new(),
            entity_glow_scratch: crate::render::entity::EntityBatchScratch::default(),
            entity_layer_fingerprint: 0,
            armor_stands: Vec::new(),
            armor_stands_rendered: false,
            entity_texture_cache,
            player_preview_rect: None,
            player_preview_gui_split: None,
            player_preview_equipment: crate::render::entity::EntityEquipment::default(),
            player_preview_shoulders: (None, None),
            player_preview_mouse: None,
            player_preview_ubo,
            player_preview_bind_group,
            player_preview_vertex_buffer,
            player_preview_index_buffer,
            player_preview_vertex_capacity,
            player_preview_index_capacity,
            player_preview_index_count: 0,
            block_entities,
            panorama,
            panorama_visible: false,
            sky,
            clouds,
            weather,
            world_border,
            debug_toggles: debug::DebugToggles::default(),
            debug_lines,
            debug_fps: debug::FpsChart::new(),
            lightning,
            particles,
            particle_renderer,
            particle_scratch: Vec::new(),
            shadows,
            entity_shadows: true,
            overlay,
            render_distance: 12,
            dimension: crate::world::gen::dimension::Dimension::Overworld,
            environment: EnvironmentOverlay::NONE,
            animation_time: 0.0,
            last_frame_instant: std::time::Instant::now(),
            last_atlas_tick_instant: std::time::Instant::now(),
            sky_demo: None,
        };

        // Origines auxiliaires initiales : main (slot 0) et items (slot 1).
        renderer.write_aux_origin(0, crate::render::models::HAND_ORIGIN);
        renderer.write_aux_origin(1, [0.0; 3]);

        // Mode démo (`MC_SKY_DEMO`, `MC_SKY_DEMO_WEATHER`, `MC_SKY_DEMO_CLOUDS`) :
        // outil de test conservé, sans câblage dans `src/app/**`.
        renderer.apply_sky_demo_env();
        renderer
    }

    /// Lit les variables d'environnement du mode démo du ciel (outil de test) et
    /// applique les réglages correspondants.
    fn apply_sky_demo_env(&mut self) {
        if let Ok(value) = std::env::var("MC_SKY_DEMO") {
            let value = value.trim().to_string();
            match value.parse::<f32>() {
                Ok(t) if t != 1.0 => {
                    let t = t.rem_euclid(1.0);
                    self.sky_demo = Some(SkyDemo::Fixed(t));
                    self.set_time_of_day(t);
                }
                _ => self.sky_demo = Some(SkyDemo::Auto),
            }
            eprintln!("[CIEL] mode démo MC_SKY_DEMO={}", value);
        }
        if let Ok(value) = std::env::var("MC_SKY_DEMO_WEATHER") {
            if let Ok(w) = value.trim().parse::<u8>() {
                self.set_weather(w);
                eprintln!("[CIEL] météo forcée : {}", w);
            }
        }
        if let Ok(value) = std::env::var("MC_SKY_DEMO_CLOUDS") {
            if let Ok(c) = value.trim().parse::<u8>() {
                self.set_clouds(c);
                eprintln!("[CIEL] nuages forcés : {}", c);
            }
        }
        if let Ok(value) = std::env::var("MC_SKY_DEMO_SEED") {
            if let Ok(seed) = value.trim().parse::<i64>() {
                self.set_world_seed(seed);
                eprintln!("[CIEL] graine forcée : {}", seed);
            }
        }
    }

    /// Avance l'horloge d'animation (défilement des nuages et de la pluie) et le
    /// cycle jour/nuit en mode démo. Appelé au début de chaque `render`.
    fn tick_sky(&mut self) {
        let now = std::time::Instant::now();
        let dt = now
            .duration_since(self.last_frame_instant)
            .as_secs_f32()
            .min(0.25);
        self.last_frame_instant = now;
        self.animation_time += dt;
        if let Some(SkyDemo::Auto) = self.sky_demo {
            let t = (self.animation_time / SKY_DEMO_DAY_SECONDS).rem_euclid(1.0);
            self.set_time_of_day(t);
        }
    }

    /// Avance les textures animées de l'atlas (eau, lave, feu, portail, magma,
    /// prismarine…) de `elapsed` secondes : conversion en ticks de 50 ms (même
    /// cadence que `TextureAtlasSprite.tick`), avancement selon le `frametime`
    /// du `.mcmeta` et **ré-upload des seules régions dont la frame a changé**
    /// (`Queue::write_texture` sur le sous-rect de la frame). Retourne le nombre
    /// de régions ré-uploadées.
    pub fn tick_animated_textures(&mut self, queue: &wgpu::Queue, elapsed: f32) -> usize {
        self.atlas.tick_animated(queue, elapsed)
    }

    /// Applique `mipmapLevels` (option Vanilla « Mipmap Levels », 0..4) à
    /// l'atlas du monde : borne le LOD maximum du sampler trilinéaire.
    ///
    /// La chaîne de mip physique comporte toujours [`atlas_dynamic::MAX_MIP_LEVELS`]
    /// niveaux (générés par sprite avec gouttière) ; `0`/`1` revient à
    /// n'échantillonner que le niveau 0. Le GUI garde son sampler nearest dédié
    /// (aucune régression visuelle).
    ///
    /// Retourne le nombre de niveaux effectivement appliqué (1..=4).
    pub fn set_mipmap_levels(&mut self, levels: u32) -> u32 {
        let applied = self.atlas.set_mipmap_levels(&self.device, levels);
        // Les bind groups créés au démarrage capturent le sampler : on les
        // recrée pour que le terrain, les items et le bloc en main utilisent le
        // nouveau `lod_max_clamp`. (GUI : sampler dédié nearest, inchangé ;
        // overlay plein écran et block entities conservent l'ancien sampler,
        // ce qui n'a d'effet que si l'option est changée en cours de jeu.)
        self.uniform_bind_group = self.create_atlas_bind_group(
            &self.uniform_buffer,
            &self.section_origins_buffer,
            "Uniform Bind Group (Mips)",
        );
        self.item_bind_group = self.create_atlas_bind_group(
            &self.item_ubo,
            &self.aux_origins_buffer,
            "Item Bind Group (Mips)",
        );
        self.hand_bind_group = self.create_atlas_bind_group(
            &self.hand_ubo,
            &self.aux_origins_buffer,
            "Hand Bind Group (Mips)",
        );
        applied
    }

    /// Crée un bind group `(texture atlas, sampler atlas, UBO, table d'atlas,
    /// origines)` avec le sampler courant de l'atlas.
    fn create_atlas_bind_group(
        &self,
        ubo: &wgpu::Buffer,
        origins: &wgpu::Buffer,
        label: &str,
    ) -> wgpu::BindGroup {
        self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some(label),
            layout: &self.bind_group_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&self.atlas.view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&self.atlas.sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: ubo.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: self.atlas_layers_buffer.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: origins.as_entire_binding(),
                },
            ],
        })
    }

    /// Définit l'heure du monde : `t = dayTime / 24000` (0 = lever, 0.25 = midi,
    /// 0.5 = coucher, 0.75 = minuit), convertie par `DimensionType.timeOfDay`.
    pub fn set_time_of_day(&mut self, t: f32) {
        self.sky.set_time_of_day(t);
    }

    /// Définit la météo : 0 = clair, 1 = pluie, 2 = orage. Assombrit le ciel et
    /// le brouillard (`FogRenderer.setupColor`) et déclenche les colonnes de
    /// pluie/neige (Overworld uniquement). Variante immédiate (mode démo) :
    /// l'app utilise [`Self::set_weather_mode`] + [`Self::set_weather_levels`].
    pub fn set_weather(&mut self, weather: u8) {
        self.sky.set_weather(weather);
        self.weather.set_weather(weather);
    }

    /// État météo (0/1/2) sans modifier les niveaux interpolés
    /// (`WeatherLevels` : `getRainLevel(partialTick)` / `getThunderLevel`).
    pub fn set_weather_mode(&mut self, weather: u8) {
        self.sky.set_weather_mode(weather);
        self.weather.set_weather(weather);
    }

    /// Applique `getRainLevel(partialTick)` et `getThunderLevel(partialTick)`
    /// au ciel, au brouillard et aux colonnes de pluie/neige.
    pub fn set_weather_levels(&mut self, rain_level: f32, thunder_level: f32) {
        self.sky.set_weather_levels(rain_level, thunder_level);
    }

    /// Bordure du monde (`WorldBorder.getSize()` interpolée par l'app) :
    /// centre, taille courante et couleur `BorderStatus.getColor()`.
    pub fn set_world_border(&mut self, center_x: f64, center_z: f64, size: f64, color: u32) {
        self.world_border
            .set_world_border(center_x, center_z, size, color);
    }

    /// `ClientLevel.getSkyFlashTime` : 0 = pas d'éclair, 2..1 = flash actif
    /// (décrémenté par le gameplay à chaque tick, cf.
    /// `entity::lightning::tick_sky_flash`).
    pub fn set_sky_flash_time(&mut self, time: i32) {
        self.sky.set_sky_flash_time(time);
    }

    /// Éclairs actifs de la frame (`LevelRenderer` : entités `LightningBolt`).
    pub fn set_lightning_bolts(&mut self, bolts: &[crate::entity::lightning::LightningBolt]) {
        self.lightning.set_bolts(bolts);
    }

    /// Rayons de mort des dragons (`EnderDragonRenderer.render`,
    /// `RenderType.lightning()`), en espace monde.
    pub fn set_dragon_death_rays(
        &mut self,
        rays: &[lightning::LightningVertex],
    ) {
        self.lightning.set_dragon_rays(rays);
    }

    /// Option « Clouds » : 0 = Off, 1 = Fast, 2 = Fancy.
    pub fn set_clouds(&mut self, mode: u8) {
        self.clouds.set_mode(mode);
    }

    /// Phase de lune 0..7 (`moon_phases.png`, 0 = pleine lune).
    pub fn set_moon_phase(&mut self, phase: u8) {
        self.sky.set_moon_phase(phase);
    }

    /// Graine du monde : couleurs de ciel/brouillard du biome et pluie/neige
    /// (`worldgen_biome_at_fiddled`).
    pub fn set_world_seed(&mut self, seed: i64) {
        self.sky.set_world_seed(seed);
        self.weather.set_world_seed(seed);
    }

    /// Distance de rendu en chunks : fin du brouillard du ciel et du terrain
    /// (`renderDistance·16`), début `− 51` blocs (Vanilla `FogRenderer`).
    pub fn set_render_distance(&mut self, chunks: i32) {
        self.render_distance = chunks.clamp(2, 32);
        self.sky.set_render_distance(chunks);
    }

    /// Distance de rendu courante (chunks).
    pub fn render_distance(&self) -> i32 {
        self.render_distance
    }

    /// Change de dimension (`Level`/`ClientLevel` changement de niveau) : le
    /// Nether n'a ni ciel, ni soleil, ni lune, ni étoiles, ni nuages ; l'End
    /// affiche `environment/end_sky.png` (pas de soleil/lune/étoiles).
    ///
    /// **Hook d'intégration** (`src/app/**` n'est pas modifiable ici) : appeler
    /// ceci quand `World::dimension` change, par exemple à côté de
    /// `renderer.set_render_distance(world.render_distance)` dans
    /// `app/frame.rs` :
    /// `renderer.set_dimension(world.dimension);`.
    pub fn set_dimension(&mut self, dimension: crate::world::gen::dimension::Dimension) {
        self.dimension = dimension;
        self.sky.set_dimension(dimension);
    }

    /// Dimension courante.
    pub fn dimension(&self) -> crate::world::gen::dimension::Dimension {
        self.dimension
    }

    /// Option `Brightness` (gamma 0..1) : reconstruit la lightmap
    /// (`LightTexture`, `options.gamma()`).
    pub fn set_brightness(&mut self, gamma: f32) {
        self.brightness = gamma.clamp(0.0, 1.0);
    }

    /// Publie `f5` (`LightTexture` : vision nocturne ou Conduit Power, 0..1).
    pub fn set_night_vision(&mut self, scale: f32) {
        self.night_vision = scale.clamp(0.0, 1.0);
    }

    /// Publie `LocalPlayer.getWaterVision()` (0..1) pour le brouillard d'eau.
    pub fn set_water_vision(&mut self, scale: f32) {
        self.water_vision = scale.clamp(0.0, 1.0);
    }

    /// Publie le `partialTick` de la frame (interpolation `darkenWorldAmount`).
    pub fn set_partial_tick(&mut self, partial: f32) {
        self.partial_tick = partial.clamp(0.0, 1.0);
    }

    /// Un tick (`GameRenderer.tick`) de `darkenWorldAmount` : +0,05 si une
    /// barre de boss assombrit l'écran (plafond 1,0), sinon −0,0125 (plancher 0).
    pub fn tick_darken_world(&mut self, darken: bool) {
        self.darken_world_amount_o = self.darken_world_amount;
        if darken {
            self.darken_world_amount = (self.darken_world_amount + 0.05).min(1.0);
        } else if self.darken_world_amount > 0.0 {
            self.darken_world_amount = (self.darken_world_amount - 0.0125).max(0.0);
        }
    }

    /// `GameRenderer.getDarkenWorldAmount(partialTick)` arrondi/interpolé.
    pub fn darken_world_amount(&self, partial: f32) -> f32 {
        let p = partial.clamp(0.0, 1.0);
        self.darken_world_amount_o
            + (self.darken_world_amount - self.darken_world_amount_o) * p
    }

    /// Publie l'effet Blindness de la frame (`None` = absent, `Some(-1)` =
    /// infini, sinon durée restante en ticks), pour `FogRenderer`.
    pub fn set_blindness(&mut self, duration: Option<i32>) {
        self.blindness_duration = duration;
    }

    /// Publie l'effet Darkness de la frame : `factor` = `FactorData.getFactor`
    /// interpolé (0..1), `gamma` = `factor × darknessEffectScale` (`f3`) et
    /// `scale` = pulsation `calculateDarknessScale` (`f4`).
    pub fn set_darkness(&mut self, factor: f32, gamma: f32, scale: f32) {
        self.darkness_factor = factor.clamp(0.0, 1.0);
        self.darkness_gamma = gamma.clamp(0.0, 1.0);
        self.darkness_scale = scale.max(0.0);
    }

    /// `Options.glintStrength` (uniforme `GlintAlpha` du reflet, 0..1).
    pub fn set_glint_strength(&mut self, strength: f32) {
        self.glint_strength = strength.clamp(0.0, 1.0);
    }

    /// `Options.glintSpeed` (vitesse de défilement du reflet, 0..1).
    pub fn set_glint_speed(&mut self, speed: f32) {
        self.glint_speed = speed.clamp(0.0, 1.0);
    }

    /// Reflet de l'armure du joueur (`HumanoidArmorLayer.renderGlint`).
    pub fn set_player_glint(
        &mut self,
        data: &crate::render::models::PlayerRenderData,
        equipment: &crate::render::entity::EntityEquipment,
    ) {
        let register = |uv: crate::render::atlas_dynamic::UvRect| {
            crate::world::mesher::greedy::register_atlas_layer(
                crate::render::entity::glint::GLINT_ATLAS_ID,
                [uv.u_min, uv.v_min],
                [uv.u_max, uv.v_max],
            ) as u32
        };
        let mesh = match (
            self.atlas
                .get_uv(crate::render::entity::glint::GLINT_ENTITY_TEXTURE),
            self.atlas
                .get_uv(crate::render::entity::glint::GLINT_ITEM_TEXTURE),
        ) {
            (Some(entity), Some(item)) => crate::render::models::player_glint_mesh(
                data,
                equipment,
                register(entity),
                register(item),
            ),
            _ => crate::render::entity::glint::GlintMesh::default(),
        };
        self.glint.set_player(&self.device, &self.queue, &mesh);
    }

    /// Met à jour la lightmap 16×16 pour cette frame (heure, météo, dimension,
    /// gamma, scintillement du blocklight). `dt` avance le scintillement 20 TPS.
    pub(crate) fn update_lightmap(&mut self, dt: f32) {
        let (rain, thunder) = self.sky.levels();
        let sky_darken = draw::sky_darken(self.sky.time_of_day(), rain, thunder);
        self.darken_world_frame = self.darken_world_amount(self.partial_tick);
        let params = lightmap::LightmapParams {
            sky_darken,
            ambient: match self.dimension {
                crate::world::gen::dimension::Dimension::Nether => 0.1,
                _ => 0.0,
            },
            gamma: self.brightness,
            end_bright: matches!(
                self.dimension,
                crate::world::gen::dimension::Dimension::End
            ),
            // `LightTexture.updateLightTexture` : `getSkyFlashTime() > 0` force
            // la composante ciel à 1.0.
            sky_flash: self.sky.sky_flash_time() > 0,
            night_vision: self.night_vision,
            darkness_gamma: self.darkness_gamma,
            darkness_scale: self.darkness_scale,
            darken_world: self.darken_world_frame,
        };
        let queue = std::sync::Arc::clone(&self.queue);
        self.lightmap.update(&queue, params, dt);
    }

    /// Environnement caméra (eau, lave, poudre de neige, portail, vignette),
    /// recalculé chaque frame par le gameplay.
    ///
    /// **Hook d'intégration** : dans `app/frame.rs`, après la mise à jour de la
    /// position des yeux, appeler par exemple
    /// `renderer.set_environment(crate::render::EnvironmentOverlay {
    ///     underwater: eye_in_water, lava: eye_in_lava, powder_snow: eye_in_powder_snow,
    ///     ticks_frozen: player.getTicksFrozen(),
    ///     portal_intensity: lerp(partial, o_spinning, spinning), vignette: low_health_or_dark })`.
    pub fn set_environment(&mut self, environment: EnvironmentOverlay) {
        self.environment = environment;
    }

    /// Environnement caméra courant.
    pub fn environment(&self) -> EnvironmentOverlay {
        self.environment
    }

    /// Paramètres de brouillard linéaire `(start, end, kind, density)` pour la
    /// frame courante, d'après la dimension et les fluides (`FogRenderer`).
    pub fn fog_parameters(&self) -> (f32, f32, u32, f32) {
        let end = self.render_distance as f32 * 16.0;
        // `FogRenderer.setupFog` : lave et poudreuse priment sur les effets ;
        // viennent ensuite `BlindnessFogFunction` puis `DarknessFogFunction`
        // (ordre de `MOB_EFFECT_FOG`), avant le brouillard d'eau.
        if self.environment.lava {
            return (0.25, 2.0, 2, 0.0);
        }
        if self.environment.powder_snow {
            return (0.25, 2.0, 3, 0.0);
        }
        if let Some(duration) = self.blindness_duration {
            let (start, end_b) = crate::render::sky::blindness_fog(end, duration);
            return (start, end_b, 0, 0.0);
        }
        // `DarknessFogFunction` remplace le brouillard de terrain par
        // `f = lerp(factor, max(rd·16, 32), 15)`, `start = f·0.75`.
        if self.darkness_factor > 0.0 {
            let (start, end) = crate::render::sky::darkness_fog(
                (self.render_distance as f32 * 16.0).max(32.0),
                self.darkness_factor,
            );
            return (start, end, 0, 0.0);
        }
        if self.environment.underwater {
            // `FogRenderer` : visibilité sous l'eau ≈ 96 blocs, brouillard
            // exponentiel (`1 - exp(-d·distance)`).
            return (0.0, 96.0f32.min(end), 1, 0.035);
        }
        match self.dimension {
            crate::world::gen::dimension::Dimension::Overworld => {
                (end - FOG_TERRAIN_MARGIN, end, 0, 0.0)
            }
            crate::world::gen::dimension::Dimension::Nether => {
                // Nether : brouillard épais et constant (`NetherEffects`).
                (end * 0.35, end, 4, 0.0)
            }
            crate::world::gen::dimension::Dimension::End => (end - FOG_TERRAIN_MARGIN, end, 0, 0.0),
        }
    }

    /// Couleur de brouillard effective pour la frame (fluides prioritaires).
    pub fn effective_fog_color(&self) -> [f32; 3] {
        let c = if self.environment.underwater {
            [5.0 / 255.0, 5.0 / 255.0, 51.0 / 255.0] // 0x050533
        } else if self.environment.lava {
            [0.6, 0.1, 0.0]
        } else if self.environment.powder_snow {
            [0.80, 0.90, 1.0]
        } else {
            self.sky.fog_color()
        };
        let mut lin = crate::render::sky::srgb_to_linear3(c);
        // `FogRenderer.setupColor` : `getModifiedVoidDarkness` de l'effet
        // prioritaire (Blindness puis Darkness), élevé au carré ; lave et
        // poudreuse sont exclues.
        let void_darkness = if self.blindness_duration.is_some() {
            crate::render::sky::blindness_void_darkness(self.blindness_duration.unwrap_or(0))
        } else if self.darkness_factor > 0.0 {
            1.0 - self.darkness_factor
        } else {
            0.0
        };
        if void_darkness > 0.0 && !self.environment.lava && !self.environment.powder_snow {
            let s = void_darkness * void_darkness;
            lin = [lin[0] * s, lin[1] * s, lin[2] * s];
        }
        // `darkenWorldAmount` (barres de boss) : `fog × (1 - a) + fog × (0,7 ;
        // 0,6 ; 0,6) × a`, appliqué aux mêmes composantes que la lightmap.
        let dark = self.darken_world_frame;
        if dark > 0.0 {
            lin = [
                lin[0] * (1.0 - dark) + lin[0] * 0.7 * dark,
                lin[1] * (1.0 - dark) + lin[1] * 0.6 * dark,
                lin[2] * (1.0 - dark) + lin[2] * 0.6 * dark,
            ];
        }
        // Éclaircissement du brouillard par la vision : sous l'eau, Vanilla
        // utilise `getWaterVision()` ; ailleurs Night Vision (sans Darkness).
        let fog_vision = if self.environment.underwater {
            self.water_vision
        } else if self.darkness_factor <= 0.0 {
            self.night_vision
        } else {
            0.0
        };
        if fog_vision > 0.0 && lin[0] != 0.0 && lin[1] != 0.0 && lin[2] != 0.0 {
            let f9 = (1.0 / lin[0]).min((1.0 / lin[1]).min(1.0 / lin[2]));
            lin = [
                lin[0] * (1.0 - fog_vision) + lin[0] * f9 * fog_vision,
                lin[1] * (1.0 - fog_vision) + lin[1] * f9 * fog_vision,
                lin[2] * (1.0 - fog_vision) + lin[2] * f9 * fog_vision,
            ];
        }
        lin
    }

    /// Système de particules (spawn/tick côté gameplay, rendu GPU automatique
    /// dans `render`). Aucun site de spawn n'est câblé ici.
    pub fn particles_mut(&mut self) -> &mut particles::ParticleSystem {
        &mut self.particles
    }

    /// Itère sur les particules vivantes (lecture seule).
    pub fn particles(&self) -> &particles::ParticleSystem {
        &self.particles
    }

    /// Avance la simulation de particules de `ticks` ticks (20 tps).
    pub fn tick_particles(&mut self, ticks: u32) {
        self.particles.tick(ticks);
    }

    /// Couleur du brouillard du niveau (`FogRenderer.setupColor`), utilisée par
    /// le shader des chunks, les nuages, la pluie et la couleur de clear.
    pub fn fog_color(&self) -> [f32; 3] {
        crate::render::sky::srgb_to_linear3(self.sky.fog_color())
    }

    /// Couleur du ciel (`ClientLevel.getSkyColor`), en linéaire pour le rendu.
    pub fn sky_color(&self) -> [f32; 3] {
        crate::render::sky::srgb_to_linear3(self.sky.sky_color())
    }

    /// Compteurs du dernier rendu, affichés par l'écran F3.
    pub fn debug_stats(&self) -> RenderDebugStats {
        RenderDebugStats {
            visible_chunks: self.visible_chunks.len(),
            drawn_chunks: self.chunks_drawn_last_frame,
            culled_chunks: self.culled_chunks_last_frame,
            pending_uploads: self.pending_uploads.len(),
            uploads_last_frame: self.uploads_last_frame,
            entities: self.entity_cull_indices.len(),
            culled_entities: self.culled_entities_last_frame,
            particles: self.particles.len(),
            opaque_draws: self.opaque_draws_last_frame,
            transparent_draws: self.transparent_draws_last_frame,
            gpu_ms: self.gpu_ms_last_frame,
        }
    }

    /// Option `entityShadows` : les ombres d'entités sont-elles dessinées ?
    pub fn entity_shadows_enabled(&self) -> bool {
        self.entity_shadows
    }

    /// Applique l'option `entityShadows` (`renderShadow` n'est pas appelé
    /// quand elle est désactivée).
    pub fn set_entity_shadows_enabled(&mut self, enabled: bool) {
        self.entity_shadows = enabled;
    }

    /// `ClientLevel.getSkyDarken` courant (0.2 nuit … 1.0 midi).
    pub fn sky_darken(&self) -> f32 {
        let (rain, thunder) = self.sky.levels();
        crate::render::draw::sky_darken(self.sky.time_of_day(), rain, thunder)
    }

    /// Météo : 0 = clair, 1 = pluie, 2 = orage.
    pub fn weather(&self) -> u8 {
        self.sky.weather()
    }

    /// Nombre de colonnes de pluie/neige générées (diagnostic/tests).
    pub fn weather_columns(&self) -> (u32, u32) {
        self.weather.column_count()
    }
}

#[cfg(test)]
mod hand_matrix_tests {
    use super::{mat4_mul, MAT4_IDENTITY};

    #[test]
    fn produit_identite_et_translation() {
        let mut t = MAT4_IDENTITY;
        t[3] = [1.0, 2.0, 3.0, 1.0];
        assert_eq!(mat4_mul(&MAT4_IDENTITY, &t), t);
        assert_eq!(mat4_mul(&t, &MAT4_IDENTITY), t);
        // Une rotation pure conserve la translation à droite.
        let mut rz = MAT4_IDENTITY;
        let (s, c) = 90f32.to_radians().sin_cos();
        rz[0] = [c, s, 0.0, 0.0];
        rz[1] = [-s, c, 0.0, 0.0];
        let m = mat4_mul(&t, &rz);
        assert!((m[3][0] - 1.0).abs() < 1e-6);
        assert!((m[3][1] - 2.0).abs() < 1e-6);
        // `rz · t` applique d'abord t puis la rotation : translation tournée.
        let m = mat4_mul(&rz, &t);
        assert!((m[3][0] + 2.0).abs() < 1e-6, "x = {}", m[3][0]);
        assert!((m[3][1] - 1.0).abs() < 1e-6, "y = {}", m[3][1]);
    }
}

#[cfg(test)]
mod rendu_monde_regression_tests {
    /// La couche `cutout` est une couche de **terrain** : elle doit lier
    /// `section_origins_buffer` (origines des sections, indexées par
    /// `instance_index` du chunk) et jamais `aux_origins_buffer` (main/items).
    /// Ce bug envoyait toutes les plantes/vitraux/torches à l'origine du monde.
    #[test]
    fn cutout_lie_les_origines_de_section() {
        let src = include_str!("mod.rs");
        let start = src
            .find("let cutout_bind_group =")
            .expect("création du bind group cutout");
        let rest = &src[start..];
        let end = rest.find("});").expect("fin du bind group cutout");
        let block = &rest[..end];
        assert!(
            block.contains("resource: section_origins_buffer.as_entire_binding()"),
            "cutout : binding 4 doit être section_origins_buffer"
        );
        assert!(
            !block.contains("aux_origins_buffer"),
            "cutout : ne doit pas utiliser les origines auxiliaires"
        );
    }

    /// Le shader monde reproduit la multiplication Vanilla en espace gamma :
    /// AO, teinte biome, ombrage directionnel et lightmap sont décodés sRGB
    /// (les trois premiers explicitement, la lightmap par son format sRGB)
    /// pour ne pas laver les couleurs et le contraste.
    #[test]
    fn shader_decode_les_facteurs_d_affichage_vanilla() {
        let src = include_str!("../shader.wgsl");
        assert!(src.contains("fn srgb_to_linear_channel(c: f32) -> f32"));
        assert!(
            src.contains("srgb_to_linear_channel(0.25 + 0.25 * f32(model.uv_ao.z & 3u))"),
            "AO décodé en linéaire"
        );
        assert!(
            src.contains("let tint = srgb_to_linear(tint_display)"),
            "teinte biome décodée en linéaire"
        );
        assert!(
            src.contains("srgb_to_linear_channel(shade_dir)"),
            "face shading décodé en linéaire"
        );
        let lod = include_str!("lod.wgsl");
        assert!(
            lod.contains("srgb_to_linear(input.color.rgb) * light"),
            "couleur LOD décodée avant la lightmap"
        );
    }
}
