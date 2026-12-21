// lightning.wgsl — Éclair (`RenderType.lightning`, Minecraft Java 1.20.1).
//
// Format `POSITION_COLOR` : le shader `rendertype_lightning` de Vanilla ne
// prélève aucune texture, il ne fait que projeter la position et transmettre
// la couleur du sommet. Le mélange additif (`SRC_ALPHA`, `ONE`) est configuré
// dans le pipeline (`LIGHTNING_TRANSPARENCY`).

struct LightningUniforms {
    mvp: mat4x4<f32>,
}

@group(0) @binding(0) var<uniform> u: LightningUniforms;

struct VertexInput {
    @location(0) position: vec3<f32>,
    @location(1) color: vec4<f32>,
}

struct VertexOutput {
    @builtin(position) clip_position: vec4<f32>,
    @location(0) color: vec4<f32>,
}

@vertex
fn vs_main(model: VertexInput) -> VertexOutput {
    var out: VertexOutput;
    out.clip_position = u.mvp * vec4<f32>(model.position, 1.0);
    out.color = model.color;
    return out;
}

@fragment
fn fs_main(input: VertexOutput) -> @location(0) vec4<f32> {
    return input.color;
}
