// player.wgsl - Modèle du joueur 3ᵉ personne (skin `player/wide/steve.png`).
//
// Sommets en espace **monde** (construits côté CPU par `render::models::
// player_vertices`, comme les entités), UBO caméra + brouillard partagé avec
// les chunks (`shader.wgsl`), texture du skin dédiée (bind group `resources.rs`).
//
// Cutout : `PlayerModel` est rendu avec `RenderType.entityTranslucent`
// (`rendertype_entity_translucent.fsh` : `if (color.a < 0.1) discard;`). Le
// skin par défaut n'a que des pixels alpha 0/255 (vérifié sur
// `assets/minecraft/textures/entity/player/wide/steve.png`), le blending
// `srcalpha` de Vanilla n'est donc pas reproduit (pipeline opaque).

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
// Lightmap 16×16 (`LightTexture`) : x = block_light, y = sky_light.
@group(1) @binding(0) var lightmap_tex: texture_2d<f32>;
@group(1) @binding(1) var lightmap_sampler: sampler;

struct VertexInput {
    @location(0) position: vec3<f32>, // position monde
    @location(1) uv: vec2<f32>,       // UV du skin (64×64)
    @location(2) tint: vec4<f32>,     // teinte (blanc ; flash de dégâts Vanilla)
    @location(3) light: vec2<f32>,    // [block_light, sky_light] 0..15
}

struct VertexOutput {
    @builtin(position) clip_position: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) tint: vec4<f32>,
    @location(2) world_pos: vec3<f32>,
    @location(3) light: vec2<f32>,
}

@vertex
fn vs_main(model: VertexInput) -> VertexOutput {
    var output: VertexOutput;
    output.clip_position = uniforms.mvp * vec4<f32>(model.position, 1.0);
    output.uv = model.uv;
    output.tint = model.tint;
    output.world_pos = model.position;
    output.light = model.light;
    return output;
}

// Brouillard linéaire Vanilla (`FogRenderer`), identique aux chunks.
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

    // Cutout `rendertype_entity_translucent.fsh` (0.1) : les pixels
    // transparents du skin (couche chapeau absente) ne sont pas dessinés.
    if (tex_color.a < 0.1) {
        discard;
    }

    let light = textureSample(
        lightmap_tex,
        lightmap_sampler,
        vec2<f32>((input.light.x + 0.5) / 16.0, (input.light.y + 0.5) / 16.0),
    ).rgb;
    let base_color = tex_color.rgb * srgb_to_linear(input.tint.rgb) * light;
    let fog_factor = compute_fog(distance(input.world_pos, uniforms.camera_pos));
    return vec4<f32>(mix(base_color, uniforms.fog_color.rgb, fog_factor), 1.0);
}
