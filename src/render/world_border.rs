// render/world_border.rs - Parois de la bordure du monde.
//
// Port de `LevelRenderer.renderWorldBorder` (1.20.1) :
//   · quatre parois verticales (`ForceField`), chacune découpée sur la fenêtre
//     de rendu `±d0` autour de la caméra (`d0 = renderDistance · 16`) ;
//   · quads de 1 bloc de long, hauteur `±depthFar` (`depthFar = d0 · 4`) ;
//   · texture `textures/misc/forcefield.png`, sampler répété (UV animées) ;
//   · couleur `BorderStatus.getColor()` (vert qui pousse, rouge qui rétrécit,
//     bleu immobile), alpha `(1 − distance/d0)^4` ;
//   · blend `SRC_ALPHA, ONE` (additif), pas d'écriture de profondeur, pas de
//     culling, `polygonOffset(-3, -3)`.
//
// Écart documenté : `RenderSystem.polygonOffset` est approximé par le biais de
// profondeur wgpu (constante −3, pente −3) ; le résultat visuel (paroi plaquée
// sur le terrain) est identique.

use wgpu::util::DeviceExt;

/// `forefield.png` : 64×64, UV en unités de texture (1 UV = 1 bloc / 2).
pub const FORCEFIELD_TEXTURE: &str = "minecraft/textures/misc/forcefield.png";

/// Sommet d'une paroi (`position` relative à la caméra, `uv` de base).
#[repr(C)]
#[derive(Copy, Clone, Debug, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct WorldBorderVertex {
    pub position: [f32; 3],
    pub uv: [f32; 2],
}

impl WorldBorderVertex {
    pub fn desc() -> wgpu::VertexBufferLayout<'static> {
        wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<WorldBorderVertex>() as wgpu::BufferAddress,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &[
                wgpu::VertexAttribute {
                    offset: 0,
                    shader_location: 0,
                    format: wgpu::VertexFormat::Float32x3,
                },
                wgpu::VertexAttribute {
                    offset: 12,
                    shader_location: 1,
                    format: wgpu::VertexFormat::Float32x2,
                },
            ],
        }
    }
}

/// Bornes X/Z de la bordure (`getMinX`/`getMaxX`/`getMinZ`/`getMaxZ`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WallBounds {
    pub min_x: f64,
    pub max_x: f64,
    pub min_z: f64,
    pub max_z: f64,
}

impl WallBounds {
    /// Bornes à partir du centre/taille (clampées par la taille maximale
    /// absolue, comme `WorldBorder.getMinX`).
    pub fn from_center(center_x: f64, center_z: f64, size: f64, absolute_max: f64) -> Self {
        let clamp = |v: f64| v.clamp(-absolute_max, absolute_max);
        Self {
            min_x: clamp(center_x - size / 2.0),
            max_x: clamp(center_x + size / 2.0),
            min_z: clamp(center_z - size / 2.0),
            max_z: clamp(center_z + size / 2.0),
        }
    }

    /// `getDistanceToBorder(x, z)` pour la caméra.
    pub fn distance_to(&self, x: f64, z: f64) -> f64 {
        let d0 = z - self.min_z;
        let d1 = self.max_z - z;
        let d2 = x - self.min_x;
        let d3 = self.max_x - x;
        d3.min(d2).min(d0).min(d1)
    }
}

/// `renderWorldBorder` : la paroi est dessinée si la caméra est à moins de
/// `d0` d'au moins un bord.
pub fn wall_visible(bounds: &WallBounds, cam_x: f64, cam_z: f64, d0: f64) -> bool {
    // Java : `if (!(x < maxX−d0) || !(x > minX+d0) || !(z < maxZ−d0) ||
    // !(z > minZ+d0))` → dessine dès qu'une des quatre comparaisons échoue.
    !(cam_x < bounds.max_x - d0
        && cam_x > bounds.min_x + d0
        && cam_z < bounds.max_z - d0
        && cam_z > bounds.min_z + d0)
}

/// `d1 = clamp(pow(1 − distance/d0, 4), 0, 1)` (alpha de la paroi).
pub fn wall_alpha(bounds: &WallBounds, cam_x: f64, cam_z: f64, d0: f64) -> f32 {
    if d0 <= 0.0 {
        return 0.0;
    }
    let d1 = 1.0 - bounds.distance_to(cam_x, cam_z) / d0;
    let d1 = d1.powi(4);
    d1.clamp(0.0, 1.0) as f32
}

/// Décalage UV animé : `(f3, f3 + f4)` avec
/// `f3 = (millis % 3000)/3000`, `f4 = -frac(cameraY * 0.5)`.
pub fn uv_scroll(animation_ms: f64, camera_y: f64) -> [f32; 2] {
    let f3 = (animation_ms as i64 % 3000) as f64 / 3000.0;
    let half_y = camera_y * 0.5;
    let f4 = -(half_y - half_y.floor());
    [f3 as f32, (f3 + f4) as f32]
}

/// `Mth.floor(v)` vers f64 (les bornes Java sont des doubles).
fn floor(v: f64) -> f64 {
    v.floor()
}

/// `Mth.ceil(v)`.
fn ceil(v: f64) -> f64 {
    v.ceil()
}

fn push_quad(
    verts: &mut Vec<WorldBorderVertex>,
    indices: &mut Vec<u32>,
    corners: [[f32; 3]; 4],
    uv: [[f32; 2]; 4],
) {
    let base = verts.len() as u32;
    for i in 0..4 {
        verts.push(WorldBorderVertex {
            position: corners[i],
            uv: uv[i],
        });
    }
    indices.extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
}

/// Construit les quatre parois (`LevelRenderer.renderWorldBorder`).
///
/// - `camera` : `(x, y, z)` ; les sommets X/Z sont **relatifs à la caméra** et
///   Y vaut `±depth_far` (relatif à la caméra aussi) ;
/// - `d0` : `renderDistance · 16` (fenêtre de découpe) ;
/// - `depth_far` : `d0 · 4` (hauteur des quads).
///
/// Les UV de base excluent le décalage animé (voir [`uv_scroll`]) : la partie V
/// des sommets bas vaut `depth_far`, la partie haute 0.
pub fn build_wall_geometry(
    bounds: &WallBounds,
    camera: [f64; 3],
    d0: f64,
    depth_far: f64,
) -> (Vec<WorldBorderVertex>, Vec<u32>) {
    let mut verts = Vec::new();
    let mut indices = Vec::new();
    if d0 <= 0.0 || depth_far <= 0.0 {
        return (verts, indices);
    }
    let (cam_x, _cam_y, cam_z) = (camera[0], camera[1], camera[2]);
    let d4 = depth_far;
    // `enableBlend`/`disableCull` : aucune face n'est écartée.

    // ── Faces X (maxX puis minX) : découpées sur la plage Z visible.
    let mut d5 = floor(cam_z - d0).max(bounds.min_z);
    let mut d6 = ceil(cam_z + d0).min(bounds.max_z);
    let mut f6 = (floor(d5) as i64 & 1) as f64 * 0.5;

    if cam_x > bounds.max_x - d0 {
        let x = (bounds.max_x - cam_x) as f32;
        let mut f7 = f6;
        let mut d7 = d5;
        while d7 < d6 {
            let d8 = 1.0f64.min(d6 - d7);
            let f8 = d8 * 0.5;
            push_quad(
                &mut verts,
                &mut indices,
                [
                    [x, -d4 as f32, (d7 - cam_z) as f32],
                    [x, -d4 as f32, (d7 + d8 - cam_z) as f32],
                    [x, d4 as f32, (d7 + d8 - cam_z) as f32],
                    [x, d4 as f32, (d7 - cam_z) as f32],
                ],
                [
                    [-f7 as f32, d4 as f32],
                    [-(f8 + f7) as f32, d4 as f32],
                    [-(f8 + f7) as f32, 0.0],
                    [-f7 as f32, 0.0],
                ],
            );
            f7 += 0.5;
            d7 += 1.0;
        }
    }

    if cam_x < bounds.min_x + d0 {
        let x = (bounds.min_x - cam_x) as f32;
        let mut f9 = f6;
        let mut d9 = d5;
        while d9 < d6 {
            let d12 = 1.0f64.min(d6 - d9);
            let f12 = d12 * 0.5;
            push_quad(
                &mut verts,
                &mut indices,
                [
                    [x, -d4 as f32, (d9 - cam_z) as f32],
                    [x, -d4 as f32, (d9 + d12 - cam_z) as f32],
                    [x, d4 as f32, (d9 + d12 - cam_z) as f32],
                    [x, d4 as f32, (d9 - cam_z) as f32],
                ],
                [
                    [f9 as f32, d4 as f32],
                    [(f12 + f9) as f32, d4 as f32],
                    [(f12 + f9) as f32, 0.0],
                    [f9 as f32, 0.0],
                ],
            );
            f9 += 0.5;
            d9 += 1.0;
        }
    }

    // ── Faces Z (maxZ puis minZ) : plage X visible.
    d5 = floor(cam_x - d0).max(bounds.min_x);
    d6 = ceil(cam_x + d0).min(bounds.max_x);
    f6 = (floor(d5) as i64 & 1) as f64 * 0.5;

    if cam_z > bounds.max_z - d0 {
        let z = (bounds.max_z - cam_z) as f32;
        let mut f10 = f6;
        let mut d10 = d5;
        while d10 < d6 {
            let d13 = 1.0f64.min(d6 - d10);
            let f13 = d13 * 0.5;
            push_quad(
                &mut verts,
                &mut indices,
                [
                    [(d10 - cam_x) as f32, -d4 as f32, z],
                    [(d10 + d13 - cam_x) as f32, -d4 as f32, z],
                    [(d10 + d13 - cam_x) as f32, d4 as f32, z],
                    [(d10 - cam_x) as f32, d4 as f32, z],
                ],
                [
                    [f10 as f32, d4 as f32],
                    [(f13 + f10) as f32, d4 as f32],
                    [(f13 + f10) as f32, 0.0],
                    [f10 as f32, 0.0],
                ],
            );
            f10 += 0.5;
            d10 += 1.0;
        }
    }

    if cam_z < bounds.min_z + d0 {
        let z = (bounds.min_z - cam_z) as f32;
        let mut f11 = f6;
        let mut d11 = d5;
        while d11 < d6 {
            let d14 = 1.0f64.min(d6 - d11);
            let f14 = d14 * 0.5;
            push_quad(
                &mut verts,
                &mut indices,
                [
                    [(d11 - cam_x) as f32, -d4 as f32, z],
                    [(d11 + d14 - cam_x) as f32, -d4 as f32, z],
                    [(d11 + d14 - cam_x) as f32, d4 as f32, z],
                    [(d11 - cam_x) as f32, d4 as f32, z],
                ],
                [
                    [-f11 as f32, d4 as f32],
                    [-(f14 + f11) as f32, d4 as f32],
                    [-(f14 + f11) as f32, 0.0],
                    [-f11 as f32, 0.0],
                ],
            );
            f11 += 0.5;
            d11 += 1.0;
        }
    }

    (verts, indices)
}

/// Uniforms de la paroi (112 octets, même disposition que `WeatherUniforms`).
#[repr(C)]
#[derive(Copy, Clone, Debug, bytemuck::Pod, bytemuck::Zeroable)]
struct WorldBorderUniforms {
    mvp: [[f32; 4]; 4],
    camera_pos: [f32; 4],
    color: [f32; 4],
    uv_scroll: [f32; 2],
    _pad: [f32; 2],
}

/// Ressources GPU et état de la bordure.
pub struct WorldBorderRenderer {
    pipeline: wgpu::RenderPipeline,
    bind_group: wgpu::BindGroup,
    ubo: wgpu::Buffer,
    vertex_buffer: wgpu::Buffer,
    vertex_capacity: usize,
    index_buffer: wgpu::Buffer,
    index_capacity: usize,
    index_count: u32,
    /// Centre/taille/couleur publiés par l'app (`set_world_border`).
    center_x: f64,
    center_z: f64,
    size: f64,
    color: u32,
    /// Clé de la dernière géométrie (centre, taille, couleur, caméra).
    built_key: Option<(u64, u64, u64, u64, u64, u64)>,
    /// Nombre de quads de la dernière géométrie (diagnostic).
    quad_count: u32,
}

impl WorldBorderRenderer {
    pub fn new(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        format: wgpu::TextureFormat,
        assets_root: &std::path::Path,
    ) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("World Border Shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("world_border.wgsl").into()),
        });

        let path = assets_root.join(FORCEFIELD_TEXTURE);
        let (image, width, height) = match image::open(&path) {
            Ok(img) => {
                let rgba = img.to_rgba8();
                let (w, h) = rgba.dimensions();
                (rgba, w, h)
            }
            Err(err) => {
                crate::vlog!(
                    "[BORDURE] {} introuvable ou illisible ({}) : texture de repli",
                    path.display(),
                    err
                );
                (
                    image::RgbaImage::from_pixel(1, 1, image::Rgba([255, 255, 255, 255])),
                    1,
                    1,
                )
            }
        };
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("World Border Texture"),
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
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        // UV répétées (`forcefield.png` carrelée le long de la paroi).
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("World Border Sampler"),
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::Repeat,
            address_mode_w: wgpu::AddressMode::Repeat,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::FilterMode::Nearest,
            ..Default::default()
        });

        let bind_group_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("World Border Bind Group Layout"),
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
                            std::mem::size_of::<WorldBorderUniforms>() as u64,
                        ),
                    },
                    count: None,
                },
            ],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("World Border Pipeline Layout"),
            bind_group_layouts: &[&bind_group_layout],
            push_constant_ranges: &[],
        });

        let ubo = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("World Border UBO"),
            size: std::mem::size_of::<WorldBorderUniforms>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("World Border Bind Group"),
            layout: &bind_group_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&view),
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
            label: Some("World Border Pipeline"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: "vs_main",
                buffers: &[WorldBorderVertex::desc()],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: "fs_main",
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    // `blendFuncSeparate(SRC_ALPHA, ONE, ONE, ZERO)`.
                    blend: Some(wgpu::BlendState {
                        color: wgpu::BlendComponent {
                            src_factor: wgpu::BlendFactor::SrcAlpha,
                            dst_factor: wgpu::BlendFactor::One,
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
                // `RenderSystem.disableCull()`.
                cull_mode: None,
                polygon_mode: wgpu::PolygonMode::Fill,
                unclipped_depth: false,
                conservative: false,
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: wgpu::TextureFormat::Depth32Float,
                // `depthMask(useShaderTransparency())` = false en graphismes
                // normaux.
                depth_write_enabled: false,
                depth_compare: wgpu::CompareFunction::LessEqual,
                stencil: wgpu::StencilState::default(),
                // `polygonOffset(-3, -3)`.
                bias: wgpu::DepthBiasState {
                    constant: -3,
                    slope_scale: -3.0,
                    clamp: 0.0,
                },
            }),
            multisample: wgpu::MultisampleState::default(),
            multiview: None,
        });

        let vertex_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("World Border Vertex Buffer"),
            contents: bytemuck::cast_slice(&[WorldBorderVertex {
                position: [0.0; 3],
                uv: [0.0; 2],
            }]),
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
        });
        let index_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("World Border Index Buffer"),
            contents: bytemuck::cast_slice(&[0u32]),
            usage: wgpu::BufferUsages::INDEX | wgpu::BufferUsages::COPY_DST,
        });

        Self {
            pipeline,
            bind_group,
            ubo,
            vertex_buffer,
            vertex_capacity: 1,
            index_buffer,
            index_capacity: 1,
            index_count: 0,
            center_x: 0.0,
            center_z: 0.0,
            size: crate::world::world_border::MAX_SIZE,
            color: crate::world::world_border::BorderStatus::Stationary.color(),
            built_key: None,
            quad_count: 0,
        }
    }

    /// Publie l'état courant (centre, taille interpolée, couleur de statut).
    pub fn set_world_border(&mut self, center_x: f64, center_z: f64, size: f64, color: u32) {
        if self.center_x != center_x
            || self.center_z != center_z
            || self.size != size
            || self.color != color
        {
            self.center_x = center_x;
            self.center_z = center_z;
            self.size = size;
            self.color = color;
            self.built_key = None;
        }
    }

    /// Nombre de quads dessinés au dernier `prepare` (diagnostic).
    pub fn quad_count(&self) -> u32 {
        self.quad_count
    }

    /// Prépare la frame : reconstruit la géométrie si la caméra ou l'état de la
    /// bordure a changé, puis met à jour l'uniform.
    pub fn prepare(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        mvp: &[[f32; 4]; 4],
        camera: [f32; 3],
        render_distance_chunks: i32,
        animation_time: f32,
    ) {
        let d0 = (render_distance_chunks.max(1) as f64) * 16.0;
        let depth_far = d0 * 4.0;
        let bounds = WallBounds::from_center(
            self.center_x,
            self.center_z,
            self.size,
            crate::world::world_border::ABSOLUTE_MAX_SIZE as f64,
        );
        let (cam_x, cam_z) = (camera[0] as f64, camera[2] as f64);
        let visible = wall_visible(&bounds, cam_x, cam_z, d0);
        let alpha = if visible {
            wall_alpha(&bounds, cam_x, cam_z, d0)
        } else {
            0.0
        };
        if !visible || alpha <= 0.0 || self.size <= 0.0 {
            self.index_count = 0;
            self.quad_count = 0;
            return;
        }

        let key = (
            self.center_x.to_bits(),
            self.center_z.to_bits(),
            self.size.to_bits(),
            self.color as u64,
            camera[0].to_bits() as u64 | ((camera[2].to_bits() as u64) << 32),
            ((camera[1].to_bits() as u64) << 32)
                ^ ((render_distance_chunks as u64) << 16),
        );
        if self.built_key != Some(key) {
            let (verts, indices) =
                build_wall_geometry(&bounds, [cam_x, camera[1] as f64, cam_z], d0, depth_far);
            self.built_key = Some(key);
            self.quad_count = (indices.len() / 6) as u32;
            if verts.len() > self.vertex_capacity {
                self.vertex_capacity = verts.len().next_power_of_two().max(1);
                self.vertex_buffer = device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("World Border Vertex Buffer (grown)"),
                    size: (self.vertex_capacity * std::mem::size_of::<WorldBorderVertex>())
                        as u64,
                    usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                });
            }
            if indices.len() > self.index_capacity {
                self.index_capacity = indices.len().next_power_of_two().max(1);
                self.index_buffer = device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("World Border Index Buffer (grown)"),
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
        }

        let r = ((self.color >> 16) & 255) as f32 / 255.0;
        let g = ((self.color >> 8) & 255) as f32 / 255.0;
        let b = (self.color & 255) as f32 / 255.0;
        let uniforms = WorldBorderUniforms {
            mvp: *mvp,
            camera_pos: [camera[0], camera[1], camera[2], 0.0],
            color: [r, g, b, alpha],
            uv_scroll: uv_scroll(animation_time as f64 * 1000.0, camera[1] as f64),
            _pad: [0.0; 2],
        };
        queue.write_buffer(&self.ubo, 0, bytemuck::bytes_of(&uniforms));
    }

    /// Dessine les parois (après la pluie/neige, comme Vanilla).
    pub fn draw<'a>(&'a self, pass: &mut wgpu::RenderPass<'a>) {
        if self.index_count == 0 {
            return;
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

    #[test]
    fn uv_animees() {
        // 1500 ms : f3 = 0.5 ; camY = 0 → f4 = 0.
        assert_eq!(uv_scroll(1500.0, 0.0), [0.5, 0.5]);
        // camY = 1.5 → frac(0.75) = 0.75 → f4 = -0.75.
        assert_eq!(uv_scroll(1500.0, 1.5), [0.5, -0.25]);
        // camY négatif : frac(-0.75) = 0.25 → f4 = -0.25.
        assert_eq!(uv_scroll(0.0, -1.5), [0.0, -0.25]);
        // Défilement cyclique toutes les 3000 ms (`% 3000`).
        assert_eq!(uv_scroll(3000.0, 0.0)[0], 0.0);
        assert_eq!(uv_scroll(2999.0, 0.0)[0], 2999.0 / 3000.0);
    }

    #[test]
    fn alpha_et_visibilite_vanilla() {
        let b = WallBounds::from_center(0.0, 0.0, 100.0, 29_999_984.0);
        assert_eq!((b.min_x, b.max_x), (-50.0, 50.0));
        // `d0` plus petit que la demi-taille : le centre est loin des quatre
        // bords, aucune paroi n'est dans la fenêtre.
        assert!(!wall_visible(&b, 0.0, 0.0, 16.0));
        let d0 = 64.0;
        // Avec d0 = 64 > demi-taille (50), le centre est à moins de d0 du bord
        // : Vanilla dessine la paroi (alpha non nul).
        assert!(wall_visible(&b, 0.0, 0.0, d0));
        // Près du bord maxX : visible.
        assert!(wall_visible(&b, 20.0, 0.0, d0));
        // Dehors : visible aussi.
        assert!(wall_visible(&b, 200.0, 0.0, d0));
        // Alpha : grande bordure (demi-taille 500) pour parcourir toute la
        // fenêtre. Au bord maxX, distance 0 → 1.
        let big = WallBounds::from_center(0.0, 0.0, 1000.0, 29_999_984.0);
        assert!((wall_alpha(&big, 500.0, 0.0, d0) - 1.0).abs() < 1e-6);
        // À mi-fenêtre : (0.5)^4 = 0.0625.
        assert!((wall_alpha(&big, 500.0 - 32.0, 0.0, d0) - 0.0625).abs() < 1e-6);
        // À la limite de la fenêtre : 0. (Au-delà, `pow` repasse positif puis
        // est borné à 1 ; Vanilla ne dessine jamais cette zone, `wall_visible`
        // exige un bord à moins de d0.)
        assert_eq!(wall_alpha(&big, 500.0 - 64.0, 0.0, d0), 0.0);
        assert_eq!(wall_alpha(&big, 0.0, 0.0, d0), 1.0);
        // Dehors : distance négative → alpha borné à 1.
        assert_eq!(wall_alpha(&big, 600.0, 0.0, d0), 1.0);
    }

    #[test]
    fn geometrie_parois_et_uv_de_base() {
        let b = WallBounds::from_center(0.0, 0.0, 20.0, 29_999_984.0);
        let (verts, indices) = build_wall_geometry(&b, [15.0, 70.0, 0.0], 64.0, 256.0);
        // maxX (camX 15 > 10−64) et minX (15 < −10+64) ; maxZ (0 > 10−64) et
        // minZ (0 < −10+64) : les quatre parois sont visibles.
        assert_eq!(indices.len() % 6, 0);
        assert_eq!(verts.len(), indices.len() / 6 * 4);

        // Quatre parois de 20 quads (plage [-10, 10]).
        assert_eq!(indices.len() / 6, 4 * 20);
        assert_eq!(verts.len(), 4 * 20 * 4);

        // Ordre Vanilla : maxX, minX, maxZ, minZ. Face maxX :
        // x relatif = 10 − 15 = −5, premier quad z relatif -10 → -9.
        let max_x = &verts[0..80];
        assert!((max_x[0].position[0] + 5.0).abs() < 1e-6);
        assert!((max_x[0].position[2] + 10.0).abs() < 1e-6);
        assert!((max_x[1].position[2] + 9.0).abs() < 1e-6);
        assert_eq!(max_x[0].position[1], -256.0);
        assert_eq!(max_x[2].position[1], 256.0);
        // UV de base : f6 = floor(-10) & 1 = 0 ; U = 0 puis −0.5 ; V bas = 256,
        // haut = 0 (le décalage f3/f4 est ajouté par l'uniform).
        assert_eq!(max_x[0].uv, [0.0, 256.0]);
        assert_eq!(max_x[1].uv, [-0.5, 256.0]);
        assert_eq!(max_x[3].uv, [0.0, 0.0]);

        // Face minX : x relatif = -10 − 15 = −25 ; U positif (f9 = 0, +0.5).
        let min_x = &verts[80..160];
        assert!((min_x[0].position[0] + 25.0).abs() < 1e-6);
        assert_eq!(min_x[1].uv, [0.5, 256.0]);
        // Face maxZ / minZ : z relatif = +10 / −10 (camZ = 0).
        assert!((verts[160].position[2] - 10.0).abs() < 1e-6);
        assert!((verts[240].position[2] + 10.0).abs() < 1e-6);
    }

    #[test]
    fn geometrie_hors_fenetre_vide() {
        let b = WallBounds::from_center(0.0, 0.0, 100.0, 29_999_984.0);
        // Caméra loin à l'intérieur : aucune paroi dans la fenêtre.
        let (verts, indices) = build_wall_geometry(&b, [0.0, 70.0, 0.0], 16.0, 64.0);
        assert!(verts.is_empty());
        assert!(indices.is_empty());
        // d0 nul : rien.
        let (verts, indices) = build_wall_geometry(&b, [0.0, 70.0, 0.0], 0.0, 0.0);
        assert!(verts.is_empty() && indices.is_empty());
    }
}
