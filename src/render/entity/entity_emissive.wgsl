// render/entity/entity_emissive.wgsl - Couches émissives d'entités
// (`WardenEmissiveLayer`, `RenderType.entityTranslucentEmissive`).
//
// Même interface de sommets et même disposition de bind groups que
// `entity.wgsl` (position monde, UV, teinte RGBA, lumière) mais le fragment
// n'échantillonne **pas** la lightmap (pleine luminosité), multiplie la
// couleur par la teinte RVB et l'alpha par `tint.a` (0..1), puis applique le
// brouillard en multipliant couleur et alpha comme le shader Java
// `rendertype_entity_translucent_emissive` (`color * linear_fog_fade`).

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
    @location(1) tint: vec4<f32>,
    @location(2) world_pos: vec3<f32>,
}

@vertex
fn vs_main(model: VertexInput) -> VertexOutput {
    var output: VertexOutput;
    output.clip_position = uniforms.mvp * vec4<f32>(model.position, 1.0);
    output.uv = model.uv;
    output.tint = model.tint;
    output.world_pos = model.position;
    return output;
}

fn compute_fog(dist: f32) -> f32 {
    let span = max(uniforms.fog_end - uniforms.fog_start, 1e-3);
    var f = clamp((dist - uniforms.fog_start) / span, 0.0, 1.0);
    if (uniforms.fog_kind == 1u) {
        f = 1.0 - exp(-uniforms.fog_param * max(dist, 0.0));
    }
    return clamp(f, 0.0, 1.0);
}

fn srgb_to_linear_channel(c: f32) -> f32 {
    let x = max(c, 0.0);
    if (x <= 0.04045) {
        return x / 12.92;
    }
    return pow((x + 0.055) / 1.055, 2.4);
}

fn srgb_to_linear(c: vec3<f32>) -> vec3<f32> {
    return vec3<f32>(
        srgb_to_linear_channel(c.x),
        srgb_to_linear_channel(c.y),
        srgb_to_linear_channel(c.z),
    );
}

@fragment
fn fs_main(input: VertexOutput) -> @location(0) vec4<f32> {
    let tex_color = textureSample(texture, tex_sampler, input.uv);
    if (tex_color.a < 0.1) {
        discard;
    }
    let color = tex_color.rgb * srgb_to_linear(input.tint.rgb);
    let alpha = tex_color.a * clamp(input.tint.a, 0.0, 1.0);
    let fog = compute_fog(distance(input.world_pos, uniforms.camera_pos));
    let fade = 1.0 - fog;
    return vec4<f32>(color * fade, alpha * fade);
}
