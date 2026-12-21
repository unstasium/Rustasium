// outline.wgsl - Shader pour le contour du bloc visé (wireframe)
struct Uniforms {
    mvp: mat4x4<f32>,
}

@group(0) @binding(0) var<uniform> uniforms: Uniforms;

struct VertexInput {
    @location(0) position: vec3<f32>,
}

struct VertexOutput {
    @builtin(position) clip_position: vec4<f32>,
}

@vertex
fn vs_main(model: VertexInput) -> VertexOutput {
    var output: VertexOutput;
    output.clip_position = uniforms.mvp * vec4<f32>(model.position, 1.0);
    return output;
}

@fragment
fn fs_main(_in: VertexOutput) -> @location(0) vec4<f32> {
    // Vanilla (`LevelRenderer.renderHitOutline`) : noir, alpha 0.4.
    return vec4<f32>(0.0, 0.0, 0.0, 0.4);
}