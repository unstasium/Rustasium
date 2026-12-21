// render/overlay.wgsl - Overlays plein écran Vanilla (effets d'écran).
//
// Quads texturés depuis l'atlas dynamique (eau, feu, poudre de neige,
// portail, vignette, longue-vue, blur de citrouille), coordonnées en pixels
// GUI puis converties en clip space. Alpha blending, pas de profondeur
// (dessinés après le monde, avant le HUD).

struct OverlayUniforms {
    screen: vec2<f32>,
    _pad: vec2<f32>,
}

@group(0) @binding(0) var overlay_texture: texture_2d<f32>;
@group(0) @binding(1) var overlay_sampler: sampler;
@group(0) @binding(2) var<uniform> u: OverlayUniforms;

struct VertexInput {
    @location(0) position: vec2<f32>, // pixels écran (origine haut-gauche)
    @location(1) uv: vec2<f32>,
    @location(2) color: vec4<f32>,
}

struct VertexOutput {
    @builtin(position) clip_position: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) color: vec4<f32>,
}

@vertex
fn vs_main(model: VertexInput) -> VertexOutput {
    var out: VertexOutput;
    let x = model.position.x / max(u.screen.x, 1.0) * 2.0 - 1.0;
    let y = 1.0 - model.position.y / max(u.screen.y, 1.0) * 2.0;
    out.clip_position = vec4<f32>(x, y, 0.0, 1.0);
    out.uv = model.uv;
    out.color = model.color;
    return out;
}

@fragment
fn fs_main(input: VertexOutput) -> @location(0) vec4<f32> {
    return textureSample(overlay_texture, overlay_sampler, input.uv) * input.color;
}
