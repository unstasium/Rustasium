// render/entity/entity_alpha.wgsl - Passe `dragonExplosionAlpha`
// (`EnderDragonRenderer.render` en mort, `RenderType.dragonExplosionAlpha`).
//
// Même interface de sommets et mêmes bind groups que `entity.wgsl`, mais le
// fragment reproduit `assets/.../rendertype_entity_alpha.fsh` :
//   `if (color.a < vertexColor.a) discard; fragColor = color;`
// où `vertexColor.a` porte `dragonDeathTime / 200` (aucun éclairage, aucun
// brouillard, aucune teinte RGB). Le mélange alpha (`SRCALPHA / 1-SRCALPHA`)
// est configuré par le pipeline (`DRAGON_EXPLOSION_ALPHA`).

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

struct VertexInput {
    @location(0) position: vec3<f32>,
    @location(1) uv: vec2<f32>,
    @location(2) tint: vec4<f32>,
    @location(3) light: vec2<f32>,
}

struct VertexOutput {
    @builtin(position) clip_position: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) alpha_threshold: f32,
}

@vertex
fn vs_main(model: VertexInput) -> VertexOutput {
    var output: VertexOutput;
    output.clip_position = uniforms.mvp * vec4<f32>(model.position, 1.0);
    output.uv = model.uv;
    output.alpha_threshold = model.tint.a;
    return output;
}

@fragment
fn fs_main(input: VertexOutput) -> @location(0) vec4<f32> {
    let color = textureSample(texture, tex_sampler, input.uv);
    if (color.a < input.alpha_threshold) {
        discard;
    }
    return color;
}
