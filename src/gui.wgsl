// gui.wgsl - Shader pour l'interface utilisateur (menus, HUD) style Minecraft vanilla
struct GuiUniforms {
    projection: mat4x4<f32>,
};

@group(0) @binding(0) var<uniform> uniforms: GuiUniforms;

@group(1) @binding(0) var gui_texture: texture_2d<f32>;
@group(1) @binding(1) var gui_sampler: sampler;

struct VertexInput {
    @location(0) position: vec2<f32>,   // position en pixels écran
    @location(1) uv: vec2<f32>,         // coordonnées locales 0..1 sur le quad
    @location(2) uv_min: vec2<f32>,     // bord min de la sous-texture dans l'atlas
    @location(3) uv_max: vec2<f32>,     // bord max de la sous-texture dans l'atlas
    @location(4) repeat: vec2<f32>,     // nombre de répétitions (1,1 = pas de tiling)
    @location(5) color: vec4<f32>,      // teinte (blanc = pas de teinte)
};

struct VertexOutput {
    @builtin(position) clip_position: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) uv_min: vec2<f32>,
    @location(2) uv_max: vec2<f32>,
    @location(3) repeat: vec2<f32>,
    @location(4) color: vec4<f32>,
};

@vertex
fn vs_main(in: VertexInput) -> VertexOutput {
    var out: VertexOutput;
    out.clip_position = uniforms.projection * vec4<f32>(in.position, 0.0, 1.0);
    out.uv = in.uv;
    out.uv_min = in.uv_min;
    out.uv_max = in.uv_max;
    out.repeat = in.repeat;
    out.color = in.color;
    return out;
}

@fragment
fn fs_main(in: VertexOutput) -> @location(0) vec4<f32> {
    // Tiling optionnel dans la sous-région de l'atlas
    var local = in.uv;
    if (in.repeat.x > 1.0001 || in.repeat.y > 1.0001) {
        local = fract(in.uv * in.repeat);
    }
    // Recentrage demi-texel **uniquement** pour les sprites répétés (tiling) :
    // il évite de rééchantillonner le bord voisin aux raccords. Pour un quad
    // non répété, le mapping linéaire `local` est déjà exact (uv_min/uv_max
    // couvrent pile la sous-région) ; le recentrage décalait les frontières de
    // texels et rendait la police bitmap irrégulière (blocs de 2/3/5 px).
    let sprite_px = max((in.uv_max - in.uv_min) * 4096.0, vec2<f32>(1.0));
    var texel_local = local;
    if (in.repeat.x > 1.0001) {
        texel_local.x = (local.x * (sprite_px.x - 1.0) + 0.5) / sprite_px.x;
    }
    if (in.repeat.y > 1.0001) {
        texel_local.y = (local.y * (sprite_px.y - 1.0) + 0.5) / sprite_px.y;
    }
    let atlas_uv = mix(in.uv_min, in.uv_max, texel_local);
    let tex_color = textureSample(gui_texture, gui_sampler, atlas_uv);
    let out = tex_color * in.color;
    // Discard complètement transparent pour éviter les artefacts
    if (out.a < 0.01) {
        discard;
    }
    return out;
}