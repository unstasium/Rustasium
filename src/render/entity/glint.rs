// render/entity/glint.rs — Reflet d'enchantement (`Enchantment glint` / foil),
// Minecraft Java 1.20.1.
//
// Références absolues :
//   - `client/renderer/RenderType.java` l. 101-107 : `GLINT`, `GLINT_DIRECT`,
//     `ENTITY_GLINT`, `ARMOR_GLINT`, `ARMOR_ENTITY_GLINT` — pipelines
//     `POSITION_TEX`, texte `misc/enchanted_glint_item.png` (objets) /
//     `misc/enchanted_glint_entity.png` (entités et armure), `NO_CULL`,
//     `EQUAL_DEPTH_TEST`, `GLINT_TRANSPARENCY`, `GLINT_TEXTURING` (échelle 8.0)
//     / `ENTITY_GLINT_TEXTURING` (échelle 0.16), `COLOR_WRITE` ;
//   - `client/renderer/RenderStateShard.java` l. 46-52 :
//     `glint_transparency` = `blendFuncSeparate(SRC_COLOR, ONE, ZERO, ONE)` ;
//     l. 129-140 : `setupGlintTexturing(scale)` —
//       `i = (long)(millis * glintSpeed * 8.0)`,
//       `f = (i % 110000) / 110000`, `f1 = (i % 30000) / 30000`,
//       `TextureMat = translation(-f, f1, 0) · rotateZ(0.17453292) · scale(s)` ;
//   - `client/renderer/entity/ItemRenderer.java` l. 160-181 :
//     `getArmorFoilBuffer` (`armorGlint`/`armorEntityGlint`) et
//     `getFoilBufferDirect` (`glintDirect`/`entityGlintDirect`) ;
//   - `world/item/Item.java` l. 276-278 (`isFoil` = `ItemStack.isEnchanted`),
//     `ItemStack.java` l. 773-805, `EnchantedBookItem` (`isFoil` = true),
//     `SimpleFoiledItem`, `ExperienceBottleItem`, `EndCrystalItem`,
//     `EnchantedGoldenAppleItem`, `WrittenBookItem`, `CompassItem`
//     (boussole de magnétite) ;
//   - shaders fournis par le dépôt :
//     `assets/minecraft/shaders/core/rendertype_glint.fsh` —
//       `color = texture(Sampler0, texCoord0) * ColorModulator`,
//       `discard` si `a < 0.1`,
//       `fade = linear_fog_fade(...) * GlintAlpha`,
//       `fragColor = vec4(color.rgb * fade, color.a)`.
//
// `ColorModulator` vaut le blanc par défaut (`RenderSystem.shaderColor`) : la
// « teinte 0.5 » des versions antérieures à 1.19 est remplacée en 1.20.1 par
// `GlintAlpha` (option `glintStrength`, défaut 0.75). Le rendu additif
// (`SRC_COLOR, ONE`) écrase visuellement le gris du modulateur : on garde donc
// `ColorModulator = 1.0` et `GlintAlpha = 0.75`, valeurs de la référence.
//
// Textures du dépôt (aucune invention) :
//   - `assets/minecraft/textures/misc/enchanted_glint_item.png` (128×128) ;
//   - `assets/minecraft/textures/misc/enchanted_glint_entity.png` (128×128).
// `enchanted_glint_armor.png` n'existe **pas** en 1.20.1 : `RenderType`
// l. 101-102 fait utiliser `ENCHANTED_GLINT_ENTITY` pour l'armure (ce module
// suit la référence).

use bytemuck::{Pod, Zeroable};

use crate::minecraft_data::ItemMeta;

/// Clé d'atlas de la texture de reflet des objets
/// (`ItemRenderer.ENCHANTED_GLINT_ITEM` → `misc/enchanted_glint_item.png`).
pub const GLINT_ITEM_TEXTURE: &str = "minecraft_textures_misc_enchanted_glint_item";
/// Clé d'atlas de la texture de reflet des entités **et de l'armure**
/// (`ItemRenderer.ENCHANTED_GLINT_ENTITY` → `misc/enchanted_glint_entity.png`).
pub const GLINT_ENTITY_TEXTURE: &str = "minecraft_textures_misc_enchanted_glint_entity";

/// Échelle de la matrice de texture des objets (`GLINT_TEXTURING` : 8.0).
pub const GLINT_SCALE_ITEM: f32 = 8.0;
/// Échelle de la matrice de texture des entités/armures
/// (`ENTITY_GLINT_TEXTURING` : 0.16).
pub const GLINT_SCALE_ENTITY: f32 = 0.16;
/// Rotation de la matrice de texture (`Matrix4f.rotateZ(0.17453292F)`, 10°).
pub const GLINT_ROTATION_RAD: f32 = 0.174_532_92;
/// Vitesse de défilement par défaut (`Options.glintSpeed`, 0.5).
pub const GLINT_SPEED_DEFAULT: f32 = 0.5;
/// Intensité par défaut (`Options.glintStrength`, 0.75).
pub const GLINT_STRENGTH_DEFAULT: f32 = 0.75;
/// Multiplicateur de temps de `setupGlintTexturing` (`* 8.0`).
pub const GLINT_TIME_FACTOR: f64 = 8.0;
/// Période du défilement horizontal (`% 110000`).
pub const GLINT_PERIOD_U: i64 = 110_000;
/// Période du défilement vertical (`% 30000`).
pub const GLINT_PERIOD_V: i64 = 30_000;
/// `ColorModulator` par défaut (`RenderSystem.shaderColor`, blanc).
pub const GLINT_COLOR_MODULATOR: [f32; 4] = [1.0, 1.0, 1.0, 1.0];
/// Seuil d'alpha du fragment shader (`if (color.a < 0.1) discard`).
pub const GLINT_ALPHA_CUTOFF: f32 = 0.1;

/// Identifiant factice de « bloc » pour enregistrer la couche d'atlas du reflet
/// dans la table partagée (`render::atlas_layers`). Distinct des ids de blocs
/// réels et des ids d'items.
pub const GLINT_ATLAS_ID: u16 = u16::MAX;

/// Convertit des sommets `EntityVertex` (positions monde, UV de texture
/// modèle 0..1) en géométrie de reflet d'armure (`HumanoidArmorLayer.
/// renderGlint` : `RenderType.armorEntityGlint`, texture d'entité).
pub fn mesh_from_entity_vertices(
    vertices: &[super::EntityVertex],
    indices: &[u32],
    layer: u32,
    scale: f32,
) -> GlintMesh {
    let mut mesh = GlintMesh::default();
    mesh.vertices.reserve(vertices.len());
    for v in vertices {
        mesh.vertices.push(GlintVertex {
            position: v.position,
            uv: v.uv,
            layer,
            scale,
        });
    }
    mesh.indices.extend_from_slice(indices);
    mesh
}

/// Convertit des sommets `GreedyVertex` (main 1ʳᵉ personne, objets au sol) en
/// géométrie de reflet : position monde = `origin + local`, UV modèle
/// (`tex_coords`, 0..1).
pub fn mesh_from_greedy_vertices(
    vertices: &[crate::world::mesher::GreedyVertex],
    indices: &[u32],
    origin: [f32; 3],
    layer: u32,
    scale: f32,
) -> GlintMesh {
    let mut mesh = GlintMesh::default();
    mesh.vertices.reserve(vertices.len());
    for v in vertices {
        mesh.vertices.push(GlintVertex {
            position: v.world_position(origin),
            uv: v.tex_coords(),
            layer,
            scale,
        });
    }
    mesh.indices.extend_from_slice(indices);
    mesh
}

/// `GLINT_TRANSPARENCY` : `blendFuncSeparate(SRC_COLOR, ONE, ZERO, ONE)`.
pub const GLINT_BLEND: wgpu::BlendState = wgpu::BlendState {
    color: wgpu::BlendComponent {
        src_factor: wgpu::BlendFactor::Src,
        dst_factor: wgpu::BlendFactor::One,
        operation: wgpu::BlendOperation::Add,
    },
    alpha: wgpu::BlendComponent {
        src_factor: wgpu::BlendFactor::Zero,
        dst_factor: wgpu::BlendFactor::One,
        operation: wgpu::BlendOperation::Add,
    },
};

/// Nature du reflet : objet (texture `item`, échelle 8) ou entité/armure
/// (texture `entity`, échelle 0.16).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GlintKind {
    Item,
    Entity,
}

impl GlintKind {
    /// Clé de la texture dans l'atlas dynamique.
    pub fn texture_key(self) -> &'static str {
        match self {
            GlintKind::Item => GLINT_ITEM_TEXTURE,
            GlintKind::Entity => GLINT_ENTITY_TEXTURE,
        }
    }

    /// Échelle appliquée aux UV (`TexturingStateShard`).
    pub fn texture_scale(self) -> f32 {
        match self {
            GlintKind::Item => GLINT_SCALE_ITEM,
            GlintKind::Entity => GLINT_SCALE_ENTITY,
        }
    }
}

/// Un sommet de reflet : position **monde** (f32, aucune quantification — les
/// entités peuvent être loin de la caméra), UV locales du modèle, couche
/// d'atlas de la texture de reflet, échelle de texture (objets vs entités).
#[repr(C)]
#[derive(Copy, Clone, Debug, PartialEq, Pod, Zeroable)]
pub struct GlintVertex {
    pub position: [f32; 3],
    pub uv: [f32; 2],
    /// Index dans la table `atlas_layers` (rectangle du sprite de reflet).
    pub layer: u32,
    /// `GLINT_SCALE_ITEM` ou `GLINT_SCALE_ENTITY` (`TextureMat.scale`).
    pub scale: f32,
}

impl GlintVertex {
    pub const SIZE: usize = 28;

    pub fn desc() -> wgpu::VertexBufferLayout<'static> {
        const _: () = assert!(std::mem::size_of::<GlintVertex>() == GlintVertex::SIZE);
        wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<GlintVertex>() as wgpu::BufferAddress,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &[
                wgpu::VertexAttribute {
                    offset: std::mem::offset_of!(GlintVertex, position) as wgpu::BufferAddress,
                    shader_location: 0,
                    format: wgpu::VertexFormat::Float32x3,
                },
                wgpu::VertexAttribute {
                    offset: std::mem::offset_of!(GlintVertex, uv) as wgpu::BufferAddress,
                    shader_location: 1,
                    format: wgpu::VertexFormat::Float32x2,
                },
                wgpu::VertexAttribute {
                    offset: std::mem::offset_of!(GlintVertex, layer) as wgpu::BufferAddress,
                    shader_location: 2,
                    format: wgpu::VertexFormat::Uint32,
                },
                wgpu::VertexAttribute {
                    offset: std::mem::offset_of!(GlintVertex, scale) as wgpu::BufferAddress,
                    shader_location: 3,
                    format: wgpu::VertexFormat::Float32,
                },
            ],
        }
    }
}

/// Géométrie de reflet (sommets + indices) pour une passe additive.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct GlintMesh {
    pub vertices: Vec<GlintVertex>,
    pub indices: Vec<u32>,
}

impl GlintMesh {
    pub fn is_empty(&self) -> bool {
        self.vertices.is_empty() || self.indices.is_empty()
    }

    /// Ajoute un quad (ordre Vanilla : `0,1,2, 0,2,3`).
    pub fn push_quad(
        &mut self,
        corners: [[f32; 3]; 4],
        uvs: [[f32; 2]; 4],
        layer: u32,
        scale: f32,
    ) {
        let base = self.vertices.len() as u32;
        for (position, uv) in corners.into_iter().zip(uvs) {
            self.vertices.push(GlintVertex {
                position,
                uv,
                layer,
                scale,
            });
        }
        self.indices
            .extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
    }

    pub fn append(&mut self, other: &GlintMesh) {
        let base = self.vertices.len() as u32;
        self.vertices.extend_from_slice(&other.vertices);
        self.indices.extend(other.indices.iter().map(|i| i + base));
    }
}

/// Uniforme de la passe de reflet. `TextureMat` est réduite au décalage animé
/// (la rotation et l'échelle sont constantes / par sommet) : rotation constante
/// appliquée dans le shader, `scale` lue sur le sommet.
#[repr(C)]
#[derive(Copy, Clone, Debug, PartialEq, Pod, Zeroable)]
pub struct GlintUniforms {
    pub mvp: [[f32; 4]; 4],
    /// `translation(-f, f1)` de `setupGlintTexturing`.
    pub uv_offset: [f32; 2],
    /// `GlintAlpha` (`options.glintStrength`).
    pub glint_alpha: f32,
    pub _pad0: f32,
    pub fog_start: f32,
    pub fog_end: f32,
    /// Deux f32 de bourrage : `camera_pos` (vec3) doit être aligné sur 16
    /// octets dans l'uniforme WGSL (offset 96).
    pub _pad_cam0: f32,
    pub _pad_cam1: f32,
    pub camera_pos: [f32; 3],
    pub _pad1: f32,
    pub fog_color: [f32; 4],
}

impl GlintUniforms {
    /// Construit l'uniforme pour une frame (`millis` = horloge murale en ms).
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        mvp: [[f32; 4]; 4],
        millis: f64,
        glint_speed: f32,
        glint_alpha: f32,
        fog_start: f32,
        fog_end: f32,
        camera_pos: [f32; 3],
        fog_color: [f32; 4],
    ) -> Self {
        Self {
            mvp,
            uv_offset: glint_scroll(millis, glint_speed),
            glint_alpha: glint_alpha.clamp(0.0, 1.0),
            _pad0: 0.0,
            fog_start,
            fog_end,
            _pad_cam0: 0.0,
            _pad_cam1: 0.0,
            camera_pos,
            _pad1: 0.0,
            fog_color,
        }
    }
}

/// `setupGlintTexturing` : décalage `(-f, f1)` où
/// `i = (long)(millis * glintSpeed * 8.0)`,
/// `f = (i % 110000) / 110000`, `f1 = (i % 30000) / 30000`.
pub fn glint_scroll(millis: f64, glint_speed: f32) -> [f32; 2] {
    let i = (millis * glint_speed as f64 * GLINT_TIME_FACTOR) as i64;
    let f = (i.rem_euclid(GLINT_PERIOD_U)) as f32 / GLINT_PERIOD_U as f32;
    let f1 = (i.rem_euclid(GLINT_PERIOD_V)) as f32 / GLINT_PERIOD_V as f32;
    [-f, f1]
}

/// Matrice `TextureMat` de `setupGlintTexturing` (ligne majeure) :
/// `scale(s) · rotateZ(10°)` appliquée à `uv + translation`.
pub fn glint_texture_matrix(glint_speed: f32, scale: f32) -> [[f32; 2]; 2] {
    let _ = glint_speed;
    let c = GLINT_ROTATION_RAD.cos() * scale;
    let s = GLINT_ROTATION_RAD.sin() * scale;
    // Rotation Z (repère GL, row-major) : x' = c·x − s·y ; y' = s·x + c·y.
    [[c, -s], [s, c]]
}

/// Applique `TextureMat` (`M = translation · rotateZ · scale`) à une UV
/// modèle : échelle, puis rotation, puis translation `(-f, f1)`.
pub fn glint_transform_uv(uv: [f32; 2], millis: f64, glint_speed: f32, scale: f32) -> [f32; 2] {
    let offset = glint_scroll(millis, glint_speed);
    let m = glint_texture_matrix(glint_speed, scale);
    [
        m[0][0] * uv[0] + m[0][1] * uv[1] + offset[0],
        m[1][0] * uv[0] + m[1][1] * uv[1] + offset[1],
    ]
}

/// Items toujours « foil » indépendamment de leurs enchantements
/// (`isFoil` redéfini dans les classes Java, cf. en-tête).
pub const ALWAYS_FOIL_ITEMS: &[&str] = &[
    "enchanted_book",       // EnchantedBookItem.isFoil → true
    "written_book",         // WrittenBookItem.isFoil → true
    "experience_bottle",    // ExperienceBottleItem.isFoil → true
    "end_crystal",          // EndCrystalItem.isFoil → true
    "enchanted_golden_apple", // EnchantedGoldenAppleItem.isFoil → true
    "debug_stick",          // DebugStickItem.isFoil → true
];

/// Normalise `minecraft:foo` → `foo`.
fn short_name(name: &str) -> &str {
    name.rsplit(':').next().unwrap_or(name)
}

/// `ItemStack.hasFoil()` / `Item.isFoil(stack)` :
///   - `ItemStack.isEnchanted()` : `Enchantments` non vide (le livre stocke ses
///     enchantements dans `StoredEnchantments`, mais `EnchantedBookItem.isFoil`
///     renvoie **toujours** vrai) ;
///   - `SimpleFoiledItem` et les redéfinitions listées dans
///     [`ALWAYS_FOIL_ITEMS`] ;
///   - `HideFlags` ne masque que les **infobulles**, jamais le reflet
///     (`ItemStack.java` l. 599-746).
pub fn is_foil(item_name: Option<&str>, meta: Option<&ItemMeta>) -> bool {
    let lodestone_compass = meta.is_some_and(|m| m.is_lodestone_compass());
    is_foil_with_lodestone(item_name, meta, lodestone_compass)
}

/// Variante avec l'état « boussole de magnétite » (`CompassItem.isFoil` =
/// `isLodestoneCompass(stack) || super.isFoil(stack)`), porté par
/// `ItemMeta::is_lodestone_compass` (le paramètre reste pour les appels et
/// tests directs).
pub fn is_foil_with_lodestone(
    item_name: Option<&str>,
    meta: Option<&ItemMeta>,
    lodestone_compass: bool,
) -> bool {
    if let Some(meta) = meta {
        if !meta.enchantments.is_empty() {
            return true;
        }
    }
    let Some(name) = item_name.map(short_name) else {
        return false;
    };
    if name == "compass" && lodestone_compass {
        return true;
    }
    ALWAYS_FOIL_ITEMS.contains(&name)
}

// ── Rendu GPU ────────────────────────────────────────────────────────────────

/// Passe GPU du reflet : pipeline additif dédié, buffers dynamiques et
/// uniforme de frame. Deux jeux de buffers (objets / entités-autruches) sont
/// dessinés par le **même** pipeline (échelle et texture portées par le
/// sommet).
pub struct GlintRenderer {
    pipeline: wgpu::RenderPipeline,
    ubo: wgpu::Buffer,
    bind_group: wgpu::BindGroup,
    /// UBO/bind group dédiés à la main 1ʳᵉ personne (MVP caméra + pose,
    /// brouillard désactivé) : ne pas écraser l'UBO monde de la frame.
    hand_ubo: wgpu::Buffer,
    hand_bind_group: wgpu::BindGroup,
    item: GlintBuffers,
    armor: GlintBuffers,
    player: GlintBuffers,
    hand: GlintBuffers,
    projectile: GlintBuffers,
    /// Items exposés dans les cadres (`ItemFrameRenderer` → `renderStatic`
    /// → `getFoilBufferDirect`) : même pipeline additif, dessiné après la
    /// passe des block entities/décorations.
    decoration: GlintBuffers,
}

struct GlintBuffers {
    vertex: wgpu::Buffer,
    vertex_capacity: usize,
    index: wgpu::Buffer,
    index_capacity: usize,
    index_count: u32,
}

impl GlintBuffers {
    fn new(device: &wgpu::Device, label: &str) -> Self {
        let vertex_capacity = 1024;
        let index_capacity = 1536;
        Self {
            vertex: device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size: (vertex_capacity * GlintVertex::SIZE) as u64,
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }),
            vertex_capacity,
            index: device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size: (index_capacity * std::mem::size_of::<u32>()) as u64,
                usage: wgpu::BufferUsages::INDEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }),
            index_capacity,
            index_count: 0,
        }
    }

    fn upload(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, mesh: &GlintMesh) {
        self.upload_slices(device, queue, &mesh.vertices, &mesh.indices);
    }

    /// Téléverse des tranches déjà construites (tampons de travail réutilisés
    /// par le `Renderer`, sans `GlintMesh` propriétaire).
    fn upload_slices(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        vertices: &[GlintVertex],
        indices: &[u32],
    ) {
        if vertices.is_empty() || indices.is_empty() {
            self.index_count = 0;
            return;
        }
        if vertices.len() > self.vertex_capacity {
            self.vertex_capacity = (vertices.len() * 2).next_power_of_two();
            self.vertex = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("Glint Vertex Buffer (grown)"),
                size: (self.vertex_capacity * GlintVertex::SIZE) as u64,
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
        }
        if indices.len() > self.index_capacity {
            self.index_capacity = (indices.len() * 2).next_power_of_two();
            self.index = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("Glint Index Buffer (grown)"),
                size: (self.index_capacity * std::mem::size_of::<u32>()) as u64,
                usage: wgpu::BufferUsages::INDEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
        }
        queue.write_buffer(&self.vertex, 0, bytemuck::cast_slice(vertices));
        queue.write_buffer(&self.index, 0, bytemuck::cast_slice(indices));
        self.index_count = indices.len() as u32;
    }
}

impl GlintRenderer {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        device: &wgpu::Device,
        layout: &wgpu::BindGroupLayout,
        pipeline_layout: &wgpu::PipelineLayout,
        format: wgpu::TextureFormat,
        atlas_view: &wgpu::TextureView,
        atlas_sampler: &wgpu::Sampler,
        atlas_layers: &wgpu::Buffer,
        aux_origins: &wgpu::Buffer,
    ) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Glint Shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("../glint.wgsl").into()),
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("Glint Render Pipeline"),
            layout: Some(pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: "vs_main",
                buffers: &[GlintVertex::desc()],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: "fs_main",
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: Some(GLINT_BLEND),
                    write_mask: wgpu::ColorWrites::COLOR,
                })],
                compilation_options: Default::default(),
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                strip_index_format: None,
                front_face: wgpu::FrontFace::Ccw,
                // `NO_CULL` (RenderType l. 104-106).
                cull_mode: None,
                polygon_mode: wgpu::PolygonMode::Fill,
                unclipped_depth: false,
                conservative: false,
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: wgpu::TextureFormat::Depth32Float,
                // `COLOR_WRITE` : pas d'écriture de profondeur.
                depth_write_enabled: false,
                // `EQUAL_DEPTH_TEST` : le reflet épouse exactement l'item.
                depth_compare: wgpu::CompareFunction::Equal,
                stencil: wgpu::StencilState::default(),
                bias: wgpu::DepthBiasState::default(),
            }),
            multisample: wgpu::MultisampleState::default(),
            multiview: None,
        });
        let ubo = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Glint Uniform Buffer"),
            size: std::mem::size_of::<GlintUniforms>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Glint Bind Group"),
            layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(atlas_view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(atlas_sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: ubo.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: atlas_layers.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: aux_origins.as_entire_binding(),
                },
            ],
        });
        let hand_ubo = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Glint Hand Uniform Buffer"),
            size: std::mem::size_of::<GlintUniforms>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let hand_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Glint Hand Bind Group"),
            layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(atlas_view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(atlas_sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: hand_ubo.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: atlas_layers.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: aux_origins.as_entire_binding(),
                },
            ],
        });
        Self {
            pipeline,
            ubo,
            bind_group,
            hand_ubo,
            hand_bind_group,
            item: GlintBuffers::new(device, "Glint Item Buffer"),
            armor: GlintBuffers::new(device, "Glint Armor Buffer"),
            player: GlintBuffers::new(device, "Glint Player Buffer"),
            hand: GlintBuffers::new(device, "Glint Hand Buffer"),
            projectile: GlintBuffers::new(device, "Glint Projectile Buffer"),
            decoration: GlintBuffers::new(device, "Glint Decoration Buffer"),
        }
    }

    pub fn set_items(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        mesh: &GlintMesh,
    ) {
        self.item.upload(device, queue, mesh);
    }

    /// Variante de [`GlintRenderer::set_items`] prenant les tampons empruntés
    /// (scratch réutilisés du `Renderer`, aucune allocation par mise à jour).
    pub fn set_items_slices(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        vertices: &[GlintVertex],
        indices: &[u32],
    ) {
        self.item.upload_slices(device, queue, vertices, indices);
    }

    pub fn set_armor(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        mesh: &GlintMesh,
    ) {
        self.armor.upload(device, queue, mesh);
    }

    pub fn set_player(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        mesh: &GlintMesh,
    ) {
        self.player.upload(device, queue, mesh);
    }

    pub fn set_hand(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        mesh: &GlintMesh,
    ) {
        self.hand.upload(device, queue, mesh);
    }

    pub fn set_projectile(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        mesh: &GlintMesh,
    ) {
        self.projectile.upload(device, queue, mesh);
    }

    /// Reflet des items exposés dans les cadres d'objet.
    pub fn set_decorations(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        mesh: &GlintMesh,
    ) {
        self.decoration.upload(device, queue, mesh);
    }

    pub fn item_index_count(&self) -> u32 {
        self.item.index_count
    }

    pub fn armor_index_count(&self) -> u32 {
        self.armor.index_count
    }

    pub fn player_index_count(&self) -> u32 {
        self.player.index_count
    }

    pub fn hand_index_count(&self) -> u32 {
        self.hand.index_count
    }

    pub fn projectile_index_count(&self) -> u32 {
        self.projectile.index_count
    }

    pub fn decoration_index_count(&self) -> u32 {
        self.decoration.index_count
    }

    /// Écrit l'uniforme de la frame (décalage animé, alpha, brouillard).
    #[allow(clippy::too_many_arguments)]
    pub fn prepare(
        &self,
        queue: &wgpu::Queue,
        mvp: &[[f32; 4]; 4],
        millis: f64,
        glint_speed: f32,
        glint_alpha: f32,
        fog_start: f32,
        fog_end: f32,
        camera_pos: [f32; 3],
        fog_color: [f32; 4],
    ) {
        let uniforms = GlintUniforms::new(
            *mvp,
            millis,
            glint_speed,
            glint_alpha,
            fog_start,
            fog_end,
            camera_pos,
            fog_color,
        );
        queue.write_buffer(&self.ubo, 0, bytemuck::bytes_of(&uniforms));
    }

    /// Uniforme de la passe **main** : pas de brouillard (`fog_start = 0`,
    /// `fog_end` infini), caméra à l'origine du mesh main.
    #[allow(clippy::too_many_arguments)]
    pub fn prepare_hand(
        &self,
        queue: &wgpu::Queue,
        mvp: &[[f32; 4]; 4],
        millis: f64,
        glint_speed: f32,
        glint_alpha: f32,
    ) {
        let uniforms = GlintUniforms::new(
            *mvp,
            millis,
            glint_speed,
            glint_alpha,
            0.0,
            1.0e9,
            crate::render::models::HAND_ORIGIN,
            [0.0, 0.0, 0.0, 1.0],
        );
        queue.write_buffer(&self.hand_ubo, 0, bytemuck::bytes_of(&uniforms));
    }

    fn draw_buffers<'a>(
        &'a self,
        pass: &mut wgpu::RenderPass<'a>,
        bind_group: &'a wgpu::BindGroup,
        buffers: &'a GlintBuffers,
    ) {
        if buffers.index_count == 0 {
            return;
        }
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, bind_group, &[]);
        pass.set_vertex_buffer(0, buffers.vertex.slice(..));
        pass.set_index_buffer(buffers.index.slice(..), wgpu::IndexFormat::Uint32);
        pass.draw_indexed(0..buffers.index_count, 0, 0..1);
    }

    /// Reflet des items au sol (`RenderType.glintDirect`), après leur draw.
    pub fn draw_items<'a>(&'a self, pass: &mut wgpu::RenderPass<'a>) {
        self.draw_buffers(pass, &self.bind_group, &self.item);
    }

    /// Reflet des armures d'entités (`armorEntityGlint`), après la passe des
    /// entités.
    pub fn draw_armor<'a>(&'a self, pass: &mut wgpu::RenderPass<'a>) {
        self.draw_buffers(pass, &self.bind_group, &self.armor);
    }

    /// Reflet de l'armure du joueur (passe joueur, même profondeur).
    pub fn draw_player<'a>(&'a self, pass: &mut wgpu::RenderPass<'a>) {
        self.draw_buffers(pass, &self.bind_group, &self.player);
    }

    /// Reflet de l'item tenu en main 1ʳᵉ personne (passe main).
    pub fn draw_hand<'a>(&'a self, pass: &mut wgpu::RenderPass<'a>) {
        self.draw_buffers(pass, &self.hand_bind_group, &self.hand);
    }

    /// Reflet des items lancés (`ThrownItemRenderer` → `getFoilBufferDirect`).
    pub fn draw_projectile<'a>(&'a self, pass: &mut wgpu::RenderPass<'a>) {
        self.draw_buffers(pass, &self.bind_group, &self.projectile);
    }

    /// Reflet des items exposés dans les cadres d'objet, après la passe des
    /// block entities/décorations (`EQUAL_DEPTH_TEST`).
    pub fn draw_decorations<'a>(&'a self, pass: &mut wgpu::RenderPass<'a>) {
        self.draw_buffers(pass, &self.bind_group, &self.decoration);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::minecraft_data::EnchantmentInstance;

    fn meta_with(id: &str, level: i32) -> ItemMeta {
        let mut meta = ItemMeta::default();
        meta.enchantments.push(EnchantmentInstance::new(id, level));
        meta
    }

    #[test]
    fn foil_detection_matches_item_is_foil() {
        // Aucun enchantement, item ordinaire : pas de reflet.
        assert!(!is_foil(Some("diamond_sword"), None));
        assert!(!is_foil(Some("diamond_sword"), Some(&ItemMeta::default())));
        // `Enchantments` non vide → reflet (`ItemStack.isEnchanted`).
        let sharp = meta_with("sharpness", 5);
        assert!(is_foil(Some("diamond_sword"), Some(&sharp)));
        assert!(is_foil(Some("minecraft:diamond_sword"), Some(&sharp)));
        // Le nom personnalisé / les dégâts ne changent rien.
        let mut named = ItemMeta::default();
        named.custom_name = Some("Excalibur".into());
        assert!(!is_foil(Some("diamond_sword"), Some(&named)));
        // Livre enchanté : toujours foil, même sans `StoredEnchantments` lus.
        assert!(is_foil(Some("enchanted_book"), None));
        // Autres `isFoil` redéfinis.
        for name in [
            "written_book",
            "experience_bottle",
            "end_crystal",
            "enchanted_golden_apple",
        ] {
            assert!(is_foil(Some(name), None), "{name} doit briller");
        }
        // Boussole : foil seulement si magnétite.
        assert!(!is_foil(Some("compass"), None));
        assert!(is_foil_with_lodestone(Some("compass"), None, true));
        // Item inconnu sans métadonnées.
        assert!(!is_foil(None, None));
    }

    #[test]
    fn glint_scroll_matches_setup_glint_texturing() {
        // t = 0 → aucun décalage.
        assert_eq!(glint_scroll(0.0, GLINT_SPEED_DEFAULT), [0.0, 0.0]);
        // millis = 27 500, speed 0.5 → i = 110 000 → f = 0 (période 110 000).
        let s = glint_scroll(27_500.0, GLINT_SPEED_DEFAULT);
        assert!(s[0].abs() < 1e-6, "f = {0} doit reboucler à 0", s[0]);
        // décalage horizontal négatif, vertical positif.
        let s = glint_scroll(1_000.0, GLINT_SPEED_DEFAULT);
        // i = 4 000 ; f = 4 000/110 000 ; f1 = 4 000/30 000.
        assert!((s[0] + 4_000.0 / 110_000.0).abs() < 1e-6, "{s:?}");
        assert!((s[1] - 4_000.0 / 30_000.0).abs() < 1e-6, "{s:?}");
        // vitesse 0 → immobile.
        assert_eq!(glint_scroll(12_345.0, 0.0), [0.0, 0.0]);
    }

    #[test]
    fn glint_uv_is_rotated_then_scaled() {
        // UV nulle et t = 0 → UV nulle.
        assert_eq!(
            glint_transform_uv([0.0, 0.0], 0.0, GLINT_SPEED_DEFAULT, 8.0),
            [0.0, 0.0]
        );
        // uv = (1, 0), t = 0, échelle 8 : (8·cos10°, 8·sin10°).
        let uv = glint_transform_uv([1.0, 0.0], 0.0, GLINT_SPEED_DEFAULT, GLINT_SCALE_ITEM);
        assert!((uv[0] - 8.0 * GLINT_ROTATION_RAD.cos()).abs() < 1e-5, "{uv:?}");
        assert!((uv[1] - 8.0 * GLINT_ROTATION_RAD.sin()).abs() < 1e-5, "{uv:?}");
        // Entités : échelle 0.16.
        let uv = glint_transform_uv([1.0, 0.0], 0.0, GLINT_SPEED_DEFAULT, GLINT_SCALE_ENTITY);
        assert!((uv[0] - 0.16 * GLINT_ROTATION_RAD.cos()).abs() < 1e-5, "{uv:?}");
        // `M = T · R · S` : le décalage n'est ni tourné ni mis à l'échelle.
        let a = glint_transform_uv([0.0, 0.0], 1_000.0, 0.5, 3.0);
        let o = glint_scroll(1_000.0, 0.5);
        assert!((a[0] - o[0]).abs() < 1e-6, "{a:?} {o:?}");
        assert!((a[1] - o[1]).abs() < 1e-6, "{a:?} {o:?}");
    }

    #[test]
    fn blending_and_texture_constants_are_vanilla() {
        assert_eq!(GLINT_BLEND.color.src_factor, wgpu::BlendFactor::Src);
        assert_eq!(GLINT_BLEND.color.dst_factor, wgpu::BlendFactor::One);
        assert_eq!(GLINT_BLEND.color.operation, wgpu::BlendOperation::Add);
        assert_eq!(GLINT_BLEND.alpha.src_factor, wgpu::BlendFactor::Zero);
        assert_eq!(GLINT_BLEND.alpha.dst_factor, wgpu::BlendFactor::One);
        assert_eq!(GLINT_SCALE_ITEM, 8.0);
        assert_eq!(GLINT_SCALE_ENTITY, 0.16);
        assert_eq!(GLINT_ROTATION_RAD, 0.174_532_92);
        assert_eq!(GLINT_COLOR_MODULATOR, [1.0, 1.0, 1.0, 1.0]);
        assert_eq!(GLINT_STRENGTH_DEFAULT, 0.75);
        assert_eq!(GLINT_ALPHA_CUTOFF, 0.1);
        // L'armure utilise bien la texture d'entité (pas de PNG `armor`).
        assert_eq!(GlintKind::Entity.texture_key(), GLINT_ENTITY_TEXTURE);
        assert_eq!(GlintKind::Item.texture_key(), GLINT_ITEM_TEXTURE);
        assert!(GLINT_ENTITY_TEXTURE.ends_with("enchanted_glint_entity"));
        assert!(GLINT_ITEM_TEXTURE.ends_with("enchanted_glint_item"));
    }

    #[test]
    fn glint_mesh_builds_quads() {
        let mut mesh = GlintMesh::default();
        mesh.push_quad(
            [
                [0.0, 0.0, 0.0],
                [1.0, 0.0, 0.0],
                [1.0, 1.0, 0.0],
                [0.0, 1.0, 0.0],
            ],
            [[0.0, 1.0], [1.0, 1.0], [1.0, 0.0], [0.0, 0.0]],
            3,
            GLINT_SCALE_ITEM,
        );
        assert_eq!(mesh.vertices.len(), 4);
        assert_eq!(mesh.indices, vec![0, 1, 2, 0, 2, 3]);
        assert_eq!(mesh.vertices[0].layer, 3);
        assert_eq!(mesh.vertices[0].scale, 8.0);
        let mut other = GlintMesh::default();
        other.push_quad([[0.0; 3]; 4], [[0.0; 2]; 4], 4, GLINT_SCALE_ENTITY);
        mesh.append(&other);
        assert_eq!(mesh.vertices.len(), 8);
        assert_eq!(mesh.indices[6..], [4, 5, 6, 4, 6, 7]);
    }

    #[test]
    fn glint_vertex_layout_is_7_words() {
        assert_eq!(std::mem::size_of::<GlintVertex>(), 28);
        assert_eq!(GlintVertex::desc().array_stride, 28);
        let offsets: Vec<u64> = GlintVertex::desc()
            .attributes
            .iter()
            .map(|a| a.offset)
            .collect();
        assert_eq!(offsets, vec![0, 12, 20, 24]);
    }
}
