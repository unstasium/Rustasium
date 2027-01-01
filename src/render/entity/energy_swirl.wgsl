// render/entity/energy_swirl.wgsl - Couches « énergie swirl »
// (`EnergySwirlLayer` : `CreeperPowerLayer`, `WitherArmorLayer`).
//
// Équivalent WGSL de `rendertype_energy_swirl` (1.20.1) :
//   · `TextureMat` (décalage UV `EnergySwirlLayer` : creeper `f×0.01`,
//     wither `cos(f×0.02)×3`, `y = f×0.01`, modulo 1) est cuit dans les UV
//     côté CPU (`energy_swirl_uv_offset`), échantillonnés avec un sampler
//     `Repeat` ;
//   · fragment : `texture * vertexColor * ColorModulator`, rejet `alpha < 0.1`,
//     puis multiplication par `linear_fog_fade` (= `1 − fog`) — pas de
//     lightmap (le shader Vanilla ne la lit pas) ;
//   · `RenderType.energySwirl` utilise `ADDITIVE_TRANSPARENCY` (`ONE, ONE`),
//     `NO_CULL` et n'écrit pas la profondeur (`depth_compare` `LessEqual`).
// Le `tint` porte la couleur `(0,5, 0,5, 0,5, 1)` de `EnergySwirlLayer`.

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
    let color = tex_color * vec4<f32>(srgb_to_linear(input.tint.rgb), input.tint.a);
    if (color.a < 0.1) {
        discard;
    }
    let fade = 1.0 - compute_fog(distance(input.world_pos, uniforms.camera_pos));
    return color * fade;
}
