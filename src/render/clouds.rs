// render/clouds.rs - Nuages (`LevelRenderer.renderClouds`/`buildClouds`, 1.20.1).
//
// Deux modes, comme l'option « Clouds » Vanilla (`CloudStatus`) :
// - `Fast`  : 4 quads de 32 unités (×12 = 384 blocs) à la hauteur `f17` ;
// - `Fancy` : 8×8 cellules de 96 blocs ; face supérieure, face inférieure (vue
//   de dessous) et flancs (normales ±X à 0.9×, ±Z à 0.8×), exactement les faces
//   de `buildClouds` ;
// - `Off`   : rien.
//
// La grille est ancrée au monde (UV Vanilla dépendant de la position monde et
// du défilement), mais les **sommets sont locaux à l'origine de la grille**
// (`mvp · T(base)` côté uniform) : aucune grande coordonnée f32. Elle est
// reconstruite quand la cellule de 12 blocs de la caméra change (comme
// `renderClouds` quand `floor(d2)`/`floor(d4)` change) ; le défilement, lui,
// reste dans l'uniform.

use wgpu::util::DeviceExt;

use super::sky::SkyVertex;

/// `OverworldEffects.CLOUD_LEVEL` : altitude des nuages. Valeur Java 1.20.1 =
/// 192 ; le monde du moteur indexe les Y depuis `min_y = −64` (0 = Java −64),
/// donc 192 + 64 = 256. Conversion de coordonnées, pas une valeur inventée.
pub const CLOUD_HEIGHT: f32 = 192.0 + 64.0;
/// Épaisseur de la couche (Vanilla : faces à `f17` et `f17 + 4`).
pub const CLOUD_THICKNESS: f32 = 4.0;
/// Décalage de la face supérieure (`buildClouds` : `f17 + 4 - 9.765625E-4`).
pub const CLOUD_TOP_EPSILON: f32 = 9.765625E-4;
/// Échelle de `renderClouds` (`scale(12, 1, 12)`).
pub const CLOUD_SCALE: f32 = 12.0;
/// Côté d'une cellule en blocs : 8 unités × 12.
pub const CLOUD_CELL: f32 = 8.0 * CLOUD_SCALE;
/// Cellules par côté de la grille (`buildClouds` : k, l ∈ -3..=4).
pub const CLOUD_CELLS: i32 = 8;
/// Vitesse de défilement Vanilla : `ticks · 0.03` blocs.
pub const CLOUD_SCROLL_PER_TICK: f32 = 0.03;
/// Taille de `clouds.png`.
pub const CLOUD_TEXTURE_SIZE: f32 = 256.0;

/// Mode nuages : 0 = Off, 1 = Fast, 2 = Fancy (option Vanilla `CloudStatus`).
pub const CLOUD_OFF: u8 = 0;
pub const CLOUD_FAST: u8 = 1;
pub const CLOUD_FANCY: u8 = 2;

/// Coordonnée U d'un point monde (sans défilement) : `x / (12 · 256)`.
#[inline]
fn cloud_u(x: f32) -> f32 {
    x / (CLOUD_SCALE * CLOUD_TEXTURE_SIZE)
}

/// Coordonnée V d'un point monde : `z / (12 · 256) + 0.33 / 256`
/// (`renderClouds` : `d4 = camZ/12 + 0.33`).
#[inline]
fn cloud_v(z: f32) -> f32 {
    z / (CLOUD_SCALE * CLOUD_TEXTURE_SIZE) + 0.33 / CLOUD_TEXTURE_SIZE
}

/// Décalage UV du défilement : `(ticks · 0.03) / 3072`.
#[inline]
pub fn scroll_u_offset(ticks: f32) -> f32 {
    ticks * CLOUD_SCROLL_PER_TICK / (CLOUD_SCALE * CLOUD_TEXTURE_SIZE)
}

/// Décalage vertical `f17` de `buildClouds` (repère caméra) : `d3 = f − camY +
/// 0.33`, `f17 = floor(d3 / 4) · 4`. C'est la hauteur de la face inférieure
/// **relative à la caméra** ; la couche monde est à `camY + f17` (voir
/// [`cloud_level`]).
///
/// `f` vaut 192 en Java ; notre monde indexe les Y depuis `min_y = −64`, donc
/// `CLOUD_HEIGHT = 192 + 64 = 256` et la même formule s'applique directement
/// avec la caméra moteur (les deux décalages +64 s'annulent).
#[inline]
pub fn cloud_level_offset(camera_y: f32) -> f32 {
    let d3 = CLOUD_HEIGHT - camera_y + 0.33;
    (d3 / 4.0).floor() * 4.0
}

/// Hauteur **monde** (repère moteur) de la face inférieure des nuages, pour
/// une caméra à `camera_y`.
#[inline]
pub fn cloud_level(camera_y: f32) -> f32 {
    camera_y + cloud_level_offset(camera_y)
}

/// Émet un quad (4 sommets + 6 indices) en respectant l'ordre Vanilla.
fn push_quad(
    verts: &mut Vec<SkyVertex>,
    indices: &mut Vec<u32>,
    corners: [[f32; 3]; 4],
    uv: [[f32; 2]; 4],
    color: [f32; 4],
) {
    let base = verts.len() as u32;
    for i in 0..4 {
        verts.push(SkyVertex {
            position: corners[i],
            uv: uv[i],
            color,
        });
    }
    indices.extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
}

/// Couleurs par face de `buildClouds` : facteur appliqué à la couleur des nuages.
const TOP_COLOR: [f32; 4] = [1.0, 1.0, 1.0, 0.8];
const BOTTOM_COLOR: [f32; 4] = [0.7, 0.7, 0.7, 0.8];
const SIDE_X_COLOR: [f32; 4] = [0.9, 0.9, 0.9, 0.8];
const SIDE_Z_COLOR: [f32; 4] = [0.8, 0.8, 0.8, 0.8];

/// Construit la géométrie des nuages pour une grille ancrée en `(base_x, base_z)`
/// (origine de la grille de `CLOUD_CELLS²` cellules) et une couche à `y_base`
/// (relatif caméra, `f17`).
///
/// `bottom`/`top` : faces à dessiner (Vanilla ne dessine la face inférieure que
/// si `f17 > -5` et la supérieure que si `f17 <= 5`, cf.
/// [`cloud_level_offset`]).
pub fn build_clouds(
    mode: u8,
    base_x: f32,
    base_z: f32,
    y_base: f32,
    bottom: bool,
    top: bool,
) -> (Vec<SkyVertex>, Vec<u32>) {
    let mut verts = Vec::new();
    let mut indices = Vec::new();

    if mode == CLOUD_FAST {
        // `buildClouds` (branche non Fancy) : 4 quads de 32 unités = 384 blocs,
        // à la hauteur de la couche (f17), UV = position monde.
        let size = 32.0 * CLOUD_SCALE;
        let y = y_base;
        for ix in 0..2 {
            for iz in 0..2 {
                let x0 = base_x + ix as f32 * size;
                let z0 = base_z + iz as f32 * size;
                let x1 = x0 + size;
                let z1 = z0 + size;
                push_quad(
                    &mut verts,
                    &mut indices,
                    [[x0, y, z1], [x1, y, z1], [x1, y, z0], [x0, y, z0]],
                    [
                        [cloud_u(x0), cloud_v(z1)],
                        [cloud_u(x1), cloud_v(z1)],
                        [cloud_u(x1), cloud_v(z0)],
                        [cloud_u(x0), cloud_v(z0)],
                    ],
                    TOP_COLOR,
                );
            }
        }
        return (verts, indices);
    }

    let y_bottom = y_base;
    // `buildClouds` : face supérieure à `f17 + 4 - 9.765625E-4`, mais flancs
    // jusqu'à `f17 + 4` exactement.
    let y_top = y_base + CLOUD_THICKNESS - CLOUD_TOP_EPSILON;
    let y_side_top = y_base + CLOUD_THICKNESS;
    // Demi-texel utilisé par les flancs Vanilla (`0.5F * 0.00390625F`).
    let half_texel = 0.5 / CLOUD_TEXTURE_SIZE;

    // `k`/`l` Vanilla vont de -3 à 4 ; l'indice Rust `k` vaut `k_java + 3`.
    for k in 0..CLOUD_CELLS {
        for l in 0..CLOUD_CELLS {
            let x0 = base_x + k as f32 * CLOUD_CELL;
            let z0 = base_z + l as f32 * CLOUD_CELL;
            let x1 = x0 + CLOUD_CELL;
            let z1 = z0 + CLOUD_CELL;

            if top {
                push_quad(
                    &mut verts,
                    &mut indices,
                    [
                        [x0, y_top, z1],
                        [x1, y_top, z1],
                        [x1, y_top, z0],
                        [x0, y_top, z0],
                    ],
                    [
                        [cloud_u(x0), cloud_v(z1)],
                        [cloud_u(x1), cloud_v(z1)],
                        [cloud_u(x1), cloud_v(z0)],
                        [cloud_u(x0), cloud_v(z0)],
                    ],
                    TOP_COLOR,
                );
            }
            if bottom {
                push_quad(
                    &mut verts,
                    &mut indices,
                    [
                        [x0, y_bottom, z1],
                        [x1, y_bottom, z1],
                        [x1, y_bottom, z0],
                        [x0, y_bottom, z0],
                    ],
                    [
                        [cloud_u(x0), cloud_v(z1)],
                        [cloud_u(x1), cloud_v(z1)],
                        [cloud_u(x1), cloud_v(z0)],
                        [cloud_u(x0), cloud_v(z0)],
                    ],
                    BOTTOM_COLOR,
                );
            }

            // Flancs -X : `if (k > -1)` → k_java ∈ 0..=4 → k ∈ 3..=7.
            if k >= 3 {
                for i in 0..8 {
                    let sx = x0 + i as f32 * (CLOUD_CELL / 8.0);
                    let u = cloud_u(sx) + half_texel;
                    push_quad(
                        &mut verts,
                        &mut indices,
                        [
                            [sx, y_bottom, z1],
                            [sx, y_side_top, z1],
                            [sx, y_side_top, z0],
                            [sx, y_bottom, z0],
                        ],
                        [
                            [u, cloud_v(z1)],
                            [u, cloud_v(z1)],
                            [u, cloud_v(z0)],
                            [u, cloud_v(z0)],
                        ],
                        SIDE_X_COLOR,
                    );
                }
            }
            // Flancs +X : `if (k <= 1)` → k ∈ 0..=4. Vanilla décale le sommet
            // de `1 - 9.765625E-4` unité mais garde `u = (x + 0.5) · f1` :
            // soit un demi-texel de **moins** que `cloud_u(x)`.
            if k <= 4 {
                for j in 0..8 {
                    let sx = x0 + (j + 1) as f32 * (CLOUD_CELL / 8.0);
                    let px = sx - CLOUD_SCALE / 1024.0;
                    let u = cloud_u(sx) - half_texel;
                    push_quad(
                        &mut verts,
                        &mut indices,
                        [
                            [px, y_bottom, z1],
                            [px, y_side_top, z1],
                            [px, y_side_top, z0],
                            [px, y_bottom, z0],
                        ],
                        [
                            [u, cloud_v(z1)],
                            [u, cloud_v(z1)],
                            [u, cloud_v(z0)],
                            [u, cloud_v(z0)],
                        ],
                        SIDE_X_COLOR,
                    );
                }
            }
            // Flancs -Z : `if (l > -1)` → l ∈ 3..=7.
            if l >= 3 {
                for m in 0..8 {
                    let sz = z0 + m as f32 * (CLOUD_CELL / 8.0);
                    let v = cloud_v(sz) + half_texel;
                    push_quad(
                        &mut verts,
                        &mut indices,
                        [
                            [x0, y_side_top, sz],
                            [x1, y_side_top, sz],
                            [x1, y_bottom, sz],
                            [x0, y_bottom, sz],
                        ],
                        [
                            [cloud_u(x0), v],
                            [cloud_u(x1), v],
                            [cloud_u(x1), v],
                            [cloud_u(x0), v],
                        ],
                        SIDE_Z_COLOR,
                    );
                }
            }
            // Flancs +Z : `if (l <= 1)` → l ∈ 0..=4, même décalage demi-texel
            // que +X (sommet à `1 - 9.765625E-4`, UV `(z + 0.5) · f1`).
            if l <= 4 {
                for m in 0..8 {
                    let sz = z0 + (m + 1) as f32 * (CLOUD_CELL / 8.0);
                    let pz = sz - CLOUD_SCALE / 1024.0;
                    let v = cloud_v(sz) - half_texel;
                    push_quad(
                        &mut verts,
                        &mut indices,
                        [
                            [x0, y_side_top, pz],
                            [x1, y_side_top, pz],
                            [x1, y_bottom, pz],
                            [x0, y_bottom, pz],
                        ],
                        [
                            [cloud_u(x0), v],
                            [cloud_u(x1), v],
                            [cloud_u(x1), v],
                            [cloud_u(x0), v],
                        ],
                        SIDE_Z_COLOR,
                    );
                }
            }
        }
    }

    (verts, indices)
}

/// Origine de la grille de nuages, calquée sur `renderClouds`/`buildClouds` :
/// la grille est ancrée sur la cellule de 12 blocs contenant la caméra, puis
/// reculée de `288` blocs (Fancy, `k = -3`) ou `384` blocs (Fast,
/// `l1 = -32`). La grille couvre ainsi 768 blocs, comme Vanilla.
pub fn grid_origin(mode: u8, camera: [f32; 3]) -> (f32, f32) {
    let back = if mode == CLOUD_FAST {
        32.0 * CLOUD_SCALE
    } else {
        3.0 * CLOUD_CELL
    };
    (
        (camera[0] / CLOUD_SCALE).floor() * CLOUD_SCALE - back,
        (camera[2] / CLOUD_SCALE).floor() * CLOUD_SCALE - back,
    )
}

/// Cellule de 12 blocs (précision de `d2`/`d4` Vanilla) contenant la caméra.
fn camera_cell(camera: [f32; 3]) -> (i32, i32) {
    (
        (camera[0] / CLOUD_SCALE).floor() as i32,
        (camera[2] / CLOUD_SCALE).floor() as i32,
    )
}

/// Uniforms des nuages (128 octets).
#[repr(C)]
#[derive(Copy, Clone, Debug, bytemuck::Pod, bytemuck::Zeroable)]
struct CloudUniforms {
    /// `mvp · T(origine de grille + camY)` : les sommets sont locaux à la
    /// grille en X/Z et à la caméra en Y (`f17`).
    mvp: [[f32; 4]; 4],
    /// Origine de grille relative à la caméra (pour la distance de brouillard).
    origin: [f32; 4],
    color: [f32; 4],
    fog_color: [f32; 4],
    fog_start: f32,
    fog_end: f32,
    u_offset: f32,
    _pad: f32,
}

/// Ressources et état des nuages.
pub struct CloudRenderer {
    pipeline: wgpu::RenderPipeline,
    /// Passe profondeur seule du mode Fancy (`colorMask(false…)` avant le
    /// dessin couleur, cf. `renderClouds`).
    depth_pipeline: wgpu::RenderPipeline,
    bind_group: wgpu::BindGroup,
    ubo: wgpu::Buffer,
    vertex_buffer: wgpu::Buffer,
    vertex_capacity: usize,
    index_buffer: wgpu::Buffer,
    index_capacity: usize,
    index_count: u32,
    mode: u8,
    /// Cellule caméra et hauteur (`f17`) au moment du dernier rebuild ;
    /// invalidés si la caméra sort de la grille ou si le pas vertical change.
    built: Option<(i32, i32, bool, bool, f32)>,
    texture_view: wgpu::TextureView,
    sampler: wgpu::Sampler,
}

impl CloudRenderer {
    pub fn new(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        format: wgpu::TextureFormat,
        assets_root: &std::path::Path,
    ) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Clouds Shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("clouds.wgsl").into()),
        });

        let path = assets_root.join("minecraft/textures/environment/clouds.png");
        let (image, width, height) = match image::open(&path) {
            Ok(img) => {
                let rgba = img.to_rgba8();
                let (w, h) = rgba.dimensions();
                (rgba, w, h)
            }
            Err(err) => {
                crate::vlog!(
                    "[NUAGES] {} introuvable ou illisible ({}) : nuages désactivés",
                    path.display(),
                    err
                );
                (image::RgbaImage::new(1, 1), 1, 1)
            }
        };
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("Clouds Texture"),
            size: wgpu::Extent3d {
                width,
                height,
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
                texture: &texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            image.as_raw(),
            wgpu::ImageDataLayout {
                offset: 0,
                bytes_per_row: Some(4 * width),
                rows_per_image: Some(height),
            },
            wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
        );
        let texture_view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        // Répétition : la texture couvre 3072 blocs et les UV débordent.
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("Clouds Sampler"),
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::Repeat,
            address_mode_w: wgpu::AddressMode::Repeat,
            // Vanilla `RenderType.clouds` : texture sans blur ni mipmap
            // (`TextureStateShard(CLOUDS, false, false)`) → Nearest. Le filtrage
            // linéaire rendait les nuages flous et « étirés ».
            mag_filter: wgpu::FilterMode::Nearest,
            min_filter: wgpu::FilterMode::Nearest,
            mipmap_filter: wgpu::FilterMode::Nearest,
            ..Default::default()
        });

        let bind_group_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("Clouds Bind Group Layout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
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
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: wgpu::BufferSize::new(
                            std::mem::size_of::<CloudUniforms>() as u64,
                        ),
                    },
                    count: None,
                },
            ],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("Clouds Pipeline Layout"),
            bind_group_layouts: &[&bind_group_layout],
            push_constant_ranges: &[],
        });
        let ubo = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Clouds UBO"),
            size: std::mem::size_of::<CloudUniforms>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Clouds Bind Group"),
            layout: &bind_group_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&texture_view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: ubo.as_entire_binding(),
                },
            ],
        });

        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("Clouds Pipeline"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: "vs_main",
                buffers: &[SkyVertex::desc()],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: "fs_main",
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    // `blendFuncSeparate(SRC_ALPHA, ONE_MINUS_SRC_ALPHA, ONE, ONE_MINUS_SRC_ALPHA)`.
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: Default::default(),
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                strip_index_format: None,
                front_face: wgpu::FrontFace::Ccw,
                // `RenderSystem.disableCull()` dans `renderClouds`.
                cull_mode: None,
                polygon_mode: wgpu::PolygonMode::Fill,
                unclipped_depth: false,
                conservative: false,
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: wgpu::TextureFormat::Depth32Float,
                // `RenderSystem.depthMask(true)` pour les nuages.
                depth_write_enabled: true,
                depth_compare: wgpu::CompareFunction::LessEqual,
                stencil: wgpu::StencilState::default(),
                bias: wgpu::DepthBiasState::default(),
            }),
            multisample: wgpu::MultisampleState::default(),
            multiview: None,
        });

        // Passe profondeur seule du mode Fancy : `renderClouds` dessine le
        // buffer deux fois (`colorMask(false,false,false,false)` puis couleur)
        // pour que le depth buffer résolve l'ordre des quads translucides avant
        // le blending. Le mode Fast n'a qu'une passe couleur.
        let depth_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("Clouds Depth Pipeline"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: "vs_main",
                buffers: &[SkyVertex::desc()],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: "fs_main",
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: None,
                    write_mask: wgpu::ColorWrites::empty(),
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
        let vertex_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Clouds Vertex Buffer"),
            size: (8192 * std::mem::size_of::<SkyVertex>()) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let index_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Clouds Index Buffer"),
            size: (12288 * std::mem::size_of::<u32>()) as u64,
            usage: wgpu::BufferUsages::INDEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        Self {
            pipeline,
            depth_pipeline,
            bind_group,
            ubo,
            vertex_buffer,
            vertex_capacity: 8192,
            index_buffer,
            index_capacity: 12288,
            index_count: 0,
            mode: CLOUD_FANCY,
            built: None,
            texture_view,
            sampler,
        }
    }

    /// Option « Clouds » : 0 = Off, 1 = Fast, 2 = Fancy.
    pub fn set_mode(&mut self, mode: u8) {
        let mode = mode.min(2);
        if mode != self.mode {
            self.mode = mode;
            self.built = None;
        }
    }

    /// Mode courant (0/1/2).
    pub fn mode(&self) -> u8 {
        self.mode
    }

    /// Prépare la frame : reconstruit la géométrie si la grille ancrée doit
    /// changer, puis met à jour l'uniform (couleur, brouillard, défilement).
    pub fn prepare(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        mvp: &[[f32; 4]; 4],
        camera: [f32; 3],
        cloud_color: [f32; 3],
        fog_color: [f32; 3],
        fog_start: f32,
        fog_end: f32,
        animation_time: f32,
    ) {
        if self.mode == CLOUD_OFF {
            self.index_count = 0;
            return;
        }

        // `renderClouds` : `d3 = f - camY + 0.33`, `f17 = floor(d3/4)·4` ;
        // la couche est à `camY + f17`, mais on garde `f17` **relatif caméra**
        // (comme `buildClouds`) et on le réintroduit via `mvp · T(camY)`.
        let f17 = cloud_level_offset(camera[1]);
        let bottom = f17 > -5.0;
        let top = f17 <= 5.0;
        let cell = camera_cell(camera);
        let (base_x, base_z) = grid_origin(self.mode, camera);
        let stale = match self.built {
            Some((cx, cz, b, t, lv)) => {
                // `renderClouds` régénère dès que `floor(d2)`/`floor(d4)`
                // (cellule de 12 blocs) ou `floor(d3/4)` change.
                b != bottom || t != top || lv != f17 || cell.0 != cx || cell.1 != cz
            }
            None => true,
        };

        if stale {
            let (mut verts, indices) = build_clouds(self.mode, base_x, base_z, f17, bottom, top);
            // Géométrie **locale** à l'origine de la grille : à 30 millions de
            // blocs, les sommets restent dans [0, 768] au lieu de perdre toute
            // leur précision en f32. La matrice `mvp · T(base)` replace la
            // grille dans le monde.
            for v in &mut verts {
                v.position[0] -= base_x;
                v.position[2] -= base_z;
            }
            if verts.len() > self.vertex_capacity {
                self.vertex_capacity = verts.len().next_power_of_two();
                self.vertex_buffer = device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("Clouds Vertex Buffer (grown)"),
                    size: (self.vertex_capacity * std::mem::size_of::<SkyVertex>()) as u64,
                    usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                });
            }
            if indices.len() > self.index_capacity {
                self.index_capacity = indices.len().next_power_of_two();
                self.index_buffer = device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("Clouds Index Buffer (grown)"),
                    size: (self.index_capacity * std::mem::size_of::<u32>()) as u64,
                    usage: wgpu::BufferUsages::INDEX | wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                });
            }
            if !verts.is_empty() {
                queue.write_buffer(&self.vertex_buffer, 0, bytemuck::cast_slice(&verts));
                queue.write_buffer(&self.index_buffer, 0, bytemuck::cast_slice(&indices));
            }
            self.index_count = indices.len() as u32;
            self.built = Some((cell.0, cell.1, bottom, top, f17));
        }

        let uniforms = CloudUniforms {
            // Les sommets sont locaux à `(base_x, base_z)` et `f17` est relatif
            // caméra : la translation réintroduit l'origine de grille et la
            // hauteur de la caméra.
            mvp: super::mvp_relative_to(mvp, [base_x, camera[1], base_z]),
            origin: [base_x - camera[0], 0.0, base_z - camera[2], 0.0],
            color: [cloud_color[0], cloud_color[1], cloud_color[2], 1.0],
            fog_color: [fog_color[0], fog_color[1], fog_color[2], 1.0],
            fog_start,
            fog_end,
            // `ticks · 0.03` blocs, converti en UV (`/ 3072`).
            u_offset: scroll_u_offset(animation_time * 20.0),
            _pad: 0.0,
        };
        queue.write_buffer(&self.ubo, 0, bytemuck::bytes_of(&uniforms));
    }

    /// Dessine les nuages (après le terrain, avant la pluie).
    pub fn draw<'a>(&'a self, pass: &mut wgpu::RenderPass<'a>) {
        if self.index_count == 0 {
            return;
        }
        // Fancy : profondeur seule puis couleur (deux passes Vanilla).
        if self.mode == CLOUD_FANCY {
            pass.set_pipeline(&self.depth_pipeline);
            pass.set_bind_group(0, &self.bind_group, &[]);
            pass.set_vertex_buffer(0, self.vertex_buffer.slice(..));
            pass.set_index_buffer(self.index_buffer.slice(..), wgpu::IndexFormat::Uint32);
            pass.draw_indexed(0..self.index_count, 0, 0..1);
        }
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &self.bind_group, &[]);
        pass.set_vertex_buffer(0, self.vertex_buffer.slice(..));
        pass.set_index_buffer(self.index_buffer.slice(..), wgpu::IndexFormat::Uint32);
        pass.draw_indexed(0..self.index_count, 0, 0..1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Mode Fast : 4 quads de 384 blocs à la hauteur de la couche (f17 relatif
    /// caméra), UV = position / 3072.
    #[test]
    fn geometrie_fast() {
        let (verts, indices) = build_clouds(CLOUD_FAST, -384.0, -384.0, 0.0, true, true);
        assert_eq!(verts.len(), 16);
        assert_eq!(indices.len(), 24);
        for v in &verts {
            assert_eq!(v.position[1], 0.0);
        }
        let min_x = verts
            .iter()
            .map(|v| v.position[0])
            .fold(f32::INFINITY, f32::min);
        let max_x = verts
            .iter()
            .map(|v| v.position[0])
            .fold(f32::NEG_INFINITY, f32::max);
        assert_eq!(min_x, -384.0);
        assert_eq!(max_x, 384.0);
        // UV du coin (-384, -384) : -384/3072 = -0.125 (répétition de texture).
        assert!((cloud_u(-384.0) - (-0.125)).abs() < 1e-6);
        assert!((cloud_v(-384.0) - (-0.125 + 0.33 / 256.0)).abs() < 1e-6);
    }

    /// Mode Fancy : 8×8 cellules ; 64 faces supérieures + 64 inférieures +
    /// flancs `k > -1` (5 colonnes), `k <= 1` (5), `l > -1` (5), `l <= 1` (5),
    /// chacun × 8 lignes × 8 sous-quads = 1280 quads de flanc, soit 1408 au
    /// total (exactement `buildClouds` Vanilla).
    #[test]
    fn geometrie_fancy() {
        let (verts, indices) = build_clouds(CLOUD_FANCY, 0.0, 0.0, 0.0, true, true);
        let quads = verts.len() / 4;
        assert_eq!(quads, 64 * 2 + 4 * 5 * 8 * 8, "{} quads", quads);
        assert_eq!(indices.len(), quads * 6);
        // La couche est bien épaisse de 4 blocs (flancs) ; la face supérieure
        // est à 4 − epsilon (anti z-fighting Vanilla).
        let ys: Vec<f32> = verts.iter().map(|v| v.position[1]).collect();
        let min_y = ys.iter().cloned().fold(f32::INFINITY, f32::min);
        let max_y = ys.iter().cloned().fold(f32::NEG_INFINITY, f32::max);
        assert_eq!(min_y, 0.0);
        assert!((max_y - CLOUD_THICKNESS).abs() < 1e-6);
        // Couleurs de face Vanilla : dessous 0.7, dessus 1.0, flancs X 0.9, Z 0.8.
        assert!(verts.iter().any(|v| v.color[0] == 0.7));
        assert!(verts.iter().any(|v| v.color[0] == 1.0));
        assert!(verts.iter().any(|v| v.color[0] == 0.9));
        assert!(verts.iter().any(|v| v.color[0] == 0.8));
        // Toutes les faces supérieure/inférieure sont sur la couche complète.
        for v in verts.iter().filter(|v| v.color[0] == 1.0) {
            assert!((v.position[1] - (CLOUD_THICKNESS - CLOUD_TOP_EPSILON)).abs() < 1e-6);
        }
    }

    /// Les faces horizontales sont optionnelles (Vanilla : dessous si
    /// `f17 > -5`, dessus si `f17 <= 5`) et les flancs suivent exactement
    /// `k > -1`, `k <= 1`, `l > -1`, `l <= 1`.
    #[test]
    fn faces_conditionnelles_et_bords_sans_flancs() {
        let flancs = 4 * 5 * 8 * 8;
        let (dessus, _) = build_clouds(CLOUD_FANCY, 0.0, 0.0, 0.0, false, true);
        assert_eq!(dessus.len() / 4, 64 + flancs);
        let (dessous, _) = build_clouds(CLOUD_FANCY, 0.0, 0.0, 0.0, true, false);
        assert_eq!(dessous.len() / 4, 64 + flancs);
        let (aucune, _) = build_clouds(CLOUD_FANCY, 0.0, 0.0, 0.0, false, false);
        assert_eq!(aucune.len() / 4, flancs);
        let (complet, _) = build_clouds(CLOUD_FANCY, 0.0, 0.0, 0.0, true, true);
        assert_eq!(complet.len() / 4, 128 + flancs);
    }

    /// `buildClouds` rogne la hauteur en pas de 4 autour de `f - camY + 0.33`.
    #[test]
    fn hauteur_rognee_par_pas_de_4() {
        // camY = 256 → d3 = 0.33 → f17 = 0 → couche à 256.
        assert_eq!(cloud_level(CLOUD_HEIGHT), CLOUD_HEIGHT);
        // Descendre de 1 bloc ne change pas encore la tranche.
        assert_eq!(cloud_level(CLOUD_HEIGHT - 1.0), CLOUD_HEIGHT - 1.0 + 0.0);
        // À -4, d3 = 4.33 → f17 = 4 → la couche remonte à 256 (pas de 4).
        assert_eq!(cloud_level(CLOUD_HEIGHT - 4.0), CLOUD_HEIGHT);
        // À -5, d3 = 5.33 → f17 = 4 → 255.
        assert!((cloud_level(CLOUD_HEIGHT - 5.0) - (CLOUD_HEIGHT - 1.0)).abs() < 1e-4);
        // La couche reste dans (F-4, F] : elle « saute » de 4 en 4.
        for dy in 0..40 {
            let level = cloud_level(CLOUD_HEIGHT - dy as f32);
            assert!(level <= CLOUD_HEIGHT + 1e-4);
            assert!(level > CLOUD_HEIGHT - CLOUD_THICKNESS - 1e-4);
        }
    }

    /// Le défilement est bien `ticks · 0.03` blocs converti en UV.
    #[test]
    fn defilement_des_nuages() {
        assert!((scroll_u_offset(0.0) - 0.0).abs() < 1e-9);
        let expected = 100.0 * 0.03 / (12.0 * 256.0);
        assert!((scroll_u_offset(100.0) - expected).abs() < 1e-9);
    }

    /// La grille est ancrée sur la cellule de 12 blocs de la caméra, reculée
    /// de 288 blocs (Fancy) ou 384 (Fast), comme Vanilla.
    #[test]
    fn grille_ancree_sur_la_camera() {
        let (bx, bz) = grid_origin(CLOUD_FANCY, [100.0, 70.0, -50.0]);
        assert_eq!(bx, 96.0 - 288.0);
        assert_eq!(bz, -60.0 - 288.0);
        let (bx2, _) = grid_origin(CLOUD_FANCY, [100.5, 70.0, -50.0]);
        assert_eq!(bx, bx2, "la grille ne bouge pas dans la cellule");
        let (fx, fz) = grid_origin(CLOUD_FAST, [100.0, 70.0, -50.0]);
        assert_eq!(fx, 96.0 - 384.0);
        assert_eq!(fz, -60.0 - 384.0);
    }
}
