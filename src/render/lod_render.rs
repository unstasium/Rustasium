// render/lod_render.rs — Couche GPU de rendu lointain (LOD).
//
// Consomme `world::lod` (sélection de résolution, maillage grossier et cache)
// et branche le rendu wgpu :
//   · arène GPU partagée par toutes les colonnes LOD (`LodArena`) : un seul
//     vertex buffer `LodVertex` compact (16 o : position f32×3 + couleur RGB
//     unorm8×3 + lumière packée dans l'alpha unorm8) et un seul index buffer
//     u32, avec free-list (`ArenaAllocator`) pour recycler les colonnes
//     déchargées ou remplacées ;
//   · sélection des colonnes chargées au-delà de la distance de rendu pleine
//     résolution (`LodSettings`, `near_radius` élargi à `render_distance`
//     pour ne jamais recouvrir les chunks pleine résolution) ;
//   · budget de constructions par frame (évite les hoquets lors d'un
//     déplacement rapide), élagage des colonnes déchargées ou hors rayon ;
//   · culling frustum + brouillard, puis dessin groupé : un `multi_draw_indexed_indirect`
//     (si `MULTI_DRAW_INDIRECT` + `INDIRECT_FIRST_INSTANCE`, comme les chunks
//     opaques) ou un `draw_indexed` par colonne en repli, tous sur l'arène
//     unique ; `instance = index de la colonne` (origines compactées dans un
//     buffer storage mis à jour seulement quand la liste change).
//
// Colonnes lointaines (`distant`) : au-delà des chunks streamés, `sync`
// demande les colonnes LOD du worldgen (`world::lod_worker`, pool de workers
// dédié, anneau par anneau rayon `near_radius + 1` → `max_radius`, plafonné
// par `DEFAULT_MAX_LOD_IN_FLIGHT` tâches en vol), sans générer de chunk
// complet ni bloquer le thread principal. Les meshes terminés passent par le
// cache CPU borné `LodStore` (`memory_budget_bytes`), puis sont téléversés au
// budget `LOD_BUILDS_PER_FRAME` par frame. Quand un chunk réel arrive pour la
// même clé, sa colonne LOD est remplacée par le maillage exact du chunk
// (révision suivie) ; au déchargement, la colonne redevient lointaine.
//
// Écarts documentés :
//   · le maillage LOD reste la coque de surface de `world::lod` (pas de
//     grottes ni de teinte biome fine : palette de sol par biome pour les
//     colonnes lointaines) ;
//   · les colonnes **lointaines** (worldgen) et les colonnes de chunks
//     **chargés** au-delà de la zone pleine résolution sont toutes deux
//     construites sur les workers du pool partagé (source `LodJob::source`) ;
//     le thread principal ne fait que soumettre, valider et téléverser les
//     meshes prêts (le worker verrouille brièvement le chunk chargé, comme
//     `World::build_lod_column`) ;
//   · les tâches en file sont priorisées par distance de Chebyshev au centre
//     (`distant_job_priority`), annulées/repriorisées quand le centre bouge et
//     la pire tâche en file peut être évincée au profit d'une plus proche
//     (`DistantLodWorkers::submit_prioritized`) ; une tâche déjà commencée est
//     annulée coopérativement (`DistantLodWorkers::cancel_running` +
//     `build_worldgen_column_lod_cancelled`) : le worker s'arrête au prochain
//     point de contrôle (cf. `world::lod_worker`) ;
//   · l'éclairage est échantillonné en un point par cellule (air au-dessus de
//     la surface) et appliqué par la lightmap `@group(1)` ; les flancs
//     réutilisent la lumière de la cellule de surface ;
//   · le nombre de colonnes GPU est plafonné par `MAX_LOD_COLUMNS` (les
//     anneaux les plus proches sont prioritaires) ; à saturation, la colonne
//     la plus lointaine (colonnes lointaines avant les colonnes chargées à
//     distance égale) peut être évincée au profit d'une colonne plus proche,
//     ce qui fait tourner le LOD autour du joueur au lieu de rester bloqué
//     sur des colonnes restées derrière lui ;
//   · robustesse de la file et du budget : une éviction croisée
//     (`Worldgen` ↔ `Loaded`) nettoie la table `pending_*` de la bonne source,
//     les meshes chargés prêts mais non téléversés faute de budget par frame
//     sont différés (pas reconstruits), un mesh lointain refusé par le budget
//     mémoire n'est plus redemandé en boucle (`rejected_distant`), et les
//     élagages O(colonnes) de `store`/`ready_distant` ne tournent qu'au
//     changement de centre/réglages/graine. Le miroir `ready_distant_set` et
//     le cache de la victime GPU (`farthest_cache`, invalidé aux
//     insertions/retraits/changements de centre) évitent les parcours
//     linéaires répétés par clé scannée ;
//   · le balayage des anneaux lointains repart du premier anneau lointain
//     (`near_radius + 1`) dès que le centre (même d'un seul chunk), les
//     réglages, la graine ou la dimension changent, afin de combler les
//     colonnes nouvellement entrées sur le bord avant de chaque anneau ; le
//     coût reste borné par `LOD_DISTANT_SCAN_BUDGET` clés examinées/frame.

use std::collections::{HashMap, VecDeque};

use crate::render::draw::{ArenaAlloc, ArenaAllocator, Frustum};
use crate::world::lod::{LodMesh, LodSettings, LodStore, LodVertex};
use crate::world::lod_worker::{
    default_lod_workers, DistantLodWorkers, LodJob, LodJobResult, LodJobSource, SubmitOutcome,
    DEFAULT_MAX_LOD_IN_FLIGHT,
};
use crate::world::world::{ChunkKey, ChunkValueMap, World};

/// Source WGSL de la couche LOD (validée par `shader_validation.rs`).
pub const LOD_WGSL: &str = include_str!("lod.wgsl");

/// Nombre maximal de colonnes LOD simultanément dessinées (capacité du buffer
/// d'origines : 32 768 × 16 o = 512 Kio). Couvre les colonnes hors zone pleine
/// résolution jusqu'à un rayon de 90 chunks (181² − 33² = 31 672 colonnes),
/// donc toute la bande stride 2 et une large part de la bande stride 4 des
/// réglages par défaut (le cache CPU `LodStore` reste borné par son budget
/// mémoire de 64 Mio).
pub const MAX_LOD_COLUMNS: usize = 32_768;

/// Constructions de colonnes LOD autorisées par frame (budget CPU/GPU).
pub const LOD_BUILDS_PER_FRAME: usize = 4;

/// Buffer d'index : `u32` (un mesh LOD de colonne peut dépasser 65 535
/// sommets avec un stride fin, et le format évite tout compactage).
pub const LOD_INDEX_FORMAT: wgpu::IndexFormat = wgpu::IndexFormat::Uint32;

/// Taille du buffer d'origines (octets).
pub const LOD_ORIGINS_BUFFER_SIZE: u64 = (MAX_LOD_COLUMNS * 16) as u64;

/// Layout des sommets LOD : position f32×3 (offset 0) + couleur unorm8×4
/// (offset 12), pas de 16 o.
pub fn vertex_buffer_layout() -> wgpu::VertexBufferLayout<'static> {
    const ATTRS: [wgpu::VertexAttribute; 2] = [
        wgpu::VertexAttribute {
            format: wgpu::VertexFormat::Float32x3,
            offset: 0,
            shader_location: 0,
        },
        wgpu::VertexAttribute {
            format: wgpu::VertexFormat::Unorm8x4,
            offset: 12,
            shader_location: 1,
        },
    ];
    wgpu::VertexBufferLayout {
        array_stride: std::mem::size_of::<LodVertex>() as wgpu::BufferAddress,
        step_mode: wgpu::VertexStepMode::Vertex,
        attributes: &ATTRS,
    }
}

/// Layout de bind group LOD : `0` = uniforme de scène (uniform), `1` = table
/// des origines de colonnes (storage read-only, vertex). Le groupe `1` est la
/// lightmap partagée (`init::create_layouts`, texture + sampler).
pub fn create_bind_group_layout(device: &wgpu::Device) -> wgpu::BindGroupLayout {
    device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("LOD Bind Group Layout"),
        entries: &[
            wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX | wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 1,
                visibility: wgpu::ShaderStages::VERTEX,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Storage { read_only: true },
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            },
        ],
    })
}

/// Buffer storage des origines de colonnes (`vec4<f32>` par colonne).
pub fn create_origins_buffer(device: &wgpu::Device) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("LOD Origins Buffer"),
        size: LOD_ORIGINS_BUFFER_SIZE,
        usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}

/// Bind group LOD (uniforme de scène partagé + origines).
pub fn create_bind_group(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    uniform_buffer: &wgpu::Buffer,
    origins_buffer: &wgpu::Buffer,
) -> wgpu::BindGroup {
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("LOD Bind Group"),
        layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: uniform_buffer.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: origins_buffer.as_entire_binding(),
            },
        ],
    })
}

/// Pipeline LOD : opaque, profondeur écrite, culling arrière (comme les
/// chunks pleine résolution).
pub fn create_pipeline(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    lightmap_layout: &wgpu::BindGroupLayout,
    format: wgpu::TextureFormat,
) -> wgpu::RenderPipeline {
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("LOD Shader"),
        source: wgpu::ShaderSource::Wgsl(LOD_WGSL.into()),
    });
    let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("LOD Pipeline Layout"),
        bind_group_layouts: &[layout, lightmap_layout],
        push_constant_ranges: &[],
    });
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("LOD Render Pipeline"),
        layout: Some(&pipeline_layout),
        vertex: wgpu::VertexState {
            module: &shader,
            entry_point: "vs_main",
            buffers: &[vertex_buffer_layout()],
            compilation_options: Default::default(),
        },
        fragment: Some(wgpu::FragmentState {
            module: &shader,
            entry_point: "fs_main",
            targets: &[Some(wgpu::ColorTargetState {
                format,
                blend: Some(wgpu::BlendState::REPLACE),
                write_mask: wgpu::ColorWrites::ALL,
            })],
            compilation_options: Default::default(),
        }),
        primitive: wgpu::PrimitiveState {
            topology: wgpu::PrimitiveTopology::TriangleList,
            strip_index_format: None,
            front_face: wgpu::FrontFace::Ccw,
            cull_mode: Some(wgpu::Face::Back),
            polygon_mode: wgpu::PolygonMode::Fill,
            unclipped_depth: false,
            conservative: false,
        },
        depth_stencil: Some(wgpu::DepthStencilState {
            format: wgpu::TextureFormat::Depth32Float,
            depth_write_enabled: true,
            depth_compare: wgpu::CompareFunction::LessEqual,
            stencil: wgpu::StencilState::default(),
            bias: wgpu::DepthBiasState::default(),
        }),
        multisample: wgpu::MultisampleState::default(),
        multiview: None,
    })
}

/// Placement d'une colonne LOD dans l'arène GPU partagée (aucun buffer par
/// colonne).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LodRange {
    pub index_count: u32,
    /// Premier index dans l'index buffer de l'arène (indices u32).
    pub first_index: u32,
    /// Base des sommets dans le vertex buffer de l'arène (`offset / 16`).
    pub base_vertex: i32,
    pub vertex_alloc: ArenaAlloc,
    pub index_alloc: ArenaAlloc,
}

/// Colonne LOD suivie par la couche GPU.
pub struct LodColumn {
    pub key: ChunkKey,
    pub revision: u64,
    pub stride: u8,
    pub min_y: f32,
    pub max_y: f32,
    /// Vrai si le mesh vient du worldgen (`build_worldgen_column_lod`) et non
    /// d'un chunk chargé ; remplacé dès qu'un chunk réel existe.
    pub distant: bool,
    /// `None` = mesh vide (colonne gardée pour ne pas la reconstruire chaque
    /// frame tant que sa révision ne change pas).
    pub buffers: Option<LodRange>,
}

/// Placements d'arène d'un mesh LOD (calcul pur, testable sans GPU).
pub fn lod_range_for(
    index_count: usize,
    vertex_alloc: ArenaAlloc,
    index_alloc: ArenaAlloc,
) -> Option<LodRange> {
    if index_count == 0 || vertex_alloc.used == 0 || index_alloc.used == 0 {
        return None;
    }
    debug_assert_eq!(vertex_alloc.offset % LOD_VERTEX_STRIDE as u64, 0);
    debug_assert_eq!(index_alloc.offset % 4, 0);
    Some(LodRange {
        index_count: index_count as u32,
        first_index: (index_alloc.offset / 4) as u32,
        base_vertex: (vertex_alloc.offset / LOD_VERTEX_STRIDE as u64) as i32,
        vertex_alloc,
        index_alloc,
    })
}

/// Taille d'un sommet LOD côté GPU (`LodVertex`, 16 octets).
const LOD_VERTEX_STRIDE: usize = std::mem::size_of::<LodVertex>();

/// Arène GPU partagée par toutes les colonnes LOD : un vertex buffer et un
/// index buffer uniques, agrandis par doublement et copiés intégralement
/// (comme `OpaqueArena`). Les allocations sont recyclées par `ArenaAllocator`.
pub struct LodArena {
    vertex_buffer: wgpu::Buffer,
    index_buffer: wgpu::Buffer,
    vertices: ArenaAllocator,
    indices: ArenaAllocator,
    growths: u64,
}

const LOD_ARENA_INITIAL_VERTEX_BYTES: u64 = 1 << 20;
const LOD_ARENA_INITIAL_INDEX_BYTES: u64 = 1 << 19;

impl LodArena {
    pub fn new(device: &wgpu::Device) -> Self {
        let vertex_buffer = Self::create_buffer(
            device,
            "LOD Vertex Arena",
            LOD_ARENA_INITIAL_VERTEX_BYTES,
            wgpu::BufferUsages::VERTEX,
        );
        let index_buffer = Self::create_buffer(
            device,
            "LOD Index Arena",
            LOD_ARENA_INITIAL_INDEX_BYTES,
            wgpu::BufferUsages::INDEX,
        );
        let mut vertices = ArenaAllocator::default();
        vertices.set_capacity(LOD_ARENA_INITIAL_VERTEX_BYTES);
        let mut indices = ArenaAllocator::default();
        indices.set_capacity(LOD_ARENA_INITIAL_INDEX_BYTES);
        Self {
            vertex_buffer,
            index_buffer,
            vertices,
            indices,
            growths: 0,
        }
    }

    fn create_buffer(
        device: &wgpu::Device,
        label: &str,
        size: u64,
        usage: wgpu::BufferUsages,
    ) -> wgpu::Buffer {
        device.create_buffer(&wgpu::BufferDescriptor {
            label: Some(label),
            size: size.max(4),
            usage: usage | wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::COPY_SRC,
            mapped_at_creation: false,
        })
    }

    pub fn vertex_buffer(&self) -> &wgpu::Buffer {
        &self.vertex_buffer
    }

    pub fn index_buffer(&self) -> &wgpu::Buffer {
        &self.index_buffer
    }

    pub fn growths(&self) -> u64 {
        self.growths
    }

    pub fn bytes(&self) -> (u64, u64, u64, u64) {
        (
            self.vertices.used(),
            self.vertices.capacity(),
            self.indices.used(),
            self.indices.capacity(),
        )
    }

    fn alloc_vertex(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, len: u64) -> ArenaAlloc {
        let align = LOD_VERTEX_STRIDE as u64;
        loop {
            if let Some(alloc) = self.vertices.allocate(len, align) {
                return alloc;
            }
            let required = self.vertices.required_capacity(len, align);
            let capacity = required
                .max(self.vertices.capacity().saturating_mul(2))
                .next_power_of_two();
            self.grow_vertex(device, queue, capacity);
        }
    }

    fn alloc_index(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, len: u64) -> ArenaAlloc {
        loop {
            if let Some(alloc) = self.indices.allocate(len, 4) {
                return alloc;
            }
            let required = self.indices.required_capacity(len, 4);
            let capacity = required
                .max(self.indices.capacity().saturating_mul(2))
                .next_power_of_two();
            self.grow_index(device, queue, capacity);
        }
    }

    fn grow_vertex(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, capacity: u64) {
        let new_buffer = Self::create_buffer(
            device,
            "LOD Vertex Arena (grown)",
            capacity,
            wgpu::BufferUsages::VERTEX,
        );
        Self::copy_growth(
            device,
            queue,
            &self.vertex_buffer,
            &new_buffer,
            self.vertices.used(),
        );
        self.vertex_buffer = new_buffer;
        self.vertices.set_capacity(capacity);
        self.growths += 1;
    }

    fn grow_index(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, capacity: u64) {
        let new_buffer = Self::create_buffer(
            device,
            "LOD Index Arena (grown)",
            capacity,
            wgpu::BufferUsages::INDEX,
        );
        Self::copy_growth(
            device,
            queue,
            &self.index_buffer,
            &new_buffer,
            self.indices.used(),
        );
        self.index_buffer = new_buffer;
        self.indices.set_capacity(capacity);
        self.growths += 1;
    }

    fn copy_growth(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        old: &wgpu::Buffer,
        new: &wgpu::Buffer,
        bytes: u64,
    ) {
        if bytes == 0 {
            return;
        }
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("LOD Arena Growth Copy"),
        });
        encoder.copy_buffer_to_buffer(old, 0, new, 0, bytes);
        queue.submit(std::iter::once(encoder.finish()));
    }

    fn free_range(&mut self, range: LodRange) {
        self.vertices.free(range.vertex_alloc);
        self.indices.free(range.index_alloc);
    }

    /// Téléverse un mesh dans l'arène et retourne la colonne prête au dessin.
    fn upload(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        key: ChunkKey,
        revision: u64,
        stride: u8,
        mesh: &LodMesh,
    ) -> LodColumn {
        let range = if mesh.is_empty() {
            None
        } else {
            let vertex_bytes = (mesh.vertices.len() * LOD_VERTEX_STRIDE) as u64;
            let index_bytes = (mesh.indices.len() * std::mem::size_of::<u32>()) as u64;
            let vertex_alloc = self.alloc_vertex(device, queue, vertex_bytes);
            let index_alloc = self.alloc_index(device, queue, index_bytes);
            queue.write_buffer(
                &self.vertex_buffer,
                vertex_alloc.offset,
                bytemuck::cast_slice(&mesh.vertices),
            );
            queue.write_buffer(
                &self.index_buffer,
                index_alloc.offset,
                bytemuck::cast_slice(&mesh.indices),
            );
            lod_range_for(mesh.indices.len(), vertex_alloc, index_alloc)
        };
        LodColumn {
            key,
            revision,
            stride,
            min_y: mesh.min_y,
            max_y: mesh.max_y,
            distant: false,
            buffers: range,
        }
    }
}

/// Budget maximal de colonnes examinées par frame lors du balayage des
/// anneaux lointains (borne le coût du scan quand un anneau reste incomplet).
pub const LOD_DISTANT_SCAN_BUDGET: usize = 4096;

/// Révision synthétique d'une colonne LOD lointaine (jamais égale aux
/// révisions de mesh chargées, qui démarrent à 1 et croissent par petits pas ;
/// `distant` distingue de toute façon les deux sources).
pub fn distant_revision(seed: i64, dimension: crate::world::gen::dimension::Dimension, stride: u8) -> u64 {
    let d = match dimension {
        crate::world::gen::dimension::Dimension::Overworld => 1u64,
        crate::world::gen::dimension::Dimension::Nether => 2,
        crate::world::gen::dimension::Dimension::End => 3,
    };
    (seed as u64)
        .rotate_left(17)
        ^ (d << 48)
        ^ ((stride as u64) << 56)
        ^ 0x9E37_79B9_7F4A_7C15
}

/// Origine monde d'une colonne (`chunk × 16`, y = 0).
#[inline]
pub fn column_origin(key: ChunkKey) -> [f32; 4] {
    [
        key.0 as f32 * 16.0,
        0.0,
        key.1 as f32 * 16.0,
        1.0,
    ]
}

/// AABB monde d'une colonne LOD (mêmes bornes que `draw::chunk_world_aabb`
/// mais verticales issues du mesh).
#[inline]
pub fn column_aabb(key: ChunkKey, min_y: f32, max_y: f32) -> ([f32; 3], [f32; 3]) {
    let x = key.0 as f32 * 16.0;
    let z = key.1 as f32 * 16.0;
    let lo = min_y.min(max_y);
    let hi = min_y.max(max_y);
    ([x, lo, z], [x + 16.0, hi, z + 16.0])
}

/// Priorité de file d'une colonne lointaine : distance de Chebyshev (en
/// chunks) au centre joueur, plus petite = plus urgente. Strictement croissante
/// d'un anneau au suivant, contrairement à la distance euclidienne qui
/// inverserait les coins d'un anneau avec les côtés du suivant.
#[inline]
pub fn distant_job_priority(center: ChunkKey, key: ChunkKey) -> i64 {
    let dx = (key.0 - center.0).abs() as i64;
    let dz = (key.1 - center.1).abs() as i64;
    dx.max(dz)
}

/// État dont dépend le balayage des anneaux lointains : tout changement
/// (centre, réglages, graine, dimension) impose de repartir du premier anneau
/// pour combler les colonnes nouvellement entrées dans le carré (et les cas
/// de stride modifié). Un déplacement d'un seul chunk fait entrer de nouvelles
/// colonnes sur le bord avant de *chaque* anneau, pas seulement à l'extérieur.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct DistantScanKey {
    center: ChunkKey,
    settings: LodSettings,
    seed: i64,
    dimension: crate::world::gen::dimension::Dimension,
}

/// Prochain anneau à scanner après un éventuel changement de centre/réglages :
/// repart de `near_radius + 1` dès que l'état change, sinon conserve `ring`
/// (sans jamais redescendre sous `near_radius + 1`).
fn next_distant_ring(
    previous: Option<DistantScanKey>,
    current: DistantScanKey,
    ring: i32,
) -> i32 {
    if previous != Some(current) {
        current.settings.near_radius + 1
    } else {
        ring.max(current.settings.near_radius + 1)
    }
}

/// Colonne GPU la plus lointaine du centre (candidat à l'éviction quand le
/// plafond `MAX_LOD_COLUMNS` est atteint) : distance de Chebyshev maximale,
/// départage en faveur des colonnes lointaines (`distant`) puis de la clé la
/// plus grande (déterminisme).
fn farthest_gpu_column<I>(center: ChunkKey, columns: I) -> Option<(ChunkKey, i64, bool)>
where
    I: IntoIterator<Item = (ChunkKey, bool)>,
{
    let mut best: Option<(ChunkKey, i64, bool)> = None;
    for (key, distant) in columns {
        let d = distant_job_priority(center, key);
        let replace = match best {
            None => true,
            Some((best_key, best_d, best_distant)) => {
                d > best_d
                    || (d == best_d && distant && !best_distant)
                    || (d == best_d && distant == best_distant && key > best_key)
            }
        };
        if replace {
            best = Some((key, d, distant));
        }
    }
    best
}

/// Décide si une nouvelle colonne GPU peut évincer la victime la plus
/// lointaine : uniquement si elle est strictement plus proche (ou à distance
/// égale, si la victime est lointaine et la candidate issue d'un chunk
/// chargé), ce qui évite tout thrashing entre colonnes d'un même anneau.
fn gpu_candidate_admitted(
    center: ChunkKey,
    key: ChunkKey,
    loaded: bool,
    victim: (ChunkKey, i64, bool),
) -> bool {
    let (victim_key, victim_d, victim_distant) = victim;
    if key == victim_key {
        return true;
    }
    let d = distant_job_priority(center, key);
    d < victim_d || (d == victim_d && loaded && victim_distant)
}

/// Paramètres LOD effectifs pour une frame : le rayon pleine résolution ne
/// descend jamais sous la distance de rendu (`render_distance`) pour éviter
/// que la LOD ne recouvre les chunks déjà dessinés en pleine résolution.
pub fn effective_settings(settings: LodSettings, render_distance: i32) -> LodSettings {
    let mut s = settings.sanitized();
    s.near_radius = s.near_radius.max(render_distance.max(0));
    s.sanitized()
}

/// Clé de l'état dont dépend le balayage des chunks chargés (colonnes LOD
/// pleine résolution). Quand elle n'a pas changé (et qu'aucun candidat n'est
/// resté en attente), `sync` n'itère plus sur tous les chunks chargés.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct LoadedScanKey {
    center: ChunkKey,
    settings: LodSettings,
    render_distance: i32,
    section_mesh_generation: u64,
    chunk_count: usize,
}

/// Re-balayage périodique de sécurité (frames) : rattrape le cas rare d'un
/// déchargement et d'un chargement simultanés qui conserveraient le même
/// nombre de chunks sans nouveau mesh.
const LOADED_RESCAN_INTERVAL: u32 = 60;

/// Décide si `sync` doit refaire le balayage des chunks chargés.
fn needs_loaded_scan(
    last: Option<LoadedScanKey>,
    current: LoadedScanKey,
    frames_since_scan: u32,
    pending: bool,
) -> bool {
    pending
        || last != Some(current)
        || frames_since_scan >= LOADED_RESCAN_INTERVAL
}

/// Couche LOD du renderer : colonnes GPU, origines compactées et visibilité.
pub struct LodLayer {
    settings: LodSettings,
    columns: ChunkValueMap<LodColumn>,
    /// Ordre stable des colonnes (clés triées), utilisé pour indexer le
    /// buffer d'origines et la liste de visibilité.
    order: Vec<ChunkKey>,
    order_dirty: bool,
    origins: Vec<[f32; 4]>,
    origins_dirty: bool,
    visible: Vec<usize>,
    /// Prochain anneau de Chebyshev à compléter en colonnes lointaines.
    distant_ring: i32,
    /// Dernier état de balayage lointain (centre, réglages, graine,
    /// dimension) : sert à réinitialiser `distant_ring` dès qu'il change.
    distant_scan: Option<DistantScanKey>,
    /// Cache CPU borné des meshes lointains (LRU) : un mesh généré par les
    /// workers y reste après élagage GPU et évite toute régénération.
    store: LodStore,
    /// Pool de workers de génération lointaine, créé au premier besoin.
    distant_workers: Option<DistantLodWorkers>,
    /// Tâches lointaines en vol : clé → `(stride, révision)`.
    pending_distant: ChunkValueMap<(u8, u64)>,
    /// Tâches de colonnes chargées en vol (ou résultat en attente de budget) :
    /// clé → `(stride, révision)`.
    pending_loaded: ChunkValueMap<(u8, u64)>,
    /// Clés dont le mesh est prêt dans `store` et attend son téléversement.
    ready_distant: VecDeque<ChunkKey>,
    /// Miroir O(1) de `ready_distant` (évite un `contains` linéaire par clé
    /// examinée dans le balayage lointain, jusqu'à 4096 par frame).
    ready_distant_set: crate::world::world::ChunkSet,
    /// Clés lointaines dont le mesh a été refusé par le budget du `LodStore`
    /// (mesh plus gros que le budget) : ne pas les redemander en boucle tant
    /// que les réglages/la graine/le centre ne changent pas.
    rejected_distant: crate::world::world::ChunkSet,
    /// Meshes de colonnes chargées déjà calculés par les workers mais non
    /// téléversés faute de budget par frame : réutilisés au frame suivant au
    /// lieu d'être jetés et recalculés.
    deferred_loaded: Vec<LodJobResult>,
    /// Budget mémoire du cache CPU précédent (pour vider `rejected_distant`
    /// quand le budget augmente).
    last_store_budget: usize,
    /// Dernière clé de balayage lointain (pour n'élaguer `store` /
    /// `ready_distant` que lors d'un changement de centre/réglages/graine).
    last_pruned_scan: Option<DistantScanKey>,
    /// Cache de la colonne GPU la plus lointaine (invalidé à chaque
    /// insertion/retrait de colonne) : évite un parcours O(colonnes) répété
    /// dans `make_room_for` quand des candidats sont refusés.
    farthest_cache: Option<(ChunkKey, i64, bool)>,
    farthest_cache_center: ChunkKey,
    farthest_cache_valid: bool,
    /// Compteur cumulé de meshes lointains refusés par le budget mémoire.
    pub rejected_oversize: u64,
    pub uploaded_columns: u64,
    pub uploaded_bytes: u64,
    pub distant_built: u64,
    pub drawn_columns: usize,
    pub culled_columns: usize,
    pub drawn_triangles: usize,
    /// Dernière clé de balayage des chunks chargés et compteur de frames
    /// depuis ce balayage (cache du coût O(chunks) de `sync`).
    loaded_scan_last: Option<LoadedScanKey>,
    loaded_scan_frames: u32,
    /// Vrai si des candidats chargés restent à construire (budget atteint).
    loaded_scan_pending: bool,
    /// Tampons réutilisés entre frames (évite les allocations de `sync`).
    doomed_scratch: Vec<ChunkKey>,
    candidates_scratch: Vec<(i64, ChunkKey, u8, u64)>,
    /// Tâches lointaines annulées / résultats drainés du frame courant
    /// (capacité conservée d'un frame à l'autre).
    cancelled_scratch: Vec<LodJob>,
    drained_scratch: Vec<LodJobResult>,
    /// Arène GPU unique (créée au premier `sync` avec le device).
    arena: Option<LodArena>,
}

impl Default for LodLayer {
    fn default() -> Self {
        Self::new()
    }
}

impl LodLayer {
    pub fn new() -> Self {
        Self {
            settings: LodSettings::default(),
            columns: ChunkValueMap::default(),
            order: Vec::new(),
            order_dirty: false,
            origins: Vec::new(),
            origins_dirty: false,
            visible: Vec::new(),
            distant_ring: 0,
            distant_scan: None,
            store: LodStore::default(),
            distant_workers: None,
            pending_distant: ChunkValueMap::default(),
            pending_loaded: ChunkValueMap::default(),
            ready_distant: VecDeque::new(),
            ready_distant_set: crate::world::world::ChunkSet::default(),
            rejected_distant: crate::world::world::ChunkSet::default(),
            deferred_loaded: Vec::new(),
            last_store_budget: crate::world::lod::DEFAULT_LOD_MEMORY_BUDGET,
            last_pruned_scan: None,
            farthest_cache: None,
            farthest_cache_center: (0, 0),
            farthest_cache_valid: false,
            rejected_oversize: 0,
            uploaded_columns: 0,
            uploaded_bytes: 0,
            distant_built: 0,
            drawn_columns: 0,
            culled_columns: 0,
            drawn_triangles: 0,
            loaded_scan_last: None,
            loaded_scan_frames: 0,
            loaded_scan_pending: false,
            doomed_scratch: Vec::new(),
            candidates_scratch: Vec::new(),
            cancelled_scratch: Vec::new(),
            drained_scratch: Vec::new(),
            arena: None,
        }
    }

    pub fn settings(&self) -> LodSettings {
        self.settings
    }

    pub fn set_settings(&mut self, settings: LodSettings) {
        self.settings = settings.sanitized();
    }

    pub fn len(&self) -> usize {
        self.columns.len()
    }

    pub fn is_empty(&self) -> bool {
        self.columns.is_empty()
    }

    pub fn visible(&self) -> &[usize] {
        &self.visible
    }

    pub fn clear_visible(&mut self) {
        self.visible.clear();
        self.drawn_columns = 0;
        self.drawn_triangles = 0;
    }

    /// Remplace ou insère une colonne en libérant l'ancienne allocation
    /// d'arène (si elle existait).
    fn insert_column(&mut self, key: ChunkKey, column: LodColumn) {
        self.farthest_cache_valid = false;
        if let Some(old) = self.columns.insert(key, column) {
            if let (Some(range), Some(arena)) = (old.buffers, self.arena.as_mut()) {
                arena.free_range(range);
            }
        }
    }

    /// Retire une colonne et rend ses plages à l'arène.
    fn remove_column(&mut self, key: ChunkKey) -> Option<LodColumn> {
        self.farthest_cache_valid = false;
        let old = self.columns.remove(&key)?;
        if let (Some(range), Some(arena)) = (old.buffers, self.arena.as_mut()) {
            arena.free_range(range);
        }
        Some(old)
    }

    fn ready_push_back(&mut self, key: ChunkKey) {
        if self.ready_distant_set.insert(key) {
            self.ready_distant.push_back(key);
        }
    }

    fn ready_push_front(&mut self, key: ChunkKey) {
        if self.ready_distant_set.insert(key) {
            self.ready_distant.push_front(key);
        }
    }

    fn ready_pop_front(&mut self) -> Option<ChunkKey> {
        let key = self.ready_distant.pop_front()?;
        self.ready_distant_set.remove(&key);
        Some(key)
    }

    fn ready_contains(&self, key: ChunkKey) -> bool {
        self.ready_distant_set.contains(&key)
    }

    /// Oublie la ou les entrées `pending_*` d'une tâche évincée de la file,
    /// selon sa source (`Worldgen` → `pending_distant`, `Loaded` →
    /// `pending_loaded`). Sans cela, la clé évincée resterait marquée « en
    /// vol » et sa colonne ne serait jamais remaillée.
    fn forget_pending_job(&mut self, job: &LodJob) {
        match job.source {
            LodJobSource::Worldgen => {
                self.pending_distant.remove(&job.key);
            }
            LodJobSource::Loaded(_) => {
                self.pending_loaded.remove(&job.key);
            }
        }
    }

    /// Garantit une place GPU pour la colonne `key` : si le plafond
    /// `MAX_LOD_COLUMNS` est atteint, évince la colonne la plus lointaine
    /// lorsqu'elle est plus éloignée que la candidate (`loaded` = chunk
    /// chargé). Retourne faux si aucune éviction n'est justifiée.
    fn make_room_for(&mut self, center: ChunkKey, key: ChunkKey, loaded: bool) -> bool {
        self.make_room_for_with_limit(center, key, loaded, MAX_LOD_COLUMNS)
    }

    fn make_room_for_with_limit(
        &mut self,
        center: ChunkKey,
        key: ChunkKey,
        loaded: bool,
        limit: usize,
    ) -> bool {
        if self.columns.contains_key(&key) || self.columns.len() < limit {
            return true;
        }
        if !self.farthest_cache_valid || self.farthest_cache_center != center {
            self.farthest_cache =
                farthest_gpu_column(center, self.columns.iter().map(|(k, c)| (*k, c.distant)));
            self.farthest_cache_center = center;
            self.farthest_cache_valid = true;
        }
        let Some(victim) = self.farthest_cache else {
            return false;
        };
        if !gpu_candidate_admitted(center, key, loaded, victim) {
            return false;
        }
        self.remove_column(victim.0);
        self.order_dirty = true;
        true
    }

    /// Buffers GPU de l'arène (vertex, index), si l'arène a déjà été créée.
    pub fn arena_buffers(&self) -> Option<(&wgpu::Buffer, &wgpu::Buffer)> {
        self.arena
            .as_ref()
            .map(|arena| (arena.vertex_buffer(), arena.index_buffer()))
    }

    /// Statistiques de l'arène LOD : `(sommets utilisés, capacité sommets,
    /// indices utilisés, capacité indices, croissance)`.
    pub fn arena_stats(&self) -> (u64, u64, u64, u64, u64) {
        match &self.arena {
            Some(arena) => {
                let (vu, vc, iu, ic) = arena.bytes();
                (vu, vc, iu, ic, arena.growths())
            }
            None => (0, 0, 0, 0, 0),
        }
    }

    /// Placement d'arène d'une colonne visible (index d'ordre stable).
    pub fn range_at(&self, order_index: usize) -> Option<LodRange> {
        let key = self.order.get(order_index)?;
        self.columns.get(key)?.buffers
    }

    /// Colonne à l'index de l'ordre stable (correspond à `instance_index`).
    pub fn column_at(&self, order_index: usize) -> Option<&LodColumn> {
        let key = self.order.get(order_index)?;
        self.columns.get(key)
    }

    /// Construit les arguments `draw_indexed_indirect` des colonnes visibles :
    /// `[index_count, 1, first_index, base_vertex, first_instance]`. Utilise
    /// l'index d'ordre stable comme `instance_index` (origine de colonne).
    pub fn build_indirect_args(&self, out: &mut Vec<[u32; 5]>) {
        out.clear();
        for &order_index in &self.visible {
            let Some(range) = self.range_at(order_index) else {
                continue;
            };
            out.push([
                range.index_count,
                1,
                range.first_index,
                range.base_vertex as u32,
                order_index as u32,
            ]);
        }
    }

    /// Synchronise les colonnes LOD depuis les chunks **déjà chargés** du
    /// monde, au budget de `budget` constructions par appel. Retourne le
    /// nombre de colonnes construites.
    #[allow(clippy::too_many_arguments)]
    pub fn sync(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        origins_buffer: &wgpu::Buffer,
        world: &World,
        camera_pos: [f32; 3],
        render_distance: i32,
        budget: usize,
    ) -> usize {
        if self.arena.is_none() {
            self.arena = Some(LodArena::new(device));
        }
        let settings = effective_settings(self.settings, render_distance);
        let seed = world.generator.seed();
        let dimension = world.dimension;
        let center = (
            (camera_pos[0].floor() as i32).div_euclid(16),
            (camera_pos[2].floor() as i32).div_euclid(16),
        );

        let distant_scan = DistantScanKey {
            center,
            settings,
            seed,
            dimension,
        };
        let center_changed = self
            .distant_scan
            .is_some_and(|prev| prev.center != center);
        let scan_changed = self.distant_scan != Some(distant_scan);
        // Tout déplacement (même d'un chunk) ou changement de réglages/graine/
        // dimension fait entrer de nouvelles colonnes sur le bord avant de
        // chaque anneau : repartir du premier anneau pour les combler.
        self.distant_ring = next_distant_ring(self.distant_scan, distant_scan, self.distant_ring);
        self.distant_scan = Some(distant_scan);
        if scan_changed || self.last_store_budget != settings.memory_budget_bytes {
            self.rejected_distant.clear();
            self.last_store_budget = settings.memory_budget_bytes;
        }

        // Élagage + candidats des chunks chargés : ne refait le balayage (et
        // les allocations/tris) que si le centre, les réglages, le nombre de
        // chunks ou la génération des meshes ont changé ; sinon les colonnes
        // déjà construites restent valides et `sync` ne coûte rien.
        let scan_key = LoadedScanKey {
            center,
            settings,
            render_distance,
            section_mesh_generation: world.section_mesh_generation,
            chunk_count: world.chunks.len(),
        };
        let do_loaded_scan = needs_loaded_scan(
            self.loaded_scan_last,
            scan_key,
            self.loaded_scan_frames,
            self.loaded_scan_pending,
        );
        if do_loaded_scan {
            self.loaded_scan_last = Some(scan_key);
            self.loaded_scan_frames = 0;
            self.loaded_scan_pending = false;
        } else {
            self.loaded_scan_frames = self.loaded_scan_frames.saturating_add(1);
        }

        let mut built = 0usize;
        if do_loaded_scan {
            // Élagage : colonnes hors rayon, stride changé, ou colonne chargée
            // déchargée (une colonne lointaine survit sans chunk, une colonne
            // chargée est remplacée par la version lointaine au déchargement).
            let mut doomed = std::mem::take(&mut self.doomed_scratch);
            doomed.clear();
            doomed.extend(self.columns.iter().filter_map(|(key, col)| {
                let stride_ok = settings.stride_for_key(center, *key) == Some(col.stride);
                let loaded = world.chunks.contains_key(key);
                let keep = settings.enabled
                    && stride_ok
                    && (loaded || col.distant);
                (!keep).then_some(*key)
            }));
            if !doomed.is_empty() {
                for &key in &doomed {
                    self.remove_column(key);
                }
                self.order_dirty = true;
            }
            self.doomed_scratch = doomed;

            // Candidats à construire (absents ou révision obsolète), triés par
            // distance croissante pour mailler d'abord ce qui est le plus proche.
            let mut candidates = std::mem::take(&mut self.candidates_scratch);
            candidates.clear();
            if self.settings.enabled {
                for &key in world.chunks.keys() {
                    let Some(stride) = settings.stride_for_key(center, key) else {
                        continue;
                    };
                    let revision = world.lod_column_revision(key);
                    let stale = self.columns.get(&key).is_none_or(|c| {
                        c.distant || c.revision != revision || c.stride != stride
                    });
                    if !stale {
                        continue;
                    }
                    let dx = (key.0 - center.0) as i64;
                    let dz = (key.1 - center.1) as i64;
                    candidates.push((dx * dx + dz * dz, key, stride, revision));
                }
            }
            candidates.sort_unstable_by_key(|&(dist, key, _, _)| (dist, key));
            let mut remaining_candidates = false;
            for &(_, key, stride, revision) in &candidates {
                if self.pending_loaded.get(&key) == Some(&(stride, revision)) {
                    continue; // déjà soumise au worker
                }
                if !self.make_room_for(center, key, true) {
                    remaining_candidates = true;
                    break;
                }
                let Some(chunk) = world.chunks.get(&key).cloned() else {
                    continue;
                };
                let workers = self
                    .distant_workers
                    .get_or_insert_with(|| DistantLodWorkers::new(default_lod_workers()));
                let job = LodJob {
                    key,
                    stride,
                    revision,
                    seed,
                    dimension,
                    priority: distant_job_priority(center, key),
                    source: LodJobSource::Loaded(chunk),
                };
                match workers.submit_prioritized(job, DEFAULT_MAX_LOD_IN_FLIGHT) {
                    SubmitOutcome::Accepted => {
                        self.pending_loaded.insert(key, (stride, revision));
                    }
                    SubmitOutcome::Replaced(old) => {
                        // La victime peut venir de l'autre source (chargée ou
                        // lointaine) : nettoyer la table correspondante.
                        self.forget_pending_job(&old);
                        self.pending_loaded.insert(key, (stride, revision));
                    }
                    SubmitOutcome::Rejected => {
                        // Pool saturé par des tâches en cours ou plus urgentes :
                        // le candidat restera à soumettre après un drainage.
                        remaining_candidates = true;
                        break;
                    }
                }
            }
            if remaining_candidates {
                self.loaded_scan_pending = true;
            }
            self.candidates_scratch = candidates;
        }

        // Colonnes lointaines : la génération worldgen est déportée sur les
        // workers (`world::lod_worker`) ; le thread principal ne fait que
        // soumettre les anneaux proches et téléverser les meshes prêts.
        self.store.set_budget(settings.memory_budget_bytes);
        // Élagage seulement quand le centre/réglages changent (pas de parcours
        // O(colonnes) à chaque frame au repos).
        if scan_changed || self.last_pruned_scan.is_none() {
            self.store.prune_outside(center, settings.max_radius);
            self.ready_distant
                .retain(|&key| settings.enabled && settings.stride_for_key(center, key).is_some());
            self.ready_distant_set = self.ready_distant.iter().copied().collect();
            self.last_pruned_scan = Some(distant_scan);
        }

        // Annulation / repriorisation des tâches encore en file : une tâche
        // devenue obsolète (hors rayon, stride/graine/dimension/révision
        // changés, chunk chargé) est retirée avant d'être calculée ; les
        // priorités restantes suivent le nouveau centre.
        let mut cancelled_jobs = std::mem::take(&mut self.cancelled_scratch);
        cancelled_jobs.clear();
        if let Some(workers) = self.distant_workers.as_mut() {
            let job_still_needed = |job: &LodJob| {
                if !settings.enabled
                    || job.seed != seed
                    || job.dimension != dimension
                    || settings.stride_for_key(center, job.key) != Some(job.stride)
                {
                    return false;
                }
                match &job.source {
                    LodJobSource::Worldgen => {
                        job.revision == distant_revision(seed, dimension, job.stride)
                            && !world.chunks.contains_key(&job.key)
                    }
                    LodJobSource::Loaded(_) => {
                        world.chunks.contains_key(&job.key)
                            && world.lod_column_revision(job.key) == job.revision
                    }
                }
            };
            workers.cancel_queued_into(job_still_needed, &mut cancelled_jobs);
            // Les tâches déjà calculées par un worker reçoivent le même
            // signal coopératif : elles s'arrêtent au prochain point de
            // contrôle au lieu de finir un calcul devenu inutile.
            workers.cancel_running(job_still_needed);
            if center_changed {
                workers.reprioritize_queued(|job| distant_job_priority(center, job.key));
            }
        }
        for job in cancelled_jobs.drain(..) {
            match job.source {
                LodJobSource::Worldgen => {
                    self.pending_distant.remove(&job.key);
                }
                LodJobSource::Loaded(_) => {
                    self.pending_loaded.remove(&job.key);
                }
            }
        }
        self.cancelled_scratch = cancelled_jobs;

        // 1. Résultats des workers → cache CPU borné (aucun blocage).
        let mut drained = std::mem::take(&mut self.drained_scratch);
        if let Some(workers) = self.distant_workers.as_mut() {
            workers.drain_ready_into(DEFAULT_MAX_LOD_IN_FLIGHT, &mut drained);
        } else {
            drained.clear();
        }
        if !self.deferred_loaded.is_empty() {
            // Reprendre d'abord les meshes chargés différés faute de budget
            // au frame précédent (aucune reconstruction).
            let mut combined = std::mem::take(&mut self.deferred_loaded);
            combined.append(&mut drained);
            drained = combined;
        }
        for result in drained.drain(..) {
            if result.loaded {
                // Une colonne vient d'être libérée (ou un résultat différé
                // revient) : relancer le balayage des candidats chargés.
                self.loaded_scan_pending = true;
                let valid = settings.enabled
                    && settings.stride_for_key(center, result.key) == Some(result.stride)
                    && result.seed == seed
                    && result.dimension == dimension
                    && world.chunks.contains_key(&result.key)
                    && world.lod_column_revision(result.key) == result.revision
                    && result.mesh.is_some();
                if !valid {
                    if self.pending_loaded.get(&result.key)
                        == Some(&(result.stride, result.revision))
                    {
                        self.pending_loaded.remove(&result.key);
                    }
                    continue;
                }
                if built >= budget {
                    // Budget de téléversement atteint : garder le mesh déjà
                    // calculé et la clé marquée en vol jusqu'au prochain frame.
                    self.deferred_loaded.push(result);
                    continue;
                }
                let Some(mesh) = result.mesh else {
                    self.pending_loaded.remove(&result.key);
                    continue;
                };
                if !self.make_room_for(center, result.key, true) {
                    if self.pending_loaded.get(&result.key)
                        == Some(&(result.stride, result.revision))
                    {
                        self.pending_loaded.remove(&result.key);
                    }
                    continue;
                }
                if self.pending_loaded.get(&result.key)
                    == Some(&(result.stride, result.revision))
                {
                    self.pending_loaded.remove(&result.key);
                }
                let mut column = {
                    let arena = self.arena.as_mut().expect("arène LOD initialisée");
                    arena.upload(device, queue, result.key, result.revision, result.stride, &mesh)
                };
                column.distant = false;
                if column.buffers.is_some() {
                    self.uploaded_bytes += (mesh.vertices.len() * LOD_VERTEX_STRIDE
                        + mesh.indices.len() * std::mem::size_of::<u32>())
                        as u64;
                    self.uploaded_columns += 1;
                }
                self.insert_column(result.key, column);
                self.order_dirty = true;
                built += 1;
                continue;
            }
            if self.pending_distant.get(&result.key) == Some(&(result.stride, result.revision)) {
                self.pending_distant.remove(&result.key);
            }
            if !settings.enabled {
                continue;
            }
            let Some(stride) = settings.stride_for_key(center, result.key) else {
                continue;
            };
            // Un chunk réel a remplacé la colonne entre-temps : le chemin des
            // chunks chargés fait foi.
            if world.chunks.contains_key(&result.key) {
                continue;
            }
            if !result.matches(result.key, stride, result.revision, seed, dimension) {
                continue; // résultat obsolète (graine, dimension ou stride changés)
            }
            let Some(mesh) = result.mesh else {
                continue;
            };
            let key = result.key;
            if self.store.insert(key, result.revision, mesh) {
                self.ready_push_back(key);
            } else {
                // Mesh refusé par le budget du cache : ne pas redemander la
                // même colonne indéfiniment (livelock workers/CPU).
                self.rejected_distant.insert(key);
                self.rejected_oversize += 1;
            }
        }
        self.drained_scratch = drained;

        // 2. Téléversement GPU des colonnes prêtes, dans le budget par frame.
        let mut remaining = budget.saturating_sub(built);
        while remaining > 0 {
            let Some(key) = self.ready_pop_front() else {
                break;
            };
            if !settings.enabled {
                continue;
            }
            let Some(stride) = settings.stride_for_key(center, key) else {
                continue;
            };
            if world.chunks.contains_key(&key) || self.columns.contains_key(&key) {
                continue;
            }
            if !self.make_room_for(center, key, false) {
                self.ready_push_front(key);
                break;
            }
            let revision = distant_revision(seed, dimension, stride);
            let Some(mesh) = self.store.get(key, revision) else {
                continue; // évincé faute de budget mémoire : sera redemandé
            };
            let mut column = {
                let arena = self.arena.as_mut().expect("arène LOD initialisée");
                arena.upload(device, queue, key, revision, stride, &mesh)
            };
            if column.buffers.is_some() {
                self.uploaded_bytes += (mesh.vertices.len() * LOD_VERTEX_STRIDE
                    + mesh.indices.len() * std::mem::size_of::<u32>())
                    as u64;
                self.uploaded_columns += 1;
            }
            column.distant = true;
            self.insert_column(key, column);
            self.order_dirty = true;
            self.distant_built += 1;
            built += 1;
            remaining -= 1;
        }

        // 3. Soumission des anneaux lointains (du plus proche au plus loin),
        // sans générer de chunk complet ni bloquer le thread principal.
        if settings.enabled {
            let max_radius = settings.max_radius;
            let mut ring = self.distant_ring.max(settings.near_radius + 1);
            let mut scanned = 0usize;
            while ring <= max_radius && scanned < LOD_DISTANT_SCAN_BUDGET {
                let mut ring_complete = true;
                for key in crate::world::streaming::ring_columns(center, ring) {
                    if scanned >= LOD_DISTANT_SCAN_BUDGET {
                        ring_complete = false;
                        break;
                    }
                    scanned += 1;
                    let Some(stride) = settings.stride_for_key(center, key) else {
                        continue;
                    };
                    if world.chunks.contains_key(&key) {
                        continue; // géré par le chemin des chunks chargés
                    }
                    if self
                        .columns
                        .get(&key)
                        .is_some_and(|c| c.distant && c.stride == stride)
                    {
                        continue;
                    }
                    let revision = distant_revision(seed, dimension, stride);
                    if self.pending_distant.get(&key) == Some(&(stride, revision)) {
                        continue; // déjà en cours de génération
                    }
                    if self.rejected_distant.contains(&key) {
                        continue; // mesh plus gros que le budget mémoire courant
                    }
                    if self.ready_contains(key) {
                        continue; // mesh prêt, en attente de téléversement
                    }
                    if self.store.get(key, revision).is_some() {
                        self.ready_push_back(key);
                        continue;
                    }
                    if self.columns.len() + self.pending_distant.len() >= MAX_LOD_COLUMNS
                        && !self.make_room_for(center, key, false)
                    {
                        ring_complete = false;
                        break;
                    }
                    let workers = self
                        .distant_workers
                        .get_or_insert_with(|| DistantLodWorkers::new(default_lod_workers()));
                    let job = LodJob {
                        key,
                        stride,
                        revision,
                        seed,
                        dimension,
                        priority: distant_job_priority(center, key),
                        source: LodJobSource::Worldgen,
                    };
                    match workers.submit_prioritized(job, DEFAULT_MAX_LOD_IN_FLIGHT) {
                        SubmitOutcome::Accepted => {
                            self.pending_distant.insert(key, (stride, revision));
                        }
                        SubmitOutcome::Replaced(old) => {
                            // La victime peut être une tâche `Loaded` : nettoyer
                            // la table de la bonne source pour ne pas perdre la
                            // colonne chargée.
                            self.forget_pending_job(&old);
                            self.pending_distant.insert(key, (stride, revision));
                        }
                        SubmitOutcome::Rejected => {
                            ring_complete = false;
                            break;
                        }
                    }
                }
                if ring_complete {
                    ring += 1;
                } else {
                    break;
                }
            }
            self.distant_ring = ring;
        }

        if self.order_dirty {
            self.order.clear();
            self.order.extend(self.columns.keys().copied());
            self.order.sort_unstable();
            self.origins.clear();
            self.origins
                .extend(self.order.iter().map(|&key| column_origin(key)));
            self.origins_dirty = true;
            self.order_dirty = false;
        }
        if self.origins_dirty {
            let len = self.origins.len().min(MAX_LOD_COLUMNS);
            if len > 0 {
                queue.write_buffer(
                    origins_buffer,
                    0,
                    bytemuck::cast_slice(&self.origins[..len]),
                );
            }
            self.origins_dirty = false;
        }
        built
    }

    /// Culling frustum + distance de brouillard des colonnes LOD. Remplit
    /// `visible` avec les indices d'ordre (aussi `instance_index` GPU).
    pub fn cull(
        &mut self,
        mvp: &[[f32; 4]; 4],
        camera_pos: [f32; 3],
        fog_end: f32,
        fog_kind: u32,
    ) {
        self.visible.clear();
        self.drawn_triangles = 0;
        let frustum = Frustum::from_mvp(mvp);
        let fog_cut = fog_kind != 1;
        let mut culled = 0usize;
        for (index, &key) in self.order.iter().enumerate() {
            let Some(col) = self.columns.get(&key) else {
                continue;
            };
            let Some(buffers) = &col.buffers else {
                continue;
            };
            let (min, max) = column_aabb(key, col.min_y, col.max_y);
            if fog_cut
                && crate::render::draw::chunk_culled_by_distance(
                    min, max, camera_pos, fog_end,
                )
            {
                culled += 1;
                continue;
            }
            if frustum.intersects_aabb(min, max) {
                self.visible.push(index);
                self.drawn_triangles += buffers.index_count as usize / 3;
            } else {
                culled += 1;
            }
        }
        self.culled_columns = culled;
        self.drawn_columns = self.visible.len();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::lod::{LodSettings, LodVertex, LOD_VERTEX_BYTES};

    /// Le balayage des chunks chargés n'est relancé que sur changement
    /// d'état, candidat en attente ou intervalle de sécurité écoulé.
    #[test]
    fn needs_loaded_scan_evite_le_balayage_au_repos() {
        let key = LoadedScanKey {
            center: (0, 0),
            settings: LodSettings::default(),
            render_distance: 12,
            section_mesh_generation: 5,
            chunk_count: 625,
        };
        assert!(needs_loaded_scan(None, key, 0, false));
        assert!(!needs_loaded_scan(Some(key), key, 0, false));
        assert!(!needs_loaded_scan(Some(key), key, 59, false));
        assert!(needs_loaded_scan(Some(key), key, 60, false), "rescan périodique");
        assert!(needs_loaded_scan(Some(key), key, 1, true), "candidats en attente");
        assert!(needs_loaded_scan(
            Some(key),
            LoadedScanKey { center: (1, 0), ..key },
            0,
            false
        ));
        assert!(needs_loaded_scan(
            Some(key),
            LoadedScanKey { section_mesh_generation: 6, ..key },
            0,
            false
        ));
        assert!(needs_loaded_scan(
            Some(key),
            LoadedScanKey { chunk_count: 626, ..key },
            0,
            false
        ));
        assert!(needs_loaded_scan(
            Some(key),
            LoadedScanKey { render_distance: 16, ..key },
            0,
            false
        ));
    }

    #[test]
    fn vertex_layout_compact_16_octets() {
        let layout = vertex_buffer_layout();
        assert_eq!(layout.array_stride, 16);
        assert_eq!(std::mem::size_of::<LodVertex>(), 16);
        assert_eq!(layout.array_stride as usize, LOD_VERTEX_BYTES);
        assert_eq!(layout.attributes.len(), 2);
        assert_eq!(layout.attributes[0].offset, 0);
        assert_eq!(layout.attributes[0].shader_location, 0);
        assert_eq!(layout.attributes[1].offset, 12);
        assert_eq!(layout.attributes[1].shader_location, 1);
        assert_eq!(layout.attributes[1].format, wgpu::VertexFormat::Unorm8x4);
    }

    #[test]
    fn origines_et_aabb_des_colonnes() {
        assert_eq!(column_origin((2, -3)), [32.0, 0.0, -48.0, 1.0]);
        let (min, max) = column_aabb((2, -3), 64.0, 70.0);
        assert_eq!(min, [32.0, 64.0, -48.0]);
        assert_eq!(max, [48.0, 70.0, -32.0]);
        // Bornes verticales inversées : normalisées sans paniquer.
        let (min, max) = column_aabb((0, 0), 10.0, 2.0);
        assert_eq!(min[1], 2.0);
        assert_eq!(max[1], 10.0);
    }

    #[test]
    fn parametres_effectifs_ne_recouvrent_pas_la_pleine_resolution() {
        let base = LodSettings {
            enabled: true,
            near_radius: 16,
            mid_radius: 48,
            far_radius: 96,
            max_radius: 192,
            memory_budget_bytes: 1024,
        };
        let s = effective_settings(base, 12);
        assert_eq!(s.near_radius, 16);
        assert_eq!(s.stride_at(0, 0), None);
        assert_eq!(s.stride_at(16, 0), None);
        assert_eq!(s.stride_at(17, 0), Some(2));

        // Distance de rendu supérieure au near : la zone pleine résolution
        // repousse le début de la LOD, et les bandes restent ordonnées.
        let s = effective_settings(base, 64);
        assert_eq!(s.near_radius, 64);
        assert!(s.mid_radius >= s.near_radius);
        assert_eq!(s.stride_at(64, 0), None);
        // La bande stride 2 est absorbée par le near élargi (mid remonte à
        // 64) : la LOD commence directement en stride 4 puis 8.
        assert_eq!(s.stride_at(65, 0), Some(4));
        assert_eq!(s.stride_at(97, 0), Some(8));
        assert_eq!(s.stride_at(193, 0), None);

        // LOD désactivée : aucun stride, même au loin.
        let off = LodSettings {
            enabled: false,
            ..base
        };
        let s = effective_settings(off, 12);
        assert_eq!(s.stride_at(20, 0), None);
    }

    #[test]
    fn revisions_lointaines_distinctes_et_budget_scan_borne() {
        use crate::world::gen::dimension::Dimension;
        let a = distant_revision(42, Dimension::Overworld, 8);
        let b = distant_revision(43, Dimension::Overworld, 8);
        let c = distant_revision(42, Dimension::End, 8);
        let d = distant_revision(42, Dimension::Overworld, 4);
        assert_ne!(a, b);
        assert_ne!(a, c);
        assert_ne!(a, d);
        assert_eq!(a, distant_revision(42, Dimension::Overworld, 8));
        assert!(LOD_DISTANT_SCAN_BUDGET >= LOD_BUILDS_PER_FRAME);
        assert!(crate::world::lod::LodSettings::default().max_radius > 16);
    }

    #[test]
    fn capacite_lod_couvre_le_rayon_utile_et_buffer_origines() {
        assert_eq!(
            LOD_ORIGINS_BUFFER_SIZE,
            (MAX_LOD_COLUMNS * std::mem::size_of::<[f32; 4]>()) as u64
        );
        // Colonnes LOD hors zone pleine résolution (`near_radius = 16`) dans
        // un carré de rayon 90 : (2·90+1)² − (2·16+1)² = 31 672.
        let near = crate::world::lod::LodSettings::default().near_radius;
        let radius = 90i32;
        let inside = (2 * near + 1).pow(2) as usize;
        let total = (2 * radius + 1).pow(2) as usize;
        assert!(total - inside <= MAX_LOD_COLUMNS);
        assert!((total - inside) > (2 * 47 + 1usize).pow(2) - inside);
    }

    #[test]
    fn priorite_chebyshev_par_anneau_croissant() {
        let center = (0, 0);
        assert_eq!(distant_job_priority(center, (0, 0)), 0);
        assert_eq!(distant_job_priority(center, (3, -2)), 3);
        assert_eq!(distant_job_priority(center, (-4, 1)), 4);
        // Tout l'anneau 5 est prioritaire devant n'importe quel point de
        // l'anneau 6, y compris ses coins (contrairement à la distance²).
        for key5 in crate::world::streaming::ring_columns(center, 5) {
            for key6 in crate::world::streaming::ring_columns(center, 6) {
                assert!(distant_job_priority(center, key5) < distant_job_priority(center, key6));
            }
        }
    }

    #[test]
    fn arguments_indirects_et_ranges_d_arene() {
        let vertex = ArenaAlloc {
            offset: 64,
            capacity: 160,
            used: 160,
        };
        let index = ArenaAlloc {
            offset: 20,
            capacity: 24,
            used: 24,
        };
        let range = lod_range_for(6, vertex, index).expect("mesh non vide");
        assert_eq!(range.index_count, 6);
        assert_eq!(range.first_index, 5);
        assert_eq!(range.base_vertex, 4);
        assert!(lod_range_for(0, vertex, index).is_none(), "mesh vide → aucun range");

        let mut layer = LodLayer::new();
        layer.columns.insert(
            (0, 0),
            LodColumn {
                key: (0, 0),
                revision: 1,
                stride: 2,
                min_y: 0.0,
                max_y: 10.0,
                distant: false,
                buffers: Some(range),
            },
        );
        // Colonne sans géométrie : ignorée par la liste d'arguments.
        layer.columns.insert(
            (1, 0),
            LodColumn {
                key: (1, 0),
                revision: 1,
                stride: 2,
                min_y: 0.0,
                max_y: 0.0,
                distant: false,
                buffers: None,
            },
        );
        layer.order = vec![(0, 0), (1, 0)];
        layer.visible = vec![0, 1];
        let mut args = Vec::new();
        layer.build_indirect_args(&mut args);
        assert_eq!(args, vec![[6, 1, 5, 4, 0]]);
        let mut empty = Vec::new();
        layer.build_indirect_args(&mut empty);
        assert_eq!(empty, vec![[6, 1, 5, 4, 0]]);
        assert_eq!(layer.range_at(0), Some(range));
        assert!(layer.range_at(1).is_none());
        assert!(layer.arena_buffers().is_none(), "pas encore d'arène sans device");
        assert_eq!(layer.arena_stats(), (0, 0, 0, 0, 0));
    }

    #[test]
    fn couche_vide_et_culling_sans_gpu() {
        let mut layer = LodLayer::new();
        assert!(layer.is_empty());
        assert_eq!(layer.len(), 0);
        let mvp = crate::render::MAT4_IDENTITY;
        layer.cull(&mvp, [0.0, 64.0, 0.0], 1000.0, 0);
        assert!(layer.visible().is_empty());
        assert_eq!(layer.drawn_columns, 0);
        assert_eq!(layer.drawn_triangles, 0);
        layer.clear_visible();
        assert!(layer.visible().is_empty());
    }

    fn test_column(key: ChunkKey, stride: u8, distant: bool) -> LodColumn {
        LodColumn {
            key,
            revision: 1,
            stride,
            min_y: 0.0,
            max_y: 10.0,
            distant,
            buffers: Some(LodRange {
                index_count: 6,
                first_index: 0,
                base_vertex: 0,
                vertex_alloc: ArenaAlloc {
                    offset: 0,
                    capacity: 16,
                    used: 16,
                },
                index_alloc: ArenaAlloc {
                    offset: 0,
                    capacity: 24,
                    used: 24,
                },
            }),
        }
    }

    #[test]
    fn anneau_lointain_repart_a_tout_changement_de_centre_ou_reglages() {
        use crate::world::gen::dimension::Dimension;
        let settings = LodSettings {
            near_radius: 16,
            ..LodSettings::default()
        };
        let base = DistantScanKey {
            center: (0, 0),
            settings,
            seed: 42,
            dimension: Dimension::Overworld,
        };
        // Même état : l'anneau courant est conservé.
        assert_eq!(next_distant_ring(Some(base), base, 37), 37);
        // Déplacement d'un seul chunk : repart au premier anneau lointain
        // (les nouvelles colonnes entrent sur le bord avant de chaque anneau).
        let moved = DistantScanKey {
            center: (1, 0),
            ..base
        };
        assert_eq!(next_distant_ring(Some(base), moved, 37), 17);
        let moved_diag = DistantScanKey {
            center: (0, -1),
            ..base
        };
        assert_eq!(next_distant_ring(Some(base), moved_diag, 17), 17);
        // Changement de graine, de dimension ou de réglages : repart aussi.
        assert_eq!(
            next_distant_ring(Some(base), DistantScanKey { seed: 43, ..base }, 90),
            17
        );
        assert_eq!(
            next_distant_ring(
                Some(base),
                DistantScanKey {
                    dimension: Dimension::End,
                    ..base
                },
                90
            ),
            17
        );
        let wider = LodSettings {
            near_radius: 24,
            ..settings
        };
        assert_eq!(
            next_distant_ring(
                Some(base),
                DistantScanKey {
                    settings: wider,
                    ..base
                },
                90
            ),
            25
        );
        // Premier appel : premier anneau lointain.
        assert_eq!(next_distant_ring(None, base, 0), 17);
        // Jamais sous `near_radius + 1`.
        assert_eq!(next_distant_ring(Some(base), base, 3), 17);
    }

    #[test]
    fn eviction_gpu_choisit_la_colonne_la_plus_lointaine() {
        let center = (0, 0);
        let cols = vec![
            ((10, 0), false),
            ((-40, 5), true), // distance 40
            ((3, 39), true),  // distance 39
            ((0, 40), true),  // distance 40, clé plus grande → départagée
        ];
        let victim = farthest_gpu_column(center, cols).expect("des colonnes");
        assert_eq!(victim.0, (0, 40));
        assert_eq!(victim.1, 40);
        assert!(victim.2);

        // À distance égale, une colonne chargée n'est évincée qu'en dernier
        // recours (priorité aux colonnes lointaines).
        let cols = vec![((40, 0), false), ((0, 40), true)];
        assert_eq!(
            farthest_gpu_column(center, cols).expect("victime").0,
            (0, 40)
        );
        assert!(farthest_gpu_column(center, std::iter::empty()).is_none());

        // Admission : une candidate strictement plus proche évince la plus
        // lointaine ; à distance égale seule une colonne chargée peut évincer
        // une colonne lointaine ; une candidate plus lointaine est refusée.
        let victim = ((0, 40), 40, true);
        assert!(gpu_candidate_admitted(center, (0, 39), false, victim));
        assert!(!gpu_candidate_admitted(center, (0, 41), false, victim));
        assert!(!gpu_candidate_admitted(center, (40, 0), false, victim));
        assert!(gpu_candidate_admitted(center, (40, 0), true, victim));
        assert!(!gpu_candidate_admitted(
            center,
            (0, 40),
            true,
            ((40, 0), 40, false)
        ));
        assert!(gpu_candidate_admitted(center, (0, 40), false, victim));
    }

    #[test]
    fn eviction_croisee_nettoie_la_bonne_table_pending_et_cache_victime() {
        use crate::world::gen::dimension::Dimension;
        let mut layer = LodLayer::new();
        layer.pending_distant.insert((1, 0), (8, 11));
        layer.pending_loaded.insert((2, 0), (8, 12));
        let worldgen = LodJob {
            key: (1, 0),
            stride: 8,
            revision: 11,
            seed: 42,
            dimension: Dimension::Overworld,
            priority: 100,
            source: LodJobSource::Worldgen,
        };
        layer.forget_pending_job(&worldgen);
        assert!(!layer.pending_distant.contains_key(&(1, 0)));
        assert!(layer.pending_loaded.contains_key(&(2, 0)));
        let loaded = LodJob {
            key: (2, 0),
            stride: 8,
            revision: 12,
            seed: 42,
            dimension: Dimension::Overworld,
            priority: 100,
            source: LodJobSource::Loaded(std::sync::Arc::new(std::sync::Mutex::new(
                crate::world::chunk::Chunk::new(0, 0),
            ))),
        };
        layer.forget_pending_job(&loaded);
        assert!(!layer.pending_loaded.contains_key(&(2, 0)));

        // Le cache de victime est invalidé dès qu'une colonne entre/sort : une
        // éviction acceptée suivie d'un refus utilise la nouvelle plus
        // lointaine, jamais l'ancienne déjà retirée.
        layer.columns.insert((192, 0), test_column((192, 0), 8, true));
        layer.columns.insert((0, -192), test_column((0, -192), 8, true));
        assert!(layer.make_room_for_with_limit((0, 0), (0, 100), false, 2));
        assert!(!layer.columns.contains_key(&(192, 0)));
        // Après insertion de la candidate, la plus lointaine est (0, -192).
        layer.columns.insert((0, 100), test_column((0, 100), 8, true));
        assert!(!layer.make_room_for_with_limit((0, 0), (0, -193), false, 2));
        assert!(layer.columns.contains_key(&(0, -192)));
        assert!(layer.columns.contains_key(&(0, 100)));
        // Un changement de centre recalcule la victime (pas de cache périmé).
        assert!(layer.make_room_for_with_limit((100, 0), (0, 0), false, 2));
        assert!(!layer.columns.contains_key(&(0, -192)));
        assert!(layer.columns.contains_key(&(0, 100)));
    }

    #[test]
    fn plafond_gpu_evince_les_colonnes_lointaines_au_profit_des_proches() {
        let center = (0, 0);
        let mut layer = LodLayer::new();
        // Simule un plafond de 2 colonnes toutes deux très lointaines.
        layer.columns.insert((192, 0), test_column((192, 0), 8, true));
        layer.columns.insert((0, -192), test_column((0, -192), 8, true));
        // Une colonne plus proche est admise et évince la plus lointaine
        // (à distance égale, la clé la plus grande est évincée).
        assert!(layer.make_room_for_with_limit(center, (0, 100), false, 2));
        assert!(!layer.columns.contains_key(&(192, 0)));
        assert!(layer.order_dirty);
        layer.columns.insert((0, 100), test_column((0, 100), 8, true));
        // Une colonne encore plus lointaine est refusée sans éviction.
        assert!(!layer.make_room_for_with_limit(center, (0, -193), false, 2));
        assert!(layer.columns.contains_key(&(0, -192)));
        assert!(layer.columns.contains_key(&(0, 100)));
        // Une colonne chargée à distance égale évince une colonne lointaine.
        let mut layer = LodLayer::new();
        layer.columns.insert((0, 192), test_column((0, 192), 8, true));
        layer.columns.insert((0, -100), test_column((0, -100), 8, true));
        assert!(layer.make_room_for_with_limit(center, (0, -192), true, 2));
        assert!(!layer.columns.contains_key(&(0, 192)));
        layer.columns.insert((0, -192), test_column((0, -192), 8, false));
        assert!(layer.columns.contains_key(&(0, -192)));
        assert!(layer.columns.contains_key(&(0, -100)));
    }
}

impl super::Renderer {
    /// Remplace les paramètres LOD (rayons / activation).
    pub fn set_lod_settings(&mut self, settings: LodSettings) {
        self.lod_layer.set_settings(settings);
    }

    /// Paramètres LOD courants.
    pub fn lod_settings(&self) -> LodSettings {
        self.lod_layer.settings()
    }

    /// Nombre de colonnes LOD dessinées à la dernière frame.
    pub fn lod_drawn_columns(&self) -> usize {
        self.lod_layer.drawn_columns
    }

    /// Colonnes LOD écartées au dernier culling.
    pub fn lod_culled_columns(&self) -> usize {
        self.lod_layer.culled_columns
    }

    /// Triangles LOD dessinés à la dernière frame.
    pub fn lod_drawn_triangles(&self) -> usize {
        self.lod_layer.drawn_triangles
    }

    /// Colonnes LOD actuellement en mémoire GPU.
    pub fn lod_column_count(&self) -> usize {
        self.lod_layer.len()
    }

    /// Nombre de draw calls LOD émis à la dernière frame (1 en multi-draw).
    pub fn lod_draw_calls_last_frame(&self) -> usize {
        self.lod_draws_last_frame
    }

    /// Statistiques de l'arène LOD : `(sommets utilisés, capacité sommets,
    /// indices utilisés, capacité indices, croissances)`.
    pub fn lod_arena_stats(&self) -> (u64, u64, u64, u64, u64) {
        self.lod_layer.arena_stats()
    }

    /// Synchronise les buffers GPU de la couche LOD depuis les chunks déjà
    /// chargés (budget [`LOD_BUILDS_PER_FRAME`] par frame). Appelé en jeu
    /// juste après `sync_chunk_meshes` ; `MC_NO_LOD=1` désactive la couche.
    pub fn sync_lod_meshes(&mut self, world: &World) -> usize {
        if std::env::var("MC_NO_LOD").is_ok() {
            return 0;
        }
        self.lod_layer.sync(
            &self.device,
            &self.queue,
            &self.lod_origins_buffer,
            world,
            self.camera_pos,
            self.render_distance,
            LOD_BUILDS_PER_FRAME,
        )
    }
}
