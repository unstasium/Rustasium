// clouds.wgsl - Nuages (quad plat « Fast » ou volume « Fancy »).
//
// Port de `LevelRenderer.renderClouds` / `buildClouds` (1.20.1) :
// - plan de nuages à `OverworldEffects.CLOUD_LEVEL` = 192 blocs ;
// - défilement `ticks · 0.03` blocs (uniform `u_offset`) ;
// - UV = position monde / (12 · 256) : l'échelle 12 est le `scale(12,1,12)` de
//   `renderClouds`, la texture `clouds.png` (256×256) couvre 12·256 = 3072 blocs ;
// - couleur de nuage `getCloudColor` et alpha de texture (0.8 sur les sommets) ;
// - brouillard **linéaire** Vanilla (`FogRenderer`), calculé sur la position
//   relative à la caméra (grille locale + `origin`, sans grande coordonnée).

struct CloudUniforms {
    mvp: mat4x4<f32>,
    origin: vec4<f32>,
    color: vec4<f32>,
    fog_color: vec4<f32>,
    fog_start: f32,
    fog_end: f32,
    u_offset: f32,
    _pad: f32,
}

@group(0) @binding(0) var cloud_texture: texture_2d<f32>;
@group(0) @binding(1) var cloud_sampler: sampler;
@group(0) @binding(2) var<uniform> u: CloudUniforms;

struct VertexInput {
    @location(0) position: vec3<f32>,
    @location(1) uv: vec2<f32>,
    @location(2) color: vec4<f32>,
}

struct VertexOutput {
    @builtin(position) clip_position: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) color: vec4<f32>,
    @location(2) world_pos: vec3<f32>,
}

@vertex
fn vs_main(model: VertexInput) -> VertexOutput {
    var out: VertexOutput;
    // Sommet local à la grille (X/Z) et à la caméra (Y = f17) ; `mvp` inclut
    // déjà `T(base_x, camY, base_z)`.
    out.clip_position = u.mvp * vec4<f32>(model.position, 1.0);
    out.uv = vec2<f32>(model.uv.x + u.u_offset, model.uv.y);
    out.color = model.color * u.color;
    out.world_pos = model.position + u.origin.xyz;
    return out;
}

@fragment
fn fs_main(input: VertexOutput) -> @location(0) vec4<f32> {
    let tex = textureSample(cloud_texture, cloud_sampler, input.uv);
    let color = tex * input.color;
    let dist = length(input.world_pos);
    let span = max(u.fog_end - u.fog_start, 1e-3);
    let fog_factor = clamp((dist - u.fog_start) / span, 0.0, 1.0);
    let rgb = mix(color.rgb, u.fog_color.rgb, fog_factor);
    return vec4<f32>(rgb, color.a);
}
