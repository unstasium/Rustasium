// lod.wgsl — Rendu des colonnes LOD (niveau de détail lointain).
//
// Un sommet LOD (16 o, cf. `world::lod::LodVertex`) porte une position locale
// à la colonne (`x`, `z` dans `0..=16`, `y` en coordonnée monde) et une couleur
// RGBA (couleur de carte Vanilla, ombrage directionnel déjà cuit par le
// maillage). L'origine de la colonne (`chunk_x * 16, 0, chunk_z * 16`) est
// fournie par le buffer storage d'origines indexé par `instance_index`.
//
// Même uniforme de scène (112 o) et même brouillard que `shader.wgsl` ; pas de
// texture ni de lightmap (la LOD est une coque de couleur unie vue de loin).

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

@group(0) @binding(0) var<uniform> uniforms: Uniforms;
@group(0) @binding(1) var<storage, read> lod_origins: array<vec4<f32>>;

struct VertexInput {
    @location(0) position: vec3<f32>,
    @location(1) color: vec4<f32>,
}

struct VertexOutput {
    @builtin(position) clip_position: vec4<f32>,
    @location(0) color: vec4<f32>,
    @location(1) world_pos: vec3<f32>,
}

@vertex
fn vs_main(input: VertexInput, @builtin(instance_index) instance: u32) -> VertexOutput {
    var output: VertexOutput;
    let origin = lod_origins[instance].xyz;
    let world_pos = vec3<f32>(
        input.position.x + origin.x,
        input.position.y + origin.y,
        input.position.z + origin.z,
    );
    output.clip_position = uniforms.mvp * vec4<f32>(world_pos, 1.0);
    output.color = input.color;
    output.world_pos = world_pos;
    return output;
}

@fragment
fn fs_main(input: VertexOutput) -> @location(0) vec4<f32> {
    let dist = distance(input.world_pos, uniforms.camera_pos);
    let span = max(uniforms.fog_end - uniforms.fog_start, 1e-3);
    var f = clamp((dist - uniforms.fog_start) / span, 0.0, 1.0);
    if (uniforms.fog_kind == 1u) {
        f = 1.0 - exp(-uniforms.fog_param * max(dist, 0.0));
    }
    let fog_factor = clamp(f, 0.0, 1.0);
    return vec4<f32>(
        mix(input.color.rgb, uniforms.fog_color.rgb, fog_factor),
        input.color.a,
    );
}
