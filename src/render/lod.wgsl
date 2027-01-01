// lod.wgsl — Rendu des colonnes LOD (niveau de détail lointain).
//
// Un sommet LOD (16 o, cf. `world::lod::LodVertex`) porte une position locale
// à la colonne (`x`, `z` dans `0..=16`, `y` en coordonnée monde), une couleur
// RGB (couleur de carte Vanilla, ombrage directionnel déjà cuit par le
// maillage) et la lumière packée Vanilla (`sky << 4 | block`) dans l'octet
// alpha. L'origine de la colonne (`chunk_x * 16, 0, chunk_z * 16`) est
// fournie par le buffer storage d'origines indexé par `instance_index`.
//
// Même uniforme de scène (112 o), même brouillard et même lightmap 16×16
// (`@group(1)`) que `shader.wgsl`/`entity.wgsl` : la LOD s'assombrit la nuit,
// sous la pluie et dans les grottes, et s'éclaire aux torches/lave.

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

// Les couleurs Vanilla (couleur de carte / biome) sont des valeurs d'affichage
// sRGB ; la swapchain est sRGB et la lightmap est décodée elle aussi : on
// décode donc la couleur du sommet pour que le produit affiché soit fidèle.
fn srgb_to_linear(c: vec3<f32>) -> vec3<f32> {
    let lo = c / vec3<f32>(12.92);
    let hi = pow((c + vec3<f32>(0.055)) / vec3<f32>(1.055), vec3<f32>(2.4));
    return select(hi, lo, c <= vec3<f32>(0.04045));
}

@group(0) @binding(0) var<uniform> uniforms: Uniforms;
@group(0) @binding(1) var<storage, read> lod_origins: array<vec4<f32>>;
// Lightmap 16×16 (`LightTexture`) : x = block_light, y = sky_light.
@group(1) @binding(0) var lightmap_tex: texture_2d<f32>;
@group(1) @binding(1) var lightmap_sampler: sampler;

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
    // Lumière packée dans l'alpha : nibble bas = block, nibble haut = sky.
    let packed = u32(input.color.a * 255.0 + 0.5);
    let block_light = f32(packed & 15u);
    let sky_light = f32((packed >> 4u) & 15u);
    let light = textureSample(
        lightmap_tex,
        lightmap_sampler,
        vec2<f32>((block_light + 0.5) / 16.0, (sky_light + 0.5) / 16.0),
    ).rgb;
    let base_color = srgb_to_linear(input.color.rgb) * light;
    let dist = distance(input.world_pos, uniforms.camera_pos);
    let span = max(uniforms.fog_end - uniforms.fog_start, 1e-3);
    var f = clamp((dist - uniforms.fog_start) / span, 0.0, 1.0);
    if (uniforms.fog_kind == 1u) {
        f = 1.0 - exp(-uniforms.fog_param * max(dist, 0.0));
    }
    let fog_factor = clamp(f, 0.0, 1.0);
    return vec4<f32>(
        mix(base_color, uniforms.fog_color.rgb, fog_factor),
        1.0,
    );
}
