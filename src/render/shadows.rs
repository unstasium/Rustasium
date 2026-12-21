// render/shadows.rs - Ombres portées des entités (quad `misc/shadow.png`).
//
// Vanilla `EntityRenderDispatcher.renderShadow` projette l'ombre sur les
// blocs voisins (plusieurs quads, atténuation par distance/lightmap) ; ce
// module est une **simplification de portage** : un seul quad horizontal au
// sol sous l'entité, texturé par `textures/misc/shadow.png`. Le rayon suit
// `shadowRadius` des renderers, mais le `SHADOW_LIFT` (0.02) et l'absence de
// projection multi-blocs sont des écarts documentés, pas des valeurs Vanilla.
//
// Les positions sont envoyées en **espace monde** (comme les entités). Pas de
// dépendance UI.

/// Demi-taille par défaut d'une ombre (rayon Vanilla d'un mob humanoïde).
pub const DEFAULT_SHADOW_RADIUS: f32 = 0.5;
/// Décalage vertical du décalque (évite le z-fighting avec le sol).
pub const SHADOW_LIFT: f32 = 0.02;

#[repr(C)]
#[derive(Copy, Clone, Debug, bytemuck::Pod, bytemuck::Zeroable)]
struct ShadowVertex {
    position: [f32; 3],
    uv: [f32; 2],
}

impl ShadowVertex {
    fn desc() -> wgpu::VertexBufferLayout<'static> {
        wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<Self>() as wgpu::BufferAddress,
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

#[repr(C)]
#[derive(Copy, Clone, Debug, bytemuck::Pod, bytemuck::Zeroable)]
struct ShadowUniforms {
    mvp: [[f32; 4]; 4],
}

/// Rendu des ombres d'entités (un seul draw indexé pour toutes les ombres).
pub struct ShadowRenderer {
    pipeline: wgpu::RenderPipeline,
    bind_group: wgpu::BindGroup,
    ubo: wgpu::Buffer,
    vertex_buffer: wgpu::Buffer,
    vertex_capacity: usize,
    index_buffer: wgpu::Buffer,
    index_capacity: usize,
    index_count: u32,
    /// Positions au sol des entités (pieds) et rayons.
    shadows: Vec<([f32; 3], f32)>,
    /// Piles d'items au sol (`ItemEntityRenderer.shadowRadius = 0.15`).
    items: Vec<([f32; 3], f32)>,
    /// Entités non-vivantes (`TntRenderer`/`FallingBlockRenderer` : 0.5).
    projectiles: Vec<([f32; 3], f32)>,
    player: Option<[f32; 3]>,
}

impl ShadowRenderer {
    pub fn new(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        format: wgpu::TextureFormat,
        assets_root: &std::path::Path,
    ) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Shadow Shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("shadow.wgsl").into()),
        });

        let path = assets_root.join("minecraft/textures/misc/shadow.png");
        let image = match image::open(&path) {
            Ok(img) => img.to_rgba8(),
            Err(err) => {
                crate::vlog!(
                    "[OMBRES] {} introuvable ou illisible ({}) : ombres désactivées",
                    path.display(),
                    err
                );
                image::RgbaImage::from_pixel(1, 1, image::Rgba([0, 0, 0, 0]))
            }
        };
        let (w, h) = image.dimensions();
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("Shadow Texture"),
            size: wgpu::Extent3d {
                width: w,
                height: h,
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
                bytes_per_row: Some(4 * w),
                rows_per_image: Some(h),
            },
            wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
        );
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        // `shadow.png` : alpha doux → filtrage linéaire.
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("Shadow Sampler"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            address_mode_w: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::FilterMode::Nearest,
            ..Default::default()
        });

        let bind_group_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("Shadow Bind Group Layout"),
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
                    visibility: wgpu::ShaderStages::VERTEX,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: wgpu::BufferSize::new(
                            std::mem::size_of::<ShadowUniforms>() as u64,
                        ),
                    },
                    count: None,
                },
            ],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("Shadow Pipeline Layout"),
            bind_group_layouts: &[&bind_group_layout],
            push_constant_ranges: &[],
        });
        let ubo = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Shadow UBO"),
            size: std::mem::size_of::<ShadowUniforms>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Shadow Bind Group"),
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
            label: Some("Shadow Pipeline"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: "vs_main",
                buffers: &[ShadowVertex::desc()],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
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
                // `RenderType.entityShadow` : test de profondeur, pas d'écriture.
                depth_write_enabled: false,
                depth_compare: wgpu::CompareFunction::LessEqual,
                stencil: wgpu::StencilState::default(),
                bias: wgpu::DepthBiasState::default(),
            }),
            multisample: wgpu::MultisampleState::default(),
            multiview: None,
        });

        let vertex_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Shadow Vertex Buffer"),
            size: (256 * std::mem::size_of::<ShadowVertex>()) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let index_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Shadow Index Buffer"),
            size: (384 * std::mem::size_of::<u32>()) as u64,
            usage: wgpu::BufferUsages::INDEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        Self {
            pipeline,
            bind_group,
            ubo,
            vertex_buffer,
            vertex_capacity: 256,
            index_buffer,
            index_capacity: 384,
            index_count: 0,
            shadows: Vec::new(),
            items: Vec::new(),
            projectiles: Vec::new(),
            player: None,
        }
    }

    /// Remplace la liste des ombres d'entités (positions = pieds, échelle).
    pub fn set_entities(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        entities: &[crate::render::entity::EntityRenderData],
    ) {
        self.shadows.clear();
        self.shadows.extend(
            entities
                .iter()
                .map(|e| (e.position, DEFAULT_SHADOW_RADIUS * e.scale.max(0.1))),
        );
        self.rebuild(device, queue);
    }

    /// Ombres des piles d'items au sol (`ItemEntityRenderer.shadowRadius`).
    pub fn set_items(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        items: &[crate::entity::ItemEntity],
        partial: f32,
    ) {
        self.items.clear();
        self.items.extend(items.iter().map(|it| {
            (
                crate::render::models::lerp_render_position(
                    [it.prev_position.x, it.prev_position.y, it.prev_position.z],
                    [it.position.x, it.position.y, it.position.z],
                    partial,
                ),
                0.15,
            )
        }));
        self.rebuild(device, queue);
    }

    /// Ombres des entités non-vivantes (`TNT`/blocs tombants : rayon 0.5).
    /// Les projectiles (flèches, œufs…) n'ont pas d'ombre Vanilla
    /// (`EntityRenderer.shadowRadius` par défaut = 0).
    pub fn set_projectiles(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        shadows: &[([f32; 3], f32)],
    ) {
        if self.projectiles.len() == shadows.len()
            && self.projectiles.iter().zip(shadows).all(|(a, b)| a == b)
        {
            return;
        }
        self.projectiles.clear();
        self.projectiles.extend_from_slice(shadows);
        self.rebuild(device, queue);
    }

    /// Ombre du joueur (vue 3ᵉ personne), `None` pour la retirer.
    pub fn set_player(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        feet: Option<[f32; 3]>,
    ) {
        self.player = feet;
        self.rebuild(device, queue);
    }

    /// Nombre d'ombres à dessiner.
    pub fn count(&self) -> u32 {
        self.index_count / 6
    }

    fn rebuild(&mut self, device: &wgpu::Device, queue: &wgpu::Queue) {
        let mut verts: Vec<ShadowVertex> = Vec::new();
        let mut indices: Vec<u32> = Vec::new();
        let all = self
            .shadows
            .iter()
            .copied()
            .chain(self.items.iter().copied())
            .chain(self.projectiles.iter().copied())
            .chain(self.player.map(|p| (p, DEFAULT_SHADOW_RADIUS * 1.6)));
        for (pos, radius) in all {
            let y = pos[1] + SHADOW_LIFT;
            let r = radius.max(0.05);
            let base = verts.len() as u32;
            let corners = [
                ([pos[0] - r, y, pos[2] + r], [0.0f32, 0.0]),
                ([pos[0] + r, y, pos[2] + r], [1.0, 0.0]),
                ([pos[0] + r, y, pos[2] - r], [1.0, 1.0]),
                ([pos[0] - r, y, pos[2] - r], [0.0, 1.0]),
            ];
            for (p, uv) in corners {
                verts.push(ShadowVertex { position: p, uv });
            }
            indices.extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
        }
        self.index_count = indices.len() as u32;
        if verts.is_empty() {
            return;
        }
        if verts.len() > self.vertex_capacity {
            self.vertex_capacity = verts.len().next_power_of_two();
            self.vertex_buffer = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("Shadow Vertex Buffer (grown)"),
                size: (self.vertex_capacity * std::mem::size_of::<ShadowVertex>()) as u64,
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
        }
        if indices.len() > self.index_capacity {
            self.index_capacity = indices.len().next_power_of_two();
            self.index_buffer = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("Shadow Index Buffer (grown)"),
                size: (self.index_capacity * std::mem::size_of::<u32>()) as u64,
                usage: wgpu::BufferUsages::INDEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
        }
        queue.write_buffer(&self.vertex_buffer, 0, bytemuck::cast_slice(&verts));
        queue.write_buffer(&self.index_buffer, 0, bytemuck::cast_slice(&indices));
    }

    /// Met à jour la matrice caméra de la frame.
    pub fn prepare(&mut self, queue: &wgpu::Queue, mvp: &[[f32; 4]; 4]) {
        let uniforms = ShadowUniforms { mvp: *mvp };
        queue.write_buffer(&self.ubo, 0, bytemuck::bytes_of(&uniforms));
    }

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
