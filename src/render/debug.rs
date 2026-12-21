// render/debug.rs - Aides de débogage F3 (hitboxes, bordures de chunks, FPS).
//
// Port de :
//   · `EntityRenderDispatcher.renderHitbox` (1.20.1) — boîte blanche filaire de
//     l'AABB, bande rouge des yeux (`LivingEntity`), ligne bleue du regard
//     (`getViewVector`, longueur 2) ;
//   · `debug.ChunkBorderRenderer` — grille jaune/cyan autour de la colonne de
//     chunks du joueur, marques de section et arêtes bleues épaisses ;
//   · `DebugScreenOverlay.drawChart` — graphe des durées de frame
//     (`renderFpsChart`, F3 + Alt maintenus).
//
// Écarts documentés :
//   · largeurs de ligne : wgpu ne supporte pas `lineWidth` avec une topologie
//     `LineList` : toutes les lignes font 1 px physique. Vanilla passe par
//     `RenderStateShard.LineStateShard` : `RenderType.lines()` (hitboxes)
//     demande `max(2.5, windowWidth / 1920 * 2.5)` et `debugLineStrip(1.0/2.0)`
//     (bordures de chunk) demande 1 ou 2 px (`glLineWidth`). Géométrie et
//     couleurs sont identiques ; seule l'épaisseur diffère.
//   · `EntityRenderDispatcher.render` n'affiche la hitbox que si
//     `renderHitBoxes && !entity.isInvisible() && !showOnlyReducedInfo()`
//     (l. 154). Le filtrage `isInvisible()` est porté
//     (`EntityHitbox.invisible`, alimenté par
//     `entity::effect::is_invisible(&mob.effects)` et les effets du joueur
//     local) ; `showOnlyReducedInfo` (`reducedDebugInfo`) n'est pas modélisé.
//   · `getEyeHeight()` est celui du moteur Rust (`height × 0.85`, cf.
//     `Mob::eye_position`) ; Vanilla a des valeurs par espèce.
//   · Le joueur local n'a d'hitbox qu'en vue 3ᵉ personne, comme Vanilla
//     (`LevelRenderer` ne rend pas l'entité caméra en 1ʳᵉ personne).
//   · Pie chart / profiler (1.20.1) : `options.renderDebugCharts =
//     renderDebug && Screen.hasShiftDown()` (touche Maj, `KeyboardHandler`
//     l. 394) affiche `Minecraft.renderFpsMeter` alimenté par
//     `ContinuousProfiler`/`ProfileResults` ; les touches 1..9 font
//     `debugFpsMeterKeyPress` (navigation dans les enfants). Le crate n'a pas
//     d'infrastructure de profilage (`ContinuousProfiler`/`ProfileResults`
//     absents) : le pie chart n'est donc pas porté, et F3+1 n'a pas d'effet
//     (en 1.20.1 F3+1 ne fait que sélectionner l'enfant 1 du pie chart, il ne
//     l'active pas).

use bytemuck::{Pod, Zeroable};

/// Couleur de l'AABB (`renderHitbox` : `1.0F, 1.0F, 1.0F, 1.0F`).
pub const HITBOX_COLOR: [f32; 4] = [1.0, 1.0, 1.0, 1.0];
/// Bande des yeux (`renderHitbox` : `1.0F, 0.0F, 0.0F, 1.0F`).
pub const EYE_COLOR: [f32; 4] = [1.0, 0.0, 0.0, 1.0];
/// Ligne du regard (`color(0, 0, 255, 255)`).
pub const VIEW_COLOR: [f32; 4] = [0.0, 0.0, 1.0, 1.0];

/// `FastColor.ARGB32.color(255, 0, 155, 155)` — marque de section (cyan).
pub const CHUNK_CELL_BORDER: [f32; 4] = [0.0, 155.0 / 255.0, 155.0 / 255.0, 1.0];
/// `FastColor.ARGB32.color(255, 255, 255, 0)` — grille de chunk (jaune).
pub const CHUNK_YELLOW: [f32; 4] = [1.0, 1.0, 0.0, 1.0];
/// Arêtes épaisses (`0.25F, 0.25F, 1.0F`).
pub const CHUNK_THICK: [f32; 4] = [0.25, 0.25, 1.0, 1.0];

/// État persistant des aides F3 (durée de la session, comme les options
/// `renderDebug`/`renderHitBoxes` de Vanilla).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DebugToggles {
    pub hitboxes: bool,
    pub chunk_borders: bool,
    pub fps_chart: bool,
}

impl DebugToggles {
    /// F3+B (`KeyboardHandler` case 66) : bascule et renvoie le nouvel état.
    pub fn toggle_hitboxes(&mut self) -> bool {
        self.hitboxes = !self.hitboxes;
        self.hitboxes
    }

    /// F3+G (`KeyboardHandler` case 71) : bascule et renvoie le nouvel état.
    pub fn toggle_chunk_borders(&mut self) -> bool {
        self.chunk_borders = !self.chunk_borders;
        self.chunk_borders
    }

    /// `KeyboardHandler.java:395` : `renderFpsChart = renderDebug && Alt`.
    /// Ce n'est pas un basculeur : l'état reflète les touches maintenues.
    pub fn set_fps_chart(&mut self, on: bool) {
        self.fps_chart = on;
    }
}

/// Sommet d'une ligne de débogage : position **monde** et couleur RGBA.
#[repr(C)]
#[derive(Copy, Clone, Debug, PartialEq, Pod, Zeroable)]
pub struct DebugLineVertex {
    pub position: [f32; 3],
    pub color: [f32; 4],
}

impl DebugLineVertex {
    pub fn desc() -> wgpu::VertexBufferLayout<'static> {
        wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<DebugLineVertex>() as wgpu::BufferAddress,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &[
                wgpu::VertexAttribute {
                    offset: std::mem::offset_of!(DebugLineVertex, position) as wgpu::BufferAddress,
                    shader_location: 0,
                    format: wgpu::VertexFormat::Float32x3,
                },
                wgpu::VertexAttribute {
                    offset: std::mem::offset_of!(DebugLineVertex, color) as wgpu::BufferAddress,
                    shader_location: 1,
                    format: wgpu::VertexFormat::Float32x4,
                },
            ],
        }
    }
}

/// `EntityRenderDispatcher.renderHitbox` en coordonnées monde.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EntityHitbox {
    /// Coin minimum de l'AABB (`getBoundingBox().move(-pos)` + translation).
    pub min: [f32; 3],
    /// Coin maximum de l'AABB.
    pub max: [f32; 3],
    /// Hauteur des yeux **au-dessus des pieds** (`getEyeHeight`).
    pub eye_height: f32,
    /// Vecteur unitaire du regard (`getViewVector`).
    pub view: [f32; 3],
    /// `instanceof LivingEntity` → bande rouge des yeux.
    pub living: bool,
    /// `Entity.isInvisible()` (`getSharedFlag(5)`) : `EntityRenderDispatcher`
    /// n'affiche pas la hitbox d'une entité invisible.
    pub invisible: bool,
}

/// Paramètres de `ChunkBorderRenderer.render` (coordonnées monde).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ChunkBorderParams {
    /// `chunkpos.getMinBlockX()` (`x >> 4 << 4`).
    pub chunk_min_x: i32,
    /// `chunkpos.getMinBlockZ()`.
    pub chunk_min_z: i32,
    /// `level.getMinBuildHeight()`.
    pub min_y: i32,
    /// `level.getMaxBuildHeight()`.
    pub max_y: i32,
}

/// `Entity.getViewVector` pour la convention du moteur Rust :
/// lacet 0 = +X, 90 = +Z ; tangage positif = regarde vers le bas.
pub fn view_vector(yaw_deg: f32, pitch_deg: f32) -> [f32; 3] {
    let yaw = yaw_deg.to_radians();
    let pitch = pitch_deg.to_radians();
    let cos_pitch = pitch.cos();
    [
        yaw.cos() * cos_pitch,
        -pitch.sin(),
        yaw.sin() * cos_pitch,
    ]
}

/// Segments d'une polyligne (les `lineStrip` Java sont convertis en `LineList`).
fn push_strip(out: &mut Vec<DebugLineVertex>, points: &[([f32; 3], [f32; 4])]) {
    for pair in points.windows(2) {
        for (pos, color) in pair {
            out.push(DebugLineVertex {
                position: *pos,
                color: *color,
            });
        }
    }
}

/// Ajoute les 12 arêtes de l'AABB `min..max` dans `color`.
pub fn push_box_lines(
    out: &mut Vec<DebugLineVertex>,
    min: [f32; 3],
    max: [f32; 3],
    color: [f32; 4],
) {
    let (x0, y0, z0) = (min[0], min[1], min[2]);
    let (x1, y1, z1) = (max[0], max[1], max[2]);
    let c = |p: [f32; 3]| (p, color);
    // `LevelRenderer.renderLineBox` : 4 arêtes horizontales bas/haut, 4
    // verticales, 4 reliant les deux plans.
    for (a, b) in [
        ([x0, y0, z0], [x1, y0, z0]),
        ([x1, y0, z0], [x1, y0, z1]),
        ([x1, y0, z1], [x0, y0, z1]),
        ([x0, y0, z1], [x0, y0, z0]),
        ([x0, y1, z0], [x1, y1, z0]),
        ([x1, y1, z0], [x1, y1, z1]),
        ([x1, y1, z1], [x0, y1, z1]),
        ([x0, y1, z1], [x0, y1, z0]),
        ([x0, y0, z0], [x0, y1, z0]),
        ([x1, y0, z0], [x1, y1, z0]),
        ([x1, y0, z1], [x1, y1, z1]),
        ([x0, y0, z1], [x0, y1, z1]),
    ] {
        push_strip(out, &[c(a), c(b)]);
    }
}

/// Ajoute la hitbox complète d'une entité (boîte, yeux, regard).
pub fn push_hitbox(out: &mut Vec<DebugLineVertex>, hb: &EntityHitbox) {
    push_box_lines(out, hb.min, hb.max, HITBOX_COLOR);

    let eye_y = hb.min[1] + hb.eye_height;
    if hb.living {
        // `renderLineBox(minX, eyeHeight−0.01, minZ, maxX, eyeHeight+0.01, maxZ)`
        // dans l'espace local décalé de la position de l'entité.
        push_box_lines(
            out,
            [hb.min[0], eye_y - 0.01, hb.min[2]],
            [hb.max[0], eye_y + 0.01, hb.max[2]],
            EYE_COLOR,
        );
    }

    // Origine = centre des pieds `(0, eyeHeight, 0)` local ; extrémité =
    // `getViewVector × 2` (l'axe Y part de `eyeHeight`).
    let ox = (hb.min[0] + hb.max[0]) * 0.5;
    let oz = (hb.min[2] + hb.max[2]) * 0.5;
    let origin = [ox, eye_y, oz];
    let tip = [
        ox + hb.view[0] * 2.0,
        eye_y + hb.view[1] * 2.0,
        oz + hb.view[2] * 2.0,
    ];
    push_strip(out, &[(origin, VIEW_COLOR), (tip, VIEW_COLOR)]);
}

fn color_faded(color: [f32; 4]) -> [f32; 4] {
    [color[0], color[1], color[2], 0.0]
}

/// `ChunkBorderRenderer.render` : grille du chunk courant + voisins.
pub fn chunk_border_lines(p: &ChunkBorderParams) -> Vec<DebugLineVertex> {
    let mut out = Vec::new();
    let f = p.min_y as f32;
    let f1 = p.max_y as f32;
    let f2 = p.chunk_min_x as f32;
    let f3 = p.chunk_min_z as f32;

    // Grille verticale fine aux intersections −16/0/16/32 (rouge dégradé).
    let red = [1.0, 0.0, 0.0, 0.5];
    let red_fade = color_faded(red);
    for i in (-16..=32).step_by(16) {
        for j in (-16..=32).step_by(16) {
            let x = f2 + i as f32;
            let z = f3 + j as f32;
            push_strip(
                &mut out,
                &[
                    ([x, f, z], red_fade),
                    ([x, f, z], red),
                    ([x, f1, z], red),
                    ([x, f1, z], red_fade),
                ],
            );
        }
    }

    // Marques tous les 2 blocs sur les bords du chunk courant.
    let mut marks: Vec<([f32; 4], [f32; 3])> = Vec::new();
    for l in (2..16).step_by(2) {
        let c = if l % 4 == 0 {
            CHUNK_CELL_BORDER
        } else {
            CHUNK_YELLOW
        };
        let l = l as f32;
        marks.push((c, [f2 + l, f, f3]));
        marks.push((c, [f2 + l, f, f3 + 16.0]));
        marks.push((c, [f2, f, f3 + l]));
        marks.push((c, [f2 + 16.0, f, f3 + l]));
    }
    for (c, pos) in marks {
        push_strip(
            &mut out,
            &[
                (pos, color_faded(CHUNK_YELLOW)),
                (pos, c),
                ([pos[0], f1, pos[2]], c),
                ([pos[0], f1, pos[2]], color_faded(CHUNK_YELLOW)),
            ],
        );
    }

    // Anneaux horizontaux tous les 2 blocs, cyan tous les 8.
    let yellow_fade = color_faded(CHUNK_YELLOW);
    let mut y = p.min_y;
    while y <= p.max_y {
        let c = if y % 8 == 0 {
            CHUNK_CELL_BORDER
        } else {
            CHUNK_YELLOW
        };
        let fy = y as f32;
        let ring = [
            ([f2, fy, f3], yellow_fade),
            ([f2, fy, f3], c),
            ([f2, fy, f3 + 16.0], c),
            ([f2 + 16.0, fy, f3 + 16.0], c),
            ([f2 + 16.0, fy, f3], c),
            ([f2, fy, f3], c),
            ([f2, fy, f3], yellow_fade),
        ];
        push_strip(&mut out, &ring);
        y += 2;
    }

    // Arêtes épaisses (`debugLineStrip(2.0)`) : bleu, tous les 16 blocs en Y.
    let blue_fade = color_faded(CHUNK_THICK);
    for k1 in [0.0, 16.0] {
        for k2 in [0.0, 16.0] {
            let x = f2 + k1;
            let z = f3 + k2;
            push_strip(
                &mut out,
                &[
                    ([x, f, z], blue_fade),
                    ([x, f, z], CHUNK_THICK),
                    ([x, f1, z], CHUNK_THICK),
                    ([x, f1, z], blue_fade),
                ],
            );
        }
    }
    let mut y = p.min_y;
    while y <= p.max_y {
        let fy = y as f32;
        push_strip(
            &mut out,
            &[
                ([f2, fy, f3], blue_fade),
                ([f2, fy, f3], CHUNK_THICK),
                ([f2, fy, f3 + 16.0], CHUNK_THICK),
                ([f2 + 16.0, fy, f3 + 16.0], CHUNK_THICK),
                ([f2 + 16.0, fy, f3], CHUNK_THICK),
                ([f2, fy, f3], CHUNK_THICK),
                ([f2, fy, f3], blue_fade),
            ],
        );
        y += 16;
    }

    out
}

/// Géométrie complète filtrée par les toggles (aucun sommet si tout est
/// désactivé → la passe de débogage est sautée, non-régression garantie).
pub fn build_lines(
    toggles: &DebugToggles,
    hitboxes: &[EntityHitbox],
    chunk: Option<&ChunkBorderParams>,
) -> Vec<DebugLineVertex> {
    let mut out = Vec::new();
    if toggles.hitboxes {
        // `EntityRenderDispatcher.render` : `if (renderHitBoxes &&
        // !entity.isInvisible() && !showOnlyReducedInfo())`.
        for hb in hitboxes.iter().filter(|hb| !hb.invisible) {
            push_hitbox(&mut out, hb);
        }
    }
    if toggles.chunk_borders {
        if let Some(p) = chunk {
            out.extend(chunk_border_lines(p));
        }
    }
    out
}

// ── Graphe FPS (F3 + Alt) ────────────────────────────────────────────────────

/// `FrameTimer` : 240 échantillons de durée de frame (ms), fenêtre glissante.
#[derive(Clone, Debug)]
pub struct FpsChart {
    samples: std::collections::VecDeque<f32>,
}

impl FpsChart {
    pub const CAPACITY: usize = 240;

    pub fn new() -> Self {
        Self {
            samples: std::collections::VecDeque::with_capacity(Self::CAPACITY),
        }
    }

    pub fn push(&mut self, ms: f32) {
        if self.samples.len() == Self::CAPACITY {
            self.samples.pop_front();
        }
        self.samples.push_back(ms.max(0.0));
    }

    pub fn samples(&self) -> &std::collections::VecDeque<f32> {
        &self.samples
    }

    pub fn clear(&mut self) {
        self.samples.clear();
    }
}

impl Default for FpsChart {
    fn default() -> Self {
        Self::new()
    }
}

/// `DebugScreenOverlay.getSampleColor` : vert → jaune → rouge.
pub fn fps_sample_color(ms: f32, min: f32, mid: f32, max: f32) -> [f32; 4] {
    fn lerp(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
        [
            a[0] + (b[0] - a[0]) * t,
            a[1] + (b[1] - a[1]) * t,
            a[2] + (b[2] - a[2]) * t,
        ]
    }
    const GREEN: [f32; 3] = [0.0, 1.0, 0.0]; // -16711936 = 0xFF00FF00
    const YELLOW: [f32; 3] = [1.0, 1.0, 0.0]; // -256 = 0xFFFFFF00
    const RED: [f32; 3] = [1.0, 0.0, 0.0]; // -65536 = 0xFFFF0000
    let c = if ms < mid {
        let t = if mid > min { (ms - min) / (mid - min) } else { 0.0 };
        lerp(GREEN, YELLOW, t.clamp(0.0, 1.0))
    } else {
        let t = if max > mid { (ms - mid) / (max - mid) } else { 0.0 };
        lerp(YELLOW, RED, t.clamp(0.0, 1.0))
    };
    [c[0], c[1], c[2], 1.0]
}

/// `FrameTimer.scaleSampleTo(nanos, scale, limit)` en millisecondes :
/// `(int)(ms · limit · scale / 1000)`. Pour le graphe FPS Vanilla
/// (`scale = 30`, `limit = 60`) : `ms × 1.8` (60 px = 33,3 ms).
pub fn fps_bar_height(ms: f32, scale: f32, fps_limit: f32) -> i32 {
    (ms * fps_limit * scale / 1000.0) as i32
}

/// `DebugScreenOverlay.drawChart(..., true)` : graphe des durées de frame.
///
/// Reprend les constantes Vanilla : fenêtre de 60 px de haut, lignes 30/60 FPS,
/// fond `0x90505050`, texte `0xE0E0E0`, barres colorées vert→jaune→rouge.
/// La largeur du graphe est `guiWidth / 2` ; seule la moitié gauche est
/// dessinée (pas de serveur intégré séparé).
pub fn draw_fps_chart(
    gui: &mut crate::render::gui::GuiRenderer,
    scale: f32,
    chart: &FpsChart,
    max_framerate: i32,
) {
    let gui_w = (gui.screen.0 / scale).floor().max(1.0);
    let gui_h = (gui.screen.1 / scale).floor().max(1.0);
    let width = (gui_w * 0.5).floor().max(1.0) as i32;
    let samples = chart.samples();
    let bars = samples.len().min(width.max(0) as usize) as i32;
    if bars <= 0 {
        return;
    }

    let bg = [80.0 / 255.0, 80.0 / 255.0, 80.0 / 255.0, 144.0 / 255.0];
    let white = [1.0, 1.0, 1.0, 1.0];
    let text = [224.0 / 255.0, 224.0 / 255.0, 224.0 / 255.0, 1.0];
    let cyan = [0.0, 1.0, 1.0, 1.0];
    let px = |v: f32| v * scale;

    // Statistiques sur la fenêtre visible (`getLogStart` → `getLogEnd`).
    let start = samples.len() - bars as usize;
    let visible: Vec<f32> = samples.iter().skip(start).copied().collect();
    let mut min_ms = i32::MAX;
    let mut max_ms = i32::MIN;
    let mut sum: i64 = 0;
    for ms in &visible {
        let v = *ms as i32;
        min_ms = min_ms.min(v);
        max_ms = max_ms.max(v);
        sum += v as i64;
    }
    if visible.is_empty() {
        return;
    }

    // Fond du graphe.
    gui.draw_rect(
        [px(0.0), px(gui_h - 60.0), px(bars as f32), px(60.0)],
        bg,
    );

    // Barres (1 px de large, base = bas de l'écran).
    for (i, ms) in visible.iter().enumerate() {
        let h = fps_bar_height(*ms, 30.0, 60.0);
        let color = fps_sample_color(h.clamp(0, 100) as f32, 0.0, 50.0, 100.0);
        gui.draw_rect(
            [px(i as f32), px(gui_h - h as f32), px(1.0), px(h as f32)],
            color,
        );
    }

    // Étiquettes « 60 FPS » / « 30 FPS » + lignes horizontales.
    let labels = [(30.0f32, "60 FPS"), (60.0f32, "30 FPS")];
    for (offset, label) in labels {
        let y = gui_h - offset;
        gui.draw_rect([px(1.0), px(y + 1.0), px(13.0), px(9.0)], bg);
        gui.draw_text_no_shadow(label, px(2.0), px(y + 2.0), scale, text);
        gui.draw_rect(
            [px(0.0), px(y - 0.5), px(bars as f32 - 1.0), px(1.0)],
            white,
        );
    }

    // Cadre : bas, gauche et droite.
    gui.draw_rect(
        [px(0.0), px(gui_h - 1.0), px(bars as f32 - 1.0), px(1.0)],
        white,
    );
    gui.draw_rect([px(0.0), px(gui_h - 60.0), px(1.0), px(60.0)], white);
    gui.draw_rect(
        [px(bars as f32 - 1.0), px(gui_h - 60.0), px(1.0), px(60.0)],
        white,
    );

    // Ligne de la limite de framerate (`framerateLimit ≤ 250`).
    if max_framerate > 0 && max_framerate <= 250 {
        let y = gui_h - 1.0 - 1800.0 / max_framerate as f32;
        gui.draw_rect(
            [px(0.0), px(y), px(bars as f32 - 1.0), px(1.0)],
            cyan,
        );
    }

    // `min / avg / max` au-dessus du graphe.
    let avg = (sum / visible.len() as i64) as i32;
    let top = gui_h - 60.0 - 9.0;
    gui.draw_text_no_shadow(
        &format!("{} ms min", min_ms),
        px(2.0),
        px(top),
        scale,
        text,
    );
    let avg_text = format!("{} ms avg", avg);
    let avg_w = gui.text_width(&avg_text, scale) / scale;
    gui.draw_text_no_shadow(
        &avg_text,
        px((bars as f32 - avg_w) * 0.5),
        px(top),
        scale,
        text,
    );
    let max_text = format!("{} ms max", max_ms);
    let max_w = gui.text_width(&max_text, scale) / scale;
    gui.draw_text_no_shadow(
        &max_text,
        px(bars as f32 - max_w),
        px(top),
        scale,
        text,
    );
}

// ── Ressources GPU ──────────────────────────────────────────────────────────

const DEBUG_SHADER: &str = r#"
struct Uniforms {
    mvp: mat4x4<f32>,
}

@group(0) @binding(0) var<uniform> uniforms: Uniforms;

struct VertexInput {
    @location(0) position: vec3<f32>,
    @location(1) color: vec4<f32>,
}

struct VertexOutput {
    @builtin(position) clip_position: vec4<f32>,
    @location(0) color: vec4<f32>,
}

@vertex
fn vs_main(model: VertexInput) -> VertexOutput {
    var output: VertexOutput;
    output.clip_position = uniforms.mvp * vec4<f32>(model.position, 1.0);
    output.color = model.color;
    return output;
}

@fragment
fn fs_main(in: VertexOutput) -> @location(0) vec4<f32> {
    return in.color;
}
"#;

const INITIAL_VERTEX_CAPACITY: usize = 1024;

/// Pipeline et buffers des lignes de débogage (un seul dessin par frame).
pub struct DebugLineRenderer {
    pipeline: wgpu::RenderPipeline,
    bind_group: wgpu::BindGroup,
    ubo: wgpu::Buffer,
    vertex_buffer: wgpu::Buffer,
    vertex_capacity: usize,
    vertex_count: u32,
}

impl DebugLineRenderer {
    pub fn new(device: &wgpu::Device, format: wgpu::TextureFormat) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Debug Lines Shader"),
            source: wgpu::ShaderSource::Wgsl(DEBUG_SHADER.into()),
        });

        let bind_group_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("Debug Lines Bind Group Layout"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });

        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("Debug Lines Pipeline Layout"),
            bind_group_layouts: &[&bind_group_layout],
            push_constant_ranges: &[],
        });

        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("Debug Lines Pipeline"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: "vs_main",
                buffers: &[DebugLineVertex::desc()],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: "fs_main",
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    // Vanilla : `RenderType.lines()` (hitboxes) et
                    // `debugLineStrip` (bordures) n'appliquent pas de fondu
                    // (alpha ignoré) ; les couleurs sont donc opaques.
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: Default::default(),
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::LineList,
                strip_index_format: None,
                front_face: wgpu::FrontFace::Ccw,
                cull_mode: None,
                polygon_mode: wgpu::PolygonMode::Fill,
                unclipped_depth: false,
                conservative: false,
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: wgpu::TextureFormat::Depth32Float,
                // `RenderType.lines` : `COLOR_DEPTH_WRITE`.
                depth_write_enabled: true,
                depth_compare: wgpu::CompareFunction::LessEqual,
                stencil: wgpu::StencilState::default(),
                bias: wgpu::DepthBiasState::default(),
            }),
            multisample: wgpu::MultisampleState::default(),
            multiview: None,
        });

        let ubo = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Debug Lines UBO"),
            size: 64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Debug Lines Bind Group"),
            layout: &bind_group_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: ubo.as_entire_binding(),
            }],
        });

        let vertex_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Debug Lines Vertex Buffer"),
            size: (INITIAL_VERTEX_CAPACITY * std::mem::size_of::<DebugLineVertex>()) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        Self {
            pipeline,
            bind_group,
            ubo,
            vertex_buffer,
            vertex_capacity: INITIAL_VERTEX_CAPACITY,
            vertex_count: 0,
        }
    }

    pub fn vertex_count(&self) -> u32 {
        self.vertex_count
    }

    pub fn ubo(&self) -> &wgpu::Buffer {
        &self.ubo
    }

    /// Upload de la géométrie de la frame (`LineList` : paires de sommets).
    pub fn upload(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        vertices: &[DebugLineVertex],
    ) {
        if vertices.is_empty() {
            self.vertex_count = 0;
            return;
        }
        if vertices.len() > self.vertex_capacity {
            self.vertex_capacity = (vertices.len() * 2).next_power_of_two();
            self.vertex_buffer = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("Debug Lines Vertex Buffer (grown)"),
                size: (self.vertex_capacity * std::mem::size_of::<DebugLineVertex>()) as u64,
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
        }
        queue.write_buffer(&self.vertex_buffer, 0, bytemuck::cast_slice(vertices));
        self.vertex_count = vertices.len() as u32;
    }

    pub fn draw<'a>(&'a self, pass: &mut wgpu::RenderPass<'a>) {
        if self.vertex_count == 0 {
            return;
        }
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &self.bind_group, &[]);
        pass.set_vertex_buffer(0, self.vertex_buffer.slice(..));
        pass.draw(0..self.vertex_count, 0..1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const EPS: f32 = 1e-5;

    fn assert_color(v: &DebugLineVertex, c: [f32; 4]) {
        for i in 0..4 {
            assert!(
                (v.color[i] - c[i]).abs() < EPS,
                "color[{}] = {} (attendu {})",
                i,
                v.color[i],
                c[i]
            );
        }
    }

    #[test]
    fn hitbox_box_has_twelve_white_edges_at_position() {
        let hb = EntityHitbox {
            min: [10.0, 64.0, -3.0],
            max: [10.6, 65.8, -2.4],
            eye_height: 1.62,
            view: [0.0, 0.0, 1.0],
            living: false,
            invisible: false,
        };
        let mut out = Vec::new();
        push_hitbox(&mut out, &hb);
        // 12 arêtes × 2 sommets, puis la ligne de regard (2 sommets).
        assert_eq!(out.len(), 12 * 2 + 2);
        for v in &out[..24] {
            assert_color(v, HITBOX_COLOR);
        }
        // La boîte est bien positionnée dans le monde.
        assert!(out.iter().any(|v| v.position == [10.0, 64.0, -3.0]));
        assert!(out.iter().any(|v| v.position == [10.6, 65.8, -2.4]));
    }

    #[test]
    fn living_hitbox_adds_red_eye_band_and_blue_view() {
        let hb = EntityHitbox {
            min: [0.0, 10.0, 0.0],
            max: [0.5, 11.8, 0.5],
            eye_height: 1.62,
            view: view_vector(0.0, 0.0),
            living: true,
            invisible: false,
        };
        let mut out = Vec::new();
        push_hitbox(&mut out, &hb);
        // 12 arêtes (blanc) + 12 arêtes (bande des yeux) + 1 regard.
        assert_eq!(out.len(), 12 * 2 * 2 + 2);
        let eye: Vec<_> = out[24..48].to_vec();
        for v in &eye {
            assert_color(v, EYE_COLOR);
        }
        // Bande de 0,02 d'épaisseur à `min.y + eyeHeight`.
        online::assert_near(eye[0].position[1], 11.62 - 0.01);
        online::assert_near(eye[1].position[1], 11.62 - 0.01);
        assert!(eye.iter().any(|v| (v.position[1] - 11.63).abs() < EPS));
        // Regard bleu, longueur 2 depuis les yeux.
        assert_color(&out[48], VIEW_COLOR);
        online::assert_near(out[48].position[0], 0.25);
        online::assert_near(out[48].position[1], 11.62);
        online::assert_near(out[48].position[2], 0.25);
        online::assert_near(out[49].position[0], 2.25);
        online::assert_near(out[49].position[1], 11.62);
        online::assert_near(out[49].position[2], 0.25);
    }

    #[test]
    fn view_vector_matches_vanilla_conventions() {
        // Lacet 0 = +X, tangage 0 → avant +X.
        let v = view_vector(0.0, 0.0);
        online::assert_near(v[0], 1.0);
        online::assert_near(v[2], 0.0);
        // Lacet 90 = +Z.
        let v = view_vector(90.0, 0.0);
        online::assert_near(v[0], 0.0);
        online::assert_near(v[2], 1.0);
        // Tangage +90 = vers le bas.
        let v = view_vector(0.0, 90.0);
        online::assert_near(v[1], -1.0);
    }

    #[test]
    fn chunk_borders_span_world_height_and_include_blue_edges() {
        let p = ChunkBorderParams {
            chunk_min_x: -32,
            chunk_min_z: 16,
            min_y: -64,
            max_y: 320,
        };
        let lines = chunk_border_lines(&p);
        assert!(!lines.is_empty());
        assert_eq!(lines.len() % 2, 0, "LineList = paires de sommets");
        let has_blue = lines.iter().any(|v| {
            (v.color[0] - CHUNK_THICK[0]).abs() < EPS
                && (v.color[2] - CHUNK_THICK[2]).abs() < EPS
                && v.color[3] > 0.0
        });
        assert!(has_blue, "arêtes épaisses bleues présentes");
        let has_yellow = lines.iter().any(|v| {
            v.color[3] > 0.0 && v.color[0] > 0.99 && v.color[1] > 0.99 && v.color[2] < 0.01
        });
        assert!(has_yellow, "grille jaune présente");
        // Les lignes verticales couvrent bien toute la hauteur du monde.
        assert!(lines
            .iter()
            .any(|v| (v.position[1] - (-64.0)).abs() < EPS));
        assert!(lines
            .iter()
            .any(|v| (v.position[1] - 320.0).abs() < EPS));
        // Origine calée sur le coin du chunk.
        assert!(lines
            .iter()
            .any(|v| (v.position[0] - (-32.0)).abs() < EPS));
    }

    #[test]
    fn toggles_flip_and_persist() {
        let mut t = DebugToggles::default();
        assert!(!t.hitboxes && !t.chunk_borders && !t.fps_chart);
        assert!(t.toggle_hitboxes());
        assert!(t.hitboxes);
        assert!(!t.toggle_hitboxes());
        assert!(!t.hitboxes);
        assert!(t.toggle_chunk_borders());
        assert!(t.chunk_borders);
        t.set_fps_chart(true);
        assert!(t.fps_chart);
        t.set_fps_chart(false);
        assert!(!t.fps_chart);
    }

    #[test]
    fn disabled_toggles_produce_no_geometry() {
        let hb = EntityHitbox {
            min: [0.0; 3],
            max: [1.0; 3],
            eye_height: 1.6,
            view: [0.0, 0.0, 1.0],
            living: true,
            invisible: false,
        };
        let chunk = ChunkBorderParams {
            chunk_min_x: 0,
            chunk_min_z: 0,
            min_y: -64,
            max_y: 320,
        };
        // Tout désactivé : aucun sommet (la passe est sautée).
        assert!(build_lines(&DebugToggles::default(), &[hb], Some(&chunk)).is_empty());
        // Seulement les hitboxes.
        let only_hb = build_lines(
            &DebugToggles {
                hitboxes: true,
                ..DebugToggles::default()
            },
            &[hb],
            Some(&chunk),
        );
        assert_eq!(only_hb.len(), 12 * 2 * 2 + 2);
        // Seulement les bordures.
        let only_chunk = build_lines(
            &DebugToggles {
                chunk_borders: true,
                ..DebugToggles::default()
            },
            &[hb],
            Some(&chunk),
        );
        assert_eq!(only_chunk.len(), chunk_border_lines(&chunk).len());
    }

    /// `EntityRenderDispatcher.render` : `!entity.isInvisible()` — une entité
    /// invisible ne produit aucune géométrie de hitbox, les visibles oui.
    #[test]
    fn entites_invisibles_sans_hitbox() {
        let visible = EntityHitbox {
            min: [0.0; 3],
            max: [1.0; 3],
            eye_height: 1.6,
            view: [0.0, 0.0, 1.0],
            living: true,
            invisible: false,
        };
        let invisible = EntityHitbox {
            min: [4.0; 3],
            max: [5.0; 3],
            eye_height: 1.6,
            view: [0.0, 0.0, 1.0],
            living: true,
            invisible: true,
        };
        let toggles = DebugToggles {
            hitboxes: true,
            ..DebugToggles::default()
        };
        let lines = build_lines(&toggles, &[visible, invisible], None);
        assert_eq!(lines.len(), 12 * 2 * 2 + 2);
        // Aucun sommet de l'entité invisible (x dans 4..5).
        assert!(lines.iter().all(|v| v.position[0] <= 1.0));
        // Seule l'invisible : aucun sommet.
        assert!(build_lines(&toggles, &[invisible], None).is_empty());
    }

    #[test]
    fn fps_chart_ring_buffer_and_color() {
        let mut chart = FpsChart::new();
        for i in 0..(FpsChart::CAPACITY + 10) {
            chart.push(i as f32);
        }
        assert_eq!(chart.samples().len(), FpsChart::CAPACITY);
        assert_eq!(*chart.samples().back().unwrap(), (FpsChart::CAPACITY + 9) as f32);
        assert_eq!(fps_bar_height(16.0, 30.0, 60.0), 28); // 16 ms × 1.8
        assert_eq!(fps_bar_height(1000.0, 30.0, 60.0), 1800);
        let g = fps_sample_color(0.0, 0.0, 30.0, 60.0);
        assert!((g[1] - 1.0).abs() < EPS && g[0] < EPS);
        let y = fps_sample_color(30.0, 0.0, 30.0, 60.0);
        assert!((y[0] - 1.0).abs() < EPS && (y[1] - 1.0).abs() < EPS);
        let r = fps_sample_color(60.0, 0.0, 30.0, 60.0);
        assert!((r[0] - 1.0).abs() < EPS && r[1] < EPS);
    }

    /// Petite aide d'assertion (pas de dépendance externe).
    mod online {
        pub fn assert_near(actual: f32, expected: f32) {
            assert!(
                (actual - expected).abs() < 1e-5,
                "{actual} != {expected}"
            );
        }
    }
}
