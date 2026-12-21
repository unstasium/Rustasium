// destroy.wgsl - Overlay de progression de minage (Vanilla destroy_stage_0..9)
//
// Équivalent de `RenderType.crumbling` + `LevelRenderer.renderBreakingTexture` :
// la texture de fissures du stade courant est dessinée par-dessus le bloc miné,
// gonflé de 0.002 (l'inflation est faite côté CPU, cf. render/destroy.rs).
//
// Les 10 tuiles 16x16 sont empilées côte à côte dans un atlas 160x16 :
// `uv_min.x = stade / 10.0` désigne le bord gauche du stade courant.
//
// Transparence `CRUMBLING_TRANSPARENCY` : `blendFuncSeparate(DST_COLOR,
// SRC_COLOR, ONE, ZERO)` (multiplicatif), configurée dans le pipeline
// (`render/pipelines.rs`).

struct Uniforms {
    mvp: mat4x4<f32>,
    uv_min: vec2<f32>,
    _pad: vec2<f32>,
}

@group(0) @binding(0) var<uniform> uniforms: Uniforms;
@group(0) @binding(1) var destroy_atlas: texture_2d<f32>;
@group(0) @binding(2) var destroy_sampler: sampler;

struct VertexInput {
    @location(0) position: vec3<f32>,
    @location(1) uv: vec2<f32>,
}

struct VertexOutput {
    @builtin(position) clip_position: vec4<f32>,
    @location(0) uv: vec2<f32>,
}

@vertex
fn vs_main(model: VertexInput) -> VertexOutput {
    var output: VertexOutput;
    output.clip_position = uniforms.mvp * vec4<f32>(model.position, 1.0);
    output.uv = model.uv;
    return output;
}

@fragment
fn fs_main(in: VertexOutput) -> @location(0) vec4<f32> {
    // UV « decal » Vanilla : coordonnées locales du bloc, la texture 16×16 se
    // répète tous les 1 bloc (`GL_REPEAT`). On replie dans la tuile du stade,
    // sinon on déborderait sur les tuiles voisines de l'atlas 160×16.
    let local = fract(in.uv);
    let atlas_uv = vec2<f32>(uniforms.uv_min.x + local.x / 10.0, local.y);
    // `RenderType.crumbling` ne teste pas l'alpha : la transparence
    // `CRUMBLING_TRANSPARENCY` (DST_COLOR, SRC_COLOR) multiplie la couleur du
    // bloc par celle de la texture (blanc = inchangé, fissures = assombries).
    return textureSample(destroy_atlas, destroy_sampler, atlas_uv);
}
