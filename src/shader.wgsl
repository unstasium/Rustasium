// Uniforme partagé chunks / entités / joueur (112 octets, même disposition
// que `player.wgsl` et `render/entity/entity.wgsl`).
//
// `fog_start` / `fog_end` remplacent l'ancien brouillard exponentiel : Vanilla
// `FogRenderer` utilise un brouillard **linéaire** pour le terrain, de
// `renderDistance·16 − 51` à `renderDistance·16` (`FOG_TERRAIN`). Les autres
// environnements (eau, lave, poudre de neige, Nether) réutilisent la même
// formule en rapprochant les bornes.
struct Uniforms {
    mvp: mat4x4<f32>,
    fog_color: vec4<f32>,
    fog_start: f32,
    fog_end: f32,
    // 0 = linéaire (terrain), 1 = eau, 2 = lave, 3 = poudre de neige,
    // 4 = brouillard épais de dimension (Nether).
    fog_kind: u32,
    fog_param: f32,
    camera_pos: vec3<f32>,
    // Facteur de **lumière du jour** (0.2 nuit … 1.0 midi) : module le nibble
    // skylight des sommets (Vanilla `ClientLevel.getSkyDarken`).
    day_light: f32,
}

@group(0) @binding(0) var texture: texture_2d<f32>;
@group(0) @binding(1) var tex_sampler: sampler;
@group(0) @binding(2) var<uniform> uniforms: Uniforms;
// Table des rectangles d'atlas (`vec4<f32>` : u_min, v_min, u_max, v_max),
// indexée par le champ `layer` du sommet. Remplace les 48 bits d'UV dupliqués
// par sommet (équivalent d'une texture array côté métadonnées).
@group(0) @binding(3) var<storage, read> atlas_layers: array<vec4<f32>>;
// Origine de section (ou de maillage auxiliaire : main/items), indexée par
// `instance_index`. Les sommets ne stockent que des positions locales 1/16.
@group(0) @binding(4) var<storage, read> section_origins: array<vec4<f32>>;
// Lightmap 16×16 (`LightTexture` 1.20.1) : x = block_light, y = sky_light.
@group(1) @binding(0) var lightmap_tex: texture_2d<f32>;
@group(1) @binding(1) var lightmap_sampler: sampler;

// Échelle des teintes biome stockées sur 8 bits côté vertex (cf. greedy.rs) :
// `tint_ao.rgb * TINT_SCALE` (blanc [1,1,1] → 170/255 × 1.5 = 1.0). Ces teintes
// sont des multiplicateurs d'affichage Vanilla, décodés sRGB dans le vertex
// shader avant multiplication avec l'albédo linéaire.
const TINT_SCALE: f32 = 1.5;
/// Taille de l'atlas dynamique (pixels) : sert à échantillonner le **centre**
/// des texels pour éviter le repli d'un bord de sprite sur l'autre à chaque
/// bloc (grille visible sur l'eau, coutures entre blocs).
const ATLAS_SIZE: f32 = 4096.0;

struct VertexInput {
    // Uint16x4 : x, y, z locaux (1/16 bloc) + `layer` (index table d'atlas).
    @location(0) position: vec4<u32>,
    // Uint8x4 : u, v (Unorm8), ao (2 bits) | face (3 bits), lumière packée.
    @location(1) uv_ao: vec4<u32>,
    // Uint8x4 : teinte 7 bits × 3 (octet 4 = padding).
    @location(2) tint_packed: vec4<u32>,
}

struct VertexOutput {
    @builtin(position) clip_position: vec4<f32>,
    @location(0) tex_coords: vec2<f32>,
    @location(1) face_id: u32,
    @location(2) ao: f32,
    @location(3) world_pos: vec3<f32>,
    @location(4) atlas_uv_min: vec2<f32>,
    @location(5) atlas_uv_max: vec2<f32>,
    @location(6) quad_size: vec2<f32>,
    @location(7) tint: vec3<f32>,
    // Lumière lissée par sommet, **interpolée** (Vanilla `ModelBlockRenderer`
    // `AmbientOcclusionFace`). Valeurs remappées vers le centre des texels
    // 0..15 de la lightmap : `(l + 0.5) / 16`.
    @location(8) sky_light: f32,
    @location(9) block_light: f32,
    // `elements[].shade == false` : 1.0 → face shading forcé à 1.0.
    @location(10) no_shade: f32,
    // 1.0 = la couche `RenderType` applique le test d'alpha (cutout/cutoutMipped),
    // 0.0 = `solid`/`translucent` (aucun discard, comme le state Java).
    @location(11) alpha_test: f32,
}

// Conversion affichage → linéaire (sRGB exacte) des facteurs de couleur
// Vanilla : AO, teinte biome, ombrage directionnel et lightmap sont multipliés
// en espace gamma par Vanilla. La swapchain et l'atlas étant sRGB (décodage de
// l'albédo en linéaire), il faut décoder aussi ces facteurs pour retrouver le
// contraste et les couleurs réelles (sinon tout est lavé : AO 0.25 → 0.53,
// lumière 0 → 0.35, teinte herbe pâle).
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

@vertex
fn vs_main(model: VertexInput, @builtin(instance_index) instance: u32) -> VertexOutput {
    var output: VertexOutput;

    // Position locale 1/16 bloc. Les bits hauts des u16 x/y/z portent
    // (w-1) sur 4 bits et (h-1) sur 9 bits (cf. greedy.rs).
    let lx = f32(model.position.x & 0x1FFu) / 16.0;
    // y est quantifié à 1/64 (précision des hauteurs d'eau moyennées).
    let ly = f32(model.position.y & 0x7FFFu) / 64.0;
    let lz = f32(model.position.z & 0x1FFu) / 16.0;
    let wm1 = (model.position.x >> 9u) & 15u;
    let hm1 = ((model.position.x >> 13u) & 7u)
        | (((model.position.y >> 15u) & 1u) << 3u)
        | (((model.position.z >> 9u) & 31u) << 4u);
    let quad_size = vec2<f32>(f32(wm1) + 1.0, f32(hm1) + 1.0);

    let origin = section_origins[instance].xyz;
    let world_pos = origin + vec3<f32>(lx, ly, lz);

    let rect = atlas_layers[model.position.w];
    let atlas_uv_min = rect.xy;
    let atlas_uv_max = rect.zw;

    let face_id = (model.uv_ao.z >> 2u) & 7u;
    // AO Vanilla (0.25..1.0) est un facteur d'affichage appliqué en espace
    // gamma par le shader GL ; on le décode en linéaire pour la swapchain sRGB.
    let ao = srgb_to_linear_channel(0.25 + 0.25 * f32(model.uv_ao.z & 3u));
    // Lumière par coin (`skylight << 4 | blocklight`) → deux varyings f32
    // interpolés. Le centre des texels [0.5/16, 15.5/16] reproduit le filtrage
    // `LightTexture` (les extrémités ne sont jamais échantillonnées à cheval).
    let sky_bits = (model.uv_ao.w >> 4u) & 15u;
    let block_bits = model.uv_ao.w & 15u;
    let sky_light = (f32(sky_bits) + 0.5) / 16.0;
    let block_light = (f32(block_bits) + 0.5) / 16.0;
    let no_shade = f32((model.uv_ao.z >> 5u) & 1u);
    let alpha_test = f32((model.uv_ao.z >> 6u) & 1u);
    let tex_coords = vec2<f32>(
        f32(model.uv_ao.x) / 255.0,
        f32(model.uv_ao.y) / 255.0,
    );

    // Teinte biome 7 bits par canal (octets 0..2).
    let tint_bits = model.tint_packed.x
        | (model.tint_packed.y << 8u)
        | (model.tint_packed.z << 16u);
    let tint_display = vec3<f32>(
        f32(tint_bits & 127u),
        f32((tint_bits >> 7u) & 127u),
        f32((tint_bits >> 14u) & 127u),
    ) * (TINT_SCALE / 127.0);
    let tint = srgb_to_linear(tint_display);

    output.clip_position = uniforms.mvp * vec4<f32>(world_pos, 1.0);
    output.tex_coords = tex_coords;
    output.face_id = face_id;
    output.ao = ao;
    output.world_pos = world_pos;
    output.atlas_uv_min = atlas_uv_min;
    output.atlas_uv_max = atlas_uv_max;
    output.quad_size = quad_size;
    output.tint = tint;
    output.sky_light = sky_light;
    output.block_light = block_light;
    output.no_shade = no_shade;
    output.alpha_test = alpha_test;
    _ = texture;
    _ = tex_sampler;
    return output;
}

fn block_color(id: u32) -> vec4<f32> {
    switch id {
        case 1u: { return vec4<f32>(0.55, 0.42, 0.31, 1.0); } // dirt
        case 2u: { return vec4<f32>(0.39, 0.63, 0.22, 1.0); } // grass
        case 3u: { return vec4<f32>(0.50, 0.50, 0.50, 1.0); } // stone
        case 4u: { return vec4<f32>(0.2, 0.5, 0.9, 0.7); }    // water - bleu semi-transparent
        default: { return vec4<f32>(1.0, 0.0, 1.0, 1.0); }    // magenta fallback
    }
}

// Teinte "biome" appliquée aux textures greyscale (herbe, feuilles).
// En Vanilla ces textures sont colorées par le biome ; on utilise une teinte
// de plaines proche.
fn block_tint(id: u32, face_id: u32) -> vec3<f32> {
    if (id == 6u) { return vec3<f32>(0.55, 1.25, 0.42); }                 // feuilles de chêne
    if (id == 10u) { return vec3<f32>(0.60, 1.35, 0.45); }                // herbe haute
    if (id == 2u && face_id == 5u) { return vec3<f32>(0.70, 1.40, 0.50); } // dessus du bloc d'herbe
    return vec3<f32>(1.0, 1.0, 1.0);
}

// Brouillard Vanilla `FogRenderer` : linéaire entre `fog_start` et `fog_end`
// (`fog.glsl::linear_fog`), avec quelques variantes de fluides :
// - eau (`FOG_WATER`) : exponentiel doux, visibilité ~96 blocs ;
// - lave / poudre de neige : linéaire très court (0,25 → 2 blocs).
fn compute_fog(dist: f32) -> f32 {
    let span = max(uniforms.fog_end - uniforms.fog_start, 1e-3);
    var f = clamp((dist - uniforms.fog_start) / span, 0.0, 1.0);
    if (uniforms.fog_kind == 1u) {
        // Eau : `1 - exp(-densité · distance)` (FogRenderer, FOG_WATER).
        f = 1.0 - exp(-uniforms.fog_param * max(dist, 0.0));
    }
    return clamp(f, 0.0, 1.0);
}

// `ClientLevel.getShade(Direction, boolean)` (ClientLevel.java:695-715) :
// up = 1.0, down = 0.5, north/south = 0.8, east/west = 0.6.
// `face_id` suit `world::chunk::Face` : 0 N, 1 S, 2 W, 3 E, 4 Down, 5 Up.
fn vanilla_face_shade(face_id: u32) -> f32 {
    switch face_id {
        case 0u, 1u: { return 0.8; } // north / south
        case 2u, 3u: { return 0.6; } // west / east
        case 4u: { return 0.5; }     // down
        case 5u: { return 1.0; }     // up
        default: { return 1.0; }
    }
}

// Facteur de lumière analytique de secours (non utilisé : la lightmap 16×16
// est échantillonnée dans le fragment). Conservé pour documenter la courbe
// `getBrightness` et servir aux tests de parité.
fn light_factor(sky_texel: f32, block_texel: f32) -> f32 {
    let sky = (sky_texel * 16.0 - 0.5) / 15.0;
    let block = (block_texel * 16.0 - 0.5) / 15.0;
    let l = max(block, sky * uniforms.day_light);
    let b = l / (4.0 - 3.0 * l);
    return 0.05 + 0.95 * b;
}

@fragment
fn fs_main(input: VertexOutput) -> @location(0) vec4<f32> {
    // ===== UV Tiling pour l'atlas =====
    // Les tex_coords interpolées vont de 0 à 1 sur le quad fusionné.
    // On calcule des UV locaux qui se répètent pour chaque bloc du quad.
    let local_uv = fract(input.tex_coords * input.quad_size);

    // Remapper les UV locaux dans la zone de la sous-texture de l'atlas, au
    // **centre des texels** : `local_uv = 1.0` ne doit pas échantillonner le
    // bord opposé du sprite (sinon une couture d'un pixel à chaque bloc).
    let sprite_px = max(
        (input.atlas_uv_max - input.atlas_uv_min) * ATLAS_SIZE,
        vec2<f32>(1.0),
    );
    let texel_local = (local_uv * (sprite_px - 1.0) + 0.5) / sprite_px;
    let atlas_uv = mix(input.atlas_uv_min, input.atlas_uv_max, texel_local);

    // Échantillonner la texture avec les UVs corrigés
    let tex_color = textureSample(texture, tex_sampler, atlas_uv);

    // Alpha-cutout Vanilla (`RenderType.cutout`/`cutoutMipped` : seuil 0.1).
    // Un seuil plus haut (0.5) faisait disparaître les feuilles dès que les
    // mips moyennaient leur alpha avec les trous de la texture. Le test est
    // conditionné par la couche : `solid` (feuilles en Fast) ne jette aucun
    // texel, exactement comme `RenderType.solid`.
    if (input.alpha_test >= 0.5 && tex_color.a < 0.1) {
        discard;
    }

    // La couleur vient toujours de la texture (le fallback `block_color` par
    // `block_id` a disparu avec le vertex 16 o : il n'était atteint que pour
    // une texture d'alpha ≤ 0.1, déjà rejetée par le discard ci-dessus).
    let base_color = tex_color;

    // Légère variation par face pour le relief (directional lighting).
    // Constantes Vanilla `ClientLevel.java:695-715` (`getShade`) :
    // up 1.0, down 0.5, north/south 0.8, east/west 0.6.
    // `no_shade` (elements[].shade = false) force 1.0.
    let shade_dir = vanilla_face_shade(input.face_id);
    // Même conversion que l'AO/teinte : ombrage Vanilla décodé en linéaire.
    let shade = mix(srgb_to_linear_channel(shade_dir), 1.0, input.no_shade);

    // Appliquer AO, teinte biome (par sommet), lightmap 16×16 (skylight +
    // blocklight interpolés) et face shading. Tous ces facteurs sont linéaires
    // (lightmap Rgba8UnormSrgb décodée par `textureSample`).
    let light = textureSample(
        lightmap_tex,
        lightmap_sampler,
        vec2<f32>(input.block_light, input.sky_light),
    ).rgb;
    let lit_color = base_color.rgb * input.tint * shade * input.ao * light;
    let final_color = vec4<f32>(lit_color, base_color.a);

    // Brume (fog) basée sur la distance, comme `FogRenderer.FOG_TERRAIN`.
    let fog_factor = compute_fog(distance(input.world_pos, uniforms.camera_pos));
    let fogged_rgb = mix(final_color.rgb, uniforms.fog_color.rgb, fog_factor);
    let fogged_color = vec4<f32>(fogged_rgb, final_color.a);

    return fogged_color;
}