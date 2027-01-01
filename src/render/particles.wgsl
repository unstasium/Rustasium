// render/particles.wgsl - Particules billboard instanciées.
//
// Un quad unité (4 sommets) + une instance par particule
// (`ParticleRenderer::prepare` reconstruit les instances depuis
// `ParticleSystem::render_data`). Les positions d'instance sont relatives à la
// caméra ; `mvp` vaut `mvp · T(caméra)`, d'où aucune grande coordonnée f32.
//
// Texture : atlas des `assets/minecraft/textures/particle/*.png` ; couleur et
// alpha viennent de `ParticleRenderData` (fondu de fin de vie). L'éclairage
// échantillonne la `LightTexture` 16×16 (`@group(1)`, comme le shader monde et
// les entités) avec la lumière packée de `Particle.getLightColor`.

struct ParticleUniforms {
    mvp: mat4x4<f32>,
    right: vec4<f32>,
    up: vec4<f32>,
    fog_color: vec4<f32>,
    fog_start: f32,
    fog_end: f32,
    day_light: f32,
    _pad: f32,
}

@group(0) @binding(0) var particle_texture: texture_2d<f32>;
@group(0) @binding(1) var particle_sampler: sampler;
@group(0) @binding(2) var<uniform> u: ParticleUniforms;
// Lightmap 16×16 (`LightTexture` 1.20.1) : x = block_light, y = sky_light.
@group(1) @binding(0) var lightmap_tex: texture_2d<f32>;
@group(1) @binding(1) var lightmap_sampler: sampler;

struct VertexInput {
    @location(0) corner: vec2<f32>,
    // Instance
    @location(1) position: vec3<f32>,
    @location(2) size: f32,
    @location(3) color: vec4<f32>,
    @location(4) uv_min: vec2<f32>,
    @location(5) uv_max: vec2<f32>,
    @location(6) light: vec2<f32>,
    @location(7) roll: f32,
}

struct VertexOutput {
    @builtin(position) clip_position: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) color: vec4<f32>,
    @location(2) camera_dist: f32,
    @location(3) light: vec2<f32>,
}

@vertex
fn vs_main(model: VertexInput) -> VertexOutput {
    // `SingleQuadParticle.render` : rotation du quad par `roll` autour de
    // l'axe caméra (`quaternionf.rotateZ`).
    let c = cos(model.roll);
    let s = sin(model.roll);
    let rotated = vec2<f32>(
        model.corner.x * c - model.corner.y * s,
        model.corner.x * s + model.corner.y * c,
    );
    let offset = (u.right.xyz * rotated.x + u.up.xyz * rotated.y) * model.size;
    var out: VertexOutput;
    out.clip_position = u.mvp * vec4<f32>(model.position + offset, 1.0);
    // `uv_min` = coin haut-gauche, `uv_max` = coin bas-droit ; `corner` va de
    // -0.5 à +0.5 (y vers le haut en espace caméra).
    out.uv = vec2<f32>(
        mix(model.uv_min.x, model.uv_max.x, model.corner.x + 0.5),
        mix(model.uv_min.y, model.uv_max.y, 0.5 - model.corner.y),
    );
    out.color = model.color;
    out.camera_dist = length(model.position);
    out.light = model.light;
    return out;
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
    let tex = textureSample(particle_texture, particle_sampler, input.uv);
    if (tex.a < 0.02) {
        discard;
    }
    let light = textureSample(
        lightmap_tex,
        lightmap_sampler,
        vec2<f32>((input.light.x + 0.5) / 16.0, (input.light.y + 0.5) / 16.0),
    ).rgb;
    let tint = vec4<f32>(srgb_to_linear(input.color.rgb), input.color.a);
    let color = tex * tint * vec4<f32>(light, 1.0);
    let span = max(u.fog_end - u.fog_start, 1e-3);
    let fog_factor = clamp((input.camera_dist - u.fog_start) / span, 0.0, 1.0);
    let rgb = mix(color.rgb, u.fog_color.rgb, fog_factor);
    return vec4<f32>(rgb, color.a);
}
