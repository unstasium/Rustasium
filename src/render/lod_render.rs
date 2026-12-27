// render/lod_render.rs — Couche GPU de rendu lointain (LOD).
//
// Consomme `world::lod` (sélection de résolution, maillage grossier et cache)
// et branche le rendu wgpu :
//   · buffer vertex `LodVertex` compact (16 o : position f32×3 + couleur RGB
//     unorm8×3 + lumière packée dans l'alpha unorm8) et buffer d'index u32 par
//     colonne, créés à la demande ;
//   · sélection des colonnes chargées au-delà de la distance de rendu pleine
//     résolution (`LodSettings`, `near_radius` élargi à `render_distance`
//     pour ne jamais recouvrir les chunks pleine résolution) ;
//   · budget de constructions par frame (évite les hoquets lors d'un
//     déplacement rapide), élagage des colonnes déchargées ou hors rayon ;
//   · culling frustum + brouillard, puis dessin d'un `draw_indexed` par
//     colonne avec `instance = index de la colonne` (origines compactées dans
//     un buffer storage mis à jour seulement quand la liste change).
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
//   · seules les colonnes **lointaines** sont déportées sur les workers ; les
//     colonnes de chunks chargés sont extraites sur le thread principal
//     (`World::build_lod_column`, verrou du chunk) ;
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
//     anneaux les plus proches sont prioritaires).

use std::collections::{HashMap, VecDeque};

use wgpu::util::DeviceExt;

use crate::render::draw::Frustum;
use crate::world::lod::{LodMesh, LodSettings, LodStore, LodVertex};
use crate::world::lod_worker::{
    DistantLodWorkers, LodJob, SubmitOutcome, DEFAULT_LOD_WORKERS,
    DEFAULT_MAX_LOD_IN_FLIGHT,
};
use crate::world::world::{ChunkKey, World};

/// Source WGSL de la couche LOD (validée par `shader_validation.rs`).
pub const LOD_WGSL: &str = include_str!("lod.wgsl");

/// Nombre maximal de colonnes LOD simultanément dessinées (capacité du buffer
/// d'origines : 8192 × 16 o = 128 Kio).
pub const MAX_LOD_COLUMNS: usize = 8192;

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

/// Buffers GPU d'une colonne LOD non vide.
pub struct LodBuffers {
    pub vertex_buffer: wgpu::Buffer,
    pub index_buffer: wgpu::Buffer,
    pub index_count: u32,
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
    pub buffers: Option<LodBuffers>,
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
    columns: HashMap<ChunkKey, LodColumn>,
    /// Ordre stable des colonnes (clés triées), utilisé pour indexer le
    /// buffer d'origines et la liste de visibilité.
    order: Vec<ChunkKey>,
    order_dirty: bool,
    origins: Vec<[f32; 4]>,
    origins_dirty: bool,
    visible: Vec<usize>,
    /// Prochain anneau de Chebyshev à compléter en colonnes lointaines.
    distant_ring: i32,
    /// Dernier centre utilisé pour le balayage lointain (réinitialise
    /// `distant_ring` après un déplacement important).
    distant_center: Option<ChunkKey>,
    /// Cache CPU borné des meshes lointains (LRU) : un mesh généré par les
    /// workers y reste après élagage GPU et évite toute régénération.
    store: LodStore,
    /// Pool de workers de génération lointaine, créé au premier besoin.
    distant_workers: Option<DistantLodWorkers>,
    /// Tâches lointaines en vol : clé → `(stride, révision)`.
    pending_distant: HashMap<ChunkKey, (u8, u64)>,
    /// Clés dont le mesh est prêt dans `store` et attend son téléversement.
    ready_distant: VecDeque<ChunkKey>,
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
            columns: HashMap::new(),
            order: Vec::new(),
            order_dirty: false,
            origins: Vec::new(),
            origins_dirty: false,
            visible: Vec::new(),
            distant_ring: 0,
            distant_center: None,
            store: LodStore::default(),
            distant_workers: None,
            pending_distant: HashMap::new(),
            ready_distant: VecDeque::new(),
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

        /// Colonne à l'index de l'ordre stable (correspond à `instance_index`).
    pub fn column_at(&self, order_index: usize) -> Option<&LodColumn> {
        let key = self.order.get(order_index)?;
        self.columns.get(key)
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
        let settings = effective_settings(self.settings, render_distance);
        let center = (
            (camera_pos[0].floor() as i32).div_euclid(16),
            (camera_pos[2].floor() as i32).div_euclid(16),
        );

        let center_changed = self.distant_center != Some(center);
        // Déplacement important (téléportation) : repartir du début des
        // anneaux lointains pour combler d'abord la nouvelle zone proche.
        if let Some(prev) = self.distant_center {
            let jump = (prev.0 - center.0).abs().max((prev.1 - center.1).abs());
            if jump > 2 {
                self.distant_ring = settings.near_radius + 1;
            }
        }
        self.distant_center = Some(center);
        if self.distant_ring <= settings.near_radius {
            self.distant_ring = settings.near_radius + 1;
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
                    self.columns.remove(&key);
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
            let candidate_count = candidates.len();
            let take = budget.min(candidate_count);
            for &(_, key, stride, revision) in &candidates[..take] {
                if self.columns.len() >= MAX_LOD_COLUMNS && !self.columns.contains_key(&key) {
                    self.loaded_scan_pending = true;
                    break;
                }
                let Some(mesh) = world.build_lod_column(key, stride, revision) else {
                    continue;
                };
                let column = upload_column(device, key, &mesh);
                if let Some(buffers) = &column.buffers {
                    self.uploaded_bytes += (mesh.vertices.len()
                        * std::mem::size_of::<LodVertex>()
                        + mesh.indices.len() * std::mem::size_of::<u32>())
                        as u64;
                    self.uploaded_columns += 1;
                    let _ = buffers;
                }
                self.columns.insert(key, column);
                self.order_dirty = true;
                built += 1;
            }
            if candidate_count > take {
                self.loaded_scan_pending = true;
            }
            self.candidates_scratch = candidates;
        }

        // Colonnes lointaines : la génération worldgen est déportée sur les
        // workers (`world::lod_worker`) ; le thread principal ne fait que
        // soumettre les anneaux proches et téléverser les meshes prêts.
        let seed = world.generator.seed();
        let dimension = world.dimension;
        self.store.set_budget(settings.memory_budget_bytes);
        self.store.prune_outside(center, settings.max_radius);
        self.ready_distant
            .retain(|&key| settings.enabled && settings.stride_for_key(center, key).is_some());

        // Annulation / repriorisation des tâches encore en file : une tâche
        // devenue obsolète (hors rayon, stride/graine/dimension/révision
        // changés, chunk chargé) est retirée avant d'être calculée ; les
        // priorités restantes suivent le nouveau centre.
        let mut cancelled_jobs = Vec::new();
        if let Some(workers) = self.distant_workers.as_mut() {
            let job_still_needed = |job: &LodJob| {
                settings.enabled
                    && job.seed == seed
                    && job.dimension == dimension
                    && job.revision == distant_revision(seed, dimension, job.stride)
                    && settings.stride_for_key(center, job.key) == Some(job.stride)
                    && !world.chunks.contains_key(&job.key)
            };
            cancelled_jobs = workers.cancel_queued(job_still_needed);
            // Les tâches déjà calculées par un worker reçoivent le même
            // signal coopératif : elles s'arrêtent au prochain point de
            // contrôle au lieu de finir un calcul devenu inutile.
            workers.cancel_running(job_still_needed);
            if center_changed {
                workers.reprioritize_queued(|job| distant_job_priority(center, job.key));
            }
        }
        for job in cancelled_jobs {
            self.pending_distant.remove(&job.key);
        }

        // 1. Résultats des workers → cache CPU borné (aucun blocage).
        let drained = match self.distant_workers.as_mut() {
            Some(workers) => workers.drain_ready(DEFAULT_MAX_LOD_IN_FLIGHT),
            None => Vec::new(),
        };
        for result in drained {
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
            if self.store.insert(key, result.revision, mesh)
                && !self.ready_distant.contains(&key)
            {
                self.ready_distant.push_back(key);
            }
        }

        // 2. Téléversement GPU des colonnes prêtes, dans le budget par frame.
        let mut remaining = budget.saturating_sub(built);
        while remaining > 0 {
            let Some(key) = self.ready_distant.pop_front() else {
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
            if self.columns.len() >= MAX_LOD_COLUMNS {
                self.ready_distant.push_front(key);
                break;
            }
            let revision = distant_revision(seed, dimension, stride);
            let Some(mesh) = self.store.get(key, revision) else {
                continue; // évincé faute de budget mémoire : sera redemandé
            };
            let mut column = upload_column(device, key, &mesh);
            if let Some(buffers) = &column.buffers {
                self.uploaded_bytes += (mesh.vertices.len() * std::mem::size_of::<LodVertex>()
                    + mesh.indices.len() * std::mem::size_of::<u32>())
                    as u64;
                self.uploaded_columns += 1;
                let _ = buffers;
            }
            column.distant = true;
            self.columns.insert(key, column);
            self.order_dirty = true;
            self.distant_built += 1;
            built += 1;
            remaining -= 1;
        }

        // 3. Soumission des anneaux lointains (du plus proche au plus loin),
        // sans générer de chunk complet ni bloquer le thread principal.
        if settings.enabled && self.columns.len() < MAX_LOD_COLUMNS {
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
                    if self.ready_distant.contains(&key) {
                        continue; // mesh prêt, en attente de téléversement
                    }
                    if self.store.get(key, revision).is_some() {
                        self.ready_distant.push_back(key);
                        continue;
                    }
                    if self.columns.len() + self.pending_distant.len() >= MAX_LOD_COLUMNS {
                        ring_complete = false;
                        break;
                    }
                    let workers = self
                        .distant_workers
                        .get_or_insert_with(|| DistantLodWorkers::new(DEFAULT_LOD_WORKERS));
                    let job = LodJob {
                        key,
                        stride,
                        revision,
                        seed,
                        dimension,
                        priority: distant_job_priority(center, key),
                    };
                    match workers.submit_prioritized(job, DEFAULT_MAX_LOD_IN_FLIGHT) {
                        SubmitOutcome::Accepted => {
                            self.pending_distant.insert(key, (stride, revision));
                        }
                        SubmitOutcome::Replaced(old) => {
                            self.pending_distant.remove(&old.key);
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

/// Crée les buffers GPU d'une colonne LOD (vide → aucun buffer).
pub fn upload_column(device: &wgpu::Device, key: ChunkKey, mesh: &LodMesh) -> LodColumn {
    let buffers = if mesh.is_empty() {
        None
    } else {
        let vertex_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("LOD Vertex Buffer"),
            contents: bytemuck::cast_slice(&mesh.vertices),
            usage: wgpu::BufferUsages::VERTEX,
        });
        let index_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("LOD Index Buffer"),
            contents: bytemuck::cast_slice(&mesh.indices),
            usage: wgpu::BufferUsages::INDEX,
        });
        Some(LodBuffers {
            vertex_buffer,
            index_buffer,
            index_count: mesh.indices.len() as u32,
        })
    };
    LodColumn {
        key,
        revision: mesh.revision,
        stride: mesh.stride,
        min_y: mesh.min_y,
        max_y: mesh.max_y,
        distant: false,
        buffers,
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
