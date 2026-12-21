// crosshair.wgsl - Shader pour le viseur (crosshair) 2D
struct VertexInput {
    @location(0) position: vec2<f32>,
}

struct VertexOutput {
    @builtin(position) clip_position: vec4<f32>,
}

@vertex
fn vs_main(model: VertexInput) -> VertexOutput {
    var output: VertexOutput;
    // Position en NDC (-1 à 1), Z=0, W=1
    output.clip_position = vec4<f32>(model.position, 0.0, 1.0);
    return output;
}

@fragment
fn fs_main(_in: VertexOutput) -> @location(0) vec4<f32> {
    // Crosshair blanc avec transparence
    return vec4<f32>(1.0, 1.0, 1.0, 1.0);
}