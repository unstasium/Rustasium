// render/lightmap.rs - Lightmap 16×16 (Vanilla `LightTexture`, 1.20.1)
//
// Port fidèle de `net.minecraft.client.renderer.LightTexture` :
// `updateLightTexture` remplit 256 pixels `(block_light 0..15, sky_light 0..15)`
// avec la courbe `getBrightness` (ambient light de dimension comprise), la
// teinte ciel/heure/pluie, la teinte chaude du blocklight (+ scintillement),
// puis la courbe gamma (`Brightness`). Le shader monde échantillonne cette
// table par les deux niveaux interpolés du sommet.
//
// Branches Vanilla portées : vision nocturne (`GameRenderer.getNightVisionScale`,
// fondu sous 200 ticks), **Conduit Power** (`LocalPlayer.getWaterVision` :
// `waterVisionTime` 0..600, `0.6·f2 + 0.4·f3` si les yeux sont dans l'eau),
// Darkness (`f3` gamma + `f4` soustraction, ignorés en `forceBrightLightmap`),
// assombrissement du monde par les barres de boss (`darkenWorldAmount`,
// `GameRenderer.tick` : +0,05 / −0,0125 par tick, interpolé).
//
// Différences assumées et documentées :
// - format **Rgba8UnormSrgb** : la table Vanilla `LightTexture` contient des
//   multiplicateurs exprimés en espace d'affichage (le shader GL de Vanilla
//   multiplie texture et lightmap sans sRGB). Le moteur rend en linéaire sur
//   une swapchain sRGB : la lightmap doit donc être décodée sRGB comme
//   l'albédo, sinon les niveaux intermédiaires sont suréclairés (niveau 0 à
//   ~0.35 au lieu de ~0.10 à l'écran, contraste divisé par ~3,5) ;
// - le scintillement utilise un xorshift déterministe au lieu de `Math.random`
//   (même amplitude, reproductible pour les tests).
use std::f32::consts::PI;

use wgpu::util::DeviceExt;

/// Taille de la lightmap Vanilla (16×16 texels).
pub const LIGHTMAP_SIZE: u32 = 16;

/// Format GPU de la lightmap : sRGB pour que les multiplicateurs d'affichage
/// Vanilla soient décodés en linéaire avant la multiplication avec l'albédo
/// (lui aussi décodé sRGB), puis ré-encodés par la swapchain sRGB.
pub const LIGHTMAP_TEXTURE_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8UnormSrgb;

/// Paramètres d'entrée de `updateLightTexture`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LightmapParams {
    /// `ClientLevel.getSkyDarken(1.0)` : 1.0 midi, 0.2 minuit, pluie/orage en
    /// plus (le moteur l'appelle `day_light`).
    pub sky_darken: f32,
    /// `ambientLight` de la dimension (0.0 Overworld/End, 0.1 Nether).
    pub ambient: f32,
    /// Option `Brightness` (gamma) 0..1 (défaut 0.5).
    pub gamma: f32,
    /// `DimensionSpecialEffects.forceBrightLightmap()` (The End).
    pub end_bright: bool,
    /// Éclair d'orage (`getSkyFlashTime() > 0`) : 1.0 au lieu de `sky*0.95+0.05`.
    pub sky_flash: bool,
    /// `getNightVisionScale` (ou conduit power) : 0 = aucun, 1 = pleine
    /// vision nocturne (`LightTexture.updateLightTexture`).
    pub night_vision: f32,
    /// `getDarknessGamma(partialTick) × darknessEffectScale` (`f3`) : réduit
    /// la gamma et alimente la pulsation.
    pub darkness_gamma: f32,
    /// `calculateDarknessScale(player, f3, partialTick) × darknessEffectScale`
    /// (`f4`) : soustrait à la lightmap (pulsation ~80 ticks).
    pub darkness_scale: f32,
    /// `getDarkenWorldAmount(partialTick)` : 0..1, assombrit la composante
    /// colorée (`v × (0,7 ; 0,6 ; 0,6)` puis `lerp`), hors `forceBrightLightmap`.
    pub darken_world: f32,
}

impl Default for LightmapParams {
    fn default() -> Self {
        Self {
            sky_darken: 1.0,
            ambient: 0.0,
            gamma: 0.5,
            end_bright: false,
            sky_flash: false,
            night_vision: 0.0,
            darkness_gamma: 0.0,
            darkness_scale: 0.0,
            darken_world: 0.0,
        }
    }
}

/// `LightTexture.getBrightness(DimensionType, level)` :
/// `lerp(ambientLight, f/(4-3f), 1)` avec `f = level/15`.
pub fn get_brightness(ambient: f32, level: u8) -> f32 {
    let f = level.min(15) as f32 / 15.0;
    let f1 = f / (4.0 - 3.0 * f);
    // Mth.lerp(delta, start, end) = start + delta * (end - start).
    f1 + ambient * (1.0 - f1)
}

/// `LightTexture.notGamma` : `1 - (1 - v)^4`.
fn not_gamma(v: f32) -> f32 {
    let f = 1.0 - v.clamp(0.0, 1.0);
    1.0 - f * f * f * f
}

/// Génère les 256 texels RGBA (`x = block_light`, `y = sky_light`, comme
/// `setPixelRGBA(j, i)` dans Vanilla).
pub fn compute_pixels(params: &LightmapParams, flicker: f32) -> [[u8; 4]; 256] {
    let f = params.sky_darken.clamp(0.0, 1.0);
    let f1 = if params.sky_flash {
        1.0
    } else {
        f * 0.95 + 0.05
    };
    // `new Vector3f(f, f, 1).lerp(white, 0.35)`.
    let sky_color = [f + (1.0 - f) * 0.35, f + (1.0 - f) * 0.35, 1.0];
    let f7 = flicker + 1.5;
    let mut out = [[0u8; 4]; 256];

    for block in 0..16u8 {
        for sky in 0..16u8 {
            // i = sky (y), j = block (x) dans `LightTexture.updateLightTexture`.
            let f8 = get_brightness(params.ambient, sky) * f1;
            let f9 = get_brightness(params.ambient, block) * f7;
            let f10 = f9 * ((f9 * 0.6 + 0.4) * 0.6 + 0.4);
            let f11 = f9 * (f9 * f9 * 0.6 + 0.4);
            let mut v = [f9, f10, f11];

            if params.end_bright {
                // Teinte spectrale du ciel de l'End, forcée en pleine lumière.
                v = lerp3(v, [0.99, 1.12, 1.0], 0.25);
                clamp3(&mut v);
            } else {
                let sky = [sky_color[0] * f8, sky_color[1] * f8, sky_color[2] * f8];
                v[0] += sky[0];
                v[1] += sky[1];
                v[2] += sky[2];
                v = lerp3(v, [0.75, 0.75, 0.75], 0.04);
                // `this.renderer.getDarkenWorldAmount(partialTick)` : voile
                // rougeâtre des barres de boss (dragon/wither).
                if params.darken_world > 0.0 {
                    let darkened = [v[0] * 0.7, v[1] * 0.6, v[2] * 0.6];
                    v = lerp3(v, darkened, params.darken_world);
                }
            }

            // Vision nocturne / Conduit Power (`LightTexture.updateLightTexture`) :
            // si le maximum RGB est < 1, normalise puis interpole par `f5`.
            if params.night_vision > 0.0 {
                let m = v[0].max(v[1]).max(v[2]);
                if m > 1e-6 && m < 1.0 {
                    let inv = 1.0 / m;
                    v = lerp3(
                        v,
                        [v[0] * inv, v[1] * inv, v[2] * inv],
                        params.night_vision,
                    );
                }
            }

            // Darkness (`LightTexture.updateLightTexture`) : `f4` est soustrait
            // à la lightmap **hors** `forceBrightLightmap`, puis `clampColor`
            // avant la courbe gamma.
            if !params.end_bright {
                if params.darkness_scale > 0.0 {
                    let d = params.darkness_scale;
                    v[0] -= d;
                    v[1] -= d;
                    v[2] -= d;
                }
                clamp3(&mut v);
            }

            // Gamma (`Brightness`) — `max(0, gamma - darknessGamma)`.
            let g = (params.gamma.clamp(0.0, 1.0) - params.darkness_gamma).max(0.0);
            v = lerp3(
                v,
                [not_gamma(v[0]), not_gamma(v[1]), not_gamma(v[2])],
                g,
            );
            v = lerp3(v, [0.75, 0.75, 0.75], 0.04);
            clamp3(&mut v);
            let index = (sky as usize) * 16 + block as usize;
            out[index] = [
                (v[0] * 255.0) as u8,
                (v[1] * 255.0) as u8,
                (v[2] * 255.0) as u8,
                255,
            ];
        }
    }
    out
}

fn lerp3(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    [
        a[0] + (b[0] - a[0]) * t,
        a[1] + (b[1] - a[1]) * t,
        a[2] + (b[2] - a[2]) * t,
    ]
}

fn clamp3(v: &mut [f32; 3]) {
    for c in v.iter_mut() {
        *c = c.clamp(0.0, 1.0);
    }
}

/// Un pas de `LightTexture.tick` : marche aléatoire amortie (xorshift déterministe).
fn flicker_tick(rng: &mut u32, flicker: &mut f32) {
    // xorshift32 → [0, 1).
    let mut next = || {
        *rng ^= *rng << 13;
        *rng ^= *rng >> 17;
        *rng ^= *rng << 5;
        *rng as f32 / u32::MAX as f32
    };
    let a = next();
    let b = next();
    let c = next();
    let d = next();
    *flicker += (a - b) * c * d * 0.1;
    *flicker *= 0.9;
}

/// Lightmap GPU : texture 16×16, sampler Linear/ClampToEdge, bind group (group 1).
pub struct Lightmap {
    texture: wgpu::Texture,
    pub bind_group: wgpu::BindGroup,
    /// Pixels RGBA (256 × 4 octets), réutilisés entre mises à jour.
    pixels: Vec<u8>,
    /// `LightTexture.blockLightRedFlicker`.
    flicker: f32,
    /// Accumulateur de tick (50 ms).
    tick_accum: f32,
    /// Paramètres de la dernière génération.
    last: Option<LightmapParams>,
    /// Graine du scintillement déterministe.
    rng: u32,
    /// Nombre de ticks appliqués (diagnostic/tests).
    pub ticks: u64,
}

impl Lightmap {
    /// Crée la texture (contenu blanc) et le bind group `@group(1)`.
    pub fn new(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        layout: &wgpu::BindGroupLayout,
    ) -> Self {
        let initial = [[0u8; 4]; 256];
        let pixels: Vec<u8> = initial.iter().flatten().copied().collect();
        let texture = device.create_texture_with_data(
            queue,
            &wgpu::TextureDescriptor {
                label: Some("Lightmap 16x16"),
                size: wgpu::Extent3d {
                    width: LIGHTMAP_SIZE,
                    height: LIGHTMAP_SIZE,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                // Multiplicateurs d'affichage Vanilla décodés sRGB (cf. en-tête).
                format: LIGHTMAP_TEXTURE_FORMAT,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            },
            wgpu::util::TextureDataOrder::LayerMajor,
            &pixels,
        );
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("Lightmap Sampler"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            address_mode_w: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::FilterMode::Nearest,
            ..Default::default()
        });
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Lightmap Bind Group"),
            layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&sampler),
                },
            ],
        });
        Self {
            texture,
            bind_group,
            pixels,
            flicker: 0.0,
            tick_accum: 0.0,
            last: None,
            rng: 0x9e37_79b9,
            ticks: 0,
        }
    }

    /// Avance le scintillement au rythme de 20 TPS (50 ms).
    pub fn tick(&mut self, dt_seconds: f32) {
        self.tick_accum += dt_seconds.max(0.0);
        let step = 1.0 / 20.0;
        while self.tick_accum >= step {
            self.tick_accum -= step;
            flicker_tick(&mut self.rng, &mut self.flicker);
            self.ticks += 1;
        }
    }

    /// Régénère et upload la lightmap si les paramètres (ou le scintillement)
    /// ont changé. `dt_seconds` avance le scintillement interne.
    pub fn update(&mut self, queue: &wgpu::Queue, params: LightmapParams, dt_seconds: f32) {
        let before_ticks = self.ticks;
        self.tick(dt_seconds);
        if self.last == Some(params) && before_ticks == self.ticks {
            return;
        }
        self.last = Some(params);
        let pixels = compute_pixels(&params, self.flicker);
        for (i, px) in pixels.iter().enumerate() {
            self.pixels[i * 4..i * 4 + 4].copy_from_slice(px);
        }
        queue.write_texture(
            wgpu::ImageCopyTexture {
                texture: &self.texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            &self.pixels,
            wgpu::ImageDataLayout {
                offset: 0,
                bytes_per_row: Some(4 * LIGHTMAP_SIZE),
                rows_per_image: Some(LIGHTMAP_SIZE),
            },
            wgpu::Extent3d {
                width: LIGHTMAP_SIZE,
                height: LIGHTMAP_SIZE,
                depth_or_array_layers: 1,
            },
        );
    }

    /// Pixels RGBA courants (tests).
    pub fn pixels(&self) -> &[u8] {
        &self.pixels
    }

    /// Scintillement courant (tests).
    pub fn flicker(&self) -> f32 {
        self.flicker
    }

    /// Paramètres de la dernière génération (tests).
    pub fn last_params(&self) -> Option<LightmapParams> {
        self.last
    }
}

/// `GameRenderer.getNightVisionScale` (1.20.1) : au-delà de 200 ticks
/// restants (`!endsWithin(200)`), échelle pleine ; en dessous,
/// `0.7 + sin((durée - partiel) × PI × 0.2) × 0.3` (fondu de 10 s).
pub fn night_vision_scale(duration_ticks: i32, partial_tick: f32) -> f32 {
    if duration_ticks > 200 {
        1.0
    } else {
        let f = duration_ticks as f32 - partial_tick;
        0.7 + (f * PI * 0.2).sin() * 0.3
    }
}

/// `LocalPlayer.getWaterVision` (1.20.1) : `waterVisionTime` monte de 1/tick
/// (10 en spectateur) les yeux dans l'eau, redescend de 10/tick hors de l'eau,
/// borné 0..=600. Renvoie `0` hors de l'eau (ou temps nul), `1` à 600, sinon
/// `f2 × 0.6 + f3 × 0.4` avec `f2 = clamp(temps/100)`, `f3 = clamp((temps-100)/500)`.
pub fn water_vision_scale(water_vision_time: i32, eye_in_water: bool) -> f32 {
    if !eye_in_water {
        return 0.0;
    }
    let t = water_vision_time.clamp(0, 600);
    if t >= 600 {
        return 1.0;
    }
    let f2 = (t as f32 / 100.0).clamp(0.0, 1.0);
    let f3 = if t < 100 {
        0.0
    } else {
        ((t as f32 - 100.0) / 500.0).clamp(0.0, 1.0)
    };
    f2 * 0.6 + f3 * 0.4
}

/// Pas de `LocalPlayer.waterVisionTime` dans `aiStep` : +1/tick les yeux dans
/// l'eau (10 en spectateur), sinon −10/tick si > 0, borné 0..=600.
pub fn step_water_vision_time(time: i32, eye_in_water: bool, spectator: bool) -> i32 {
    if eye_in_water {
        (time + if spectator { 10 } else { 1 }).clamp(0, 600)
    } else if time > 0 {
        (time - 10).clamp(0, 600)
    } else {
        0
    }
}

/// `LightTexture.updateLightTexture` : `f5` = vision nocturne si l'effet
/// Night Vision est présent, sinon `getWaterVision()` si Conduit Power est
/// présent, sinon 0 (priorité Night Vision à Conduit Power, comme Vanilla).
pub fn effective_light_vision(
    night_vision_duration: Option<i32>,
    has_conduit_power: bool,
    water_vision_time: i32,
    eye_in_water: bool,
    partial_tick: f32,
) -> f32 {
    if let Some(duration) = night_vision_duration {
        night_vision_scale(duration, partial_tick)
    } else if has_conduit_power {
        water_vision_scale(water_vision_time, eye_in_water)
    } else {
        0.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn px(pixels: &[[u8; 4]; 256], block: usize, sky: usize) -> [u8; 4] {
        pixels[sky * 16 + block]
    }

    #[test]
    fn vision_nocturne_eclaircit_les_ombres() {
        let base = LightmapParams {
            sky_darken: 0.2,
            gamma: 0.0,
            ..LightmapParams::default()
        };
        let mut nv = base;
        nv.night_vision = 1.0;
        let dark = compute_pixels(&base, 0.0);
        let lit = compute_pixels(&nv, 0.0);
        let max = |p: [u8; 4]| p[0].max(p[1]).max(p[2]);
        // Texel sombre (block 0, sky 15) : normalisé à 1 par la vision nocturne.
        let idx = 15 * 16;
        assert!(max(lit[idx]) > max(dark[idx]), "vision nocturne éclaircit");
        // Vanilla applique encore `lerp(0.75, 0.04)` après la vision nocturne
        // (0,96 × 1 + 0,04 × 0,75 = 0,99 → 252).
        assert!(max(lit[idx]) >= 250, "maximum RGB normalisé");
        // `getNightVisionScale` : fondu seulement sous 200 ticks.
        assert_eq!(night_vision_scale(400, 0.0), 1.0);
        let f = night_vision_scale(200, 0.0);
        assert!((f - (0.7 + (200.0f32 * PI * 0.2).sin() * 0.3)).abs() < 1e-5);
    }

    #[test]
    fn midi_plus_lumineux_que_minuit() {
        let noon = compute_pixels(
            &LightmapParams {
                sky_darken: 1.0,
                ..Default::default()
            },
            0.0,
        );
        let night = compute_pixels(
            &LightmapParams {
                sky_darken: 0.2,
                ..Default::default()
            },
            0.0,
        );
        // Vanilla : double lerp vers 0.75 (4 %) → 251/255 à pleine lumière.
        assert_eq!(px(&noon, 0, 15), [251, 251, 251, 255]);
        assert!(px(&night, 0, 15)[0] < 200, "nuit : {:?}", px(&night, 0, 15));
    }

    #[test]
    fn blocklight_chaud_et_independant_du_jour() {
        let night = compute_pixels(
            &LightmapParams {
                sky_darken: 0.2,
                ..Default::default()
            },
            0.0,
        );
        // Niveau 15 sature en blanc (Vanilla), le ton chaud apparaît aux
        // niveaux intermédiaires.
        let torch = px(&night, 8, 0);
        assert!(torch[0] > torch[1] && torch[1] >= torch[2], "torche {torch:?}");
        // Le blocklight n'est pas modulé par la lumière du jour.
        let noon = compute_pixels(
            &LightmapParams {
                sky_darken: 1.0,
                ..Default::default()
            },
            0.0,
        );
        assert_eq!(px(&night, 15, 0), px(&noon, 15, 0));
    }

    #[test]
    fn ambient_nether_releve_les_niveaux_sombres() {
        let base = compute_pixels(&LightmapParams::default(), 0.0);
        let nether = compute_pixels(
            &LightmapParams {
                ambient: 0.1,
                ..Default::default()
            },
            0.0,
        );
        assert!(px(&nether, 0, 0)[0] > px(&base, 0, 0)[0]);
    }

    #[test]
    fn gamma_eclaircit_les_niveaux_sombres() {
        let base = compute_pixels(&LightmapParams::default(), 0.0);
        let bright = compute_pixels(
            &LightmapParams {
                gamma: 1.0,
                ..Default::default()
            },
            0.0,
        );
        assert!(px(&bright, 0, 0)[0] >= px(&base, 0, 0)[0]);
        assert!(px(&bright, 4, 0)[0] > px(&base, 4, 0)[0]);
    }

    #[test]
    fn flicker_augmente_le_blocklight() {
        let base = compute_pixels(&LightmapParams::default(), 0.0);
        let flick = compute_pixels(&LightmapParams::default(), 0.1);
        assert!(px(&flick, 15, 0)[0] >= px(&base, 15, 0)[0]);
    }

    #[test]
    fn end_force_une_lightmap_brillante() {
        let end = compute_pixels(
            &LightmapParams {
                sky_darken: 0.2,
                end_bright: true,
                ..Default::default()
            },
            0.0,
        );
        // `forceBrightLightmap` relève le niveau 0 (0 → ~0.99 après lerp/clamp).
        assert!(px(&end, 0, 0)[0] > 100, "End {:?}", px(&end, 0, 0));
    }

    #[test]
    fn scintillement_decroit_et_reste_borne() {
        let mut rng = 12345u32;
        let mut flicker = 0.0f32;
        for _ in 0..200 {
            flicker_tick(&mut rng, &mut flicker);
        }
        assert!(flicker.abs() < 0.2, "flicker = {flicker}");
    }

    /// Valeurs de référence calculées **directement** depuis
    /// `LightTexture.updateLightTexture` (JOML `Vector3f`, `Mth.lerp`,
    /// `notGamma`, clamp, `(int)(v*255)`), sans aucune valeur ajustée.
    #[test]
    fn table_identique_a_vanilla() {
        let noon = compute_pixels(&LightmapParams::default(), 0.0);
        assert_eq!(px(&noon, 0, 0), [25, 25, 25, 255], "midi block0 sky0");
        assert_eq!(px(&noon, 8, 0), [151, 129, 96, 255], "midi block8 sky0");
        assert_eq!(px(&noon, 0, 15), [251, 251, 251, 255], "midi sky15");
        assert_eq!(px(&noon, 8, 8), [194, 181, 161, 255], "midi block8 sky8");

        let night = compute_pixels(
            &LightmapParams {
                sky_darken: 0.2,
                ..Default::default()
            },
            0.0,
        );
        assert_eq!(px(&night, 0, 15), [80, 80, 125, 255], "nuit sky15");

        let nether = compute_pixels(
            &LightmapParams {
                ambient: 0.1,
                ..Default::default()
            },
            0.0,
        );
        assert_eq!(px(&nether, 0, 0), [128, 113, 98, 255], "Nether block0 sky0");

        let end = compute_pixels(
            &LightmapParams {
                sky_darken: 0.2,
                end_bright: true,
                ..Default::default()
            },
            0.0,
        );
        assert_eq!(px(&end, 0, 0), [121, 131, 121, 255], "End block0 sky0");

        let gamma0 = compute_pixels(
            &LightmapParams {
                gamma: 0.0,
                ..Default::default()
            },
            0.0,
        );
        assert_eq!(px(&gamma0, 8, 0), [93, 74, 51, 255], "gamma 0 block8 sky0");
    }

    /// Le format GPU sRGB est indispensable : la table Vanilla contient des
    /// multiplicateurs d'affichage ; sans décodage sRGB (ancien `Rgba8Unorm`),
    /// le niveau 0 (25/255) ressort à ~0.35 après encodage de la swapchain au
    /// lieu de 0.098, ce qui lave tout l'écran et écrase le contraste.
    #[test]
    fn format_srgb_et_contraste_affiche_fidele_vanilla() {
        assert!(
            LIGHTMAP_TEXTURE_FORMAT.is_srgb(),
            "la lightmap doit être décodée sRGB (Rgba8UnormSrgb)"
        );
        let decode = |v: u8| -> f32 {
            let c = v as f32 / 255.0;
            if c <= 0.04045 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            }
        };
        let noon = compute_pixels(&LightmapParams::default(), 0.0);
        let level0 = px(&noon, 0, 0);
        let sky15 = px(&noon, 0, 15);
        // Table Vanilla : niveau 0 = 25/255, plein ciel = 251/255.
        assert_eq!(level0[0], 25);
        assert_eq!(sky15[0], 251);
        let dark = decode(level0[0]);
        let bright = decode(sky15[0]);
        assert!(dark < 0.02, "niveau 0 décodé sombre ({dark})");
        assert!(bright > 0.9, "plein ciel clair ({bright})");
        assert!(
            bright / dark > 50.0,
            "contraste linéaire >= 50× ({bright}/{dark})"
        );
        // Sans le décodage sRGB, le multiplicateur perçu après encodage de la
        // swapchain était 0.098^(1/2.2) ≈ 0.35 (écran lavé).
        let raw = level0[0] as f32 / 255.0;
        let washed = raw.powf(1.0 / 2.2);
        assert!(
            washed > 0.3,
            "l'ancien format linéaire suréclairait le niveau 0 ({washed})"
        );
        // La courbe de gamma optionnelle reste appliquée avant compréhension
        // sRGB : gamma=1 relève encore les niveaux sombres.
        let bright_opt = compute_pixels(
            &LightmapParams {
                gamma: 1.0,
                ..Default::default()
            },
            0.0,
        );
        assert!(px(&bright_opt, 0, 0)[0] > level0[0]);
    }

    /// `LightTexture.getBrightness` : `lerp(ambient, f/(4-3f), 1)`.
    #[test]
    fn courbe_de_luminosite_vanilla() {
        assert!((get_brightness(0.0, 0) - 0.0).abs() < 1e-6);
        assert!((get_brightness(0.0, 15) - 1.0).abs() < 1e-6);
        assert!((get_brightness(0.0, 8) - 0.222_222_2).abs() < 1e-6);
        assert!((get_brightness(0.1, 0) - 0.1).abs() < 1e-6);
        assert!((get_brightness(0.1, 8) - 0.3).abs() < 1e-6);
    }

    /// Darkness (`f3`/`f4`) : non-régression quand les champs valent 0, et
    /// assombrissement strict quand ils sont actifs.
    #[test]
    fn darkness_assombrit_la_lightmap() {
        let base = compute_pixels(&LightmapParams::default(), 0.0);
        // Valeurs par défaut (aucun effet) : identique à l'ancienne lightmap.
        let zero = compute_pixels(
            &LightmapParams {
                darkness_gamma: 0.0,
                darkness_scale: 0.0,
                ..Default::default()
            },
            0.0,
        );
        assert_eq!(base, zero);

        // `f4` soustrait : toute la table baisse.
        let pulse = compute_pixels(
            &LightmapParams {
                darkness_scale: 0.2,
                ..Default::default()
            },
            0.0,
        );
        // `f4` est soustrait avant le clamp Vanilla : les pixels sous 1,0
        // baissent ; un blocklight 15 déjà saturé (>1) reste à 1 après clamp.
        assert!(px(&pulse, 0, 15)[0] < px(&base, 0, 15)[0]);
        assert!(px(&pulse, 15, 0)[0] <= px(&base, 15, 0)[0]);
        assert!(px(&pulse, 0, 0)[0] <= px(&base, 0, 0)[0]);

        // `f3` réduit la gamma appliquée (donc assombrit les niveaux sombres).
        let gamma = compute_pixels(
            &LightmapParams {
                gamma: 1.0,
                darkness_gamma: 1.0,
                ..Default::default()
            },
            0.0,
        );
        let gamma_on = compute_pixels(
            &LightmapParams {
                gamma: 1.0,
                ..Default::default()
            },
            0.0,
        );
        assert!(px(&gamma, 4, 0)[0] <= px(&gamma_on, 4, 0)[0]);

        // `forceBrightLightmap` (End) ignore Darkness (`f4`) comme Vanilla.
        let end = LightmapParams {
            end_bright: true,
            ..Default::default()
        };
        let end_dark = LightmapParams {
            end_bright: true,
            darkness_scale: 0.5,
            ..Default::default()
        };
        assert_eq!(compute_pixels(&end, 0.0), compute_pixels(&end_dark, 0.0));
    }

    /// Conduit Power : `LocalPlayer.getWaterVision` et intégration `f5`.
    #[test]
    fn conduit_power_water_vision_et_priorite() {
        assert_eq!(water_vision_scale(500, false), 0.0);
        assert_eq!(water_vision_scale(0, true), 0.0);
        assert_eq!(water_vision_scale(50, true), 0.3);
        assert_eq!(water_vision_scale(100, true), 0.6);
        assert!((water_vision_scale(300, true) - (0.6 + 0.4 * 0.4)).abs() < 1e-5);
        assert_eq!(water_vision_scale(600, true), 1.0);
        assert_eq!(water_vision_scale(10_000, true), 1.0);

        // `waterVisionTime` : +1/tick, +10 en spectateur, −10 hors de l'eau.
        assert_eq!(step_water_vision_time(0, true, false), 1);
        assert_eq!(step_water_vision_time(0, true, true), 10);
        assert_eq!(step_water_vision_time(600, true, true), 600);
        assert_eq!(step_water_vision_time(25, false, false), 15);
        assert_eq!(step_water_vision_time(5, false, false), 0);
        assert_eq!(step_water_vision_time(0, false, false), 0);

        // Priorité : Night Vision > Conduit Power > aucun.
        assert_eq!(effective_light_vision(Some(400), true, 600, true, 0.0), 1.0);
        assert_eq!(effective_light_vision(None, true, 100, true, 0.0), 0.6);
        assert_eq!(effective_light_vision(None, false, 600, true, 0.0), 0.0);
        assert_eq!(effective_light_vision(None, true, 600, false, 0.0), 0.0);
    }

    /// `darkenWorldAmount` : voile `(0,7 ; 0,6 ; 0,6)` hors End uniquement.
    #[test]
    fn darken_world_assombrit_et_ignore_end() {
        let base = compute_pixels(
            &LightmapParams {
                sky_darken: 0.2,
                ..Default::default()
            },
            0.0,
        );
        let dark = compute_pixels(
            &LightmapParams {
                sky_darken: 0.2,
                darken_world: 1.0,
                ..Default::default()
            },
            0.0,
        );
        assert!(px(&dark, 0, 15)[0] < px(&base, 0, 15)[0]);
        assert!(px(&dark, 0, 15)[2] < px(&base, 0, 15)[2]);
        // End : `forceBrightLightmap` court-circuite le voile.
        let end = LightmapParams {
            end_bright: true,
            ..Default::default()
        };
        let end_dark = LightmapParams {
            end_bright: true,
            darken_world: 1.0,
            ..Default::default()
        };
        assert_eq!(compute_pixels(&end, 0.0), compute_pixels(&end_dark, 0.0));
    }
}
