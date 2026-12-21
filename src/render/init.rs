// render/init.rs - Initialisation GPU, atlas, registre des blocs et ressources
use crate::render::atlas_dynamic::DynamicTextureAtlas;
use crate::render::models::{create_hand_mesh, cube_face_textures, find_full_box};
use crate::world::mesher::GreedyVertex;
use std::sync::Arc;
use std::sync::OnceLock;
use wgpu::util::DeviceExt;

/// Capacité maximale de la table des rectangles d'atlas (index `u16` du
/// sommet). 65 536 entrées × `vec4<f32>` = 1 Mio.
pub(super) const MAX_ATLAS_LAYERS: u64 = 1 << 16;

/// Capacité du storage buffer des origines de section (indexé par
/// `instance_index`). 262 144 sections × `vec4<f32>` = 4 Mio.
pub(super) const MAX_SECTION_ORIGINS: u64 = 1 << 18;

/// Slots d'origines auxiliaires (main = 0, items = 1, réserve = 2..4).
pub(super) const AUX_ORIGIN_SLOTS: u64 = 4;

/// Buffers de métadonnées du vertex 16 o : table d'atlas, origines de section
/// et origines auxiliaires (main/items). Tous en `STORAGE | COPY_DST`.
pub(super) fn create_vertex_metadata_buffers(
    device: &wgpu::Device,
) -> (wgpu::Buffer, wgpu::Buffer, wgpu::Buffer) {
    let make = |label: &str, size: u64| {
        device.create_buffer(&wgpu::BufferDescriptor {
            label: Some(label),
            size,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        })
    };
    (
        make("Atlas Layer Table", MAX_ATLAS_LAYERS * 16),
        make("Section Origins", MAX_SECTION_ORIGINS * 16),
        make("Auxiliary Origins", AUX_ORIGIN_SLOTS * 16),
    )
}

/// Mode de présentation sans VSync retenu au démarrage (le meilleur supporté) :
/// appliqué quand `options.vsync` est OFF (`apply_vsync`).
static NO_VSYNC_MODE: OnceLock<wgpu::PresentMode> = OnceLock::new();

/// Instance WGPU, surface, adapter, device/queue et configuration de surface.
pub(super) async fn create_gpu(
    window: &Arc<winit::window::Window>,
) -> (
    wgpu::Surface<'static>,
    wgpu::Device,
    wgpu::Queue,
    wgpu::SurfaceConfiguration,
    winit::dpi::PhysicalSize<u32>,
    wgpu::TextureFormat,
) {
    let size = window.inner_size();

    // Instance WGPU
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
        backends: wgpu::Backends::PRIMARY,
        ..Default::default()
    });

    // Surface
    let surface = instance
        .create_surface(window.clone())
        .expect("Impossible de créer la surface");

    // Adapter
    let adapter = instance
        .request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            compatible_surface: Some(&surface),
            force_fallback_adapter: false,
        })
        .await
        .expect("Aucun adapter GPU trouvé");

    // Device & Queue. On demande la taille de buffer maximale de l'adapter :
    // l'arène opaque regroupe tous les chunks et dépasse les 256 Mio par défaut
    // dès qu'on précharge une grande distance (32 chunks). Sans cela, wgpu
    // refuse le buffer et le client panique au chargement.
    let adapter_limits = adapter.limits();
    let mut required_features = wgpu::Features::empty();
    if adapter
        .features()
        .contains(wgpu::Features::MULTI_DRAW_INDIRECT)
    {
        required_features |= wgpu::Features::MULTI_DRAW_INDIRECT;
        // Origine de section par draw : `first_instance` non nul dans les
        // arguments indirects. Sans cette feature, on retombe sur des draws
        // indexés classiques (mêmes origines via la plage d'instances).
        if adapter
            .features()
            .contains(wgpu::Features::INDIRECT_FIRST_INSTANCE)
        {
            required_features |= wgpu::Features::INDIRECT_FIRST_INSTANCE;
        }
    }
    if std::env::var("MC_GPU_TIMER").is_ok()
        && adapter
            .features()
            .contains(wgpu::Features::TIMESTAMP_QUERY_INSIDE_ENCODERS)
    {
        required_features |=
            wgpu::Features::TIMESTAMP_QUERY | wgpu::Features::TIMESTAMP_QUERY_INSIDE_ENCODERS;
    }
    let mut required_limits = wgpu::Limits::default();
    required_limits.max_buffer_size = adapter_limits.max_buffer_size;
    let gpu_info = adapter.get_info();
    crate::render::set_gpu_name(gpu_info.name.clone());
    crate::vlog!(
        "[GPU] {:?} — max_buffer_size={} Mio",
        gpu_info.name,
        adapter_limits.max_buffer_size / (1024 * 1024)
    );
    let (device, queue) = adapter
        .request_device(
            &wgpu::DeviceDescriptor {
                label: Some("Device"),
                // Aucune feature requise : le contour utilise `LineList`
                // (`PolygonMode::Fill`), donc `POLYGON_MODE_LINE` n'est pas
                // nécessaire — démarrage possible sur tout adapter wgpu.
                required_features,
                required_limits,
            },
            None,
        )
        .await
        .expect("Impossible de créer le device");

    // Configuration surface - mode sans VSync pour FPS illimités
    let surface_caps = surface.get_capabilities(&adapter);
    let surface_format = surface_caps
        .formats
        .iter()
        .find(|f| f.is_srgb())
        .copied()
        .unwrap_or(surface_caps.formats[0]);

    // Choisir le meilleur mode de présentation sans VSync
    let present_mode = if surface_caps
        .present_modes
        .contains(&wgpu::PresentMode::AutoNoVsync)
    {
        wgpu::PresentMode::AutoNoVsync
    } else if surface_caps
        .present_modes
        .contains(&wgpu::PresentMode::Immediate)
    {
        wgpu::PresentMode::Immediate
    } else {
        wgpu::PresentMode::Fifo
    };
    // Mémorisé pour `apply_vsync` (options.vsync OFF → ce mode).
    let _ = NO_VSYNC_MODE.set(present_mode);

    let config = wgpu::SurfaceConfiguration {
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
        format: surface_format,
        width: size.width,
        height: size.height,
        present_mode,
        alpha_mode: surface_caps.alpha_modes[0],
        view_formats: vec![],
        desired_maximum_frame_latency: 1,
    };
    surface.configure(&device, &config);

    (surface, device, queue, config, size, surface_format)
}

/// Mode de présentation voulu par `options.vsync` : `Fifo` (synchronisé à
/// l'écran) si ON, sinon le mode sans VSync retenu au démarrage.
fn desired_present_mode(vsync: bool, no_vsync: wgpu::PresentMode) -> wgpu::PresentMode {
    if vsync {
        wgpu::PresentMode::Fifo
    } else {
        no_vsync
    }
}

/// Applique l'option VSync à la surface : ne reconfigure le device que si le
/// mode change (appelé à chaque frame par `App::apply_options`).
pub fn apply_vsync(renderer: &mut super::Renderer, vsync: bool) {
    let no_vsync = NO_VSYNC_MODE
        .get()
        .copied()
        .unwrap_or(wgpu::PresentMode::Fifo);
    let desired = desired_present_mode(vsync, no_vsync);
    if renderer.config.present_mode != desired {
        renderer.config.present_mode = desired;
        renderer
            .surface
            .configure(&renderer.device, &renderer.config);
    }
}

/// Bind group layout (atlas + uniform) et pipeline layout principal.
pub(super) fn create_layouts(
    device: &wgpu::Device,
) -> (
    wgpu::BindGroupLayout,
    wgpu::BindGroupLayout,
    wgpu::PipelineLayout,
) {
    // Bind Group Layout pour l'atlas + uniforms
    let bind_group_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("Atlas Bind Group Layout"),
        entries: &[
            wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    multisampled: false,
                    view_dimension: wgpu::TextureViewDimension::D2,
                    sample_type: wgpu::TextureSampleType::Float { filterable: true },
                },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 1,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 2,
                visibility: wgpu::ShaderStages::VERTEX | wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            },
            // Table des rectangles d'atlas (vertex) : indexée par `layer`.
            wgpu::BindGroupLayoutEntry {
                binding: 3,
                visibility: wgpu::ShaderStages::VERTEX,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Storage { read_only: true },
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            },
            // Origines de section (vertex) : indexées par `instance_index`.
            wgpu::BindGroupLayoutEntry {
                binding: 4,
                visibility: wgpu::ShaderStages::VERTEX,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Storage { read_only: true },
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            },
        ],
    });

    // Lightmap Vanilla (`LightTexture`) : groupe 1, texture 16×16 + sampler.
    // Déclarée par les shaders monde/entités/block entities (`@group(1)`).
    let lightmap_bind_group_layout =
        device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("Lightmap Bind Group Layout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        multisampled: false,
                        view_dimension: wgpu::TextureViewDimension::D2,
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });

    // Pipeline Layout
    let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("Pipeline Layout"),
        bind_group_layouts: &[&bind_group_layout, &lightmap_bind_group_layout],
        push_constant_ranges: &[],
    });

    (bind_group_layout, lightmap_bind_group_layout, pipeline_layout)
}

/// Buffers du modèle de joueur (3ème personne) : géométrie au repos
/// (`PlayerRenderData::default`), réécrite chaque frame par
/// `Renderer::set_player_pose` (usage `COPY_DST`). Les indices sont constants
/// (même topologie quelle que soit la pose).
pub(super) fn create_player_resources(device: &wgpu::Device) -> (wgpu::Buffer, wgpu::Buffer, u32) {
    use crate::render::models::{player_vertices, PlayerRenderData};
    let (player_verts, player_idxs) = player_vertices(&PlayerRenderData::default());
    let player_vertex_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("Player Vertex Buffer"),
        contents: bytemuck::cast_slice(&player_verts),
        usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
    });
    let player_index_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("Player Index Buffer"),
        contents: bytemuck::cast_slice(&player_idxs),
        usage: wgpu::BufferUsages::INDEX | wgpu::BufferUsages::COPY_DST,
    });
    let player_index_count = player_idxs.len() as u32;

    (
        player_vertex_buffer,
        player_index_buffer,
        player_index_count,
    )
}

/// Buffers initiaux du bloc tenu en main (vue 1ère personne).
pub(super) fn create_hand_resources(device: &wgpu::Device) -> (wgpu::Buffer, wgpu::Buffer, u32) {
    let (hand_verts, hand_idxs) = create_hand_mesh(1);
    let hand_vertex_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("Hand Vertex Buffer"),
        contents: bytemuck::cast_slice(&hand_verts),
        usage: wgpu::BufferUsages::VERTEX,
    });
    let hand_index_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("Hand Index Buffer"),
        contents: bytemuck::cast_slice(&hand_idxs),
        usage: wgpu::BufferUsages::INDEX,
    });
    // Aucun bloc n'est tenu au démarrage : le mesh de démonstration ne doit
    // jamais être dessiné (`hand_index_count == 0`). `set_hand`/`set_hand_item`
    // remplacent les buffers dès qu'une pile est réellement en main.
    let hand_index_count = 0;

    (hand_vertex_buffer, hand_index_buffer, hand_index_count)
}

/// Registre universel des blocs : blockstates → modèles, atlas et teintes.
pub(super) fn setup_registry(atlas: &DynamicTextureAtlas) {
    // ===== Registre universel des blocs (IDs officiels Prismarine) =====
    // Pour chaque bloc : résout son blockstate → modèle, classifie (cube plein /
    // modèle / air), extrait les textures d'atlas et construit la teinte biome.
    {
        use crate::render::atlas_dynamic::UvRect;
        use crate::world::{block_model, mesher};
        let fallback = UvRect::new(0, 0, 16, 16, 4096, 4096);
        let lookup = |n: &str| atlas.entries.get(n).map(|e| e.uv).unwrap_or(fallback);

        let count = crate::minecraft_data::block_count() as u16;
        let mut faces: std::collections::HashMap<u16, [UvRect; 3]> =
            std::collections::HashMap::new();
        let mut models: std::collections::HashMap<u16, block_model::ResolvedModel> =
            std::collections::HashMap::new();
        let mut render_map: std::collections::HashMap<u16, crate::registry::Render> =
            std::collections::HashMap::new();
        let (mut n_cube, mut n_model, mut n_air) = (0u32, 0u32, 0u32);

        const WHITE: [f32; 3] = [1.0, 1.0, 1.0];
        // `GrassColor.getDefaultColor()` = 0x91BD59 (plaines à 0.5/1.0), même
        // convention [0,1] que `biome_color::color_tint`.
        const GREEN: [f32; 3] = [
            0x91 as f32 / 255.0,
            0xBD as f32 / 255.0,
            0x59 as f32 / 255.0,
        ];
        const LILY_PAD: [f32; 3] = [0.125, 0.5, 0.188]; // 0x208030 (Vanilla)
                                                        // Teintes de **repli** : le mesher applique la couleur du biome de la
                                                        // colonne quand elle est résolue (`mesher::biome_color`) ; sans biome
                                                        // (ou pour les icônes d'inventaire), on garde ces valeurs fixes.
        let tint_for = |name: &str| -> [[f32; 3]; 3] {
            if name == "grass_block" {
                return [GREEN, WHITE, WHITE];
            }
            if name == "lily_pad" {
                return [LILY_PAD; 3];
            }
            // Groupes teintés Vanilla (`BlockColors.createDefault`) : herbe
            // (herbe haute, fougères, canne, pétales) et feuillage teinté
            // (chêne, jungle, acacia, chêne noir, palétuvier, lianes, sapin,
            // bouleau). Les autres feuilles (azalée, cerisier) ont une texture
            // déjà colorée : pas de teinte.
            let grass_group = matches!(
                name,
                "grass"
                    | "fern"
                    | "tall_grass"
                    | "large_fern"
                    | "potted_fern"
                    | "sugar_cane"
                    | "pink_petals"
            );
            // `BlockColors.createDefault` : feuillage biome (chêne, jungle,
            // acacia, chêne noir, palétuvier, lianes) ; sapin et bouleau ont
            // une couleur fixe (`Evergreen`/`Birch`).
            let foliage_group = matches!(
                name,
                "oak_leaves"
                    | "jungle_leaves"
                    | "acacia_leaves"
                    | "dark_oak_leaves"
                    | "mangrove_leaves"
                    | "vine"
            );
            if grass_group || foliage_group {
                return [GREEN; 3];
            }
            if name == "spruce_leaves" {
                return [crate::world::mesher::biome_color::color_tint(
                    crate::world::mesher::biome_color::EVERGREEN_FOLIAGE_COLOR,
                ); 3];
            }
            if name == "birch_leaves" {
                return [crate::world::mesher::biome_color::color_tint(
                    crate::world::mesher::biome_color::BIRCH_FOLIAGE_COLOR,
                ); 3];
            }
            [WHITE; 3]
        };

        for id in 0..count {
            let name = match crate::minecraft_data::block_by_id(id) {
                Some(b) => b.name.clone(),
                None => continue,
            };
            if name == "air" {
                render_map.insert(
                    id,
                    crate::registry::Render {
                        kind: crate::registry::Kind::Air,
                        full_cube: false,
                        opaque: false,
                        transparent: false,
                        tint: [WHITE; 3],
                        icon: String::new(),
                    },
                );
                n_air += 1;
                continue;
            }
            let fluid = matches!(name.as_str(), "water" | "lava");
            let cutout = name.ends_with("_leaves")
                || name.contains("glass")
                || name == "grass"
                || name == "fern";

            // Résoudre le modèle via le blockstate
            let model_name =
                block_model::default_model(&name).or_else(|| Some(format!("block/{}", name)));
            let resolved = model_name
                .as_deref()
                .and_then(block_model::load_block_model);
            // Blocs rendus par un **BlockEntityRenderer** en Vanilla (coffre,
            // lit, shulker, panneau, bannière, crâne, conduit, pot décoré) :
            // leurs JSON n'ont pas d'`elements` — la géométrie vient de la
            // table de code (MCP-Reborn) pour l'état par défaut.
            let resolved = match resolved {
                Some(m) if !m.boxes.is_empty() => Some(m),
                other => {
                    let props: Vec<(String, String)> = crate::minecraft_data::id_by_name(&name)
                        .map(crate::world::block::default_state)
                        .map(|s| crate::world::block::state_properties(s).to_vec())
                        .unwrap_or_default();
                    block_model::code_model(&name, &props).or(other)
                }
            };

            match resolved {
                Some(m) if find_full_box(&m).is_some() => {
                    // Cube plein : on prend la boîte pleine (ignore les overlays)
                    let fb = find_full_box(&m).unwrap();
                    let (top, side, bottom) = cube_face_textures(fb);
                    faces.insert(id, [lookup(&top), lookup(&side), lookup(&bottom)]);
                    render_map.insert(
                        id,
                        crate::registry::Render {
                            kind: crate::registry::Kind::Cube,
                            full_cube: true,
                            opaque: !cutout && !fluid,
                            transparent: fluid,
                            tint: tint_for(&name),
                            icon: top,
                        },
                    );
                    n_cube += 1;
                }
                Some(m) if m.boxes.is_empty() && fluid => {
                    // Fluide à modèle « texture seule » (water/lava) : Vanilla le rend
                    // comme un cube plein translucide (textures still en haut/bas,
                    // flow sur les côtés) — sans cette branche, les océans étaient
                    // invisibles (le modèle n'a aucun élément).
                    let still_name = format!("minecraft_textures_block_{}_still", name);
                    let flow_name = format!("minecraft_textures_block_{}_flow", name);
                    let still = lookup(&still_name);
                    let flow = lookup(&flow_name);
                    faces.insert(id, [still, flow, still]);
                    render_map.insert(
                        id,
                        crate::registry::Render {
                            kind: crate::registry::Kind::Cube,
                            full_cube: true,
                            opaque: false,
                            transparent: true,
                            tint: tint_for(&name),
                            icon: still_name,
                        },
                    );
                    n_cube += 1;
                }
                Some(m) => {
                    let icon = m
                        .boxes
                        .iter()
                        .flat_map(|b| b.faces.iter())
                        .next()
                        .map(|f| f.texture.clone())
                        .unwrap_or_else(|| format!("minecraft_textures_block_{}", name));
                    models.insert(id, m);
                    render_map.insert(
                        id,
                        crate::registry::Render {
                            kind: crate::registry::Kind::Model,
                            full_cube: false,
                            opaque: false,
                            transparent: fluid,
                            tint: tint_for(&name),
                            icon,
                        },
                    );
                    n_model += 1;
                }
                None => {
                    // Pas de modèle : fallback cube avec la texture block/<nom> si dispo
                    let tex = format!("minecraft_textures_block_{}", name);
                    if atlas.entries.contains_key(&tex) {
                        let uv = lookup(&tex);
                        faces.insert(id, [uv, uv, uv]);
                        render_map.insert(
                            id,
                            crate::registry::Render {
                                kind: crate::registry::Kind::Cube,
                                full_cube: true,
                                opaque: !cutout && !fluid,
                                transparent: fluid,
                                tint: tint_for(&name),
                                icon: tex,
                            },
                        );
                        n_cube += 1;
                    } else {
                        n_air += 1;
                    }
                }
            }
        }

        mesher::set_block_atlas(mesher::BlockAtlas { faces });
        block_model::set_block_models(models);
        crate::registry::set_registry(render_map);

        if std::env::var("MC_STATS").is_ok() {
            eprintln!(
                "[REGISTRY] {} blocs : {} cubes, {} modèles, {} air/sans modèle",
                count, n_cube, n_model, n_air
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// VSync ON → `Fifo` ; OFF → le mode sans VSync choisi au démarrage
    /// (`AutoNoVsync` ou `Immediate` selon la surface).
    #[test]
    fn vsync_choisit_fifo_ou_sans_vsync() {
        assert_eq!(
            desired_present_mode(true, wgpu::PresentMode::Immediate),
            wgpu::PresentMode::Fifo
        );
        assert_eq!(
            desired_present_mode(true, wgpu::PresentMode::AutoNoVsync),
            wgpu::PresentMode::Fifo
        );
        assert_eq!(
            desired_present_mode(false, wgpu::PresentMode::Immediate),
            wgpu::PresentMode::Immediate
        );
        assert_eq!(
            desired_present_mode(false, wgpu::PresentMode::AutoNoVsync),
            wgpu::PresentMode::AutoNoVsync
        );
    }
}
