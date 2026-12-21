// panorama.wgsl - Port direct de `CubeMap.render` : 6 quads (positions/UV du
// MCP) transformés par `P · Rx(180°) · T · Rx(10°) · Ry(-spin)`.

struct PanoramaUniforms {
    mvp: mat4x4<f32>,
};

@group(0) @binding(0) var<uniform> uniforms: PanoramaUniforms;
@group(0) @binding(1) var faces_tex: texture_2d_array<f32>;
@group(0) @binding(2) var faces_sampler: sampler;

struct VertexInput {
    @location(0) position: vec3<f32>,
    @location(1) uv: vec2<f32>,
    @location(2) layer: f32,
};

struct VertexOutput {
    @builtin(position) position: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) @interpolate(flat) layer: u32,
};

@vertex
fn vs_main(input: VertexInput) -> VertexOutput {
    var out: VertexOutput;
    out.position = uniforms.mvp * vec4<f32>(input.position, 1.0);
    out.uv = input.uv;
    out.layer = u32(input.layer + 0.5);
    return out;
}

@fragment
fn fs_main(input: VertexOutput) -> @location(0) vec4<f32> {
    // `panorama_<layer>.png`, sans flou (Vanilla ne blurre pas le panorama).
    return textureSampleLevel(faces_tex, faces_sampler, input.uv, input.layer, 0.0);
}
