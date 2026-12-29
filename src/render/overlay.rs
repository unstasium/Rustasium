// render/overlay.rs - Overlays plein écran (`GameRenderer.renderScreenEffect`)
// et effets d'écran de `Gui.render`.
//
// Textures Vanilla `misc/underwater.png`, `misc/vignette.png`,
// `misc/white.png` (bandes noires de la longue-vue), `misc/spyglass_scope.png`,
// `block/fire_1.png` (animée) et la texture `particle` du bloc dont la caméra
// occupe la cellule, échantillonnées dans l'atlas dynamique. Aucun texte ni
// bouton : uniquement des quads colorés, dessinés après le viseur et avant le
// HUD.
//
// **Ordre Vanilla** (1.20.1) : `GameRenderer.renderItemInHand` appelle
// `ScreenEffectRenderer.renderScreenEffect` (bloc dans la tête, eau, feu) puis
// `Gui.render` dessine la vignette, la longue-vue (ou le blur de citrouille),
// la poudre de neige
// (`renderTextureOverlay(POWDER_SNOW_OUTLINE, getPercentFrozen)`) et le portail
// (`renderPortalOverlay(spinningEffectIntensity)`). `overlay_layers` fixe cet
// ordre.
//
// **Poudre de neige** : `alpha = min(getTicksFrozen(), 140) / 140`, dessinée
// seulement si `getTicksFrozen() > 0` (même hors poudreuse pendant le
// dégel). **Portail** : alpha dérivé de `spinningEffectIntensity` (lerp du
// tick partiel), `f < 1 → f⁴·0,8 + 0,2`, texture = icône de particule du bloc
// `nether_portal` (pas `misc/portal.png`, supprimé des versions modernes). La
// lave n'a **aucun** overlay plein écran en 1.20.1 (seulement un brouillard).
//
// **Bloc dans la tête** (`renderTex`) : le bloc est choisi par
// `app::gameplay::view_blocking_state` (8 échantillons de
// `getViewBlockingState` + `isViewBlocking`), la texture par
// [`block_particle_texture`] (`BlockModelShaper.getParticleIcon`, chaîne
// `parent` du modèle).
//
// **Hook d'intégration** : `Renderer::set_environment(EnvironmentOverlay { .. })`
// à appeler depuis `app/frame.rs` avec l'état des yeux (eau, feu, bloc dans la
// tête) et la vignette de survie.
//
// **Dégâts** : contrairement à une idée répandue, `Gui.render` /
// `Gui.renderVignette` / `GameRenderer` de 1.20.1 **n'appliquent aucun voile
// rouge plein écran** quand le joueur est blessé (`hurtTime` ne sert qu'à
// `bobHurt`, inclinaison caméra, et à la teinte rouge des entités). La seule
// vignette est celle de `renderVignette`, en niveaux de gris (multiplicative).
// Ne pas ajouter de teinte rouge ici sans référence Java.

use crate::render::atlas_dynamic::{AtlasEntry, AtlasEntryMap, FastStringMap};
use crate::render::EnvironmentOverlay;
use std::collections::HashMap;
use std::hash::BuildHasherDefault;
use crate::world::world::ChunkHasher;
use std::path::Path;

/// Couleur de `Gui.renderVignette` : `setColor(f1, f1, f1, 1)` en blending
/// multiplicatif (`ZERO, ONE_MINUS_SRC_COLOR`). Aucune composante rouge.
pub fn vignette_color(v: f32) -> [f32; 4] {
    let v = v.clamp(0.0, 1.0);
    [v, v, v, 1.0]
}

// ---------------------------------------------------------------------------
// `Gui.renderTextureOverlay` (poudre de neige) / `Gui.renderPortalOverlay`
// ---------------------------------------------------------------------------

/// `Gui.renderPortalOverlay` : `p_283296_ = p_283296_²`, puis encore au carré
/// (`f⁴`), puis `f · 0,8 + 0,2` — seulement si `f < 1`.
pub const PORTAL_OVERLAY_ALPHA_MIN: f32 = 0.2;

/// Alpha du quad de `renderPortalOverlay` (`setColor(1, 1, 1, f)`).
pub fn portal_overlay_alpha(intensity: f32) -> f32 {
    let mut f = intensity;
    if f < 1.0 {
        f *= f;
        f *= f;
        f = f * 0.8 + PORTAL_OVERLAY_ALPHA_MIN;
    }
    f
}

/// `Gui.render` : la poudreuse n'est dessinée que si `getTicksFrozen() > 0`,
/// avec `alpha = getPercentFrozen() = min(ticks, 140) / 140`.
pub fn powder_snow_overlay_alpha(ticks_frozen: i32) -> Option<f32> {
    if ticks_frozen <= 0 {
        None
    } else {
        Some(
            ticks_frozen.min(crate::entity::breath::TICKS_REQUIRED_TO_FREEZE) as f32
                / crate::entity::breath::TICKS_REQUIRED_TO_FREEZE as f32,
        )
    }
}

// ---------------------------------------------------------------------------
// `Gui.render` — fondu de sommeil (1.20.1)
// ---------------------------------------------------------------------------

/// Couleur de base du remplissage de sommeil : `1052704` = `0x00101020`
/// (R = 16, G = 16, B = 32), alpha calculé par [`sleep_fade_alpha`].
pub const SLEEP_FADE_RGB: [f32; 3] = [16.0 / 255.0, 16.0 / 255.0, 32.0 / 255.0];

/// `Gui.render` : `f5 = sleepTimer / 100`, puis si `f5 > 1`
/// `f5 = 1 - (sleepTimer - 100) / 10` ; le canal alpha vaut
/// `(int)(220 * f5)` (troncature Java) et n'est dessiné que si
/// `sleepTimer > 0`.
///
/// Retourne l'alpha normalisé 0..1, ou `None` quand aucun fondu n'est dessiné.
pub fn sleep_fade_alpha(sleep_timer: i32) -> Option<f32> {
    if sleep_timer <= 0 {
        return None;
    }
    let f2 = sleep_timer as f32;
    let mut f5 = f2 / 100.0;
    if f5 > 1.0 {
        f5 = 1.0 - (f2 - 100.0) / 10.0;
    }
    let alpha = (220.0 * f5) as u8;
    Some(alpha as f32 / 255.0)
}

/// Couleur ARGB du quad plein écran (`Gui.fill(guiOverlay, ..., j)`).
pub fn sleep_fade_color(sleep_timer: i32) -> Option<[f32; 4]> {
    sleep_fade_alpha(sleep_timer).map(|alpha| {
        [
            SLEEP_FADE_RGB[0],
            SLEEP_FADE_RGB[1],
            SLEEP_FADE_RGB[2],
            alpha,
        ]
    })
}

// ---------------------------------------------------------------------------
// `ScreenEffectRenderer.renderFire` (1.20.1)
// ---------------------------------------------------------------------------

/// `p_110730_.translate((float)(-(i * 2 - 1)) * 0.24F, -0.3F, 0.0F)`.
pub const FIRE_TRANSLATE: [f32; 2] = [0.24, -0.3];
/// `Axis.YP.rotationDegrees((float)(i * 2 - 1) * 10.0F)` (degrés).
pub const FIRE_ROTATION_DEG: f32 = 10.0;
/// Demi-côté du quad `(-0.5F, 0.5F)` et plan `z = -0.5F`.
pub const FIRE_HALF_SIZE: f32 = 0.5;
pub const FIRE_QUAD_Z: f32 = -0.5;
/// `.color(1.0F, 1.0F, 1.0F, 0.9F)` des quatre sommets.
pub const FIRE_COLOR: [f32; 4] = [1.0, 1.0, 1.0, 0.9];
/// `Gui.renderSpyglassOverlay` : `fill(..., -16777216)` = noir opaque.
pub const SPYGLASS_BAR_COLOR: [f32; 4] = [0.0, 0.0, 0.0, 1.0];

/// Sommet `j` du quad `i` de `renderFire`, **en espace caméra** : la
/// `PoseStack` est l'identité après le `popPose` de `renderItemInHand`, donc
/// la vue est elle aussi l'identité et `-Z` pointe devant la caméra.
///
/// `j` suit l'ordre Vanilla : 0 = (−½,−½), 1 = (½,−½), 2 = (½,½), 3 = (−½,½).
pub fn fire_corner(i: usize, j: usize) -> [f32; 3] {
    let (sx, sy) = match j {
        0 => (-1.0f32, -1.0f32),
        1 => (1.0, -1.0),
        2 => (1.0, 1.0),
        _ => (-1.0, 1.0),
    };
    let x = sx * FIRE_HALF_SIZE;
    let y = sy * FIRE_HALF_SIZE;
    let z = FIRE_QUAD_Z;
    let sign = (i * 2) as f32 - 1.0;
    let (s, c) = (sign * FIRE_ROTATION_DEG).to_radians().sin_cos();
    // `Axis.YP.rotationDegrees` (JOML) : x' = c·x + s·z, z' = −s·x + c·z.
    let rx = c * x + s * z;
    let rz = -s * x + c * z;
    [rx - sign * FIRE_TRANSLATE[0], y + FIRE_TRANSLATE[1], rz]
}

/// `GameRenderer.getProjectionMatrix` (perspective JOML, vue identité) :
/// espace caméra → pixels écran (origine haut-gauche). Le `near`/`far`
/// n'intervient pas dans `x`/`y`; `m23 = -1` donne `w = -z`.
pub fn project_camera_space(p: [f32; 3], fov_deg: f32, width: f32, height: f32) -> [f32; 2] {
    let f = 1.0 / (fov_deg.to_radians() * 0.5).tan();
    let aspect = (width / height.max(1.0)).max(1e-6);
    let w = (-p[2]).max(1e-6);
    let ndc_x = (f / aspect) * p[0] / w;
    let ndc_y = f * p[1] / w;
    [
        (ndc_x * 0.5 + 0.5) * width,
        (0.5 - ndc_y * 0.5) * height,
    ]
}

/// UV du sommet `j` du quad de feu : Vanilla miroir `x = −½` sur `f8` (u max)
/// et `y = −½` sur `f10` (v max).
///
/// Même miroir pour `renderTex` (bloc dans la tête).
///
/// ```text
/// fire_uv(0, [0.1, 0.2], [0.3, 0.4]) == [0.3, 0.4]  // (−½, −½)
/// fire_uv(2, [0.1, 0.2], [0.3, 0.4]) == [0.1, 0.2]  // (½, ½)
/// ```
pub fn fire_uv(j: usize, min: [f32; 2], max: [f32; 2]) -> [f32; 2] {
    match j {
        0 => [max[0], max[1]],
        1 => [min[0], max[1]],
        2 => [min[0], min[1]],
        _ => [max[0], min[1]],
    }
}

/// `renderFire` : `f6 = uvShrinkRatio() = 4 / atlasSize`, puis
/// `Mth.lerp(f6, u0, centre)` / `Mth.lerp(f6, u1, centre)` (idem en V).
///
/// Retourne `(min, max)` rétrécis.
pub fn fire_shrunk_uv(uv_min: [f32; 2], uv_max: [f32; 2], shrink: f32) -> ([f32; 2], [f32; 2]) {
    let centre = [
        (uv_min[0] + uv_max[0]) * 0.5,
        (uv_min[1] + uv_max[1]) * 0.5,
    ];
    let lerp = |a: f32, b: f32| a + (b - a) * shrink;
    (
        [
            lerp(uv_min[0], centre[0]),
            lerp(uv_min[1], centre[1]),
        ],
        [
            lerp(uv_max[0], centre[0]),
            lerp(uv_max[1], centre[1]),
        ],
    )
}

// ---------------------------------------------------------------------------
// `ScreenEffectRenderer.renderTex` (bloc dans la tête)
// ---------------------------------------------------------------------------

/// `renderTex` : quad `2 × 2` (`−1..1` en X/Y) en espace caméra à `z = -0,5`,
/// `color(0.1F, 0.1F, 0.1F, 1.0F)` sur les quatre sommets (aucune lumière :
/// le renderType n'a pas de lightmap).
pub const HEAD_BLOCK_COLOR: [f32; 4] = [0.1, 0.1, 0.1, 1.0];

/// Sommet `j` du quad plein écran de `renderTex` (`j` : 0 = (−1,−1),
/// 1 = (1,−1), 2 = (1,1), 3 = (−1,1)).
pub fn head_block_corner(j: usize) -> [f32; 3] {
    let (sx, sy) = match j {
        0 => (-1.0f32, -1.0f32),
        1 => (1.0, -1.0),
        2 => (1.0, 1.0),
        _ => (-1.0, 1.0),
    };
    [sx, sy, FIRE_QUAD_Z]
}

/// `BlockModelShaper.getParticleIcon(blockstate)` : texture `particle` du
/// modèle, chaîne `parent` fusionnée (racine → enfant) puis références `#var`
/// suivies — `block_model::load_block_model` ne conserve que les `elements`.
///
/// Retourne le nom du sprite dans l'atlas (`minecraft_textures_block_x`).
fn model_particle_texture(models_dir: &Path, model: &str) -> Option<String> {
    let normalize =
        |n: &str| -> String { n.strip_prefix("minecraft:").unwrap_or(n).to_string() };
    let mut chain: Vec<serde_json::Value> = Vec::new();
    let mut current = Some(normalize(model));
    while let Some(name) = current {
        let data = std::fs::read_to_string(models_dir.join(format!("{name}.json"))).ok()?;
        let json: serde_json::Value = serde_json::from_str(&data).ok()?;
        current = json
            .get("parent")
            .and_then(|p| p.as_str())
            .map(normalize);
        chain.push(json);
        if chain.len() > 32 {
            break;
        }
    }
    let mut textures: HashMap<String, String> = HashMap::new();
    for json in chain.iter().rev() {
        if let Some(map) = json.get("textures").and_then(|t| t.as_object()) {
            for (k, v) in map {
                if let Some(v) = v.as_str() {
                    textures.insert(k.clone(), v.to_string());
                }
            }
        }
    }
    let mut value = textures.get("particle")?.clone();
    for _ in 0..8 {
        let Some(reference) = value.strip_prefix('#').map(str::to_string) else {
            break;
        };
        value = textures.get(&reference)?.clone();
    }
    let path = value.strip_prefix("minecraft:").unwrap_or(&value);
    Some(format!("minecraft_textures_{}", path.replace('/', "_")))
}

/// Icône de particule du bloc (modèle de l'état par défaut). Repli : texture
/// `block/<nom>` comme `setup_registry` quand le modèle n'a pas de `particle`.
pub fn block_particle_texture(models_dir: &Path, block_name: &str) -> Option<String> {
    let model = crate::world::block_model::default_model(block_name)
        .unwrap_or_else(|| format!("block/{block_name}"));
    model_particle_texture(models_dir, &model)
        .or_else(|| Some(format!("minecraft_textures_block_{block_name}")))
}

// ---------------------------------------------------------------------------
// `Gui.renderSpyglassOverlay` (1.20.1)
// ---------------------------------------------------------------------------

/// `Mth.lerp(0.5F * deltaFrameTime, scopeScale, 1.125F)` : rampe d'entrée de
/// la longue-vue (`Gui.render`). Le facteur est borné à 1 (comme les autres
/// horloges du portage) pour qu'un `dt` aberrant ne fasse pas dépasser 1,125.
pub fn scope_scale_step(current: f32, frame_dt: f32) -> f32 {
    let delta = (0.5 * frame_dt).clamp(0.0, 1.0);
    current + (1.125 - current) * delta
}

/// `Gui.renderSpyglassOverlay` : carré `i × j` centré de côté
/// `floor(min(largeur, hauteur) × scopeScale)`, plus les quatre bandes noires
/// opaques qui masquent le reste de l'écran.
///
/// Retourne `(carré, [bas, haut, gauche, droite])` en pixels GUI, dans l'ordre
/// des `fill` de Vanilla. Les coordonnées sont normalisées (`min`/`max`) comme
/// `GuiGraphics.innerFill` : un carré plus grand que l'écran donne des bandes
/// de surface nulle ou hors écran (aucun pixel dessiné).
pub fn spyglass_rects(width: i32, height: i32, scope_scale: f32) -> ([f32; 4], [[f32; 4]; 4]) {
    let f = width.min(height) as f32;
    if f <= 0.0 {
        return (
            [0.0; 4],
            [[0.0; 4]; 4],
        );
    }
    let ratio = (width as f32 / f).min(height as f32 / f);
    let side = (f * ratio * scope_scale).floor() as i32;
    let x0 = (width - side) / 2;
    let y0 = (height - side) / 2;
    let x1 = x0 + side;
    let y1 = y0 + side;
    let rect = |ax: i32, ay: i32, bx: i32, by: i32| -> [f32; 4] {
        [
            ax.min(bx) as f32,
            ay.min(by) as f32,
            ax.max(bx) as f32,
            ay.max(by) as f32,
        ]
    };
    (
        rect(x0, y0, x1, y1),
        [
            rect(0, y1, width, height),
            rect(0, 0, width, y0),
            rect(0, y0, x0, y1),
            rect(x1, y0, width, y1),
        ],
    )
}

// ---------------------------------------------------------------------------
// Ordre des overlays
// ---------------------------------------------------------------------------

/// Une couche d'overlay, dans l'ordre de dessin Vanilla.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum OverlayLayer {
    /// `ScreenEffectRenderer.renderTex` : bloc `isViewBlocking` dans la tête
    /// (sable/gravier/terre…), dessiné **avant** l'eau et le feu.
    BlockInHead,
    /// `ScreenEffectRenderer.renderWater` (`misc/underwater.png`).
    Water,
    /// `ScreenEffectRenderer.renderFire` (`block/fire_1.png`).
    Fire,
    /// `Gui.renderVignette` (blending multiplicatif).
    Vignette,
    /// `Gui.renderSpyglassOverlay` (`misc/spyglass_scope.png`).
    Spyglass,
    /// `Gui.render` : `renderTextureOverlay(PUMPKIN_BLUR, 1.0F)` — citrouille
    /// sculptée en tête, hors longue-vue (`misc/pumpkinblur.png`).
    PumpkinBlur,
    /// `Gui.renderTextureOverlay(POWDER_SNOW_OUTLINE, percentFrozen)`
    /// (`misc/powder_snow_outline.png`).
    PowderSnow,
    /// `Gui.renderPortalOverlay(spinningEffectIntensity)` : icône de particule
    /// du bloc `nether_portal` (`block/nether_portal.png`).
    Portal,
}

/// Couches actives pour l'environnement courant, dans l'ordre de dessin.
///
/// Eau et feu viennent de `ScreenEffectRenderer` (appelé dans
/// `GameRenderer.renderLevel`, avant le GUI) ; le reste vient de `Gui.render`,
/// dans l'ordre vignette → longue-vue → poudre de neige → portail.
pub fn overlay_layers(env: &EnvironmentOverlay) -> Vec<OverlayLayer> {
    let mut layers = Vec::new();
    // `renderScreenEffect` : bloc dans la tête, puis eau, puis feu.
    if env.head_block.is_some() {
        layers.push(OverlayLayer::BlockInHead);
    }
    if env.underwater {
        layers.push(OverlayLayer::Water);
    }
    if env.on_fire {
        layers.push(OverlayLayer::Fire);
    }
    if env.vignette > 0.0 {
        layers.push(OverlayLayer::Vignette);
    }
    if env.scoping {
        layers.push(OverlayLayer::Spyglass);
    } else if env.pumpkin_blur {
        layers.push(OverlayLayer::PumpkinBlur);
    }
    // `Gui.render` : poudreuse puis portail, dans cet ordre.
    if powder_snow_overlay_alpha(env.ticks_frozen).is_some() {
        layers.push(OverlayLayer::PowderSnow);
    }
    if env.portal_intensity > 0.0 {
        layers.push(OverlayLayer::Portal);
    }
    layers
}

/// Région d'un sprite de l'atlas + `uvShrinkRatio()` du sprite
/// (`TextureAtlasSprite` : `4 / atlasSize`).
#[derive(Copy, Clone, Debug)]
struct IconRegion {
    uv_min: [f32; 2],
    uv_max: [f32; 2],
    uv_shrink: f32,
}

#[repr(C)]
#[derive(Copy, Clone, Debug, bytemuck::Pod, bytemuck::Zeroable)]
struct OverlayVertex {
    position: [f32; 2],
    uv: [f32; 2],
    color: [f32; 4],
}

impl OverlayVertex {
    fn desc() -> wgpu::VertexBufferLayout<'static> {
        wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<Self>() as wgpu::BufferAddress,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &[
                wgpu::VertexAttribute {
                    offset: 0,
                    shader_location: 0,
                    format: wgpu::VertexFormat::Float32x2,
                },
                wgpu::VertexAttribute {
                    offset: 8,
                    shader_location: 1,
                    format: wgpu::VertexFormat::Float32x2,
                },
                wgpu::VertexAttribute {
                    offset: 16,
                    shader_location: 2,
                    format: wgpu::VertexFormat::Float32x4,
                },
            ],
        }
    }
}

#[repr(C)]
#[derive(Copy, Clone, Debug, bytemuck::Pod, bytemuck::Zeroable)]
struct OverlayUniforms {
    screen: [f32; 2],
    _pad: [f32; 2],
}

/// Rendu des effets d'écran plein écran.
pub struct OverlayRenderer {
    pipeline: wgpu::RenderPipeline,
    /// Vignette : `Gui.renderVignette` utilise un blending **multiplicatif**
    /// (`ZERO, ONE_MINUS_SRC_COLOR`), distinct de l'alpha des autres overlays.
    pipeline_multiply: wgpu::RenderPipeline,
    /// Plage `[start, end)` de la vignette dans le buffer (multiplicatif) ; les
    /// sommets suivants (longue-vue) repassent en alpha.
    vignette_vertex_start: u32,
    vignette_vertex_end: u32,
    /// `Gui.scopeScale` : 0,5 hors longue-vue, rampe vers 1,125.
    scope_scale: f32,
    /// `assets/minecraft/models` : résolution de `getParticleIcon` à la demande.
    models_dir: std::path::PathBuf,
    /// Cache `bloc → région de son icône de particule` (`renderTex`).
    head_block_cache: HashMap<u16, Option<IconRegion>, BuildHasherDefault<ChunkHasher>>,
    /// `getParticleIcon(NETHER_PORTAL.defaultBlockState())` : région résolue
    /// une fois (`block/nether_portal`), utilisée par `renderPortalOverlay`.
    portal_region: Option<IconRegion>,
    bind_group: wgpu::BindGroup,
    ubo: wgpu::Buffer,
    vertex_buffer: wgpu::Buffer,
    vertex_capacity: usize,
    vertex_count: u32,
    /// Overlay d'eau dédié (`underwater.png`, sampler Repeat, UV 4×).
    underwater_bind_group: wgpu::BindGroup,
    underwater_vertex_buffer: wgpu::Buffer,
    underwater_vertex_count: u32,
    regions: FastStringMap<IconRegion>,
}

impl OverlayRenderer {
    pub fn new(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        assets_root: &Path,
        format: wgpu::TextureFormat,
        atlas_view: &wgpu::TextureView,
        atlas_sampler: &wgpu::Sampler,
        entries: &AtlasEntryMap,
    ) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Overlay Shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("overlay.wgsl").into()),
        });
        let bind_group_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("Overlay Bind Group Layout"),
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
                            std::mem::size_of::<OverlayUniforms>() as u64,
                        ),
                    },
                    count: None,
                },
            ],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("Overlay Pipeline Layout"),
            bind_group_layouts: &[&bind_group_layout],
            push_constant_ranges: &[],
        });
        let ubo = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Overlay UBO"),
            size: std::mem::size_of::<OverlayUniforms>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Overlay Bind Group"),
            layout: &bind_group_layout,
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
            ],
        });
        // `ScreenEffectRenderer.renderWater` : texture `misc/underwater.png`
        // répétée (`GL_REPEAT`), UV 4.0 + scroll. Elle est dédiée (pas dans
        // l'atlas) pour pouvoir utiliser un sampler Repeat.
        let uw_path = assets_root.join("minecraft/textures/misc/underwater.png");
        let uw_image = image::open(&uw_path)
            .map(|img| img.to_rgba8())
            .unwrap_or_else(|_| image::RgbaImage::from_pixel(16, 16, image::Rgba([0, 0, 0, 0])));
        let (uw_w, uw_h) = uw_image.dimensions();
        let uw_texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("Underwater Overlay Texture"),
            size: wgpu::Extent3d {
                width: uw_w,
                height: uw_h,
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
                texture: &uw_texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            uw_image.as_raw(),
            wgpu::ImageDataLayout {
                offset: 0,
                bytes_per_row: Some(4 * uw_w),
                rows_per_image: Some(uw_h),
            },
            wgpu::Extent3d {
                width: uw_w,
                height: uw_h,
                depth_or_array_layers: 1,
            },
        );
        let uw_view = uw_texture.create_view(&wgpu::TextureViewDescriptor::default());
        // `RenderSystem.setShaderTexture(0, UNDERWATER_LOCATION)` : filtrage
        // par défaut de TextureManager (Nearest), adressage répété.
        let uw_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("Underwater Overlay Sampler"),
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::Repeat,
            address_mode_w: wgpu::AddressMode::Repeat,
            mag_filter: wgpu::FilterMode::Nearest,
            min_filter: wgpu::FilterMode::Nearest,
            mipmap_filter: wgpu::FilterMode::Nearest,
            ..Default::default()
        });
        let underwater_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Underwater Overlay Bind Group"),
            layout: &bind_group_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&uw_view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&uw_sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: ubo.as_entire_binding(),
                },
            ],
        });
        let underwater_vertex_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Underwater Overlay Vertex Buffer"),
            size: (6 * std::mem::size_of::<OverlayVertex>()) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("Overlay Pipeline"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: "vs_main",
                buffers: &[OverlayVertex::desc()],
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
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview: None,
        });

        let mut regions: FastStringMap<IconRegion> = FastStringMap::default();
        for (name, entry) in entries {
            // `misc/*` (overlays) et `block/*` (icône de particule de
            // `renderTex`, feu `fire_1`).
            if name.starts_with("minecraft_textures_misc_")
                || name.starts_with("minecraft_textures_block_")
            {
                // `TextureAtlasSprite.uvShrinkRatio()` = 4 / atlasSize, avec
                // `atlasSize = frame_width / (u1 - u0)` (résolution de l'atlas
                // en texels d'une frame) : soit `4 · (u1 − u0) / frame_width`.
                let frame_w = entry.width.max(1) as f32;
                regions.insert(
                    name.clone(),
                    IconRegion {
                        uv_min: [entry.uv.u_min, entry.uv.v_min],
                        uv_max: [entry.uv.u_max, entry.uv.v_max],
                        uv_shrink: 4.0 * (entry.uv.u_max - entry.uv.u_min) / frame_w,
                    },
                );
            }
        }
        let models_dir = assets_root.join("minecraft/models");
        // `BlockModelShaper.getParticleIcon(NETHER_PORTAL.defaultBlockState())`
        // → `block/nether_portal` (resolu une fois, cf. `block_particle_texture`).
        let portal_region = block_particle_texture(&models_dir, "nether_portal")
            .and_then(|tex| regions.get(&tex).copied());
        let vertex_capacity = 64;
        let vertex_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Overlay Vertex Buffer"),
            size: (vertex_capacity * std::mem::size_of::<OverlayVertex>()) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        // Même shader/layout, blending multiplicatif de `Gui.renderVignette` :
        // couleur finale = dst × (1 − src), alpha = src (ONE/ZERO).
        let pipeline_multiply =
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("Overlay Vignette Pipeline"),
                layout: Some(&pipeline_layout),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: "vs_main",
                    buffers: &[OverlayVertex::desc()],
                    compilation_options: Default::default(),
                },
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: "fs_main",
                    targets: &[Some(wgpu::ColorTargetState {
                        format,
                        blend: Some(wgpu::BlendState {
                            color: wgpu::BlendComponent {
                                src_factor: wgpu::BlendFactor::Zero,
                                dst_factor: wgpu::BlendFactor::OneMinusSrc,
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
                    cull_mode: None,
                    polygon_mode: wgpu::PolygonMode::Fill,
                    unclipped_depth: false,
                    conservative: false,
                },
                depth_stencil: None,
                multisample: wgpu::MultisampleState::default(),
                multiview: None,
            });
        Self {
            pipeline,
            pipeline_multiply,
            vignette_vertex_start: u32::MAX,
            vignette_vertex_end: u32::MAX,
            scope_scale: 0.5,
            models_dir,
            head_block_cache: HashMap::default(),
            portal_region,
            bind_group,
            ubo,
            vertex_buffer,
            vertex_capacity,
            vertex_count: 0,
            underwater_bind_group,
            underwater_vertex_buffer,
            underwater_vertex_count: 0,
            regions,
        }
    }

    /// Nombre de sommets du dernier `prepare` (tous buffers confondus).
    pub fn count(&self) -> u32 {
        self.vertex_count + self.underwater_vertex_count
    }

    /// Reconstruit les quads actifs pour l'environnement courant.
    pub fn prepare(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        width: u32,
        height: u32,
        env: EnvironmentOverlay,
    ) {
        let w = width.max(1) as f32;
        let h = height.max(1) as f32;
        let mut verts: Vec<OverlayVertex> = Vec::new();
        // `Gui.render` : `scopeScale = Mth.lerp(0.5 * deltaFrameTime, … , 1.125)`
        // puis remise à 0,5 hors longue-vue.
        self.scope_scale = if env.scoping {
            scope_scale_step(self.scope_scale, env.frame_dt)
        } else {
            0.5
        };
        let region = |name: &str| self.regions.get(name).copied();
        let mut push_fullscreen = |verts: &mut Vec<OverlayVertex>, name: &str, color: [f32; 4]| {
            let Some(r) = region(name) else { return };
            push_quad(
                verts,
                [
                    ([0.0f32, 0.0f32], [r.uv_min[0], r.uv_min[1]]),
                    ([w, 0.0], [r.uv_max[0], r.uv_min[1]]),
                    ([w, h], [r.uv_max[0], r.uv_max[1]]),
                    ([0.0, h], [r.uv_min[0], r.uv_max[1]]),
                ],
                color,
            );
        };
        // `renderWater` est un quad à part avec texture Repeat + UV 4×. Il est
        // dessiné **avant** le feu (`ScreenEffectRenderer.renderScreenEffect`).
        let underwater_verts: Vec<OverlayVertex> = if env.underwater {
            let f = env.underwater_light;
            let (ox, oy) = (env.underwater_scroll[0], env.underwater_scroll[1]);
            let corners = [
                ([0.0f32, 0.0f32], [4.0 + ox, 0.0 + oy]),
                ([w, 0.0], [0.0 + ox, 0.0 + oy]),
                ([w, h], [0.0 + ox, 4.0 + oy]),
                ([0.0, h], [4.0 + ox, 4.0 + oy]),
            ];
            let color = [f, f, f, 0.1];
            let mut v = Vec::with_capacity(6);
            for &i in &[0usize, 1, 2, 0, 2, 3] {
                let (position, uv) = corners[i];
                v.push(OverlayVertex {
                    position,
                    uv,
                    color,
                });
            }
            v
        } else {
            Vec::new()
        };
        self.underwater_vertex_count = underwater_verts.len() as u32;
        if !underwater_verts.is_empty() {
            queue.write_buffer(
                &self.underwater_vertex_buffer,
                0,
                bytemuck::cast_slice(&underwater_verts),
            );
        }
        let mut vignette_start = u32::MAX;
        let mut vignette_end = u32::MAX;
        for layer in overlay_layers(&env) {
            match layer {
                OverlayLayer::BlockInHead => {
                    // `getParticleIcon(blockstate)` : texture du bloc, UV
                    // brutes (pas de `uvShrinkRatio` dans `renderTex`).
                    let Some(id) = env.head_block else { continue };
                    let cached = self.head_block_cache.get(&id).copied();
                    let region = match cached {
                        Some(region) => region,
                        None => {
                            let region = block_particle_texture(
                                &self.models_dir,
                                crate::minecraft_data::block_name(id),
                            )
                            .and_then(|tex| self.regions.get(&tex).copied());
                            self.head_block_cache.insert(id, region);
                            region
                        }
                    };
                    if let Some(r) = region {
                        let mut corners = [([0.0f32; 2], [0.0f32; 2]); 4];
                        for (j, corner) in corners.iter_mut().enumerate() {
                            *corner = (
                                project_camera_space(
                                    head_block_corner(j),
                                    env.effect_fov,
                                    w,
                                    h,
                                ),
                                fire_uv(j, r.uv_min, r.uv_max),
                            );
                        }
                        push_quad(&mut verts, corners, HEAD_BLOCK_COLOR);
                    }
                }
                OverlayLayer::Water => {}
                OverlayLayer::Fire => {
                    // `ModelBakery.FIRE_1` : `renderFire` utilise **fire_1**, pas
                    // fire_0 (dont la séquence de frames est décalée de 16).
                    if let Some(r) = region("minecraft_textures_block_fire_1") {
                        let (uv_min, uv_max) =
                            fire_shrunk_uv(r.uv_min, r.uv_max, r.uv_shrink);
                        for i in 0..2 {
                            let mut corners = [([0.0f32; 2], [0.0f32; 2]); 4];
                            for (j, corner) in corners.iter_mut().enumerate() {
                                *corner = (
                                    project_camera_space(fire_corner(i, j), env.effect_fov, w, h),
                                    fire_uv(j, uv_min, uv_max),
                                );
                            }
                            push_quad(&mut verts, corners, FIRE_COLOR);
                        }
                    }
                }
                OverlayLayer::Vignette => {
                    let start = verts.len() as u32;
                    push_fullscreen(
                        &mut verts,
                        "minecraft_textures_misc_vignette",
                        vignette_color(env.vignette.clamp(0.0, 1.0)),
                    );
                    if verts.len() as u32 > start {
                        vignette_start = start;
                        vignette_end = verts.len() as u32;
                    }
                }
                OverlayLayer::Spyglass => {
                    if let Some(scope_region) = region("minecraft_textures_misc_spyglass_scope") {
                        let (scope, bars) =
                            spyglass_rects(width as i32, height as i32, self.scope_scale);
                        push_rect(&mut verts, scope_region, scope, [1.0, 1.0, 1.0, 1.0]);
                        if let Some(white) = region("minecraft_textures_misc_white") {
                            for bar in bars {
                                push_rect(&mut verts, white, bar, SPYGLASS_BAR_COLOR);
                            }
                        }
                    }
                }
                OverlayLayer::PumpkinBlur => {
                    // `renderTextureOverlay(PUMPKIN_BLUR, 1.0F)` : plein écran,
                    // UV entières, alpha 1 (fixe dans Vanilla).
                    push_fullscreen(
                        &mut verts,
                        "minecraft_textures_misc_pumpkinblur",
                        [1.0, 1.0, 1.0, 1.0],
                    );
                }
                OverlayLayer::PowderSnow => {
                    // `renderTextureOverlay(POWDER_SNOW_OUTLINE, percentFrozen)` :
                    // quad plein écran, UV entières, `setColor(1,1,1,percent)`.
                    if let Some(alpha) = powder_snow_overlay_alpha(env.ticks_frozen) {
                        push_fullscreen(
                            &mut verts,
                            "minecraft_textures_misc_powder_snow_outline",
                            [1.0, 1.0, 1.0, alpha],
                        );
                    }
                }
                OverlayLayer::Portal => {
                    // `renderPortalOverlay` : `getParticleIcon(NETHER_PORTAL.defaultBlockState())`
                    // → `block/nether_portal`, UV entières, `setColor(1,1,1,f)`.
                    if let Some(r) = self.portal_region {
                        push_quad(
                            &mut verts,
                            [
                                ([0.0f32, 0.0f32], [r.uv_min[0], r.uv_min[1]]),
                                ([w, 0.0], [r.uv_max[0], r.uv_min[1]]),
                                ([w, h], [r.uv_max[0], r.uv_max[1]]),
                                ([0.0, h], [r.uv_min[0], r.uv_max[1]]),
                            ],
                            [
                                1.0,
                                1.0,
                                1.0,
                                portal_overlay_alpha(env.portal_intensity),
                            ],
                        );
                    }
                }
            }
        }
        self.vignette_vertex_start = vignette_start;
        self.vignette_vertex_end = vignette_end;
        self.vertex_count = verts.len() as u32;
        let uniforms = OverlayUniforms {
            screen: [w, h],
            _pad: [0.0; 2],
        };
        queue.write_buffer(&self.ubo, 0, bytemuck::bytes_of(&uniforms));
        if verts.is_empty() {
            return;
        }
        if verts.len() > self.vertex_capacity {
            self.vertex_capacity = verts.len().next_power_of_two();
            self.vertex_buffer = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("Overlay Vertex Buffer (grown)"),
                size: (self.vertex_capacity * std::mem::size_of::<OverlayVertex>()) as u64,
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
        }
        queue.write_buffer(&self.vertex_buffer, 0, bytemuck::cast_slice(&verts));
    }

    pub fn draw<'a>(&'a self, pass: &mut wgpu::RenderPass<'a>) {
        if self.vertex_count == 0 && self.underwater_vertex_count == 0 {
            return;
        }
        // `renderWater` d'abord (`ScreenEffectRenderer.renderScreenEffect` :
        // eau, puis feu), le reste suit l'ordre de `overlay_layers`.
        if self.underwater_vertex_count > 0 {
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, &self.underwater_bind_group, &[]);
            pass.set_vertex_buffer(0, self.underwater_vertex_buffer.slice(..));
            pass.draw(0..self.underwater_vertex_count, 0..1);
        }
        let v_start = self.vignette_vertex_start.min(self.vertex_count);
        let v_end = self.vignette_vertex_end.clamp(v_start, self.vertex_count);
        if v_start > 0 {
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, &self.bind_group, &[]);
            pass.set_vertex_buffer(0, self.vertex_buffer.slice(..));
            pass.draw(0..v_start, 0..1);
        }
        if v_end > v_start {
            pass.set_pipeline(&self.pipeline_multiply);
            pass.set_bind_group(0, &self.bind_group, &[]);
            pass.set_vertex_buffer(0, self.vertex_buffer.slice(..));
            pass.draw(v_start..v_end, 0..1);
        }
        // Longue-vue : après la vignette (`Gui.render`).
        if v_end < self.vertex_count {
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, &self.bind_group, &[]);
            pass.set_vertex_buffer(0, self.vertex_buffer.slice(..));
            pass.draw(v_end..self.vertex_count, 0..1);
        }
    }
}

/// Émet les deux triangles d'un quad (`[0,1,2, 0,2,3]`).
fn push_quad(
    verts: &mut Vec<OverlayVertex>,
    corners: [([f32; 2], [f32; 2]); 4],
    color: [f32; 4],
) {
    for &i in &[0usize, 1, 2, 0, 2, 3] {
        let (position, uv) = corners[i];
        verts.push(OverlayVertex {
            position,
            uv,
            color,
        });
    }
}

/// Quad GUI rempli d'un sprite de l'atlas (`GuiGraphics.blit`/`fill`).
fn push_rect(verts: &mut Vec<OverlayVertex>, region: IconRegion, rect: [f32; 4], color: [f32; 4]) {
    let [x0, y0, x1, y1] = rect;
    push_quad(
        verts,
        [
            ([x0, y0], region.uv_min),
            ([x1, y0], [region.uv_max[0], region.uv_min[1]]),
            ([x1, y1], region.uv_max),
            ([x0, y1], [region.uv_min[0], region.uv_max[1]]),
        ],
        color,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `Gui.render` sommeil : alpha `(int)(220 × f5)`, fondu entrant 1..100,
    /// fondu sortant 100..110, aucun voile à 0/110.
    #[test]
    fn fondu_de_sommeil_alpha_vanilla() {
        assert_eq!(sleep_fade_alpha(0), None);
        assert_eq!(sleep_fade_alpha(110), Some((220.0f32 * (1.0 - 10.0 / 10.0)) as u8 as f32 / 255.0));
        let a50 = sleep_fade_alpha(50).unwrap();
        assert!((a50 - 110.0 / 255.0).abs() < 1e-6, "50 ticks : 110/255");
        let a100 = sleep_fade_alpha(100).unwrap();
        assert!((a100 - 220.0 / 255.0).abs() < 1e-6, "100 ticks : 220/255");
        let a105 = sleep_fade_alpha(105).unwrap();
        assert!((a105 - 110.0 / 255.0).abs() < 1e-6, "sortie linéaire");
        let c = sleep_fade_color(100).unwrap();
        assert_eq!(&c[..3], &SLEEP_FADE_RGB);
        assert!((c[3] - 220.0 / 255.0).abs() < 1e-6);
    }

    #[test]
    fn overlay_vertex_layout() {
        assert_eq!(std::mem::size_of::<OverlayVertex>(), 32);
        assert_eq!(std::mem::size_of::<OverlayUniforms>(), 16);
    }

    /// `renderVignette` : gris pur, alpha 1, borné 0..1 (aucune teinte de
    /// dégâts plein écran dans `Gui`/`GameRenderer` 1.20.1).
    #[test]
    fn vignette_gris_sans_teinte_de_degats() {
        assert_eq!(vignette_color(0.5), [0.5, 0.5, 0.5, 1.0]);
        assert_eq!(vignette_color(1.0), [1.0, 1.0, 1.0, 1.0]);
        assert_eq!(vignette_color(2.0), [1.0, 1.0, 1.0, 1.0]);
        assert_eq!(vignette_color(-1.0), [0.0, 0.0, 0.0, 1.0]);
        let c = vignette_color(0.25);
        assert_eq!(c[0], c[1]);
        assert_eq!(c[1], c[2]);
    }

    fn approx(a: [f32; 2], b: [f32; 2]) -> bool {
        (a[0] - b[0]).abs() < 0.02 && (a[1] - b[1]).abs() < 0.02
    }

    /// `renderFire` : deux quads `1 × 1` à `z = -0,5`, translatés de
    /// `∓0,24`/`-0,3` et tournés de `∓10°` autour de Y (le `PoseStack` est
    /// l'identité, la vue aussi).
    #[test]
    fn feu_geometrie_espace_camera() {
        // i = 0 : `-(0*2-1) = +1` → +0,24 et `(0*2-1)*10 = -10°`.
        let j0 = fire_corner(0, 0);
        assert!((j0[1] - (-0.8)).abs() < 1e-6);
        assert!(j0[2] < -0.4);
        // Symétrie exacte des translations/rotations entre les deux quads
        // (mirror x, indices `j ↔ 1-j`).
        const MIROIR: [usize; 4] = [1, 0, 3, 2];
        for j in 0..4 {
            let a = fire_corner(0, j);
            let b = fire_corner(1, MIROIR[j]);
            assert!((a[0] + b[0]).abs() < 1e-6, "x miroir (j={j})");
            assert!((a[1] - b[1]).abs() < 1e-6);
            assert!((a[2] - b[2]).abs() < 1e-6);
        }
    }

    /// Projection `getProjectionMatrix` à 70° / 1920×1080 : valeurs relevées
    /// du calcul JOML (`f = 1/tan(35°)`, `w = -z`).
    #[test]
    fn feu_projection_ecran() {
        let (w, h) = (1920.0, 1080.0);
        let p = |i, j| project_camera_space(fire_corner(i, j), 70.0, w, h);
        assert!(approx(p(0, 0), [739.5426, 1605.1418]));
        assert!(approx(p(0, 1), [2517.7417, 2061.1802]));
        assert!(approx(p(0, 2), [2517.7417, 159.705]));
        assert!(approx(p(0, 3), [739.5426, 273.7145]));
        // Quad 1 = miroir horizontal du quad 0 (j ↔ 1-j).
        assert!(approx(p(1, 0), [w - p(0, 1)[0], p(0, 1)[1]]));
        assert!(approx(p(1, 1), [w - p(0, 0)[0], p(0, 0)[1]]));
        assert!(approx(p(1, 2), [w - p(0, 3)[0], p(0, 3)[1]]));
        assert!(approx(p(1, 3), [w - p(0, 2)[0], p(0, 2)[1]]));
        // Le feu couvre le bas de l'écran (centre des quads sous le milieu).
        let centre_y = (p(0, 0)[1] + p(0, 2)[1]) * 0.5;
        assert!(centre_y > h * 0.5);
    }

    /// `uvShrinkRatio()` : le sprite est réduit de `4 / atlasSize` vers son
    /// centre (`Mth.lerp(f6, u0, centre)`).
    #[test]
    fn feu_uv_reduites_et_miroir() {
        let (min, max) = fire_shrunk_uv([0.1, 0.2], [0.3, 0.4], 0.25);
        assert!((min[0] - 0.125).abs() < 1e-6);
        assert!((min[1] - 0.225).abs() < 1e-6);
        assert!((max[0] - 0.275).abs() < 1e-6);
        assert!((max[1] - 0.375).abs() < 1e-6);
        // `x = -½` → u **max**, `y = -½` → v max.
        assert_eq!(fire_uv(0, min, max), [max[0], max[1]]);
        assert_eq!(fire_uv(1, min, max), [min[0], max[1]]);
        assert_eq!(fire_uv(2, min, max), [min[0], min[1]]);
        assert_eq!(fire_uv(3, min, max), [max[0], min[1]]);
        // `block/fire_1.png` : 16 px dans un atlas de 4096 px → f6 = 4/4096.
        let u0 = 0.0f32;
        let u1 = 16.0f32 / 4096.0;
        let shrink = 4.0 * (u1 - u0) / 16.0;
        assert!((shrink - 4.0 / 4096.0).abs() < 1e-9);
        let (smin, smax) = fire_shrunk_uv([u0, 0.0], [u1, 1.0], shrink);
        // Retrait de `f6` vers le centre : largeur × (1 − f6) (f6 ≈ 0,001,
        // soit ~4 texels de l'atlas d'origine sur une frame de 16 px).
        let attendu = (u1 - u0) * (1.0 - shrink);
        assert!(((smax[0] - smin[0]) - attendu).abs() < 1e-7);
    }

    /// `renderFire` : `color(1, 1, 1, 0.9)` (fond alpha classique).
    #[test]
    fn feu_couleur_vanilla() {
        assert_eq!(FIRE_COLOR, [1.0, 1.0, 1.0, 0.9]);
        assert_eq!(FIRE_QUAD_Z, -0.5);
        assert_eq!(FIRE_TRANSLATE, [0.24, -0.3]);
        assert_eq!(FIRE_ROTATION_DEG, 10.0);
        assert_eq!(SPYGLASS_BAR_COLOR, [0.0, 0.0, 0.0, 1.0]);
    }

    /// `renderSpyglassOverlay` : carré centré `floor(min(w,h) × scale)` et
    /// quatre bandes noires complémentaires (`fill(..., -16777216)`).
    #[test]
    fn longue_vue_carre_et_bandes() {
        let (scope, bars) = spyglass_rects(1920, 1080, 0.5);
        assert_eq!(scope, [690.0, 270.0, 1230.0, 810.0]);
        // bas, haut, gauche, droite.
        assert_eq!(bars[0], [0.0, 810.0, 1920.0, 1080.0]);
        assert_eq!(bars[1], [0.0, 0.0, 1920.0, 270.0]);
        assert_eq!(bars[2], [0.0, 270.0, 690.0, 810.0]);
        assert_eq!(bars[3], [1230.0, 270.0, 1920.0, 810.0]);
        // 1,125 > 1 : le carré dépasse l'écran, les bandes haut/bas sont hors
        // écran (surface nulle) et les bandes latérales restent visibles.
        let (scope, bars) = spyglass_rects(1920, 1080, 1.125);
        assert_eq!(scope, [352.0, -67.0, 1567.0, 1148.0]);
        assert!(bars[0][1] >= 1080.0);
        assert!(bars[1][3] <= 0.0);
        assert_eq!(bars[2], [0.0, -67.0, 352.0, 1148.0]);
        assert_eq!(bars[3], [1567.0, -67.0, 1920.0, 1148.0]);
        // Écran nul : aucun quad (pas de NaN).
        let (scope, _) = spyglass_rects(0, 0, 1.0);
        assert_eq!(scope, [0.0; 4]);
    }

    /// `Gui.render` : `scopeScale = Mth.lerp(0.5·dt, scopeScale, 1.125)`,
    /// retour à 0,5 dès que la longue-vue n'est plus utilisée.
    #[test]
    fn longue_vue_rampe_scope_scale() {
        let mut s = 0.5f32;
        let mut prev = s;
        for _ in 0..60 {
            s = scope_scale_step(s, 1.0 / 60.0);
            assert!(s > prev, "rampe croissante");
            prev = s;
        }
        // 1 s à 60 fps : ~0,75 (constante de temps `0.5·dt`).
        assert!(s > 0.7 && s < 1.0, "s = {s}");
        for _ in 0..600 {
            s = scope_scale_step(s, 1.0 / 60.0);
        }
        assert!((s - 1.125).abs() < 5e-3, "convergence vers 1,125 : {s}");
        let s50 = scope_scale_step(0.5, 0.5);
        // Mth.lerp(0,25 ; 0,5 ; 1,125) = 0,65625
        assert!((s50 - 0.65625).abs() < 1e-6);
    }

    /// Ordre des couches : `ScreenEffectRenderer` (bloc dans la tête, eau, feu)
    /// avant le GUI (vignette, longue-vue).
    #[test]
    fn ordre_des_overlays_vanilla() {
        let env = EnvironmentOverlay {
            underwater: true,
            head_block: Some(1),
            on_fire: true,
            effect_fov: 70.0,
            scoping: true,
            frame_dt: 0.016,
            vignette: 0.5,
            ..EnvironmentOverlay::NONE
        };
        assert_eq!(
            overlay_layers(&env),
            vec![
                OverlayLayer::BlockInHead,
                OverlayLayer::Water,
                OverlayLayer::Fire,
                OverlayLayer::Vignette,
                OverlayLayer::Spyglass,
            ]
        );
    }

    /// `renderTex` : quad `−1..1` à `z = -0,5`, miroir UV identique au feu,
    /// couleur constante `0.1` (aucune lumière), projection plein écran.
    #[test]
    fn bloc_dans_la_tete_geometrie_et_uv() {
        assert_eq!(HEAD_BLOCK_COLOR, [0.1, 0.1, 0.1, 1.0]);
        for j in 0..4 {
            let c = head_block_corner(j);
            assert_eq!(c[2], -0.5);
            assert_eq!(c[0].abs(), 1.0);
            assert_eq!(c[1].abs(), 1.0);
        }
        // Les quatre coins sont hors écran : le quad couvre tout l'écran
        // (demi-angle atan(1 / 0,5) = 63° > 35° de demi-FOV).
        let (w, h) = (1920.0, 1080.0);
        for j in 0..4 {
            let p = project_camera_space(head_block_corner(j), 70.0, w, h);
            let outside = p[0] < 0.0 || p[0] > w || p[1] < 0.0 || p[1] > h;
            assert!(outside, "coin {j} hors écran : {p:?}");
        }
        // Mêmes UV que `renderFire` (miroir x/y), sans `uvShrinkRatio`.
        let (min, max) = ([0.25f32, 0.5f32], [0.5f32, 0.75f32]);
        assert_eq!(fire_uv(0, min, max), [max[0], max[1]]);
        assert_eq!(fire_uv(3, min, max), [max[0], min[1]]);
    }

    /// `BlockModelShaper.getParticleIcon` lu dans les vrais assets : texture
    /// `particle` du modèle (≠ texture du dessus pour l'herbe/la terre labourée).
    #[test]
    fn icone_de_particule_des_assets() {
        let models = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("assets/minecraft/models");
        let tex = |name: &str| block_particle_texture(&models, name);
        assert_eq!(tex("stone").unwrap(), "minecraft_textures_block_stone");
        assert_eq!(
            tex("grass_block").unwrap(),
            "minecraft_textures_block_dirt",
            "particle = block/dirt (pas grass_block_top)"
        );
        assert_eq!(tex("farmland").unwrap(), "minecraft_textures_block_dirt");
        assert_eq!(tex("dirt_path").unwrap(), "minecraft_textures_block_dirt");
        assert_eq!(
            tex("podzol").unwrap(),
            "minecraft_textures_block_podzol_side",
            "hérité de cube_bottom_top : particle = #side"
        );
        assert_eq!(tex("soul_sand").unwrap(), "minecraft_textures_block_soul_sand");
        assert_eq!(tex("snow").unwrap(), "minecraft_textures_block_snow");
        assert_eq!(tex("powder_snow").unwrap(), "minecraft_textures_block_powder_snow");
        assert_eq!(
            tex("powder_snow").unwrap(),
            "minecraft_textures_block_powder_snow",
            "particle = #texture"
        );
        // Bloc sans modèle : repli `block/<nom>`.
        assert_eq!(
            block_particle_texture(&models, "blocky_unknown_thing").unwrap(),
            "minecraft_textures_block_blocky_unknown_thing"
        );
    }

    /// Conditions d'affichage de chaque couche (aucune valeur inventée :
    /// booléens de l'état joueur/caméra).
    #[test]
    fn conditions_affichage_des_couches() {
        assert!(overlay_layers(&EnvironmentOverlay::NONE).is_empty());
        let only = |f: fn(&mut EnvironmentOverlay)| {
            let mut env = EnvironmentOverlay::NONE;
            f(&mut env);
            overlay_layers(&env)
        };
        assert_eq!(only(|e| e.on_fire = true), vec![OverlayLayer::Fire]);
        assert_eq!(
            only(|e| e.head_block = Some(0)),
            vec![OverlayLayer::BlockInHead]
        );
        assert_eq!(only(|e| e.underwater = true), vec![OverlayLayer::Water]);
        // `lava` n'ajoute aucune couche : pas d'overlay plein écran Vanilla.
        assert!(only(|e| e.lava = true).is_empty());
        // `powder_snow` est le brouillard (FogRenderer), pas l'overlay : seul
        // `ticks_frozen > 0` ajoute la couche (`Gui.render`).
        assert!(only(|e| e.powder_snow = true).is_empty());
        assert_eq!(
            only(|e| e.ticks_frozen = 1),
            vec![OverlayLayer::PowderSnow]
        );
        assert_eq!(
            only(|e| e.ticks_frozen = 140),
            vec![OverlayLayer::PowderSnow]
        );
        // Intensité de portail > 0 (la nausée est filtrée en amont par l'app,
        // comme `!hasEffect(CONFUSION)` dans `Gui.render`).
        assert!(only(|e| e.portal_intensity = 0.0).is_empty());
        assert_eq!(
            only(|e| e.portal_intensity = 0.5),
            vec![OverlayLayer::Portal]
        );
        assert_eq!(only(|e| e.scoping = true), vec![OverlayLayer::Spyglass]);
        assert_eq!(
            only(|e| e.pumpkin_blur = true),
            vec![OverlayLayer::PumpkinBlur]
        );
        // `Gui.render` : la longue-vue remplace le blur citrouille (`else`).
        assert_eq!(
            only(|e| {
                e.scoping = true;
                e.pumpkin_blur = true;
            }),
            vec![OverlayLayer::Spyglass]
        );
        // Vignette nulle (hors Fancy ou lumière maximale) → pas de couche.
        assert_eq!(only(|e| e.vignette = 0.0), Vec::<OverlayLayer>::new());
        assert_eq!(
            only(|e| e.vignette = 0.3),
            vec![OverlayLayer::Vignette]
        );
    }

    /// `Gui.renderPortalOverlay` : au-delà de 1 l'intensité est l'alpha brut ;
    /// en dessous, `f⁴ · 0,8 + 0,2`. Valeurs exactes aux points remarquables.
    #[test]
    fn portail_alpha_vanilla() {
        assert_eq!(portal_overlay_alpha(1.0), 1.0);
        assert_eq!(portal_overlay_alpha(2.0), 2.0);
        // f = 0 → 0,2 (minimum PORTAL_OVERLAY_ALPHA_MIN).
        assert!((portal_overlay_alpha(0.0) - 0.2).abs() < 1e-7);
        // f = 0,5 → 0,0625 · 0,8 + 0,2 = 0,25.
        assert!((portal_overlay_alpha(0.5) - 0.25).abs() < 1e-7);
        // f = 0,25 → 0,00390625 · 0,8 + 0,2 = 0,203125.
        assert!((portal_overlay_alpha(0.25) - 0.203125).abs() < 1e-7);
        // Monotone sur [0, 1].
        let mut prev = portal_overlay_alpha(0.0);
        for i in 1..=100 {
            let a = portal_overlay_alpha(i as f32 / 100.0);
            assert!(a >= prev, "alpha croissant à {i}%");
            prev = a;
        }
    }

    /// `Gui.render` poudreuse : aucune couche à 0, alpha `min(ticks, 140)/140`.
    #[test]
    fn poudreuse_alpha_vanilla() {
        assert_eq!(powder_snow_overlay_alpha(0), None);
        assert_eq!(powder_snow_overlay_alpha(-5), None);
        assert_eq!(powder_snow_overlay_alpha(70), Some(0.5));
        assert_eq!(powder_snow_overlay_alpha(140), Some(1.0));
        // Borné au-delà de `getTicksRequiredToFreeze`.
        assert_eq!(powder_snow_overlay_alpha(200), Some(1.0));
        // Cohérence avec `Entity.getPercentFrozen`.
        let mut b = crate::entity::breath::Breath::new();
        b.set_ticks_frozen(35);
        assert!((b.percent_frozen() - 0.25).abs() < 1e-7);
        assert_eq!(b.ticks_frozen(), 35);
    }

    /// Ordre `Gui.render` : vignette → longue-vue → poudreuse → portail.
    #[test]
    fn ordre_poudreuse_et_portail() {
        let env = EnvironmentOverlay {
            ticks_frozen: 40,
            portal_intensity: 0.5,
            vignette: 0.2,
            scoping: true,
            ..EnvironmentOverlay::NONE
        };
        assert_eq!(
            overlay_layers(&env),
            vec![
                OverlayLayer::Vignette,
                OverlayLayer::Spyglass,
                OverlayLayer::PowderSnow,
                OverlayLayer::Portal,
            ]
        );
    }

    /// Les deux textures existent réellement dans `assets/` (aucun asset
    /// inventé) : `fire_1.png` = spritesheet vertical de 32 frames de 16 px,
    /// `spyglass_scope.png` = 256².
    #[test]
    fn assets_feu_et_longue_vue() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/minecraft/textures");
        let (w, h) = image::image_dimensions(root.join("block/fire_1.png")).unwrap();
        assert_eq!((w, h), (16, 512));
        let scope = root.join("misc/spyglass_scope.png");
        assert_eq!(image::image_dimensions(&scope).unwrap(), (256, 256));
        // Overlays poudreuse/portail : textures réelles (aucun asset inventé).
        assert_eq!(
            image::image_dimensions(root.join("misc/powder_snow_outline.png")).unwrap(),
            (256, 256)
        );
        assert_eq!(
            image::image_dimensions(root.join("block/nether_portal.png")).unwrap(),
            (16, 512),
            "spritesheet animé de 32 frames de 16 px"
        );
        assert_eq!(
            image::image_dimensions(root.join("misc/pumpkinblur.png")).unwrap(),
            (256, 256),
            "renderTextureOverlay(PUMPKIN_BLUR, 1.0F)"
        );
        assert_eq!(
            block_particle_texture(
                &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/minecraft/models"),
                "nether_portal"
            )
            .as_deref(),
            Some("minecraft_textures_block_nether_portal"),
            "getParticleIcon(nether_portal) → block/nether_portal"
        );
        // `.mcmeta` de fire_1 : `{"animation": {}}` → 32 frames, frametime 1.
        let meta = std::fs::read_to_string(root.join("block/fire_1.png.mcmeta")).unwrap();
        let meta = crate::render::atlas_dynamic::parse_animation_meta(&meta).unwrap();
        assert_eq!(meta.frames, None);
        assert_eq!(meta.frametime, 1);
    }
}
