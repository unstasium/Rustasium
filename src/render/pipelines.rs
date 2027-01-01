// render/pipelines.rs - Création des shaders et pipelines WGPU
use crate::world::mesher::GreedyVertex;
use wgpu::util::DeviceExt;

/// Crée les 5 shaders (chunks, crosshair, outline, joueur, overlay de minage).
pub(super) fn create_shaders(
    device: &wgpu::Device,
) -> (
    wgpu::ShaderModule,
    wgpu::ShaderModule,
    wgpu::ShaderModule,
    wgpu::ShaderModule,
    wgpu::ShaderModule,
) {
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("Chunk Shader"),
        source: wgpu::ShaderSource::Wgsl(include_str!("../shader.wgsl").into()),
    });

    let crosshair_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("Crosshair Shader"),
        source: wgpu::ShaderSource::Wgsl(include_str!("../crosshair.wgsl").into()),
    });

    let outline_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("Outline Shader"),
        source: wgpu::ShaderSource::Wgsl(include_str!("../outline.wgsl").into()),
    });

    let player_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("Player Shader"),
        source: wgpu::ShaderSource::Wgsl(include_str!("../player.wgsl").into()),
    });

    let destroy_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("Destroy Shader"),
        source: wgpu::ShaderSource::Wgsl(include_str!("../destroy.wgsl").into()),
    });

    (
        shader,
        crosshair_shader,
        outline_shader,
        player_shader,
        destroy_shader,
    )
}

/// Pipelines des chunks : opaque, transparent (eau/verre) et panorama.
pub(super) fn create_chunk_pipelines(
    device: &wgpu::Device,
    pipeline_layout: &wgpu::PipelineLayout,
    format: wgpu::TextureFormat,
    shader: &wgpu::ShaderModule,
) -> (
    wgpu::RenderPipeline,
    wgpu::RenderPipeline,
    wgpu::RenderPipeline,
) {
    let render_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("Chunk Render Pipeline (Opaque)"),
        layout: Some(pipeline_layout),
        vertex: wgpu::VertexState {
            module: &shader,
            entry_point: "vs_main",
            buffers: &[GreedyVertex::desc()],
            compilation_options: Default::default(),
        },
        fragment: Some(wgpu::FragmentState {
            module: &shader,
            entry_point: "fs_main",
            targets: &[Some(wgpu::ColorTargetState {
                format: format,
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
    });

    // Chunk Render Pipeline (Transparent) - Alpha blending, no depth write
    let transparent_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("Chunk Render Pipeline (Transparent)"),
        layout: Some(pipeline_layout),
        vertex: wgpu::VertexState {
            module: &shader,
            entry_point: "vs_main",
            buffers: &[GreedyVertex::desc()],
            compilation_options: Default::default(),
        },
        fragment: Some(wgpu::FragmentState {
            module: &shader,
            entry_point: "fs_main",
            targets: &[Some(wgpu::ColorTargetState {
                format: format,
                blend: Some(wgpu::BlendState::ALPHA_BLENDING),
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
            depth_write_enabled: false, // Pas d'écriture de profondeur pour la transparence
            depth_compare: wgpu::CompareFunction::LessEqual,
            stencil: wgpu::StencilState::default(),
            bias: wgpu::DepthBiasState::default(),
        }),
        multisample: wgpu::MultisampleState::default(),
        multiview: None,
    });

    // Panorama Pipeline (fond du menu principal ; pas de culling, cube vu de l'intérieur)
    let panorama_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("Panorama Pipeline"),
        layout: Some(pipeline_layout),
        vertex: wgpu::VertexState {
            module: &shader,
            entry_point: "vs_main",
            buffers: &[GreedyVertex::desc()],
            compilation_options: Default::default(),
        },
        fragment: Some(wgpu::FragmentState {
            module: &shader,
            entry_point: "fs_main",
            targets: &[Some(wgpu::ColorTargetState {
                format: format,
                blend: Some(wgpu::BlendState::REPLACE),
                write_mask: wgpu::ColorWrites::ALL,
            })],
            compilation_options: Default::default(),
        }),
        primitive: wgpu::PrimitiveState {
            topology: wgpu::PrimitiveTopology::TriangleList,
            strip_index_format: None,
            front_face: wgpu::FrontFace::Ccw,
            cull_mode: None,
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
    });

    (render_pipeline, transparent_pipeline, panorama_pipeline)
}

/// Pipeline + vertex buffer du crosshair (2D, sans depth).
pub(super) fn create_crosshair_resources(
    device: &wgpu::Device,
    shader: &wgpu::ShaderModule,
    format: wgpu::TextureFormat,
) -> (wgpu::RenderPipeline, wgpu::Buffer) {
    let crosshair_pipeline_layout =
        device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("Crosshair Pipeline Layout"),
            bind_group_layouts: &[],
            push_constant_ranges: &[],
        });

    let crosshair_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("Crosshair Pipeline"),
        layout: Some(&crosshair_pipeline_layout),
        vertex: wgpu::VertexState {
            module: shader,
            entry_point: "vs_main",
            buffers: &[wgpu::VertexBufferLayout {
                array_stride: std::mem::size_of::<[f32; 2]>() as wgpu::BufferAddress,
                step_mode: wgpu::VertexStepMode::Vertex,
                attributes: &[wgpu::VertexAttribute {
                    offset: 0,
                    shader_location: 0,
                    format: wgpu::VertexFormat::Float32x2,
                }],
            }],
            compilation_options: Default::default(),
        },
        fragment: Some(wgpu::FragmentState {
            module: shader,
            entry_point: "fs_main",
            targets: &[Some(wgpu::ColorTargetState {
                format: format,
                blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                write_mask: wgpu::ColorWrites::ALL,
            })],
            compilation_options: Default::default(),
        }),
        primitive: wgpu::PrimitiveState {
            topology: wgpu::PrimitiveTopology::TriangleList,
            strip_index_format: None,
            front_face: wgpu::FrontFace::Ccw,
            cull_mode: None,
            polygon_mode: wgpu::PolygonMode::Fill,
            unclipped_depth: false,
            conservative: false,
        },
        depth_stencil: None,
        multisample: wgpu::MultisampleState::default(),
        multiview: None,
    });

    // Crosshair vertex buffer : 12 sommets (2 quads, barre horizontale +
    // barre verticale). La géométrie réelle dépend de la taille de l'écran et
    // de l'échelle GUI ; elle est réécrite chaque frame par `passes::render`
    // (`crosshair_vertices`), le buffer n'étant qu'un emplacement réservé.
    let crosshair_vertices = crosshair_vertices(1280.0, 720.0, 3.0);
    let crosshair_vertex_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("Crosshair Vertex Buffer"),
        contents: bytemuck::cast_slice(&crosshair_vertices),
        usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
    });

    (crosshair_pipeline, crosshair_vertex_buffer)
}

/// Taille du plus Vanilla en **pixels GUI** (`Gui.renderCrosshair` : les deux
/// branches du viseur couvrent 9×9 pixels GUI, épaisseur 1 pixel).
pub(super) const CROSSHAIR_SIZE_GUI: f32 = 9.0;
/// Épaisseur d'une branche, en pixels GUI.
pub(super) const CROSSHAIR_THICKNESS_GUI: f32 = 1.0;
/// Nombre de sommets dessinés (2 quads = 12 sommets).
pub(super) const CROSSHAIR_VERTEX_COUNT: u32 = 12;

/// Sommets NDC du viseur Vanilla : une barre horizontale de 9×1 pixels GUI et
/// une barre verticale de 1×9, centrées sur l'écran. `gui_scale` convertit les
/// pixels GUI en pixels physiques (`Options.guiScale`), comme
/// `GuiGraphics.pose().scale(guiScale, guiScale, 1)` côté Vanilla.
///
/// Les coordonnées sont arrondies au pixel physique après mise à l'échelle :
/// le viseur reste net (pas de demi-pixel flou) à toutes les échelles.
pub(super) fn crosshair_vertices(
    screen_w: f32,
    screen_h: f32,
    gui_scale: f32,
) -> [[f32; 2]; CROSSHAIR_VERTEX_COUNT as usize] {
    let scale = gui_scale.max(1.0);
    let span = (CROSSHAIR_SIZE_GUI * scale).max(1.0).round();
    let arm = (CROSSHAIR_THICKNESS_GUI * scale).max(1.0).round();
    let sw = screen_w.max(1.0);
    let sh = screen_h.max(1.0);

    // Centre en pixels physiques, aligné sur le pixel (Vanilla centre le quad
    // avec `(screenWidth - 15) / 2` en coordonnées GUI entières).
    let cx = (sw * 0.5).round();
    let cy = (sh * 0.5).round();

    // Rectangle écran (origine haut-gauche) → 2 triangles NDC.
    let rect = |x: f32, y: f32, w: f32, h: f32| -> [[f32; 2]; 6] {
        let to_ndc = |px: f32, py: f32| -> [f32; 2] { [px / sw * 2.0 - 1.0, 1.0 - py / sh * 2.0] };
        let (x0, y0, x1, y1) = (x, y, x + w, y + h);
        let (a, b, c, d) = (
            to_ndc(x0, y0),
            to_ndc(x1, y0),
            to_ndc(x1, y1),
            to_ndc(x0, y1),
        );
        [a, b, c, a, c, d]
    };

    // Barre horizontale (9×1) puis verticale (1×9). Les deux quads se
    // chevauchent au centre : avec un blending alpha blanc, cela reste blanc.
    let horizontal = rect(
        (cx - span * 0.5).round(),
        (cy - arm * 0.5).round(),
        span,
        arm,
    );
    let vertical = rect(
        (cx - arm * 0.5).round(),
        (cy - span * 0.5).round(),
        arm,
        span,
    );

    let mut out = [[0.0f32; 2]; CROSSHAIR_VERTEX_COUNT as usize];
    out[..6].copy_from_slice(&horizontal);
    out[6..].copy_from_slice(&vertical);
    out
}

/// Capacité initiale (en sommets) du vertex buffer du contour : assez large
/// pour 5 boîtes (escalier 3 boîtes = 72, clôture 3 boîtes…) ; agrandi à la
/// volée par `Renderer::sync_outline_geometry` si une shape en demande plus.
pub(super) const OUTLINE_INITIAL_VERTEX_CAPACITY: usize = 128;

/// Sommets du contour d'un bloc, en **coordonnées monde** : position du bloc +
/// boîtes de collision locales (`physics::collision::block_collision_boxes`,
/// alimentées par les données Prismarine `minecraft_data::collision_boxes`).
///
/// Variante **niveau bloc** (compatibilité et tests) : la forme représentative
/// du bloc. Le contour en jeu passe par `outline_line_vertices_for_state`.
///
/// Vanilla (`LevelRenderer.renderHitOutline`) dessine la shape réelle du bloc
/// (`state.getShape()`), gonflée de 0.002 pour éviter le z-fighting :
/// 1 boîte → 24 sommets (12 arêtes) ; dalle → 24 ; escalier (2 boîtes) → 48.
///
/// Si la shape est vide (air/eau/plante) ou l'ID inconnu, repli sur le cube
/// plein 0..1 (comportement historique, jamais de contour vide).
pub(super) fn outline_line_vertices(block_id: u16, block_pos: (i32, i32, i32)) -> Vec<[f32; 3]> {
    let boxes = crate::physics::collision::block_collision_boxes(block_id);
    outline_boxes_vertices(boxes, block_pos)
}

/// Sommets du contour pour un **état** précis : forme réelle de l'état
/// (`physics::collision::block_collision_boxes_for_state`) — escalier orienté
/// = 2 boîtes (48 sommets), dalle top = boîte `0.5..1`, bloc plein = 24.
/// Même repli cube plein si la forme est vide (état d'air/inconnu).
pub(super) fn outline_line_vertices_for_state(
    state: u16,
    block_pos: (i32, i32, i32),
) -> Vec<[f32; 3]> {
    let boxes = crate::physics::collision::block_collision_boxes_for_state(state);
    outline_boxes_vertices(boxes, block_pos)
}

/// Assemble les arêtes d'une shape (repli cube plein si vide).
fn outline_boxes_vertices(boxes: &[[f32; 6]], block_pos: (i32, i32, i32)) -> Vec<[f32; 3]> {
    let mut out = Vec::with_capacity(boxes.len().max(1) * 24);
    if boxes.is_empty() {
        push_box_edges(&[0.0, 0.0, 0.0, 1.0, 1.0, 1.0], block_pos, &mut out);
    } else {
        for b in boxes {
            push_box_edges(b, block_pos, &mut out);
        }
    }
    out
}

/// Ajoute les 12 arêtes (24 sommets, paires pour `LineList`) d'une boîte locale
/// `[min_x, min_y, min_z, max_x, max_y, max_z]` translatée à `block_pos`.
fn push_box_edges(b: &[f32; 6], block_pos: (i32, i32, i32), out: &mut Vec<[f32; 3]>) {
    // Vanilla gonfle la shape de 0.002 (anti z-fighting avec les faces du bloc).
    const INFLATE: f32 = 0.002;
    let (bx, by, bz) = (block_pos.0 as f32, block_pos.1 as f32, block_pos.2 as f32);
    let x0 = bx + b[0] - INFLATE;
    let y0 = by + b[1] - INFLATE;
    let z0 = bz + b[2] - INFLATE;
    let x1 = bx + b[3] + INFLATE;
    let y1 = by + b[4] + INFLATE;
    let z1 = bz + b[5] + INFLATE;

    let c = [
        [x0, y0, z0],
        [x1, y0, z0],
        [x1, y1, z0],
        [x0, y1, z0],
        [x0, y0, z1],
        [x1, y0, z1],
        [x1, y1, z1],
        [x0, y1, z1],
    ];
    const EDGES: [(usize, usize); 12] = [
        (0, 1),
        (1, 2),
        (2, 3),
        (3, 0), // bas
        (4, 5),
        (5, 6),
        (6, 7),
        (7, 4), // haut
        (0, 4),
        (1, 5),
        (2, 6),
        (3, 7), // arêtes verticales
    ];
    for &(a, b) in &EDGES {
        out.push(c[a]);
        out.push(c[b]);
    }
}

/// Pipeline, layout et vertex buffer du contour de bloc visé (wireframe).
pub(super) fn create_outline_resources(
    device: &wgpu::Device,
    shader: &wgpu::ShaderModule,
    format: wgpu::TextureFormat,
) -> (
    wgpu::RenderPipeline,
    wgpu::PipelineLayout,
    wgpu::BindGroupLayout,
    wgpu::Buffer,
) {
    // Outline bind group layout (just uniform buffer)
    let outline_bind_group_layout =
        device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("Outline Bind Group Layout"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });

    let outline_pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("Outline Pipeline Layout"),
        bind_group_layouts: &[&outline_bind_group_layout],
        push_constant_ranges: &[],
    });

    let outline_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("Outline Pipeline"),
        layout: Some(&outline_pipeline_layout),
        vertex: wgpu::VertexState {
            module: shader,
            entry_point: "vs_main",
            buffers: &[wgpu::VertexBufferLayout {
                array_stride: std::mem::size_of::<[f32; 3]>() as wgpu::BufferAddress,
                step_mode: wgpu::VertexStepMode::Vertex,
                attributes: &[wgpu::VertexAttribute {
                    offset: 0,
                    shader_location: 0,
                    format: wgpu::VertexFormat::Float32x3,
                }],
            }],
            compilation_options: Default::default(),
        },
        fragment: Some(wgpu::FragmentState {
            module: shader,
            entry_point: "fs_main",
            targets: &[Some(wgpu::ColorTargetState {
                format: format,
                blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                write_mask: wgpu::ColorWrites::ALL,
            })],
            compilation_options: Default::default(),
        }),
        primitive: wgpu::PrimitiveState {
            topology: wgpu::PrimitiveTopology::LineList,
            strip_index_format: None,
            front_face: wgpu::FrontFace::Ccw,
            cull_mode: None,
            // `LineList` dessine déjà des segments : `Fill` (toujours supporté)
            // remplace `PolygonMode::Line` (feature `POLYGON_MODE_LINE` non
            // requise) — rendu du contour identique.
            polygon_mode: wgpu::PolygonMode::Fill,
            unclipped_depth: false,
            conservative: false,
        },
        depth_stencil: Some(wgpu::DepthStencilState {
            format: wgpu::TextureFormat::Depth32Float,
            depth_write_enabled: false,
            depth_compare: wgpu::CompareFunction::LessEqual,
            stencil: wgpu::StencilState::default(),
            bias: wgpu::DepthBiasState {
                constant: 1,      // Biais constant pour pousser le contour vers l'avant
                slope_scale: 1.0, // Biais proportionnel à la pente
                clamp: 0.0,
            },
        }),
        multisample: wgpu::MultisampleState::default(),
        multiview: None,
    });

    // Buffer dynamique des arêtes du contour : les sommets sont écrits en
    // coordonnées monde par `Renderer::sync_outline_geometry` uniquement quand
    // le bloc visé change (un seul `draw` par frame, MVP caméra inchangé).
    let outline_vertex_buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("Outline Vertex Buffer"),
        size: (OUTLINE_INITIAL_VERTEX_CAPACITY * std::mem::size_of::<[f32; 3]>()) as u64,
        usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });

    (
        outline_pipeline,
        outline_pipeline_layout,
        outline_bind_group_layout,
        outline_vertex_buffer,
    )
}

/// Capacité initiale (en sommets) du vertex buffer de l'overlay de minage :
/// un cube = 24 sommets, un escalier = 48 ; agrandi à la volée par
/// `Renderer::sync_destroy_geometry` si un bloc en demande plus.
pub(super) const DESTROY_INITIAL_VERTEX_CAPACITY: usize = 64;

/// Capacité initiale de l'index buffer de l'overlay (6 indices par quad,
/// soit 1.5 × la capacité en sommets).
pub(super) const DESTROY_INITIAL_INDEX_CAPACITY: usize = DESTROY_INITIAL_VERTEX_CAPACITY * 3 / 2;

/// Ressources de l'overlay de minage Vanilla (`destroy_stage_0..9`) : atlas
/// 160x16 (10 tuiles de 16x16 côte à côte), sampler linéaire, UBO
/// (MVP + `uv_min` du stade), bind group, pipeline, vertex buffer (4 sommets
/// par quad) et index buffer (2 triangles par quad) dynamiques.
///
/// L'atlas est chargé via `render::destroy::build_destroy_atlas_image` : un PNG
/// manquant laisse une tuile vide (repli, jamais de panic).
pub(super) fn create_destroy_resources(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    shader: &wgpu::ShaderModule,
    format: wgpu::TextureFormat,
) -> (
    wgpu::RenderPipeline,
    wgpu::BindGroup,
    wgpu::Buffer,
    wgpu::Buffer,
    wgpu::Buffer,
) {
    use crate::render::destroy::{self, DestroyVertex};

    // Atlas des fissures : 160x16, même format que l'atlas principal
    // (`render::atlas_dynamic`).
    let atlas_image = destroy::build_destroy_atlas_image(std::path::Path::new("./assets"));
    let atlas_texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("Destroy Atlas (160x16)"),
        size: wgpu::Extent3d {
            width: destroy::DESTROY_ATLAS_WIDTH,
            height: destroy::DESTROY_ATLAS_HEIGHT,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8UnormSrgb,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    queue.write_texture(
        wgpu::ImageCopyTexture {
            texture: &atlas_texture,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        &atlas_image,
        wgpu::ImageDataLayout {
            offset: 0,
            bytes_per_row: Some(4 * destroy::DESTROY_ATLAS_WIDTH),
            rows_per_image: Some(destroy::DESTROY_ATLAS_HEIGHT),
        },
        wgpu::Extent3d {
            width: destroy::DESTROY_ATLAS_WIDTH,
            height: destroy::DESTROY_ATLAS_HEIGHT,
            depth_or_array_layers: 1,
        },
    );
    let atlas_view = atlas_texture.create_view(&wgpu::TextureViewDescriptor::default());

    // Vanilla `RenderType.crumbling` : texture d'atlas sans blur (`false,
    // false`) → Nearest. Le filtrage linéaire rendait les fissures floues.
    let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
        label: Some("Destroy Sampler"),
        address_mode_u: wgpu::AddressMode::ClampToEdge,
        address_mode_v: wgpu::AddressMode::ClampToEdge,
        address_mode_w: wgpu::AddressMode::ClampToEdge,
        mag_filter: wgpu::FilterMode::Nearest,
        min_filter: wgpu::FilterMode::Nearest,
        mipmap_filter: wgpu::FilterMode::Nearest,
        ..Default::default()
    });

    // UBO : MVP (64) + uv_min (8) + padding (8) = 80 octets.
    let destroy_ubo = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("Destroy UBO (MVP + uv_min)"),
        size: 80,
        usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });

    let destroy_bind_group_layout =
        device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("Destroy Bind Group Layout"),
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
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        multisampled: false,
                        view_dimension: wgpu::TextureViewDimension::D2,
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });

    let destroy_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("Destroy Bind Group"),
        layout: &destroy_bind_group_layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: destroy_ubo.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::TextureView(&atlas_view),
            },
            wgpu::BindGroupEntry {
                binding: 2,
                resource: wgpu::BindingResource::Sampler(&sampler),
            },
        ],
    });

    let destroy_pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("Destroy Pipeline Layout"),
        bind_group_layouts: &[&destroy_bind_group_layout],
        push_constant_ranges: &[],
    });

    let destroy_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("Destroy Pipeline"),
        layout: Some(&destroy_pipeline_layout),
        vertex: wgpu::VertexState {
            module: shader,
            entry_point: "vs_main",
            buffers: &[DestroyVertex::desc()],
            compilation_options: Default::default(),
        },
        fragment: Some(wgpu::FragmentState {
            module: shader,
            entry_point: "fs_main",
            targets: &[Some(wgpu::ColorTargetState {
                format,
                // `CRUMBLING_TRANSPARENCY` :
                // `blendFuncSeparate(DST_COLOR, SRC_COLOR, ONE, ZERO)` — la
                // texture multiplie la couleur du bloc (ce n'est PAS de l'alpha
                // blending standard).
                blend: Some(wgpu::BlendState {
                    color: wgpu::BlendComponent {
                        src_factor: wgpu::BlendFactor::Dst,
                        dst_factor: wgpu::BlendFactor::Src,
                        operation: wgpu::BlendOperation::Add,
                    },
                    alpha: wgpu::BlendComponent {
                        src_factor: wgpu::BlendFactor::One,
                        dst_factor: wgpu::BlendFactor::Zero,
                        operation: wgpu::BlendOperation::Add,
                    },
                }),
                write_mask: wgpu::ColorWrites::ALL,
            })],
            compilation_options: Default::default(),
        }),
        primitive: wgpu::PrimitiveState {
            topology: wgpu::PrimitiveTopology::TriangleList,
            strip_index_format: None,
            front_face: wgpu::FrontFace::Ccw,
            // `RenderType.crumbling` : cull par défaut (faces arrière masquées),
            // seules les faces extérieures du modèle sont visibles.
            cull_mode: Some(wgpu::Face::Back),
            polygon_mode: wgpu::PolygonMode::Fill,
            unclipped_depth: false,
            conservative: false,
        },
        depth_stencil: Some(wgpu::DepthStencilState {
            format: wgpu::TextureFormat::Depth32Float,
            depth_write_enabled: false, // `COLOR_WRITE` : overlay sans profondeur
            depth_compare: wgpu::CompareFunction::LessEqual,
            stencil: wgpu::StencilState::default(),
            // `POLYGON_OFFSET_LAYERING` : `polygonOffset(-1, -10)` — facteur
            // (pente) −1, unités −10. Négatif = rapproché de la caméra (comme
            // l'inflation de 0.002).
            bias: wgpu::DepthBiasState {
                constant: -10,
                slope_scale: -1.0,
                clamp: 0.0,
            },
        }),
        multisample: wgpu::MultisampleState::default(),
        multiview: None,
    });

    // Vertex buffer dynamique : réécrit par `Renderer::sync_destroy_geometry`
    // uniquement quand (position, block_id) change.
    let destroy_vertex_buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("Destroy Vertex Buffer"),
        size: (DESTROY_INITIAL_VERTEX_CAPACITY * std::mem::size_of::<DestroyVertex>()) as u64,
        usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });

    // Index buffer dynamique : deux triangles par quad (4 sommets → 6 indices),
    // réécrit avec le vertex buffer quand la cible change.
    let destroy_index_buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("Destroy Index Buffer"),
        size: (DESTROY_INITIAL_INDEX_CAPACITY * std::mem::size_of::<u32>()) as u64,
        usage: wgpu::BufferUsages::INDEX | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });

    (
        destroy_pipeline,
        destroy_bind_group,
        destroy_ubo,
        destroy_vertex_buffer,
        destroy_index_buffer,
    )
}

/// Capacité initiale (en sommets) des entités : ~42 cubes (une vingtaine
/// d'entités), agrandie à la volée (`next_power_of_two`) par `set_entities`.
pub(super) const ENTITY_INITIAL_VERTEX_CAPACITY: usize = 1024;

/// Capacité initiale de l'index buffer des entités (6 indices par face).
pub(super) const ENTITY_INITIAL_INDEX_CAPACITY: usize = ENTITY_INITIAL_VERTEX_CAPACITY * 3 / 2;

/// Shader des modèles d'entités (`entity/entity.wgsl`).
pub(super) fn create_entity_shader(device: &wgpu::Device) -> wgpu::ShaderModule {
    device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("Entity Shader"),
        source: wgpu::ShaderSource::Wgsl(include_str!("entity/entity.wgsl").into()),
    })
}

/// Pipeline des entités : opaque, culling `Back` et écriture de profondeur
/// comme les chunks (le fragment jette les texels transparents : `entityCutout`).
pub(super) fn create_entity_pipeline(
    device: &wgpu::Device,
    pipeline_layout: &wgpu::PipelineLayout,
    format: wgpu::TextureFormat,
    shader: &wgpu::ShaderModule,
) -> wgpu::RenderPipeline {
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("Entity Pipeline"),
        layout: Some(pipeline_layout),
        vertex: wgpu::VertexState {
            module: shader,
            entry_point: "vs_main",
            buffers: &[crate::render::entity::EntityVertex::desc()],
            compilation_options: Default::default(),
        },
        fragment: Some(wgpu::FragmentState {
            module: shader,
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

/// Shader des couches émissives (`WardenEmissiveLayer`, `entity_emissive.wgsl`).
pub(super) fn create_entity_emissive_shader(device: &wgpu::Device) -> wgpu::ShaderModule {
    device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("Entity Emissive Shader"),
        source: wgpu::ShaderSource::Wgsl(
            crate::render::entity::ENTITY_EMISSIVE_WGSL.into(),
        ),
    })
}

/// Pipeline des couches émissives (`entityTranslucentEmissive` Vanilla) :
/// mélange alpha, sans écriture de profondeur, sans culling (les côtes et
/// tentacules du Warden sont des plans simples face).
pub(super) fn create_entity_emissive_pipeline(
    device: &wgpu::Device,
    pipeline_layout: &wgpu::PipelineLayout,
    format: wgpu::TextureFormat,
    shader: &wgpu::ShaderModule,
) -> wgpu::RenderPipeline {
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("Entity Emissive Pipeline"),
        layout: Some(pipeline_layout),
        vertex: wgpu::VertexState {
            module: shader,
            entry_point: "vs_main",
            buffers: &[crate::render::entity::EntityVertex::desc()],
            compilation_options: Default::default(),
        },
        fragment: Some(wgpu::FragmentState {
            module: shader,
            entry_point: "fs_main",
            targets: &[Some(wgpu::ColorTargetState {
                format,
                blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                write_mask: wgpu::ColorWrites::ALL,
            })],
            compilation_options: Default::default(),
        }),
        primitive: wgpu::PrimitiveState {
            topology: wgpu::PrimitiveTopology::TriangleList,
            strip_index_format: None,
            front_face: wgpu::FrontFace::Ccw,
            cull_mode: None,
            polygon_mode: wgpu::PolygonMode::Fill,
            unclipped_depth: false,
            conservative: false,
        },
        depth_stencil: Some(wgpu::DepthStencilState {
            format: wgpu::TextureFormat::Depth32Float,
            depth_write_enabled: false,
            depth_compare: wgpu::CompareFunction::LessEqual,
            stencil: wgpu::StencilState::default(),
            bias: wgpu::DepthBiasState::default(),
        }),
        multisample: wgpu::MultisampleState::default(),
        multiview: None,
    })
}

/// Shader de la passe `RenderType.dragonExplosionAlpha`
/// (`entity_alpha.wgsl`).
pub(super) fn create_entity_alpha_shader(device: &wgpu::Device) -> wgpu::ShaderModule {
    device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("Entity Alpha Shader"),
        source: wgpu::ShaderSource::Wgsl(
            crate::render::entity::ENTITY_ALPHA_WGSL.into(),
        ),
    })
}

/// Pipeline `RenderType.dragonExplosionAlpha` : mélange alpha
/// (`SRCALPHA / 1-SRCALPHA`, blend du shader JSON `rendertype_entity_alpha`),
/// sans culling, avec écriture de profondeur (`COLOR_DEPTH_WRITE`), sans
/// lightmap.
pub(super) fn create_entity_alpha_pipeline(
    device: &wgpu::Device,
    pipeline_layout: &wgpu::PipelineLayout,
    format: wgpu::TextureFormat,
    shader: &wgpu::ShaderModule,
) -> wgpu::RenderPipeline {
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("Entity Alpha Pipeline"),
        layout: Some(pipeline_layout),
        vertex: wgpu::VertexState {
            module: shader,
            entry_point: "vs_main",
            buffers: &[crate::render::entity::EntityVertex::desc()],
            compilation_options: Default::default(),
        },
        fragment: Some(wgpu::FragmentState {
            module: shader,
            entry_point: "fs_main",
            targets: &[Some(wgpu::ColorTargetState {
                format,
                blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                write_mask: wgpu::ColorWrites::ALL,
            })],
            compilation_options: Default::default(),
        }),
        primitive: wgpu::PrimitiveState {
            topology: wgpu::PrimitiveTopology::TriangleList,
            strip_index_format: None,
            front_face: wgpu::FrontFace::Ccw,
            cull_mode: None,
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

/// Shader de la passe `RenderType.entityDecal` (`entity_decal.wgsl`).
pub(super) fn create_entity_decal_shader(device: &wgpu::Device) -> wgpu::ShaderModule {
    device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("Entity Decal Shader"),
        source: wgpu::ShaderSource::Wgsl(
            crate::render::entity::ENTITY_DECAL_WGSL.into(),
        ),
    })
}

/// Pipeline `RenderType.entityDecal` : mélange alpha, sans culling, test de
/// profondeur `EQUAL` (`RenderType.entityDecal` l. 80), lightmap + overlay.
pub(super) fn create_entity_decal_pipeline(
    device: &wgpu::Device,
    pipeline_layout: &wgpu::PipelineLayout,
    format: wgpu::TextureFormat,
    shader: &wgpu::ShaderModule,
) -> wgpu::RenderPipeline {
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("Entity Decal Pipeline"),
        layout: Some(pipeline_layout),
        vertex: wgpu::VertexState {
            module: shader,
            entry_point: "vs_main",
            buffers: &[crate::render::entity::EntityVertex::desc()],
            compilation_options: Default::default(),
        },
        fragment: Some(wgpu::FragmentState {
            module: shader,
            entry_point: "fs_main",
            targets: &[Some(wgpu::ColorTargetState {
                format,
                blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                write_mask: wgpu::ColorWrites::ALL,
            })],
            compilation_options: Default::default(),
        }),
        primitive: wgpu::PrimitiveState {
            topology: wgpu::PrimitiveTopology::TriangleList,
            strip_index_format: None,
            front_face: wgpu::FrontFace::Ccw,
            cull_mode: None,
            polygon_mode: wgpu::PolygonMode::Fill,
            unclipped_depth: false,
            conservative: false,
        },
        depth_stencil: Some(wgpu::DepthStencilState {
            format: wgpu::TextureFormat::Depth32Float,
            depth_write_enabled: true,
            depth_compare: wgpu::CompareFunction::Equal,
            stencil: wgpu::StencilState::default(),
            bias: wgpu::DepthBiasState::default(),
        }),
        multisample: wgpu::MultisampleState::default(),
        multiview: None,
    })
}

/// Shader des couches « énergie swirl » (`EnergySwirlLayer`,
/// `energy_swirl.wgsl`).
pub(super) fn create_entity_swirl_shader(device: &wgpu::Device) -> wgpu::ShaderModule {
    device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("Entity Energy Swirl Shader"),
        source: wgpu::ShaderSource::Wgsl(
            crate::render::entity::ENTITY_SWIRL_WGSL.into(),
        ),
    })
}

/// Pipeline `RenderType.energySwirl` : mélange additif `ONE/ONE`
/// (`ADDITIVE_TRANSPARENCY`), sans culling (`NO_CULL`), sans écriture de
/// profondeur (`depth_compare` `LessEqual`), même format de sommets que
/// `entity.wgsl`. La lightmap n'est pas échantillonnée (le shader Vanilla
/// `rendertype_energy_swirl` ne la lit pas).
pub(super) fn create_entity_swirl_pipeline(
    device: &wgpu::Device,
    pipeline_layout: &wgpu::PipelineLayout,
    format: wgpu::TextureFormat,
    shader: &wgpu::ShaderModule,
) -> wgpu::RenderPipeline {
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("Entity Energy Swirl Pipeline"),
        layout: Some(pipeline_layout),
        vertex: wgpu::VertexState {
            module: shader,
            entry_point: "vs_main",
            buffers: &[crate::render::entity::EntityVertex::desc()],
            compilation_options: Default::default(),
        },
        fragment: Some(wgpu::FragmentState {
            module: shader,
            entry_point: "fs_main",
            targets: &[Some(wgpu::ColorTargetState {
                format,
                blend: Some(wgpu::BlendState {
                    color: wgpu::BlendComponent {
                        src_factor: wgpu::BlendFactor::One,
                        dst_factor: wgpu::BlendFactor::One,
                        operation: wgpu::BlendOperation::Add,
                    },
                    alpha: wgpu::BlendComponent {
                        src_factor: wgpu::BlendFactor::One,
                        dst_factor: wgpu::BlendFactor::One,
                        operation: wgpu::BlendOperation::Add,
                    },
                }),
                write_mask: wgpu::ColorWrites::ALL,
            })],
            compilation_options: Default::default(),
        }),
        primitive: wgpu::PrimitiveState {
            topology: wgpu::PrimitiveTopology::TriangleList,
            strip_index_format: None,
            front_face: wgpu::FrontFace::Ccw,
            cull_mode: None,
            polygon_mode: wgpu::PolygonMode::Fill,
            unclipped_depth: false,
            conservative: false,
        },
        depth_stencil: Some(wgpu::DepthStencilState {
            format: wgpu::TextureFormat::Depth32Float,
            depth_write_enabled: false,
            depth_compare: wgpu::CompareFunction::LessEqual,
            stencil: wgpu::StencilState::default(),
            bias: wgpu::DepthBiasState::default(),
        }),
        multisample: wgpu::MultisampleState::default(),
        multiview: None,
    })
}

/// Shader de la silhouette lumineuse (`Glowing`, `entity_glow.wgsl`).
pub(super) fn create_entity_glow_shader(device: &wgpu::Device) -> wgpu::ShaderModule {
    device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("Entity Glow Shader"),
        source: wgpu::ShaderSource::Wgsl(
            crate::render::entity::ENTITY_GLOW_WGSL.into(),
        ),
    })
}

/// Pipeline de la silhouette lumineuse (`Glowing`) : même layout de bind
/// groups et même géométrie que les entités, mais couleur unie `tint` sans
/// éclairage ni brouillard, profondeur `Always` et sans écriture : la
/// silhouette colorée reste visible à travers les murs (équivalent
/// `OutlineBufferSource` de Vanilla), puis la passe des entités la recouvre
/// d'une texture là où l'entité est visible.
pub(super) fn create_entity_glow_pipeline(
    device: &wgpu::Device,
    pipeline_layout: &wgpu::PipelineLayout,
    format: wgpu::TextureFormat,
    shader: &wgpu::ShaderModule,
) -> wgpu::RenderPipeline {
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("Entity Glow Pipeline"),
        layout: Some(pipeline_layout),
        vertex: wgpu::VertexState {
            module: shader,
            entry_point: "vs_main",
            buffers: &[crate::render::entity::EntityVertex::desc()],
            compilation_options: Default::default(),
        },
        fragment: Some(wgpu::FragmentState {
            module: shader,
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
            depth_write_enabled: false,
            depth_compare: wgpu::CompareFunction::Always,
            stencil: wgpu::StencilState::default(),
            bias: wgpu::DepthBiasState::default(),
        }),
        multisample: wgpu::MultisampleState::default(),
        multiview: None,
    })
}

/// Capacité initiale (sommets) des block entities : une centaine de quads
/// (coffres, bannières, faisceaux…), agrandie à la volée par `prepare`.
pub(super) const BLOCK_ENTITY_INITIAL_VERTEX_CAPACITY: usize = 2048;

/// Capacité initiale de l'index buffer des block entities (6 indices par quad).
pub(super) const BLOCK_ENTITY_INITIAL_INDEX_CAPACITY: usize =
    BLOCK_ENTITY_INITIAL_VERTEX_CAPACITY * 3 / 2;

/// Shader des block entities (WGSL embarqué dans `render/block_entity.rs`).
pub(super) fn create_block_entity_shader(device: &wgpu::Device) -> wgpu::ShaderModule {
    device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("Block Entity Shader"),
        source: wgpu::ShaderSource::Wgsl(crate::render::block_entity::BLOCK_ENTITY_WGSL.into()),
    })
}

/// Pipeline des block entities : atlas partagé, mélange alpha (bannières,
/// faisceaux, portails), pas de culling (les panneaux plats sont visibles des
/// deux côtés) et écriture de profondeur.
pub(super) fn create_block_entity_pipeline(
    device: &wgpu::Device,
    pipeline_layout: &wgpu::PipelineLayout,
    format: wgpu::TextureFormat,
    shader: &wgpu::ShaderModule,
) -> wgpu::RenderPipeline {
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("Block Entity Pipeline"),
        layout: Some(pipeline_layout),
        vertex: wgpu::VertexState {
            module: shader,
            entry_point: "vs_main",
            buffers: &[
                crate::render::block_entity::BlockEntityVertex::desc(),
                // Attributs `end_portal` (rectangles d'atlas, couches, GameTime).
                crate::render::block_entity::EndPortalAuxVertex::desc(),
            ],
            compilation_options: Default::default(),
        },
        fragment: Some(wgpu::FragmentState {
            module: shader,
            entry_point: "fs_main",
            targets: &[Some(wgpu::ColorTargetState {
                format,
                blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                write_mask: wgpu::ColorWrites::ALL,
            })],
            compilation_options: Default::default(),
        }),
        primitive: wgpu::PrimitiveState {
            topology: wgpu::PrimitiveTopology::TriangleList,
            strip_index_format: None,
            front_face: wgpu::FrontFace::Ccw,
            cull_mode: None,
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

/// Pipeline du modèle de joueur (3ème personne) : sommets `EntityVertex`
/// (position monde + UV du skin + teinte), layout texture + sampler + UBO
/// caméra/brouillard partagé avec les chunks, cutout dans `player.wgsl`.
pub(super) fn create_player_pipeline(
    device: &wgpu::Device,
    pipeline_layout: &wgpu::PipelineLayout,
    format: wgpu::TextureFormat,
    shader: &wgpu::ShaderModule,
) -> wgpu::RenderPipeline {
    let player_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("Player Pipeline"),
        layout: Some(pipeline_layout),
        vertex: wgpu::VertexState {
            module: shader,
            entry_point: "vs_main",
            buffers: &[crate::render::entity::EntityVertex::desc()],
            compilation_options: Default::default(),
        },
        fragment: Some(wgpu::FragmentState {
            module: shader,
            entry_point: "fs_main",
            targets: &[Some(wgpu::ColorTargetState {
                format: format,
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
    });
    player_pipeline
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::chunk::{BLOCK_AIR, BLOCK_OAK_SLAB, BLOCK_OAK_STAIRS, BLOCK_STONE};

    /// Viseur Vanilla : plus de 9×9 pixels GUI (branche de 1 pixel) centré
    /// sur l'écran, dont la taille suit `guiScale` (2 quads = 12 sommets).
    #[test]
    fn crosshair_plus_9x9_gui_pixels() {
        let bounds = |verts: &[[f32; 2]], sw: f32, sh: f32| {
            let px = |p: [f32; 2]| [((p[0] + 1.0) * 0.5 * sw), ((1.0 - p[1]) * 0.5 * sh)];
            let pts: Vec<[f32; 2]> = verts.iter().map(|&p| px(p)).collect();
            let min = |a: usize| pts.iter().map(|p| p[a]).fold(f32::INFINITY, f32::min);
            let max = |a: usize| pts.iter().map(|p| p[a]).fold(f32::NEG_INFINITY, f32::max);
            [min(0), min(1), max(0), max(1)]
        };

        for scale in [1.0f32, 2.0, 3.0, 4.0] {
            let (sw, sh) = (1280.0f32, 720.0f32);
            let v = crosshair_vertices(sw, sh, scale);
            assert_eq!(v.len(), CROSSHAIR_VERTEX_COUNT as usize);
            let h = bounds(&v[..6], sw, sh); // barre horizontale
            let w = bounds(&v[6..], sw, sh); // barre verticale
            assert!((h[2] - h[0] - CROSSHAIR_SIZE_GUI * scale).abs() < 0.51);
            assert!((h[3] - h[1] - CROSSHAIR_THICKNESS_GUI * scale).abs() < 0.51);
            assert!((w[2] - w[0] - CROSSHAIR_THICKNESS_GUI * scale).abs() < 0.51);
            assert!((w[3] - w[1] - CROSSHAIR_SIZE_GUI * scale).abs() < 0.51);
            // Les deux branches partagent le même centre (à 1 px près).
            assert!(((h[0] + h[2]) - (w[0] + w[2])).abs() <= 1.0);
            assert!(((h[1] + h[3]) - (w[1] + w[3])).abs() <= 1.0);
            assert!(((h[0] + h[2]) * 0.5 - sw * 0.5).abs() <= 1.0);
            assert!(((h[1] + h[3]) * 0.5 - sh * 0.5).abs() <= 1.0);
        }

        // Une plus grande échelle GUI agrandit le viseur (pas un taille fixe).
        let small = crosshair_vertices(1280.0, 720.0, 1.0);
        let big = crosshair_vertices(1280.0, 720.0, 4.0);
        let width = |v: &[[f32; 2]]| {
            v[..6]
                .iter()
                .map(|p| p[0])
                .fold(f32::NEG_INFINITY, f32::max)
                - v[..6].iter().map(|p| p[0]).fold(f32::INFINITY, f32::min)
        };
        assert!((width(&big) - width(&small) * 4.0).abs() < 1e-4);
    }

    /// Cube → 24 sommets (12 arêtes) ; dalle → 24 (1 boîte 0..0.5) ;
    /// escalier → 48 (2 boîtes) ; shape vide/inconnue → repli cube plein.
    #[test]
    fn contour_cube_dalle_escalier() {
        assert_eq!(outline_line_vertices(BLOCK_STONE, (10, 64, -3)).len(), 24);
        assert_eq!(outline_line_vertices(BLOCK_OAK_SLAB, (0, 0, 0)).len(), 24);
        assert_eq!(outline_line_vertices(BLOCK_OAK_STAIRS, (0, 0, 0)).len(), 48);
        assert_eq!(outline_line_vertices(BLOCK_AIR, (0, 0, 0)).len(), 24);
        assert_eq!(outline_line_vertices(u16::MAX, (0, 0, 0)).len(), 24);
    }

    /// Les sommets sont en coordonnées monde (translatés à `block_pos`) et la
    /// shape est gonflée de 0.002 comme Vanilla (anti z-fighting).
    #[test]
    fn contour_dalle_coordonnees_monde_et_epsilon() {
        let v = outline_line_vertices(BLOCK_OAK_SLAB, (2, 3, 4));
        assert_eq!(v.len(), 24);
        let min = |axis: usize| v.iter().map(|p| p[axis]).fold(f32::INFINITY, f32::min);
        let max = |axis: usize| v.iter().map(|p| p[axis]).fold(f32::NEG_INFINITY, f32::max);
        // Dalle basse : y ∈ [0, 0.5] → [3 - ε, 3.5 + ε] après translation.
        assert!((min(1) - (3.0 - 0.002)).abs() < 1e-6);
        assert!((max(1) - (3.5 + 0.002)).abs() < 1e-6);
        assert!((min(0) - (2.0 - 0.002)).abs() < 1e-6);
        assert!((max(0) - (3.0 + 0.002)).abs() < 1e-6);
        assert!((min(2) - (4.0 - 0.002)).abs() < 1e-6);
        assert!((max(2) - (5.0 + 0.002)).abs() < 1e-6);
    }

    /// L'escalier contient bien les deux boîtes (base 0..0.5 et marche haute).
    #[test]
    fn contour_escalier_deux_boites() {
        let v = outline_line_vertices(BLOCK_OAK_STAIRS, (0, 0, 0));
        // Une arête de la marche haute : y = 0.5 et x = 0.5.
        assert!(v.iter().any(|p| (p[1] - (0.5 - 0.002)).abs() < 1e-6));
        assert!(v.iter().any(|p| (p[0] - (0.5 - 0.002)).abs() < 1e-6));
        assert!(v.iter().any(|p| (p[1] - (1.0 + 0.002)).abs() < 1e-6));
    }

    /// Contour par **état** : dalle bottom (boîte 0..0.5) / top (0.5..1) = 24
    /// sommets chacune, escalier orienté = 48 sommets, orientations distinctes,
    /// état d'air → repli cube plein (24).
    #[test]
    fn contour_par_etat() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        use crate::world::block::state_with;

        let bounds = |v: &[[f32; 3]], axis: usize| -> (f32, f32) {
            (
                v.iter().map(|p| p[axis]).fold(f32::INFINITY, f32::min),
                v.iter().map(|p| p[axis]).fold(f32::NEG_INFINITY, f32::max),
            )
        };

        let bottom = state_with(BLOCK_OAK_SLAB, &[("type", "bottom")]).unwrap();
        let top = state_with(BLOCK_OAK_SLAB, &[("type", "top")]).unwrap();
        let vb = outline_line_vertices_for_state(bottom, (2, 3, 4));
        let vt = outline_line_vertices_for_state(top, (2, 3, 4));
        assert_eq!(vb.len(), 24, "dalle = 1 boîte = 24 sommets");
        assert_eq!(vt.len(), 24);
        let (bmin, bmax) = bounds(&vb, 1);
        assert!((bmin - (3.0 - 0.002)).abs() < 1e-6 && (bmax - (3.5 + 0.002)).abs() < 1e-6);
        let (tmin, tmax) = bounds(&vt, 1);
        assert!((tmin - (3.5 - 0.002)).abs() < 1e-6 && (tmax - (4.0 + 0.002)).abs() < 1e-6);

        let east = state_with(BLOCK_OAK_STAIRS, &[("facing", "east")]).unwrap();
        let north = state_with(BLOCK_OAK_STAIRS, &[("facing", "north")]).unwrap();
        let ve = outline_line_vertices_for_state(east, (0, 0, 0));
        let vn = outline_line_vertices_for_state(north, (0, 0, 0));
        assert_eq!(ve.len(), 48, "escalier = 2 boîtes = 48 sommets");
        assert_eq!(vn.len(), 48);
        assert_ne!(ve, vn, "deux orientations = deux contours");
        // Marche east : arête verticale à x = 0.5 (min gonflé) ; marche north :
        // arête à z = 0.5 (max gonflé).
        assert!(ve.iter().any(|p| (p[0] - (0.5 - 0.002)).abs() < 1e-6));
        assert!(vn.iter().any(|p| (p[2] - (0.5 + 0.002)).abs() < 1e-6));

        // État d'air : shape vide → repli cube plein (jamais de contour vide).
        assert_eq!(outline_line_vertices_for_state(0, (0, 0, 0)).len(), 24);
    }
}
