// render/gui/mod.rs - Renderer d'interface 2D style Minecraft (menus, HUD, texte)
pub mod shapes;
pub mod text;

pub use text::{char_width, WHITE};

use bytemuck::{Pod, Zeroable};
use crate::render::atlas_dynamic::FastStringMap;

use text::{compute_font_widths, compute_sga_font_widths};

/// Vertex GUI : position écran (px) + UV locales + sous-rect atlas + répétition + teinte
#[repr(C)]
#[derive(Copy, Clone, Debug, Pod, Zeroable)]
pub struct GuiVertex {
    pub position: [f32; 2],
    pub uv: [f32; 2],
    pub uv_min: [f32; 2],
    pub uv_max: [f32; 2],
    pub repeat: [f32; 2],
    pub color: [f32; 4],
}

impl GuiVertex {
    pub fn desc() -> wgpu::VertexBufferLayout<'static> {
        use wgpu::{VertexAttribute, VertexBufferLayout, VertexFormat, VertexStepMode};
        VertexBufferLayout {
            array_stride: std::mem::size_of::<GuiVertex>() as wgpu::BufferAddress,
            step_mode: VertexStepMode::Vertex,
            attributes: &[
                VertexAttribute {
                    offset: 0,
                    shader_location: 0,
                    format: VertexFormat::Float32x2,
                },
                VertexAttribute {
                    offset: 8,
                    shader_location: 1,
                    format: VertexFormat::Float32x2,
                },
                VertexAttribute {
                    offset: 16,
                    shader_location: 2,
                    format: VertexFormat::Float32x2,
                },
                VertexAttribute {
                    offset: 24,
                    shader_location: 3,
                    format: VertexFormat::Float32x2,
                },
                VertexAttribute {
                    offset: 32,
                    shader_location: 4,
                    format: VertexFormat::Float32x2,
                },
                VertexAttribute {
                    offset: 40,
                    shader_location: 5,
                    format: VertexFormat::Float32x4,
                },
            ],
        }
    }
}

#[repr(C)]
#[derive(Copy, Clone, Debug, Pod, Zeroable)]
struct GuiUniforms {
    projection: [[f32; 4]; 4],
}

/// Région d'une texture dans l'atlas (bornes normalisées + taille source en pixels)
#[derive(Clone, Copy)]
pub struct AtlasRegion {
    pub uv_min: [f32; 2],
    pub uv_max: [f32; 2],
    pub tex_w: f32,
    pub tex_h: f32,
}

/// Renderer GUI : quads 2D texturés depuis l'atlas
pub struct GuiRenderer {
    pipeline: wgpu::RenderPipeline,
    uniform_buffer: wgpu::Buffer,
    uniform_bind_group: wgpu::BindGroup,
    texture_bind_group: wgpu::BindGroup,
    vertex_buffer: wgpu::Buffer,
    vertex_capacity: usize,
    pub vertices: Vec<GuiVertex>,
    pub screen: (f32, f32),
    regions: FastStringMap<AtlasRegion>,
    /// Largeur d'avance de chaque glyphe (calculée depuis font/ascii.png)
    font_widths: [f32; 256],
    /// Largeurs de la police SGA (`minecraft:alt`, ascii_sga.png).
    font_widths_sga: [f32; 256],
    /// Table des glyphes de la police par défaut 1.20.1 (unicode + accents).
    font_glyphs: text::GlyphMap,
    /// Table dense `0..128` dérivée de `font_glyphs` (repli `?` inclus) :
    /// évite un hachage par caractère pour le texte ASCII (GUI, HUD, chat).
    ascii_glyphs: text::AsciiGlyphs,
    /// Régions d'atlas résolues des trois planches de police (ASCII,
    /// accentuée, non-latin européen) : un texte n'a plus à refaire un hachage
    /// `regions.get(nom)` par glyphe.
    font_region_ascii: Option<AtlasRegion>,
    font_region_accented: Option<AtlasRegion>,
    font_region_nonlatin: Option<AtlasRegion>,
    pub enabled: bool,
}

impl GuiRenderer {
    pub fn new(
        device: &wgpu::Device,
        atlas_region_map: &FastStringMap<AtlasRegion>,
        atlas_view: &wgpu::TextureView,
        atlas_sampler: &wgpu::Sampler,
        target_format: wgpu::TextureFormat,
    ) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("GUI Shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("../../gui.wgsl").into()),
        });

        // Uniform layout (projection)
        let uniform_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("GUI Uniform Layout"),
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

        // Texture layout (atlas)
        let texture_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("GUI Texture Layout"),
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

        let uniform_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("GUI Uniform Buffer"),
            size: std::mem::size_of::<GuiUniforms>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let uniform_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("GUI Uniform Bind Group"),
            layout: &uniform_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: uniform_buffer.as_entire_binding(),
            }],
        });

        let texture_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("GUI Texture Bind Group"),
            layout: &texture_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(atlas_view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(atlas_sampler),
                },
            ],
        });

        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("GUI Pipeline Layout"),
            bind_group_layouts: &[&uniform_layout, &texture_layout],
            push_constant_ranges: &[],
        });

        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("GUI Pipeline"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: "vs_main",
                buffers: &[GuiVertex::desc()],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: "fs_main",
                targets: &[Some(wgpu::ColorTargetState {
                    format: target_format,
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

        let vertex_capacity: usize = 6 * 1024; // 1024 quads
        let vertex_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("GUI Vertex Buffer"),
            size: (vertex_capacity * std::mem::size_of::<GuiVertex>()) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let font_glyphs = text::load_font_glyphs();
        let ascii_glyphs = text::build_ascii_glyph_table(&font_glyphs);
        let font_region_ascii = atlas_region_map.get(text::REGION_ASCII).copied();
        let font_region_accented = atlas_region_map.get(text::REGION_ACCENTED).copied();
        let font_region_nonlatin = atlas_region_map.get(text::REGION_NONLATIN).copied();
        Self {
            pipeline,
            uniform_buffer,
            uniform_bind_group,
            texture_bind_group,
            vertex_buffer,
            vertex_capacity,
            vertices: Vec::new(),
            screen: (1280.0, 720.0),
            regions: atlas_region_map.clone(),
            font_widths: compute_font_widths(),
            font_widths_sga: compute_sga_font_widths(),
            font_glyphs,
            ascii_glyphs,
            font_region_ascii,
            font_region_accented,
            font_region_nonlatin,
            enabled: true,
        }
    }

    /// Met à jour la projection orthographique (origine en haut à gauche)
    pub fn set_screen(&mut self, queue: &wgpu::Queue, width: u32, height: u32) {
        let (w, h) = (width as f32, height as f32);
        self.screen = (w, h);
        let uniforms = GuiUniforms {
            projection: [
                [2.0 / w, 0.0, 0.0, 0.0],
                [0.0, -2.0 / h, 0.0, 0.0],
                [0.0, 0.0, -1.0, 0.0],
                [-1.0, 1.0, 0.0, 1.0],
            ],
        };
        queue.write_buffer(&self.uniform_buffer, 0, bytemuck::bytes_of(&uniforms));
    }

    pub fn begin(&mut self) {
        self.vertices.clear();
    }

    /// L'atlas GUI contient-il cette texture ? (`load_all_textures` charge tous
    /// les PNG d'`assets/` au démarrage ; sert au repli des icônes d'items.)
    pub fn has_region(&self, name: &str) -> bool {
        if let Some(id) = crate::render::item_atlas::block_icon_id(name) {
            return crate::render::item_atlas::block_model_icon_available(id, |key| {
                self.regions.contains_key(key)
            });
        }
        if let Some(id) = crate::render::item_atlas::block_model_icon_id(name) {
            return crate::render::item_atlas::block_model_icon_available(id, |key| {
                self.regions.contains_key(key)
            });
        }
        if let Some(id) = crate::render::item_atlas::item_layers_id(name) {
            return crate::render::item_atlas::item_layers_available(id, |key| {
                self.regions.contains_key(key)
            });
        }
        self.regions.contains_key(name)
    }

    /// Calcule la largeur d'un texte
    pub fn text_width(&self, text: &str, scale: f32) -> f32 {
        let mut w = 0.0;
        for ch in text.chars() {
            w += self.glyph_for(ch).advance * scale;
        }
        w
    }

    /// Largeur d'un texte dans la police SGA (`minecraft:alt`), en pixels GUI.
    pub fn text_width_sga(&self, text: &str, scale: f32) -> f32 {
        let mut w = 0.0;
        for ch in text.chars() {
            let code = text::cp437_code(ch) as usize;
            let cw = self.font_widths_sga[code].max(1.0);
            w += (cw + 1.0) * scale;
        }
        w
    }

    /// Tronque un texte SGA à `max_width` pixels GUI
    /// (`StringSplitter.headByWidth`, utilisé par `EnchantmentNames`).
    pub fn sga_head_by_width(&self, text: &str, max_width: f32) -> String {
        text::head_by_width(text, max_width, &self.font_widths_sga)
    }

    /// Envoie les vertices sur le GPU et rend le GUI.
    pub fn render(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        view: &wgpu::TextureView,
    ) {
        if self.vertices.is_empty() {
            return;
        }
        // (Re)allocation du buffer si nécessaire
        if self.vertices.len() > self.vertex_capacity {
            self.vertex_capacity = (self.vertices.len() * 2).next_power_of_two();
            self.vertex_buffer = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("GUI Vertex Buffer (grown)"),
                size: (self.vertex_capacity * std::mem::size_of::<GuiVertex>()) as u64,
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
        }
        queue.write_buffer(&self.vertex_buffer, 0, bytemuck::cast_slice(&self.vertices));

        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("GUI Pass"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            occlusion_query_set: None,
            timestamp_writes: None,
        });
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &self.uniform_bind_group, &[]);
        pass.set_bind_group(1, &self.texture_bind_group, &[]);
        pass.set_vertex_buffer(0, self.vertex_buffer.slice(..));
        pass.draw(0..self.vertices.len() as u32, 0..1);
    }
}
