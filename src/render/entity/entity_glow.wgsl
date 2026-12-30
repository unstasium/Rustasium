// render/entity/entity_glow.wgsl - Silhouette lumineuse (`Glowing`, 1.20.1).
//
// Même interface de sommets que `entity.wgsl` (position monde, UV, teinte,
// lumière) et mêmes bind groups (texture de la couche, sampler, UBO caméra,
// lightmap) pour réutiliser les lots/bind groups des entités. Le fragment
// n'échantillonne la texture que pour l'alpha-cutout (`entityCutout`) puis
// écrit la couleur d'équipe portée par `tint` : c'est l'équivalent du
// `OutlineBufferSource.EntityOutlineGenerator` de Vanilla (couleur
// `Entity.getTeamColor()`), dessiné à travers les murs (`depth_compare`
// `Always`, sans écriture de profondeur).

struct Uniforms {
    mvp: mat4x4<f32>,
    fog_color: vec4<f32>,
    fog_start: f32,
    fog_end: f32,
    fog_kind: u32,
    fog_param: f32,
    camera_pos: vec3<f32>,
    day_light: f32,
}

@group(0) @binding(0) var texture: texture_2d<f32>;
@group(0) @binding(1) var tex_sampler: sampler;
@group(0) @binding(2) var<uniform> uniforms: Uniforms;
@group(1) @binding(0) var lightmap_tex: texture_2d<f32>;
@group(1) @binding(1) var lightmap_sampler: sampler;

struct VertexInput {
    @location(0) position: vec3<f32>,
    @location(1) uv: vec2<f32>,
    @location(2) tint: vec4<f32>,
    @location(3) light: vec2<f32>,
}

struct VertexOutput {
    @builtin(position) clip_position: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) color: vec4<f32>,
}

@vertex
fn vs_main(model: VertexInput) -> VertexOutput {
    var output: VertexOutput;
    output.clip_position = uniforms.mvp * vec4<f32>(model.position, 1.0);
    output.uv = model.uv;
    output.color = model.tint;
    return output;
}

@fragment
fn fs_main(input: VertexOutput) -> @location(0) vec4<f32> {
    if (textureSample(texture, tex_sampler, input.uv).a < 0.1) {
        discard;
    }
    return vec4<f32>(input.color.rgb, 1.0);
}
