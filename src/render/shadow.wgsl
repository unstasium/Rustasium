// shadow.wgsl - Ombres portées des entités (`misc/shadow.png`).
//
// Quad horizontal au sol (espace monde), texture alpha doux, alpha blending,
// test de profondeur sans écriture (Vanilla `RenderType.entityShadow`).

struct ShadowUniforms {
    mvp: mat4x4<f32>,
}

@group(0) @binding(0) var shadow_texture: texture_2d<f32>;
@group(0) @binding(1) var shadow_sampler: sampler;
@group(0) @binding(2) var<uniform> u: ShadowUniforms;

struct VertexInput {
    @location(0) position: vec3<f32>,
    @location(1) uv: vec2<f32>,
    @location(2) alpha: f32,
}

struct VertexOutput {
    @builtin(position) clip_position: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) alpha: f32,
}

@vertex
fn vs_main(model: VertexInput) -> VertexOutput {
    var out: VertexOutput;
    out.clip_position = u.mvp * vec4<f32>(model.position, 1.0);
    out.uv = model.uv;
    out.alpha = model.alpha;
    return out;
}

@fragment
fn fs_main(input: VertexOutput) -> @location(0) vec4<f32> {
    // `shadow.png` est déjà noir avec un alpha radial ; on force le noir pour
    // que la texture du pack ne teinte pas l'ombre.
    let tex = textureSample(shadow_texture, shadow_sampler, input.uv);
    // `renderBlockShadow.shadowVertex` : couleur (1,1,1) × alpha de sommet,
    // texture `shadow.png` noire à alpha radial.
    return vec4<f32>(0.0, 0.0, 0.0, tex.a * input.alpha);
}
