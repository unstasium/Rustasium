// world_border.wgsl - Parois de la bordure du monde (`LevelRenderer.renderWorldBorder`, 1.20.1).
//
// Port de `LevelRenderer.renderWorldBorder` : quads verticaux de 1 bloc de long,
// texturés par `textures/misc/forcefield.png`, couleur `BorderStatus.getColor()`
// et alpha `(1 - distance/d0)^4`. Les sommets sont **relatifs à la caméra**
// (`x - camX`, `±depthFar`, `z - camZ`) comme Vanilla ; l'uniform `camera_pos`
// les ramène en coordonnées monde avant la MVP.
//
// UV : Vanilla calcule `f3 = (Util.getMillis() % 3000)/3000`,
// `f4 = -frac(camY * 0.5)`, `f5 = f4 + depthFar`. Les UV de base sont cuits par
// sommet (partie U + `depthFar` sur les sommets bas) ; l'uniform `uv_scroll`
// porte `(f3, f3 + f4)` et le shader ajoute ce même décalage aux deux
// composantes : le résultat est exactement `(f3 ∓ f7, f3 + f5)` de Vanilla.

struct WorldBorderUniforms {
    mvp: mat4x4<f32>,
    camera_pos: vec4<f32>,
    color: vec4<f32>,
    uv_scroll: vec2<f32>,
    _pad: vec2<f32>,
}

@group(0) @binding(0) var border_texture: texture_2d<f32>;
@group(0) @binding(1) var border_sampler: sampler;
@group(0) @binding(2) var<uniform> u: WorldBorderUniforms;

struct VertexInput {
    @location(0) position: vec3<f32>,
    @location(1) uv: vec2<f32>,
}

struct VertexOutput {
    @builtin(position) clip_position: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) color: vec4<f32>,
}

@vertex
fn vs_main(model: VertexInput) -> VertexOutput {
    var out: VertexOutput;
    let world = model.position + u.camera_pos.xyz;
    out.clip_position = u.mvp * vec4<f32>(world, 1.0);
    out.uv = model.uv + u.uv_scroll;
    out.color = u.color;
    return out;
}

@fragment
fn fs_main(input: VertexOutput) -> @location(0) vec4<f32> {
    let tex = textureSample(border_texture, border_sampler, input.uv);
    // `RenderSystem.setShaderColor(f, f1, f2, alpha)` : la texture module la
    // couleur/alpha du sommet.
    return tex * input.color;
}
