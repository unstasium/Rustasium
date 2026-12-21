// sky.wgsl - Dôme céleste, soleil/lune, étoiles et bande d'horizon.
//
// Port de `LevelRenderer.renderSky` (1.20.1) : le ciel est un disque horizontal
// de rayon 512 placé 16 blocs au-dessus de la caméra (camera-relative, comme le
// pose stack Vanilla qui ne contient que la rotation de la caméra), le soleil et
// la lune sont des quads sur une sphère céleste de rayon 100 tournée par
// `getSunAngle = timeOfDay * 2π`, les étoiles sont des quads générés une fois
// (`drawStars`), et la bande d'horizon est un éventail triangulaire de rayon 120
// aux couleurs de `getSunriseColor`.
//
// Le brouillard appliqué ici est celui de `FogRenderer.FogMode.FOG_SKY` :
// distance **cylindrique** (horizontale) de 0 à `fog_end` (distance de rendu en
// blocs), vers la couleur de brouillard du niveau. Les étoiles sont dessinées
// avec `setupNoFog()` (pas de brouillard).

struct SkyUniforms {
    mvp: mat4x4<f32>,
    camera_pos: vec4<f32>,
    color: vec4<f32>,
    fog_color: vec4<f32>,
    fog_end: f32,
    rotation: f32,
    band_rotation: f32,
    mode: u32,
    fog_enabled: u32,
    scale: f32,
    _pad0: u32,
    _pad1: u32,
}

@group(0) @binding(0) var sky_texture: texture_2d<f32>;
@group(0) @binding(1) var sky_sampler: sampler;
@group(0) @binding(2) var<uniform> u: SkyUniforms;

struct VertexInput {
    @location(0) position: vec3<f32>,
    @location(1) uv: vec2<f32>,
    @location(2) color: vec4<f32>,
}

struct VertexOutput {
    @builtin(position) clip_position: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) color: vec4<f32>,
    @location(2) fog_distance: f32,
}

const HALF_PI: f32 = 1.5707963267948966;

fn rotate_x(v: vec3<f32>, a: f32) -> vec3<f32> {
    let c = cos(a);
    let s = sin(a);
    return vec3<f32>(v.x, v.y * c - v.z * s, v.y * s + v.z * c);
}

fn rotate_y(v: vec3<f32>, a: f32) -> vec3<f32> {
    let c = cos(a);
    let s = sin(a);
    return vec3<f32>(v.x * c + v.z * s, v.y, -v.x * s + v.z * c);
}

fn rotate_z(v: vec3<f32>, a: f32) -> vec3<f32> {
    let c = cos(a);
    let s = sin(a);
    return vec3<f32>(v.x * c - v.y * s, v.x * s + v.y * c, v.z);
}

@vertex
fn vs_main(model: VertexInput) -> VertexOutput {
    var local = model.position;
    if (u.mode == 1u) {
        // Sphère céleste : `mulPose(YP, -90°)` puis `mulPose(XP, timeOfDay·360°)`.
        local = rotate_y(rotate_x(model.position, u.rotation), -HALF_PI);
    } else if (u.mode == 2u) {
        // Bande d'horizon : `mulPose(XP, 90°)` puis `mulPose(ZP, f3 + 90°)`.
        local = rotate_x(rotate_z(model.position, u.band_rotation), HALF_PI);
    } else if (u.mode == 3u) {
        // Ciel de l'End : cube camera-relative réduit pour rester dans le plan
        // lointain (`renderDistance·16`).
        local = model.position * u.scale;
    }

    var out: VertexOutput;
    let world = u.camera_pos.xyz + local;
    out.clip_position = u.mvp * vec4<f32>(world, 1.0);
    out.uv = model.uv;
    out.color = model.color * u.color;
    // `fog.glsl::fog_distance` avec `FogShape.CYLINDER` (forme du brouillard de
    // `FOG_SKY`) : `max(length(xz), length(y))`, dans l'espace caméra (le pose
    // stack Vanilla ne contient que la rotation caméra). Ne pas utiliser
    // `length(yz)` (ce serait `SPHERE` aplati, pas la formule Vanilla).
    out.fog_distance = max(length(local.xz), abs(local.y));
    return out;
}

@fragment
fn fs_main(input: VertexOutput) -> @location(0) vec4<f32> {
    let tex = textureSample(sky_texture, sky_sampler, input.uv);
    // `position_tex.fsh` / `position_tex_color.fsh` : un texel entièrement
    // transparent est ignoré (l'atlas céleste a des zones vides autour du
    // soleil et de la lune).
    if (tex.a == 0.0) {
        discard;
    }
    var color = tex * input.color;
    if (u.fog_enabled != 0u) {
        // `linear_fog` : smoothstep entre FogStart (0) et FogEnd.
        let f = smoothstep(0.0, max(u.fog_end, 1e-3), input.fog_distance);
        color = vec4<f32>(mix(color.rgb, u.fog_color.rgb, f * u.fog_color.a), color.a);
    }
    return color;
}
