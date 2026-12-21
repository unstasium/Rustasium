// render/entity/guardian_beam.rs — Faisceau du gardien (`GuardianRenderer`).
//
// Portage de `net.minecraft.client.renderer.entity.GuardianRenderer`
// (Minecraft Java 1.20.1, `mcp_reborn/.../GuardianRenderer.java:62-137`) et
// des paramètres d'attaque de `Guardian` / `ElderGuardian` :
//   - `Guardian.getAttackAnimationScale(partialTick)` =
//     `(clientSideAttackTime + partialTick) / getAttackDuration()`
//     (`Guardian.java:284-286`) : durée 80 pour le gardien
//     (`Guardian.java:118-120`), 60 pour l'ancien
//     (`ElderGuardian.java:39-41`) ;
//   - positions interpolées `getPosition(entity, yOffset, partialTick)`
//     (`GuardianRenderer.java:48-54`) : `Mth.lerp(partial, xo, x)` pour x/y/z
//     puis `+ yOffset` ; départ = yeux du gardien (`getEyeHeight()`), cible =
//     `target.getBbHeight() × 0.5` au-dessus des pieds ;
//   - géométrie (`GuardianRenderer.java:66-130`) : `f = scale(partial)`,
//     `f1 = clientSideAttackTime + partial`, `f2 = f1 × 0.5 % 1`,
//     `f4 = |target − yeux| + 1`, direction normalisée, `f5 = acos(dir.y)`,
//     `f6 = atan2(dir.z, dir.x)`, rotations `Axis.YP(90° − f6)` puis
//     `Axis.XP(f5)` ; `f7 = f1 × 0.05 × −1.5` ; deux quads croisés internes
//     (rayon 0.2) de y = 0 à y = f4 avec `u ∈ {0, 0.4999}` et
//     `v ∈ [f29, f30]` (`f29 = −1 + f2`, `f30 = f4 × 2.5 + f29`) ; un quad
//     carré externe (rayon 0.282) à y = f4 avec `u ∈ {0.5, 1}` et
//     `v ∈ {f31, f31 + 0.5}` (`f31 = 0.5` si `tickCount % 2 == 0`, sinon 0) ;
//   - couleur dynamique `(j, k, l, 255)` avec `f8 = f²`,
//     `j = 64 + (int)(f8 × 191)`, `k = 32 + (int)(f8 × 191)`,
//     `l = 128 − (int)(f8 × 64)` (`GuardianRenderer.java:83-86`) — pas de
//     `0xFF0000` en 1.20.1 (vérifié dans la source) ; lumière plein jour
//     `uv2(15728880)` (bloc 15, ciel 15) ;
//   - texture `textures/entity/guardian_beam.png` (16×16,
//     `GuardianRenderer.GUARDIAN_BEAM_LOCATION`).
//
// Écarts documentés (aucune invention) :
//   - Vanilla échantillonne la texture avec `GL_REPEAT` : `v` dépasse 1 le
//     long du faisceau. L'atlas dynamique du moteur ne boucle pas par sprite
//     (les UV hors sprite échantillonneraient les voisins), les deux quads
//     internes sont donc subdivisés à chaque franchissement d'entier de `v`
//     avec `v` ramené dans [0, 1] — même rendu que le wrap natif ;
//   - la géométrie est émise dans `GreedyVertex` (atlas dynamique + lightmap,
//     comme `render/entity/leash.rs`) et non dans le pipeline des entités
//     articulées `EntityVertex` ; elle est concaténée aux projectiles par
//     [`crate::render::entity::projectile::build_projectile_geometry_with_beams`] ;
//   - `GuardianRenderer.shouldRender` (le faisceau rend le gardien visible
//     hors frustum si la cible l'est) n'est pas modélisé ici : le culling
//     reste celui des entités ;
//   - le branchement côté app (`app/frame.rs`) et l'état serveur
//     `GuardianAttackGoal`/`clientSideAttackTime` (`entity/mob.rs`) sont hors
//     périmètre : `GuardianBeamRenderData` porte les champs déjà interpolés
//     attendus par le renderer ;
//   - les faisceaux dont une extrémité sort de la fenêtre de packing de 32
//     blocs (`packed_in_range`) sont ignorés (limite commune aux entités).

use crate::render::atlas_dynamic::UvRect;
use crate::render::entity::projectile::{packed_in_range, quad_vertex};
use crate::world::mesher::greedy::GreedyVertex;

/// `GuardianRenderer.GUARDIAN_BEAM_LOCATION` (`entity/guardian_beam.png`).
pub const GUARDIAN_BEAM_TEXTURE: &str = "minecraft_textures_entity_guardian_beam";
/// `Guardian.getAttackDuration()` (Guardian.java:118-120).
pub const GUARDIAN_ATTACK_DURATION: i32 = 80;
/// `ElderGuardian.getAttackDuration()` (ElderGuardian.java:39-41).
pub const ELDER_GUARDIAN_ATTACK_DURATION: i32 = 60;
/// `uv2(15728880)` : lumière de bloc 15 et de ciel 15 (`0xFF` packé).
pub const GUARDIAN_BEAM_LIGHT: u8 = 0xFF;
/// Rayon des deux quads croisés internes (`f9 = 0.2F`).
pub const GUARDIAN_BEAM_INNER_RADIUS: f32 = 0.2;
/// Rayon du quad carré externe (`f10 = 0.282F`).
pub const GUARDIAN_BEAM_OUTER_RADIUS: f32 = 0.282;
/// Taille de `guardian_beam.png` en pixels (16×16).
pub const GUARDIAN_BEAM_TEXTURE_SIZE: u32 = 16;
/// `f7 = f1 × 0.05F × -1.5F` : vitesse angulaire de la section.
pub const GUARDIAN_BEAM_ROLL_SPEED: f32 = 0.05 * -1.5;

/// Espèce de gardien : détermine `getAttackDuration()`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GuardianKind {
    Guardian,
    ElderGuardian,
}

impl GuardianKind {
    /// `Guardian.getAttackDuration()` / `ElderGuardian.getAttackDuration()`.
    pub fn attack_duration(self) -> i32 {
        match self {
            GuardianKind::Guardian => GUARDIAN_ATTACK_DURATION,
            GuardianKind::ElderGuardian => ELDER_GUARDIAN_ATTACK_DURATION,
        }
    }

    /// `getAttackAnimationScale(partialTick)` (`Guardian.java:284-286`).
    pub fn attack_animation_scale(
        self,
        client_side_attack_time: i32,
        partial_tick: f32,
    ) -> f32 {
        attack_animation_scale(
            client_side_attack_time,
            partial_tick,
            self.attack_duration(),
        )
    }
}

/// `Guardian.getAttackAnimationScale(partialTick)` :
/// `(clientSideAttackTime + partialTick) / attackDuration`.
pub fn attack_animation_scale(
    client_side_attack_time: i32,
    partial_tick: f32,
    attack_duration: i32,
) -> f32 {
    (client_side_attack_time as f32 + partial_tick) / attack_duration as f32
}

/// `GuardianRenderer.getPosition(entity, yOffset, partialTick)` : interpole
/// `xo/yo/zo → x/y/z` puis ajoute `y_offset` à la composante Y.
pub fn interpolated_position(
    prev: [f32; 3],
    current: [f32; 3],
    y_offset: f32,
    partial_tick: f32,
) -> [f32; 3] {
    [
        prev[0] + (current[0] - prev[0]) * partial_tick,
        prev[1] + (current[1] - prev[1]) * partial_tick + y_offset,
        prev[2] + (current[2] - prev[2]) * partial_tick,
    ]
}

/// `GuardianRenderer` : couleur `(j, k, l, 255)` avec `f8 = f × f`,
/// `j = 64 + (int)(f8 × 191)`, `k = 32 + (int)(f8 × 191)`,
/// `l = 128 − (int)(f8 × 64)` (`GuardianRenderer.java:83-86`).
pub fn beam_color(f: f32) -> [u8; 4] {
    let f8 = f * f;
    let j = 64 + (f8 * 191.0) as i32;
    let k = 32 + (f8 * 191.0) as i32;
    let l = 128 - (f8 * 64.0) as i32;
    [
        j.clamp(0, 255) as u8,
        k.clamp(0, 255) as u8,
        l.clamp(0, 255) as u8,
        255,
    ]
}

/// Décalage vertical de la texture `v` à `y = 0` :
/// `f29 = -1.0 + (f1 × 0.5 % 1.0)` (`GuardianRenderer.java:68,107`).
pub fn beam_scroll_v(client_side_attack_time: i32, partial_tick: f32) -> f32 {
    let f1 = client_side_attack_time as f32 + partial_tick;
    let f2 = (f1 * 0.5) % 1.0;
    -1.0 + f2
}

/// Angle de rotation de la section droite :
/// `f7 = f1 × 0.05 × -1.5` (`GuardianRenderer.java:82`).
pub fn beam_roll_radians(client_side_attack_time: i32, partial_tick: f32) -> f32 {
    (client_side_attack_time as f32 + partial_tick) * GUARDIAN_BEAM_ROLL_SPEED
}

/// `f31` du quad externe : `0.5` si `tickCount % 2 == 0`, sinon `0.0`
/// (`GuardianRenderer.java:121-124`).
pub fn beam_cap_phase(tick_count: i32) -> f32 {
    if tick_count % 2 == 0 {
        0.5
    } else {
        0.0
    }
}

/// Données d'un faisceau de gardien pour une frame.
///
/// Le gardien et la cible portent leurs positions du tick précédent et du
/// tick courant (`xOld/yOld/zOld` → `x/y/z`) ; l'interpolation
/// (`interpolated_position`) est faite par le renderer avec `partial_tick`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GuardianBeamRenderData {
    /// Pieds du gardien au tick précédent (`xOld/yOld/zOld`).
    pub guardian_prev_position: [f32; 3],
    /// Pieds du gardien au tick courant (`position()`).
    pub guardian_position: [f32; 3],
    /// `Guardian.getEyeHeight()`.
    pub guardian_eye_height: f32,
    /// Pieds de la cible au tick précédent.
    pub target_prev_position: [f32; 3],
    /// Pieds de la cible au tick courant.
    pub target_position: [f32; 3],
    /// `target.getBbHeight()` (le centre visé est `height × 0.5`).
    pub target_height: f32,
    /// `Guardian.getClientSideAttackTime()` (ticks).
    pub client_side_attack_time: i32,
    /// `Guardian.getAttackDuration()` (80 gardien, 60 ancien).
    pub attack_duration: i32,
    /// `Entity.tickCount` du gardien (parité du quad externe).
    pub tick_count: i32,
    /// Fraction de tick de la frame.
    pub partial_tick: f32,
}

impl GuardianBeamRenderData {
    /// `getAttackAnimationScale(partialTick)` pour ce faisceau.
    pub fn attack_animation_scale(&self) -> f32 {
        attack_animation_scale(
            self.client_side_attack_time,
            self.partial_tick,
            self.attack_duration,
        )
    }

    /// Position monde du départ (yeux du gardien) interpolée.
    pub fn start(&self) -> [f32; 3] {
        interpolated_position(
            self.guardian_prev_position,
            self.guardian_position,
            self.guardian_eye_height,
            self.partial_tick,
        )
    }

    /// Position monde du centre de la cible interpolée.
    pub fn end(&self) -> [f32; 3] {
        interpolated_position(
            self.target_prev_position,
            self.target_position,
            self.target_height * 0.5,
            self.partial_tick,
        )
    }
}

/// Construit la géométrie des faisceaux de gardiens (pure, testable sans GPU).
///
/// `lookup` résout `minecraft_textures_entity_guardian_beam` ; texture absente
/// → aucun sommet (aucune couleur inventée).
pub fn build_guardian_beam_geometry(
    beams: &[GuardianBeamRenderData],
    lookup: &dyn Fn(&str) -> Option<UvRect>,
    origin: [f32; 3],
) -> (Vec<GreedyVertex>, Vec<u32>) {
    let mut vertices = Vec::new();
    let mut indices = Vec::new();
    if beams.is_empty() {
        return (vertices, indices);
    }
    let Some(uv) = lookup(GUARDIAN_BEAM_TEXTURE) else {
        return (vertices, indices);
    };
    for beam in beams {
        let start = beam.start();
        let end = beam.end();
        if !packed_in_range(start, origin) || !packed_in_range(end, origin) {
            continue;
        }
        let delta = [
            end[0] - start[0],
            end[1] - start[1],
            end[2] - start[2],
        ];
        let dist = (delta[0] * delta[0] + delta[1] * delta[1] + delta[2] * delta[2])
            .sqrt();
        if dist < 1.0e-6 {
            // `Vec3.normalize()` produirait NaN dans Vanilla : on omet.
            continue;
        }
        let dir = [delta[0] / dist, delta[1] / dist, delta[2] / dist];
        let len = dist + 1.0;
        let f = beam.attack_animation_scale();
        let color = beam_color(f);
        let tint = [
            color[0] as f32 / 255.0,
            color[1] as f32 / 255.0,
            color[2] as f32 / 255.0,
        ];
        let f1 = beam.client_side_attack_time as f32 + beam.partial_tick;
        let f7 = f1 * GUARDIAN_BEAM_ROLL_SPEED;
        let f2 = (f1 * 0.5) % 1.0;
        let f29 = -1.0 + f2;
        let f30 = len * 2.5 + f29;
        let f31 = beam_cap_phase(beam.tick_count);

        // Base locale exacte de `GuardianRenderer` : `Ry(π/2 − f6) ·
        // Rx(f5)` avec `f5 = acos(dir.y)`, `f6 = atan2(dir.z, dir.x)`.
        //   ex = Ry·Rx·(1,0,0) = (sin f6, 0, -cos f6)
        //   ey = dir (axe du faisceau, longueur f4)
        //   ez = Ry·Rx·(0,0,1) = (cos f5 cos f6, -sin f5, cos f5 sin f6)
        let f5 = dir[1].clamp(-1.0, 1.0).acos();
        let f6 = dir[2].atan2(dir[0]);
        let (sin_f6, cos_f6) = f6.sin_cos();
        let (sin_f5, cos_f5) = f5.sin_cos();
        let ex = [sin_f6, 0.0, -cos_f6];
        let ez = [cos_f5 * cos_f6, -sin_f5, cos_f5 * sin_f6];
        let to_world = |lx: f32, ly: f32, lz: f32| -> [f32; 3] {
            [
                start[0] + ex[0] * lx + dir[0] * ly + ez[0] * lz,
                start[1] + ex[1] * lx + dir[1] * ly + ez[1] * lz,
                start[2] + ex[2] * lx + dir[2] * ly + ez[2] * lz,
            ]
        };

        // Deux quads croisés internes (rayon 0.2), subdivisés à chaque
        // franchissement d'entier de `v` pour reproduire `GL_REPEAT` dans
        // l'atlas (cf. en-tête).
        let span = f30 - f29;
        let mut cuts: Vec<f32> = vec![0.0, 1.0];
        if span > 0.0 {
            let mut n = f29.ceil();
            while n < f30 {
                let t = (n - f29) / span;
                if t > 0.0 && t < 1.0 {
                    cuts.push(t);
                }
                n += 1.0;
            }
        }
        cuts.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        cuts.dedup_by(|a, b| (*a - *b).abs() < 1.0e-6);

        let mut emit_inner = |angle_a: f32, angle_b: f32| {
            let (sa, ca) = (f7 + angle_a).sin_cos();
            let (sb, cb) = (f7 + angle_b).sin_cos();
            let (ax, az) = (ca * GUARDIAN_BEAM_INNER_RADIUS, sa * GUARDIAN_BEAM_INNER_RADIUS);
            let (bx, bz) = (cb * GUARDIAN_BEAM_INNER_RADIUS, sb * GUARDIAN_BEAM_INNER_RADIUS);
            for pair in cuts.windows(2) {
                let (t0, t1) = (pair[0], pair[1]);
                let ly0 = len * t0;
                let ly1 = len * t1;
                let vv0 = f29 + span * t0;
                let vv1 = f29 + span * t1;
                let base = vv0.floor();
                let uv_v0 = (vv0 - base).clamp(0.0, 1.0);
                let uv_v1 = (vv1 - base).clamp(0.0, 1.0);
                let base_index = vertices.len() as u32;
                let quad = [
                    (to_world(ax, ly1, az), [0.4999, uv_v1]),
                    (to_world(ax, ly0, az), [0.4999, uv_v0]),
                    (to_world(bx, ly0, bz), [0.0, uv_v0]),
                    (to_world(bx, ly1, bz), [0.0, uv_v1]),
                ];
                for (position, tex_coords) in quad {
                    vertices.push(quad_vertex(
                        origin,
                        position,
                        tex_coords,
                        uv,
                        tint,
                        GUARDIAN_BEAM_LIGHT,
                        5,
                    ));
                }
                indices.extend_from_slice(&[
                    base_index,
                    base_index + 1,
                    base_index + 2,
                    base_index,
                    base_index + 2,
                    base_index + 3,
                ]);
            }
        };
        use std::f32::consts::PI;
        emit_inner(PI, 0.0);
        emit_inner(PI * 0.5, PI * 1.5);

        // Quad carré externe (rayon 0.282) à y = f4.
        let outer_point = |angle: f32| -> (f32, f32) {
            let (s, c) = (f7 + angle).sin_cos();
            (c * GUARDIAN_BEAM_OUTER_RADIUS, s * GUARDIAN_BEAM_OUTER_RADIUS)
        };
        let (x135, z135) = outer_point(2.356_194_5);
        let (x45, z45) = outer_point(PI / 4.0);
        let (x315, z315) = outer_point(5.497_787_5);
        let (x225, z225) = outer_point(3.926_991);
        let cap = [
            (to_world(x135, len, z135), [0.5, f31 + 0.5]),
            (to_world(x45, len, z45), [1.0, f31 + 0.5]),
            (to_world(x315, len, z315), [1.0, f31]),
            (to_world(x225, len, z225), [0.5, f31]),
        ];
        let base_index = vertices.len() as u32;
        for (position, tex_coords) in cap {
            vertices.push(quad_vertex(
                origin,
                position,
                tex_coords,
                uv,
                tint,
                GUARDIAN_BEAM_LIGHT,
                5,
            ));
        }
        indices.extend_from_slice(&[
            base_index,
            base_index + 1,
            base_index + 2,
            base_index,
            base_index + 2,
            base_index + 3,
        ]);
    }
    (vertices, indices)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn uv() -> UvRect {
        UvRect::new(0, 0, 16, 16, 4096, 4096)
    }

    const O: [f32; 3] = [-16.0, -16.0, -16.0];

    fn beam() -> GuardianBeamRenderData {
        GuardianBeamRenderData {
            guardian_prev_position: [0.5, 10.0, 0.5],
            guardian_position: [0.5, 10.0, 0.5],
            guardian_eye_height: 0.7225,
            target_prev_position: [0.5, 10.0, 5.5],
            target_position: [0.5, 10.0, 5.5],
            target_height: 1.8,
            client_side_attack_time: 40,
            attack_duration: GUARDIAN_ATTACK_DURATION,
            tick_count: 0,
            partial_tick: 0.5,
        }
    }

    /// `Guardian.getAttackAnimationScale(partialTick)` :
    /// gardien (durée 80) et ancien (durée 60).
    #[test]
    fn attack_animation_scale_vanilla() {
        assert_eq!(GuardianKind::Guardian.attack_duration(), 80);
        assert_eq!(GuardianKind::ElderGuardian.attack_duration(), 60);
        assert_eq!(
            GuardianKind::Guardian.attack_animation_scale(0, 0.0),
            0.0
        );
        assert!(
            (GuardianKind::Guardian.attack_animation_scale(40, 0.5) - 40.5 / 80.0).abs()
                < 1e-6
        );
        assert!(
            (GuardianKind::ElderGuardian.attack_animation_scale(30, 0.0) - 0.5).abs()
                < 1e-6
        );
        assert!(
            (GuardianKind::Guardian.attack_animation_scale(80, 0.0) - 1.0).abs() < 1e-6
        );
        assert_eq!(
            attack_animation_scale(20, 0.25, 60),
            (20.0 + 0.25) / 60.0
        );
    }

    /// Couleur dynamique `(64..255, 32..223, 128..64, 255)` (pas de rouge fixe).
    #[test]
    fn beam_color_is_vanilla_ramp() {
        assert_eq!(beam_color(0.0), [64, 32, 128, 255]);
        assert_eq!(beam_color(1.0), [255, 223, 64, 255]);
        assert_eq!(beam_color(0.5), [64 + 47, 32 + 47, 128 - 16, 255]);
    }

    /// Interpolation `Mth.lerp(partial, xo, x) + yOffset` des deux extrémités.
    #[test]
    fn positions_are_interpolated() {
        let mut b = beam();
        b.guardian_prev_position = [0.0, 10.0, 0.0];
        b.guardian_position = [2.0, 12.0, 4.0];
        b.guardian_eye_height = 0.5;
        b.target_prev_position = [10.0, 20.0, 0.0];
        b.target_position = [14.0, 24.0, 8.0];
        b.target_height = 2.0;
        b.partial_tick = 0.25;
        assert_eq!(b.start(), [0.5, 10.5 + 0.5, 1.0]);
        assert_eq!(b.end(), [11.0, 21.0 + 1.0, 2.0]);
        let p = interpolated_position([0.0, 0.0, 0.0], [1.0, 2.0, 3.0], 0.5, 1.0);
        assert_eq!(p, [1.0, 2.5, 3.0]);
    }

    /// UV défilantes : `f29 = -1 + (f1 × 0.5 % 1)` avance par pas de 0.5 tick,
    /// l'angle de section tourne (`f7 = f1 × 0.05 × -1.5`) et le quad externe
    /// alterne `0/0.5` selon la parité de `tickCount`.
    #[test]
    fn uv_and_roll_scroll_with_attack_time() {
        assert_eq!(beam_scroll_v(0, 0.0), -1.0);
        assert!((beam_scroll_v(1, 0.0) - (-0.5)).abs() < 1e-6);
        // `f2 = f1 × 0.5 % 1` ∈ [0, 1) : f29 revient à −1 tous les 2 ticks.
        assert!((beam_scroll_v(2, 0.0) - (-1.0)).abs() < 1e-6);
        assert!((beam_scroll_v(3, 0.0) - (-0.5)).abs() < 1e-6);
        assert!((beam_scroll_v(0, 0.5) - (-0.75)).abs() < 1e-6);
        assert!((beam_roll_radians(0, 0.0)).abs() < 1e-6);
        assert!((beam_roll_radians(20, 0.0) - (-20.0 * 0.075)).abs() < 1e-5);
        assert_eq!(beam_cap_phase(0), 0.5);
        assert_eq!(beam_cap_phase(1), 0.0);
        assert_eq!(beam_cap_phase(2), 0.5);

        // La géométrie porte bien les UV dans l'atlas et change avec le temps.
        let lookup = |key: &str| (key == GUARDIAN_BEAM_TEXTURE).then(uv);
        let mut b0 = beam();
        b0.client_side_attack_time = 0;
        b0.partial_tick = 0.0;
        let (v0, i0) = build_guardian_beam_geometry(&[b0], &lookup, O);
        let mut b1 = b0;
        b1.client_side_attack_time = 1; // f2 = 0.5 → v défile de 0.5
        let (v1, _) = build_guardian_beam_geometry(&[b1], &lookup, O);
        assert!(!v0.is_empty() && !i0.is_empty());
        assert_eq!(v0.len(), v1.len());
        let differing = v0
            .iter()
            .zip(v1.iter())
            .filter(|(a, b)| a.tex_coords() != b.tex_coords())
            .count();
        assert!(differing > 0, "les UV/positions doivent défiler avec le temps");
    }

    /// Le faisceau part des yeux du gardien vers le centre de la cible + 1
    /// bloc (`f4 = distance + 1`), avec 2 quads croisés subdivisés en `v` et
    /// un quad externe à l'extrémité.
    #[test]
    fn beam_geometry_extents_and_tiling() {
        let lookup = |key: &str| (key == GUARDIAN_BEAM_TEXTURE).then(uv);
        // Faisceau horizontal +X : départ [0.5, 10.5, 0.5], cible
        // [4.5, 10.5, 0.5] → distance 4, f4 = 5, span v = 12.5.
        let mut b = beam();
        b.guardian_prev_position = [0.5, 10.0, 0.5];
        b.guardian_position = [0.5, 10.0, 0.5];
        b.guardian_eye_height = 0.5;
        b.target_prev_position = [4.5, 10.0, 0.5];
        b.target_position = [4.5, 10.0, 0.5];
        b.target_height = 1.0;
        b.client_side_attack_time = 0;
        b.partial_tick = 0.0;
        b.tick_count = 1; // f31 = 0.0
        let (v, i) = build_guardian_beam_geometry(&[b], &lookup, O);
        // f29 = -1, f30 = 11.5 → 13 segments par quad interne (2 × 13 × 4
        // sommets) + quad externe (4) = 108 sommets.
        assert_eq!(v.len(), 2 * 13 * 4 + 4);
        assert_eq!(i.len(), v.len() / 4 * 6);
        for vert in &v {
            let ([u_min, v_min], [u_max, v_max]) = vert.atlas_uv();
            let r = uv();
            assert!(u_min >= r.u_min && u_max <= r.u_max);
            assert!(v_min >= r.v_min && v_max <= r.v_max);
        }
        // Le cap est à f4 = distance + 1 = 5 blocs devant les yeux.
        let start = b.start();
        let max_along = v
            .iter()
            .map(|vert| vert.world_position(O)[0] - start[0])
            .fold(f32::NEG_INFINITY, f32::max);
        let min_along = v
            .iter()
            .map(|vert| vert.world_position(O)[0] - start[0])
            .fold(f32::INFINITY, f32::min);
        assert!(min_along.abs() < 1e-3, "pied du faisceau à y = 0");
        assert!(
            (max_along - 5.0).abs() < 1e-3,
            "longueur f4 = distance + 1 : {max_along}"
        );
    }

    /// Texture absente ou faisceau de longueur nulle : aucune géométrie.
    #[test]
    fn missing_texture_or_degenerate_beam_is_skipped() {
        let missing = |_key: &str| None;
        let (v, i) = build_guardian_beam_geometry(&[beam()], &missing, O);
        assert!(v.is_empty() && i.is_empty());
        let lookup = |key: &str| (key == GUARDIAN_BEAM_TEXTURE).then(uv);
        let mut b = beam();
        b.target_prev_position = b.guardian_prev_position;
        b.target_position = b.guardian_position;
        b.guardian_eye_height = 0.0;
        b.target_height = 0.0;
        let (v, _) = build_guardian_beam_geometry(&[b], &lookup, O);
        assert!(v.is_empty());
    }
}
