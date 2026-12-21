// render/glint.wgsl — passe additive du reflet d'enchantement (1.20.1).
//
// Référence : `assets/minecraft/shaders/core/rendertype_glint.{vsh,fsh}` et
// `rendertype_entity_glint.*` du dépôt :
//   - `texCoord0 = (TextureMat * vec4(UV0, 0, 1)).xy` ;
//   - `color = texture(Sampler0, texCoord0) * ColorModulator` (blanc) ;
//   - `discard` si `a < 0.1` ;
//   - `fade = linear_fog_fade(...) * GlintAlpha` ;
//   - `fragColor = vec4(color.rgb * fade, color.a)`.
//
// `TextureMat = translation(-f, f1) · rotateZ(10°) · scale(s)`. Ici `s` est
// porté par le sommet (objets 8.0, entités/armure 0.16) et `(-f, f1)` par
// l'uniforme. L'atlas n'utilise pas `GL_REPEAT` : on applique `fract` aux UV
// transformées avant de les remapper dans le rectangle du sprite de reflet.
//
// Mélange : `blendFuncSeparate(SRC_COLOR, ONE, ZERO, ONE)` (state shard
// `glint_transparency`).

struct Uniforms {
    mvp: mat4x4<f32>,
    uv_offset: vec2<f32>,
    glint_alpha: f32,
    _pad0: f32,
    fog_start: f32,
    fog_end: f32,
    _pad_cam0: f32,
    _pad_cam1: f32,
    camera_pos: vec3<f32>,
    _pad1: f32,
    fog_color: vec4<f32>,
}

@group(0) @binding(0) var texture: texture_2d<f32>;
@group(0) @binding(1) var tex_sampler: sampler;
@group(0) @binding(2) var<uniform> uniforms: Uniforms;
@group(0) @binding(3) var<storage, read> atlas_layers: array<vec4<f32>>;

// `Matrix4f.rotateZ(0.17453292F)`, 10°.
const GLINT_ROTATION: f32 = 0.17453292;
const GLINT_ALPHA_CUTOFF: f32 = 0.1;
const ATLAS_SIZE: f32 = 4096.0;

struct VertexInput {
    @location(0) position: vec3<f32>,
    @location(1) uv: vec2<f32>,
    @location(2) layer: u32,
    @location(3) scale: f32,
}

struct VertexOutput {
    @builtin(position) clip_position: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) world_pos: vec3<f32>,
    @location(2) uv_min: vec2<f32>,
    @location(3) uv_max: vec2<f32>,
    @location(4) scale: f32,
}

@vertex
fn vs_main(model: VertexInput) -> VertexOutput {
    var output: VertexOutput;
    let rect = atlas_layers[model.layer];
    output.clip_position = uniforms.mvp * vec4<f32>(model.position, 1.0);
    // UV modèle ; l'uniforme de défilement est appliqué après rotation/échelle
    // (`M = T · R · S`).
    output.uv = model.uv;
    output.world_pos = model.position;
    output.uv_min = rect.xy;
    output.uv_max = rect.zw;
    output.scale = model.scale;
    return output;
}

fn linear_fog_fade(dist: f32, start: f32, end: f32) -> f32 {
    if (dist <= start) {
        return 1.0;
    } else if (dist >= end) {
        return 0.0;
    }
    return smoothstep(end, start, dist);
}

@fragment
fn fs_main(input: VertexOutput) -> @location(0) vec4<f32> {
    // `TextureMat * vec4(uv, 0, 1)` : `M = T · R · S`, donc échelle puis
    // rotation (10°) puis translation `(-f, f1)`.
    let scaled = input.uv * input.scale;
    let c = cos(GLINT_ROTATION);
    let s = sin(GLINT_ROTATION);
    let rotated = vec2<f32>(
        c * scaled.x - s * scaled.y,
        s * scaled.x + c * scaled.y,
    ) + uniforms.uv_offset;
    // Atlas sans wrap : reproduire `GL_REPEAT` par `fract`.
    let tiled = fract(rotated);

    // Centre des texels pour éviter de déborder sur le sprite voisin.
    let sprite_px = max((input.uv_max - input.uv_min) * ATLAS_SIZE, vec2<f32>(1.0));
    let texel = (tiled * (sprite_px - 1.0) + 0.5) / sprite_px;
    let atlas_uv = mix(input.uv_min, input.uv_max, texel);

    let color = textureSample(texture, tex_sampler, atlas_uv);
    if (color.a < GLINT_ALPHA_CUTOFF) {
        discard;
    }
    let dist = distance(input.world_pos, uniforms.camera_pos);
    let fade = linear_fog_fade(dist, uniforms.fog_start, uniforms.fog_end)
        * uniforms.glint_alpha;
    _ = uniforms.fog_color;
    return vec4<f32>(color.rgb * fade, color.a);
}
