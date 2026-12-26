// weather.wgsl - Pluie et neige (colonnes de particules autour du joueur).
//
// Port de `LevelRenderer.renderSnowAndRain` (1.20.1) : pour chaque colonne
// (x, z) autour de la caméra, un quad vertical de 1 bloc de large, texturé par
// `rain.png` ou `snow.png` selon la précipitation du biome, animé par le
// défilement des UV (les valeurs aléatoires par colonne sont bakées dans les
// sommets, le temps avance dans l'uniform `weather_time`).
//
// Pluie : `i3 = (ticks + hash) & 31`, `v += -(i3 + partial)/32 · (3 + rand)`.
// Neige : `v += -((ticks & 511) + partial)/512 + r2 + t·0.001·g2`,
//         `u += r1 + t·0.01·g1` (deux `nextDouble`/`nextGaussian` par colonne).
//
// La couleur du sommet porte `(1, 1, 1, alpha)` et `light` porte
// `[block_light, sky_light]` (niveaux bruts en pluie, formule neige
// `(n·3+240)/4`), échantillonnés dans la `LightTexture` 16×16 (`@group(1)`),
// comme le shader monde, les entités et les particules.

struct WeatherUniforms {
    mvp: mat4x4<f32>,
    camera_pos: vec4<f32>,
    fog_color: vec4<f32>,
    fog_start: f32,
    fog_end: f32,
    weather_time: f32,
    kind: u32,
}

@group(0) @binding(0) var weather_texture: texture_2d<f32>;
@group(0) @binding(1) var weather_sampler: sampler;
@group(0) @binding(2) var<uniform> u: WeatherUniforms;
// Lightmap 16×16 (`LightTexture` 1.20.1) : x = block_light, y = sky_light.
@group(1) @binding(0) var lightmap_tex: texture_2d<f32>;
@group(1) @binding(1) var lightmap_sampler: sampler;

struct VertexInput {
    @location(0) position: vec3<f32>,
    @location(1) uv: vec2<f32>,
    @location(2) uv_v: f32,
    @location(3) extra: vec4<f32>,
    @location(4) color: vec4<f32>,
    @location(5) light: vec2<f32>,
}

struct VertexOutput {
    @builtin(position) clip_position: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) color: vec4<f32>,
    @location(2) world_pos: vec3<f32>,
    @location(3) light: vec2<f32>,
}

const RAIN: u32 = 0u;

@vertex
fn vs_main(model: VertexInput) -> VertexOutput {
    var out: VertexOutput;
    out.clip_position = u.mvp * vec4<f32>(model.position, 1.0);

    let t = u.weather_time;
    let ticks = floor(t);
    let partial = t - ticks;
    var u_off = 0.0;
    var v_off = 0.0;
    if (u.kind == RAIN) {
        let i3 = (u32(ticks) + u32(model.uv.y)) & 31u;
        v_off = -((f32(i3) + partial) / 32.0) * (3.0 + model.extra.x);
    } else {
        v_off = -((f32(u32(ticks) & 511u) + partial) / 512.0)
            + model.extra.z
            + t * 0.001 * model.extra.w;
        u_off = model.extra.x + t * 0.01 * model.extra.y;
    }

    // Vanilla : `uv(0|1, j2 * 0.25 + f2)` — `uv_v` porte `j2`/`k2` croisés
    // selon le sommet (haut = bas de colonne, bas = haut de colonne).
    out.uv = vec2<f32>(model.uv.x + u_off, model.uv_v + v_off);
    out.color = model.color;
    out.world_pos = model.position;
    out.light = model.light;
    return out;
}

@fragment
fn fs_main(input: VertexOutput) -> @location(0) vec4<f32> {
    let tex = textureSample(weather_texture, weather_sampler, input.uv);
    let light = textureSample(
        lightmap_tex,
        lightmap_sampler,
        vec2<f32>((input.light.x + 0.5) / 16.0, (input.light.y + 0.5) / 16.0),
    ).rgb;
    let color = tex * input.color * vec4<f32>(light, 1.0);
    // Brouillard linéaire du terrain (identique aux chunks).
    let dist = distance(input.world_pos, u.camera_pos.xyz);
    let span = max(u.fog_end - u.fog_start, 1e-3);
    let fog_factor = clamp((dist - u.fog_start) / span, 0.0, 1.0);
    let rgb = mix(color.rgb, u.fog_color.rgb, fog_factor);
    return vec4<f32>(rgb, color.a);
}
