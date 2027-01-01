// render/atlas_dynamic.rs - Atlas de textures dynamique 4096x4096
//
// Toutes les textures PNG de `assets/` sont packées dans un atlas unique.
// Les textures animées Vanilla (eau, lave, feu, portail, magma, prismarine…)
// sont des spritesheets verticales (`hauteur = N × largeur`) décrites par un
// `.mcmeta` voisin (`animation: {frametime, frames}`) : **toutes** les frames
// sont conservées en CPU et seule la région de la frame courante (avec ses
// gouttières et sa chaîne de mip) est ré-uploadée par `tick_animated`, à la
// même cadence que `TextureAtlasSprite.tick` (1 tick = 50 ms). Le reste de
// l'atlas n'est jamais ré-uploadé.
//
// Chaque sprite est packé avec une gouttière où ses pixels de bord sont
// répétés, et l'atlas possède 4 niveaux de mip générés par sprite : la
// minification est trilinéaire sans bleeding entre sprites voisins, tandis que
// la magnification reste `Nearest` (pixel art net).
use image::{Rgba, RgbaImage};
use std::collections::HashMap;
use std::hash::BuildHasherDefault;

use crate::world::world::ChunkHasher;

/// Table `String -> V` à hachage rapide (`ChunkHasher`, style FxHash) :
/// utilisée par les tables de textures et de régions consultées à chaque frame
/// (items au sol, GUI, block entities, entités).
pub type FastStringMap<V> = HashMap<String, V, BuildHasherDefault<ChunkHasher>>;
/// Table `nom de texture -> UV` de l'atlas dynamique.
pub type UvMap = FastStringMap<UvRect>;
/// Table `nom de texture -> entrée` (UV + dimensions + animation).
pub type AtlasEntryMap = FastStringMap<AtlasEntry>;
use std::path::{Path, PathBuf};
use walkdir::WalkDir;
use wgpu::{
    AddressMode, BindGroupDescriptor, BindGroupEntry, BindGroupLayout, BindGroupLayoutEntry,
    BindingResource, BindingType, Device, Extent3d, FilterMode, ImageCopyTexture, ImageDataLayout,
    Origin3d, Queue, Sampler, SamplerBindingType, SamplerDescriptor, ShaderStages, Texture,
    TextureAspect, TextureDescriptor, TextureDimension, TextureFormat, TextureSampleType,
    TextureUsages, TextureView, TextureViewDimension,
};

/// Ticks de jeu par seconde (20 tps) — unité de `frametime` des `.mcmeta`.
pub const TICKS_PER_SECOND: f32 = 20.0;

/// Durée d'un tick en secondes (50 ms), comme `Minecraft.tick` côté client.
pub const TICK_SECONDS: f32 = 1.0 / TICKS_PER_SECOND;

/// `frametime` par défaut d'un `.mcmeta` sans `frametime`
/// (`AnimationMetadataSection.DEFAULT_FRAMETIME`).
pub const DEFAULT_FRAMETIME: u32 = 1;

/// Nombre de niveaux de mip générés pour l'atlas (niveau 0 inclus).
///
/// Vanilla `mipmapLevels` vaut 4 par défaut ; on génère ici **4 niveaux**
/// (0, 1, 2, 3), soit une réduction maximale de 8×. C'est le maximum compatible
/// avec une gouttière de 8 px au niveau 0 : au niveau 3 la gouttière fait
/// exactement 1 texel, donc le filtrage bilinéaire/trilinéaire ne peut jamais
/// atteindre le sprite voisin. Un niveau de plus (réduction 16×) imposerait
/// une gouttière de 16 px par côté et ne tient pas dans l'atlas 4096².
pub const MAX_MIP_LEVELS: u32 = 4;

/// Gouttière (en pixels du niveau 0) autour de chaque sprite : elle contient
/// une copie des pixels de bord (edge repeat). `8 = 1 << (MAX_MIP_LEVELS - 1)`
/// garantit au moins 1 texel de bord à chaque niveau de mip.
pub const MIP_GUTTER: u32 = 1 << (MAX_MIP_LEVELS - 1);

/// Alignement des régions allouées. Les bords de la région *padded* sont des
/// multiples de cette valeur, ce qui rend les sous-régions de chaque niveau de
/// mip exactement adjacentes (aucun chevauchement entre sprites voisins).
const GUTTER_ALIGN: u32 = MIP_GUTTER;

/// Arrondit `value` au multiple supérieur de `align` (align > 0).
pub fn align_up(value: u32, align: u32) -> u32 {
    debug_assert!(align > 0);
    (value + align - 1) / align * align
}

/// Taille totale (contenu + gouttières, alignée) réservée dans l'atlas pour un
/// sprite de `width × height`.
pub fn padded_dimensions(width: u32, height: u32) -> (u32, u32) {
    (
        align_up(width + 2 * MIP_GUTTER, GUTTER_ALIGN),
        align_up(height + 2 * MIP_GUTTER, GUTTER_ALIGN),
    )
}

/// Origine (dans l'atlas) de la région *padded* d'un sprite dont le contenu
/// commence à `(x, y)`.
pub fn padded_origin(x: u32, y: u32) -> (u32, u32) {
    (x.saturating_sub(MIP_GUTTER), y.saturating_sub(MIP_GUTTER))
}

/// Nombre de niveaux de mip effectivement générables pour un atlas de
/// `size × size`, plafonné par `requested` (`mipmapLevels`) et par la taille
/// (impossible de réduire indéfiniment).
pub fn mip_levels_for(size: u32, requested: u32) -> u32 {
    let by_size = (u32::BITS - size.max(1).leading_zeros()).max(1);
    requested.clamp(1, MAX_MIP_LEVELS).min(by_size)
}

/// Construit l'image *padded* d'un sprite : contenu `width × height` entouré
/// de gouttières où les pixels de bord sont répétés (comme le bord d'un atlas
/// Vanilla). `out_width`/`out_height` viennent de [`padded_dimensions`].
pub fn pad_sprite(
    rgba: &[u8],
    width: u32,
    height: u32,
    out_width: u32,
    out_height: u32,
) -> Vec<u8> {
    debug_assert_eq!(rgba.len(), (width * height * 4) as usize);
    debug_assert!(out_width >= width + 2 * MIP_GUTTER);
    debug_assert!(out_height >= height + 2 * MIP_GUTTER);
    let mut out = vec![0u8; (out_width * out_height * 4) as usize];
    for oy in 0..out_height {
        // `clamp` : répète la première/dernière ligne dans la gouttière.
        let sy = (oy as i64 - MIP_GUTTER as i64).clamp(0, height as i64 - 1) as u32;
        for ox in 0..out_width {
            let sx = (ox as i64 - MIP_GUTTER as i64).clamp(0, width as i64 - 1) as u32;
            let src = ((sy * width + sx) * 4) as usize;
            let dst = ((oy * out_width + ox) * 4) as usize;
            out[dst..dst + 4].copy_from_slice(&rgba[src..src + 4]);
        }
    }
    out
}

/// Seuil de coupure d'alpha de `MipmapGenerator.ALPHA_CUTOUT_CUTOFF` (1.20.1).
const ALPHA_CUTOUT_CUTOFF: u8 = 96;

/// Table `MipmapGenerator.POW22[i] = ((float)i / 255.0F)^2.2` (espace gamma).
fn pow22_table() -> &'static [f32; 256] {
    static TABLE: std::sync::OnceLock<[f32; 256]> = std::sync::OnceLock::new();
    TABLE.get_or_init(|| {
        let mut table = [0.0f32; 256];
        for (i, slot) in table.iter_mut().enumerate() {
            let base = (i as f32 / 255.0f32) as f64;
            *slot = base.powf(2.2) as f32;
        }
        table
    })
}

/// `MipmapGenerator.hasTransparentPixel` : un pixel d'alpha 0 existe-t-il ?
fn has_transparent_pixel(rgba: &[u8]) -> bool {
    rgba.chunks_exact(4).any(|p| p[3] == 0)
}

/// `MipmapGenerator.alphaBlend(..., true)` (sprite avec pixels transparents).
///
/// Reproduit fidèlement Vanilla 1.20.1 : seuls les pixels d'alpha non nul
/// contribuent, la moyenne (divisée par 4, pas par le nombre de pixels
/// opaques) est faite en espace gamma (`pow22`), puis reconvertie en sRGB ;
/// l'alpha résultant est ramené à 0 sous 96 (`ALPHA_CUTOUT_CUTOFF`). Le
/// résultat assombrit naturellement les bords des cutouts (feuilles/plantes)
/// aux mips, au lieu du halo clair d'une moyenne pondérée par l'alpha.
fn alpha_blend_cutout(p: [[u8; 4]; 4]) -> [u8; 4] {
    let pow = pow22_table();
    let mut f = 0.0f32;
    let mut c = [0.0f32; 3];
    for px in p {
        if px[3] != 0 {
            f += pow[px[3] as usize];
            c[0] += pow[px[0] as usize];
            c[1] += pow[px[1] as usize];
            c[2] += pow[px[2] as usize];
        }
    }
    f /= 4.0;
    for v in &mut c {
        *v /= 4.0;
    }
    let to_srgb = |v: f32| -> u8 {
        ((v as f64).powf(0.45454545454545453) * 255.0)
            .clamp(0.0, 255.0) as u8
    };
    let mut a = to_srgb(f);
    if a < ALPHA_CUTOUT_CUTOFF {
        a = 0;
    }
    [to_srgb(c[0]), to_srgb(c[1]), to_srgb(c[2]), a]
}

/// `MipmapGenerator.gammaBlend` par canal : moyenne gamma des 4 valeurs
/// (`hasTransparentPixel == false`, texture opaque).
fn gamma_blend_channel(v: [u8; 4]) -> u8 {
    let pow = pow22_table();
    let sum = pow[v[0] as usize] + pow[v[1] as usize] + pow[v[2] as usize] + pow[v[3] as usize];
    // Java : `(double)(sum) * 0.25D` puis `Math.pow(..., 0.4545D)` en double,
    // résultat casté en float avant `* 255.0D`.
    let f4 = ((sum as f64) * 0.25).powf(0.45454545454545453) as f32;
    ((f4 as f64) * 255.0).clamp(0.0, 255.0) as u8
}

fn blend_pixel(p: [[u8; 4]; 4], has_transparent: bool) -> [u8; 4] {
    if has_transparent {
        alpha_blend_cutout(p)
    } else {
        [
            gamma_blend_channel([p[0][0], p[1][0], p[2][0], p[3][0]]),
            gamma_blend_channel([p[0][1], p[1][1], p[2][1], p[3][1]]),
            gamma_blend_channel([p[0][2], p[1][2], p[2][2], p[3][2]]),
            gamma_blend_channel([p[0][3], p[1][3], p[2][3], p[3][3]]),
        ]
    }
}

/// Réduit une image RGBA de moitié (filtre boîte 2×2) avec l'algorithme de
/// `MipmapGenerator` 1.20.1 ; `has_transparent` est déterminé sur l'image
/// fournie (les niveaux suivants d'une même chaîne doivent conserver le
/// drapeau calculé au niveau 0, cf. [`sprite_mip_chain`]).
pub fn downsample_mip_with_transparent(
    rgba: &[u8],
    width: u32,
    height: u32,
    has_transparent: bool,
) -> Vec<u8> {
    debug_assert!(width >= 2 && height >= 2);
    let out_w = width / 2;
    let out_h = height / 2;
    let mut out = vec![0u8; (out_w * out_h * 4) as usize];
    for oy in 0..out_h {
        for ox in 0..out_w {
            let mut p = [[0u8; 4]; 4];
            for dy in 0..2 {
                for dx in 0..2 {
                    let src = (((oy * 2 + dy) * width + (ox * 2 + dx)) * 4) as usize;
                    p[(dy * 2 + dx) as usize] = [
                        rgba[src],
                        rgba[src + 1],
                        rgba[src + 2],
                        rgba[src + 3],
                    ];
                }
            }
            let px = blend_pixel(p, has_transparent);
            let dst = ((oy * out_w + ox) * 4) as usize;
            out[dst..dst + 4].copy_from_slice(&px);
        }
    }
    out
}

/// Réduit une image RGBA de moitié (filtre boîte 2×2, équivalent Vanilla
/// [`downsample_mip_with_transparent`] avec détection du drapeau transparent).
pub fn downsample_mip(rgba: &[u8], width: u32, height: u32) -> Vec<u8> {
    let has_transparent = has_transparent_pixel(rgba);
    downsample_mip_with_transparent(rgba, width, height, has_transparent)
}

/// Chaîne de mip d'un sprite *padded* : `levels` images `(largeur, hauteur,
/// RGBA)`. Le niveau 0 est l'image padded telle quelle (avec gouttières), les
/// suivants sont réduits par [`downsample_mip_with_transparent`] avec le
/// drapeau `hasTransparentPixel` figé d'après le niveau 0 (comme Java
/// `MipmapGenerator.generateMipLevels`) — donc la gouttière reste une copie du
/// bord du sprite à chaque niveau.
pub fn sprite_mip_chain(
    padded: &[u8],
    width: u32,
    height: u32,
    levels: u32,
) -> Vec<(u32, u32, Vec<u8>)> {
    let levels = levels.clamp(1, MAX_MIP_LEVELS);
    let mut chain = Vec::with_capacity(levels as usize);
    let mut w = width;
    let mut h = height;
    let mut data = padded.to_vec();
    let has_transparent = has_transparent_pixel(&data);
    chain.push((w, h, data.clone()));
    for _ in 1..levels {
        if w < 2 || h < 2 {
            break;
        }
        data = downsample_mip_with_transparent(&data, w, h, has_transparent);
        w /= 2;
        h /= 2;
        chain.push((w, h, data.clone()));
    }
    chain
}

/// Coordonnées UV normalisées dans l'atlas
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct UvRect {
    pub u_min: f32,
    pub v_min: f32,
    pub u_max: f32,
    pub v_max: f32,
}

impl UvRect {
    pub fn new(
        atlas_x: u32,
        atlas_y: u32,
        width: u32,
        height: u32,
        atlas_w: u32,
        atlas_h: u32,
    ) -> Self {
        Self {
            u_min: atlas_x as f32 / atlas_w as f32,
            v_min: atlas_y as f32 / atlas_h as f32,
            u_max: (atlas_x + width) as f32 / atlas_w as f32,
            v_max: (atlas_y + height) as f32 / atlas_h as f32,
        }
    }
}

/// Entrée dans l'atlas
#[derive(Debug, Clone)]
pub struct AtlasEntry {
    pub name: String,
    pub uv: UvRect,
    pub width: u32,
    pub height: u32,
}

/// Métadonnées `animation` d'un `.mcmeta` (format Vanilla
/// `AnimationMetadataSection`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AnimationMeta {
    /// Durée d'une frame en ticks (défaut 1).
    pub frametime: u32,
    /// `interpolate` du `.mcmeta` (non utilisé : les frames sont affichées
    /// telles quelles, sans mélange temporel entre frames).
    pub interpolate: bool,
    /// Indices explicites dans le spritesheet (séquence d'animation), si le
    /// `.mcmeta` en fournit (`lava_still`, `fire_0`, `prismarine`…).
    pub frames: Option<Vec<u32>>,
    /// Durée explicite par frame (`{"index": i, "time": t}`), alignée sur
    /// `frames` (0 = pas de durée explicite → `frametime`).
    pub frame_times: Option<Vec<u32>>,
}

impl Default for AnimationMeta {
    fn default() -> Self {
        Self {
            frametime: DEFAULT_FRAMETIME,
            interpolate: false,
            frames: None,
            frame_times: None,
        }
    }
}

/// Entrée brute d'une frame dans le `.mcmeta` : entier ou objet
/// `{"index": i, "time": t}` (`AnimationMetadataSection.Frame`).
#[derive(serde::Deserialize)]
#[serde(untagged)]
enum RawFrame {
    Index(u32),
    Detailed { index: u32, time: Option<u32> },
}

#[derive(serde::Deserialize)]
struct RawAnimation {
    frametime: Option<u32>,
    interpolate: Option<bool>,
    frames: Option<Vec<RawFrame>>,
}

#[derive(serde::Deserialize)]
struct McmetaFile {
    animation: Option<RawAnimation>,
}

/// Parse le contenu d'un `.mcmeta` : `Some` s'il contient une section
/// `animation` (comme `AnimationMetadataSection.deserialize`), `None` sinon
/// (`.mcmeta` `villager`/`texture` par exemple).
pub fn parse_animation_meta(json: &str) -> Option<AnimationMeta> {
    let file: McmetaFile = serde_json::from_str(json).ok()?;
    let raw = file.animation?;
    let mut frames = None;
    let mut frame_times = None;
    if let Some(list) = raw.frames {
        let mut indices = Vec::with_capacity(list.len());
        let mut times = Vec::with_capacity(list.len());
        let mut any_time = false;
        for frame in list {
            match frame {
                RawFrame::Index(i) => {
                    indices.push(i);
                    times.push(0);
                }
                RawFrame::Detailed { index, time } => {
                    indices.push(index);
                    times.push(time.unwrap_or(0));
                    any_time |= time.is_some();
                }
            }
        }
        frames = Some(indices);
        if any_time {
            frame_times = Some(times);
        }
    }
    Some(AnimationMeta {
        // Un `frametime` nul ferait une boucle d'animation sans fin.
        frametime: raw.frametime.unwrap_or(DEFAULT_FRAMETIME).max(1),
        interpolate: raw.interpolate.unwrap_or(false),
        frames,
        frame_times,
    })
}

/// Lit le `.mcmeta` voisin d'un PNG (`<fichier>.png.mcmeta`), `None` s'il
/// n'existe pas ou ne déclare pas d'animation.
pub fn read_mcmeta(png_path: &Path) -> Option<AnimationMeta> {
    let mut os = png_path.as_os_str().to_owned();
    os.push(".mcmeta");
    let text = std::fs::read_to_string(PathBuf::from(os)).ok()?;
    parse_animation_meta(&text)
}

/// Taille d'une frame source : carrée (`width × width`) pour une spritesheet
/// verticale Vanilla (`hauteur = N × largeur`), sinon la texture entière.
pub fn source_frame_size(width: u32, height: u32) -> (u32, u32) {
    if height > width && height % width == 0 {
        (width, width)
    } else {
        (width, height)
    }
}

/// Séquence d'animation : uniquement si le `.mcmeta` déclare `animation`
/// (`AnimationMetadataSection` Vanilla) — les `frames` explicites si tous leurs
/// indices existent, sinon toutes les frames dans l'ordre.
///
/// **Sans `.mcmeta` animation, la texture est statique** : la détection par
/// « spritesheet verticale » seule faisait clignoter l'icône d'accessibilité
/// (`accessibility.png` 32×64 = normal/survol) et tronquait les textures
/// hautes légitimes (`witch.png` 64×128, `rain.png`…).
pub fn resolve_sequence(sheet_frames: u32, meta: Option<&AnimationMeta>) -> Vec<u32> {
    let Some(meta) = meta else {
        return Vec::new();
    };
    if sheet_frames <= 1 {
        return Vec::new();
    }
    if let Some(frames) = meta.frames.as_ref() {
        if !frames.is_empty() && frames.iter().all(|&f| f < sheet_frames) {
            return frames.clone();
        }
    }
    (0..sheet_frames).collect()
}

/// Octets RGBA de la frame `frame` d'un spritesheet à frames carrées
/// (`width × width`), empilées verticalement.
fn frame_slice(sheet: &[u8], width: u32, frame: u32) -> &[u8] {
    let frame_len = width as usize * width as usize * 4;
    let start = frame as usize * frame_len;
    &sheet[start..start + frame_len]
}

/// Données CPU d'une texture source (avant packing GPU).
#[derive(Debug, Clone)]
pub struct SpriteData {
    pub width: u32,
    pub height: u32,
    /// RGBA complet : spritesheet entière (toutes les frames) si animée.
    pub sheet: Vec<u8>,
    /// Métadonnées d'animation du `.mcmeta`, si présentes.
    pub meta: Option<AnimationMeta>,
    /// Séquence d'indices de frames (vide = texture statique).
    pub sequence: Vec<u32>,
    /// Nombre de frames présentes dans le spritesheet (`height / width`).
    pub sheet_frames: u32,
}

impl SpriteData {
    pub fn is_animated(&self) -> bool {
        !self.sequence.is_empty()
    }

    /// Taille d'une frame : carrée pour une spritesheet animée (`.mcmeta`
    /// `animation`), **texture entière sinon** — une spritesheet verticale sans
    /// métadonnées est une texture normale (`accessibility.png` 32×64 = états
    /// normal/survol, `witch.png` 64×128…) et ne doit pas être tronquée.
    pub fn frame_size(&self) -> (u32, u32) {
        if self.is_animated() {
            (self.width, self.height / self.sheet_frames.max(1))
        } else {
            (self.width, self.height)
        }
    }

    /// Octets RGBA de la frame `frame` du spritesheet.
    pub fn frame_bytes(&self, frame: u32) -> &[u8] {
        frame_slice(&self.sheet, self.width, frame)
    }
}

/// Charge un PNG (+ `.mcmeta` voisin) sans rien uploader sur le GPU :
/// toutes les frames d'une spritesheet animée restent en mémoire.
pub fn load_sprite(path: &Path) -> Result<SpriteData, String> {
    let img =
        image::open(path).map_err(|e| format!("Erreur ouverture {}: {}", path.display(), e))?;
    let rgba = img.to_rgba8();
    let (width, height) = rgba.dimensions();
    if width == 0 || height == 0 {
        return Err("texture vide".into());
    }
    let meta = read_mcmeta(path);
    let (_, frame_height) = source_frame_size(width, height);
    let sheet_frames = height / frame_height;
    let sequence = resolve_sequence(sheet_frames, meta.as_ref());
    Ok(SpriteData {
        width,
        height,
        sheet: rgba.into_raw(),
        meta,
        sequence,
        sheet_frames,
    })
}

/// Placement en lignes (row packing) dans l'atlas — sans GPU, donc testable.
///
/// Chaque sprite réserve `contenu + 2 × MIP_GUTTER` pixels, alignés sur
/// [`GUTTER_ALIGN`] : l'origine retournée est celle du **contenu**, les pixels
/// de gouttière autour sont remplis par répétition des bords. Les UVs
/// n'incluent donc jamais la gouttière, et les sous-régions des niveaux de mip
/// restent disjointes.
#[derive(Debug, Clone, Copy)]
pub struct RowPacker {
    pub size: (u32, u32),
    pub next_x: u32,
    pub next_y: u32,
    pub row_height: u32,
}

impl RowPacker {
    pub fn new(size: (u32, u32)) -> Self {
        Self {
            size,
            next_x: 0,
            next_y: 0,
            row_height: 0,
        }
    }

    /// Réserve `width × height` (plus la gouttière) et retourne l'origine du
    /// **contenu** dans l'atlas, ou une erreur si l'atlas est plein (jamais de
    /// débordement).
    pub fn alloc(&mut self, width: u32, height: u32) -> Result<(u32, u32), String> {
        if width == 0 || height == 0 {
            return Err("texture vide".into());
        }
        let (padded_w, padded_h) = padded_dimensions(width, height);
        if padded_w > self.size.0 || padded_h > self.size.1 {
            return Err(format!(
                "Atlas plein: {}x{} (texture {}x{} + gouttière)",
                self.size.0, self.size.1, width, height
            ));
        }
        if self.next_x + padded_w > self.size.0 {
            // Nouvelle ligne
            self.next_x = 0;
            self.next_y += self.row_height;
            self.row_height = 0;
        }
        if self.next_y + padded_h > self.size.1 {
            return Err(format!(
                "Atlas plein: {}x{} (texture {}x{}, next=({}, {}), row_h={})",
                self.size.0, self.size.1, width, height, self.next_x, self.next_y, self.row_height
            ));
        }
        let origin = (self.next_x + MIP_GUTTER, self.next_y + MIP_GUTTER);
        self.next_x += padded_w;
        self.row_height = self.row_height.max(padded_h);
        Ok(origin)
    }
}

/// Uploade un sprite **et sa chaîne de mip** dans l'atlas.
///
/// `x`,`y` est l'origine du contenu (retournée par [`RowPacker::alloc`]) ;
/// le niveau 0 est écrit avec ses gouttières à l'origine padded, puis chaque
/// niveau réduit à `origine >> niveau`. Les régions padded étant alignées sur
/// [`GUTTER_ALIGN`], les niveaux de mip de deux sprites voisins ne se
/// chevauchent jamais.
fn upload_sprite_mips(
    queue: &wgpu::Queue,
    atlas: &wgpu::Texture,
    x: u32,
    y: u32,
    rgba: &[u8],
    width: u32,
    height: u32,
) {
    let (padded_w, padded_h) = padded_dimensions(width, height);
    let (padded_x, padded_y) = padded_origin(x, y);
    let padded = pad_sprite(rgba, width, height, padded_w, padded_h);
    for (level, (w, h, data)) in sprite_mip_chain(&padded, padded_w, padded_h, MAX_MIP_LEVELS)
        .iter()
        .enumerate()
    {
        let level = level as u32;
        queue.write_texture(
            wgpu::ImageCopyTexture {
                texture: atlas,
                mip_level: level,
                origin: wgpu::Origin3d {
                    x: padded_x >> level,
                    y: padded_y >> level,
                    z: 0,
                },
                aspect: wgpu::TextureAspect::All,
            },
            data,
            wgpu::ImageDataLayout {
                offset: 0,
                bytes_per_row: Some(4 * w),
                rows_per_image: Some(*h),
            },
            wgpu::Extent3d {
                width: *w,
                height: *h,
                depth_or_array_layers: 1,
            },
        );
    }
}

/// Une texture animée de l'atlas : toutes les frames en CPU, l'horloge
/// d'animation et la région atlas (identique pour toutes les frames).
#[derive(Debug, Clone)]
pub struct AnimatedTexture {
    pub name: String,
    /// Région atlas de la frame (même origine pour toutes les frames).
    pub x: u32,
    pub y: u32,
    pub frame_width: u32,
    pub frame_height: u32,
    /// Spritesheet RGBA complète (frames empilées verticalement).
    pub sheet: Vec<u8>,
    /// Indices de frames du spritesheet, dans l'ordre d'animation.
    pub sequence: Vec<u32>,
    /// Durées explicites par frame (ticks), alignées sur `sequence`.
    pub frame_times: Option<Vec<u32>>,
    /// Durée d'une frame en ticks (`frametime` du `.mcmeta`, défaut 1).
    pub frametime: u32,
    /// Position courante dans `sequence`.
    pub current: usize,
    /// Ticks écoulés dans la frame courante (`TextureAtlasSprite.tickCount`).
    pub tick_count: u32,
    /// Fraction de tick accumulée entre deux appels à `advance`.
    pub sub_tick: f32,
}

impl AnimatedTexture {
    /// Construit l'entrée (frame courante = première de la séquence).
    pub fn new(
        name: String,
        x: u32,
        y: u32,
        frame_width: u32,
        frame_height: u32,
        sheet: Vec<u8>,
        sequence: Vec<u32>,
        frame_times: Option<Vec<u32>>,
        frametime: u32,
    ) -> Self {
        Self {
            name,
            x,
            y,
            frame_width,
            frame_height,
            sheet,
            sequence,
            frame_times,
            frametime: frametime.max(1),
            current: 0,
            tick_count: 0,
            sub_tick: 0.0,
        }
    }

    /// Indice de la frame affichée dans le spritesheet.
    pub fn frame_index(&self) -> u32 {
        self.sequence[self.current]
    }

    /// Durée (ticks) de la frame courante : `time` explicite du `.mcmeta` si
    /// fourni, sinon `frametime`.
    pub fn frame_duration(&self) -> u32 {
        self.frame_times
            .as_ref()
            .and_then(|times| times.get(self.current).copied())
            .filter(|&t| t > 0)
            .unwrap_or(self.frametime)
            .max(1)
    }

    /// Avance l'horloge de `elapsed_seconds` (ticks de 50 ms, comme
    /// `TextureAtlasSprite.tick`) et retourne `true` si la frame affichée a
    /// changé — seul cas nécessitant un ré-upload.
    pub fn advance(&mut self, elapsed_seconds: f32) -> bool {
        if self.sequence.len() <= 1 {
            return false;
        }
        // Borné pour éviter une boucle non bornée sur un `dt` aberrant.
        let elapsed = elapsed_seconds.clamp(0.0, 60.0);
        self.sub_tick += elapsed / TICK_SECONDS;
        // `+ 1e-3` : tolérance de la conversion secondes → ticks en f32, pour
        // qu'un dt valant exactement N ticks en avance bien N.
        let mut ticks = (self.sub_tick + 1e-3).floor();
        self.sub_tick = (self.sub_tick - ticks).max(0.0);
        let mut changed = false;
        while ticks >= 1.0 {
            ticks -= 1.0;
            self.tick_count += 1;
            if self.tick_count >= self.frame_duration() {
                self.tick_count = 0;
                self.current = (self.current + 1) % self.sequence.len();
                changed = true;
            }
        }
        changed
    }

    /// Ré-uploade la frame courante (et sa chaîne de mip) dans sa région de
    /// l'atlas. Les gouttières de bord sont régénérées à chaque frame, donc les
    /// sprites animés restent protégés du bleeding aux niveaux de mip.
    pub fn upload_frame(&self, queue: &wgpu::Queue, atlas: &wgpu::Texture) {
        let bytes = frame_slice(&self.sheet, self.frame_width, self.frame_index());
        upload_sprite_mips(
            queue,
            atlas,
            self.x,
            self.y,
            bytes,
            self.frame_width,
            self.frame_height,
        );
    }
}

/// Collecte les PNG d'`assets_root` (hors miroirs plats, panorama du menu titre
/// et `realms/`) avec leur clé d'atlas unique, triés par hauteur de frame
/// décroissante puis par ordre de parcours stable. Sans GPU : testable.
fn collect_texture_files(
    assets_root: &Path,
) -> Result<Vec<(PathBuf, PathBuf, String)>, String> {
    let textures_dir = assets_root.join("minecraft/textures");
    if !textures_dir.exists() {
        return Err(format!(
            "Dossier textures introuvable: {}",
            textures_dir.display()
        ));
    }
    // Collecter TOUS les PNG sous assets/ (minecraft + autres namespaces éventuels)
    let mut entries: Vec<(std::path::PathBuf, std::path::PathBuf, String)> = Vec::new();
    for entry in WalkDir::new(assets_root) {
        let entry = entry.map_err(|e| e.to_string())?;
        let path = entry.path();
        if path.extension().map(|e| e == "png").unwrap_or(false) {
            // Nom unique = chemin relatif à assets/ sans extension, '/' -> '_'
            if let Ok(rel) = path.strip_prefix(assets_root) {
                // **Doublons historiques** : l'extraction du jar recopie les
                // textures en miroir plat (`assets/block/x.png`,
                // `assets/item/x.png`, `assets/particle/x.png`) en plus de
                // `assets/minecraft/textures/block/x.png`. On ne garde que
                // la version namespacée (référencée par le code) — sans quoi
                // ~4 900 PNG saturent l'atlas 4096² et **la plupart des
                // textures (dont la police) ne sont plus chargées**.
                let parts: Vec<String> = rel
                    .components()
                    .map(|c| c.as_os_str().to_string_lossy().to_string())
                    .collect();
                let flat_mirror = parts.len() >= 2
                    && parts[0] != "minecraft"
                    && parts[0] != "realms"
                    && assets_root.join("minecraft/textures").join(rel).exists();
                // `realms/` n'est référencé par aucun code (écrans Realms non
                // implémentés).
                //
                // Les 6 faces du panorama du menu titre sont chargées
                // directement par `render::panorama` (cubemap 512² dédiée) :
                // les garder dans l'atlas gaspillerait 6 × 1024² (45 % de la
                // surface) et empêcherait d'y réserver la gouttière de 8 px
                // nécessaire aux mipmaps sans bleeding.
                let panorama_face = parts.len() >= 6
                    && parts[0] == "minecraft"
                    && parts[1] == "textures"
                    && parts[2] == "gui"
                    && parts[3] == "title"
                    && parts[4] == "background"
                    && parts[5].starts_with("panorama_");
                if flat_mirror || panorama_face || parts.first().is_some_and(|d| d == "realms") {
                    continue;
                }
                let name = if rel
                    .to_string_lossy()
                    .replace('\\', "/")
                    .contains("/entity/shield/")
                {
                    // `textures/entity/shield/base.png` et
                    // `textures/entity/shield_base.png` produiraient la même
                    // clé plate (`minecraft_textures_entity_shield_base`).
                    // Les motifs de bouclier (`Sheets.SHIELD_SHEET`) sont donc
                    // préfixés pour rester distincts de la plaque.
                    let stem = path
                        .file_stem()
                        .map(|s| s.to_string_lossy().to_string())
                        .unwrap_or_default();
                    format!("minecraft_textures_entity_shield_pattern_{stem}")
                } else {
                    rel.to_string_lossy()
                        .replace(".png", "")
                        .replace('\\', "/")
                        .replace('/', "_")
                };
                entries.push((
                    path.to_path_buf(),
                    path.parent().unwrap_or(assets_root).to_path_buf(),
                    name,
                ));
            }
        }
    }

    // Tri par hauteur de frame décroissante → meilleur packing (grandes d'abord)
    entries.sort_by_key(|(p, _, _)| {
        let fh = image::image_dimensions(p)
            .ok()
            .map(|(w, h)| source_frame_size(w, h).1)
            .unwrap_or(16);
        std::cmp::Reverse(fh)
    });
    Ok(entries)
}

/// Atlas de textures dynamique (4096x4096) - charge depuis assets/minecraft/textures/
pub struct DynamicTextureAtlas {
    pub texture: wgpu::Texture,
    pub view: TextureView,
    /// Sampler du monde : `Nearest` en magnification (pixel art net de près) et
    /// `Linear` en minification + mipmaps (trilinéaire) pour éviter le
    /// scintillement au loin. Les gouttières empêchent le bleeding entre sprites.
    pub sampler: Sampler,
    /// Sampler **nearest sans mipmaps** réservé au GUI (menus/HUD) : aucune
    /// régression visuelle possible pour les sprites d'interface.
    pub gui_sampler: Sampler,
    pub size: (u32, u32),
    pub entries: AtlasEntryMap,
    pub bind_group_layout: wgpu::BindGroupLayout,
    pub bind_group: wgpu::BindGroup,
    /// Textures animées (eau, lave, feu, portail…) et leur horloge.
    pub animated: Vec<AnimatedTexture>,
    /// Nombre de niveaux de mip utilisés à l'échantillonnage (1 = niveau 0).
    mip_levels: u32,
    // Placement des textures dans l'atlas.
    packer: RowPacker,
}

impl DynamicTextureAtlas {
    pub fn new(device: &wgpu::Device, queue: &wgpu::Queue, max_size: u32) -> Self {
        let size = (max_size, max_size);

        // Texture atlas vide - 4096x4096 pour tenir toutes les textures Vanilla.
        //
        // **Mipmaps** : 4 niveaux (0..3, réduction 8× max). Chaque sprite est
        // packé avec une gouttière de `MIP_GUTTER` (8 px) où ses pixels de bord
        // sont répétés ; au dernier niveau il reste 1 texel de bord, donc le
        // filtrage trilinéaire ne mélange jamais deux sprites voisins. Les mips
        // sont générés côté CPU par sprite (`upload_sprite_mips`) et ré-uploadés
        // avec la frame courante pour les textures animées.
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("Dynamic Texture Atlas"),
            size: wgpu::Extent3d {
                width: max_size,
                height: max_size,
                depth_or_array_layers: 1,
            },
            mip_level_count: MAX_MIP_LEVELS,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8UnormSrgb,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });

        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());

        let sampler = Self::create_world_sampler(device, MAX_MIP_LEVELS);
        let gui_sampler = Self::create_gui_sampler(device);

        // Bind group layout
        let bind_group_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("Atlas Bind Group Layout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        multisampled: false,
                        view_dimension: wgpu::TextureViewDimension::D2,
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });

        // Bind group initial
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Atlas Bind Group"),
            layout: &bind_group_layout,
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
            view,
            sampler,
            gui_sampler,
            size,
            entries: AtlasEntryMap::default(),
            bind_group_layout,
            bind_group,
            animated: Vec::new(),
            mip_levels: MAX_MIP_LEVELS,
            packer: RowPacker::new(size),
        }
    }

    /// Sampler du monde : `Mag = Nearest`, `Min = Nearest` + mipmaps linéaires,
    /// soit `GL_NEAREST_MIPMAP_LINEAR` (Vanilla `setFilter(blur=false,
    /// mipmap=true)` : 9986/9728). Le `Min = Linear` précédent floutait toute la
    /// scène à distance et créait des lignes aux bords de sprites (grille sur
    /// l'eau).
    fn create_world_sampler(device: &wgpu::Device, levels: u32) -> Sampler {
        device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("Atlas Sampler"),
            address_mode_u: AddressMode::ClampToEdge,
            address_mode_v: AddressMode::ClampToEdge,
            address_mode_w: AddressMode::ClampToEdge,
            mag_filter: FilterMode::Nearest,
            min_filter: FilterMode::Nearest,
            mipmap_filter: if levels > 1 {
                FilterMode::Linear
            } else {
                FilterMode::Nearest
            },
            lod_min_clamp: 0.0,
            lod_max_clamp: levels.saturating_sub(1) as f32,
            ..Default::default()
        })
    }

    /// Sampler du GUI : `Nearest` partout et LOD 0 (aucun mipmap), pour que les
    /// menus/HUD gardent exactement le rendu d'avant.
    fn create_gui_sampler(device: &wgpu::Device) -> Sampler {
        device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("Atlas GUI Sampler"),
            address_mode_u: AddressMode::ClampToEdge,
            address_mode_v: AddressMode::ClampToEdge,
            address_mode_w: AddressMode::ClampToEdge,
            mag_filter: FilterMode::Nearest,
            min_filter: FilterMode::Nearest,
            mipmap_filter: FilterMode::Nearest,
            lod_min_clamp: 0.0,
            lod_max_clamp: 0.0,
            ..Default::default()
        })
    }

    /// Nombre de niveaux de mip échantillonnés (1 = niveau 0 seulement).
    pub fn mip_levels(&self) -> u32 {
        self.mip_levels
    }

    /// Applique `mipmapLevels` (option Vanilla, 0..4) : borne le LOD maximum du
    /// sampler du monde. La chaîne de mip physique reste toujours complète
    /// (4 niveaux) ; `0`/`1` désactive l'échantillonnage des mips.
    ///
    /// Le sampler étant capturé par les bind groups, l'atlas recrée le sien ici.
    /// `Renderer::set_mipmap_levels` recrée également les bind groups du monde
    /// (terrain, items, main) pour que le changement soit effectif.
    pub fn set_mipmap_levels(&mut self, device: &wgpu::Device, levels: u32) -> u32 {
        let levels = mip_levels_for(self.size.0, levels);
        self.mip_levels = levels;
        self.sampler = Self::create_world_sampler(device, levels);
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Atlas Bind Group"),
            layout: &self.bind_group_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&self.view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&self.sampler),
                },
            ],
        });
        self.bind_group = bind_group;
        levels
    }

    /// Charge TOUTES les textures PNG depuis assets/minecraft/textures/ (+ autres namespaces).
    pub fn load_all_textures(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        assets_root: &std::path::Path,
    ) -> Result<usize, String> {
        let entries = collect_texture_files(assets_root)?;

        let mut loaded = 0;
        let mut skipped = 0;
        let debug = std::env::var("MC_STATS").is_ok();
        for (path, _, name) in entries {
            match self.add_texture(device, queue, &name, &path) {
                Ok(_) => loaded += 1,
                Err(e) => {
                    if debug && skipped < 15 {
                        eprintln!("[ATLAS-SKIP] {}: {}", name, e);
                    }
                    skipped += 1;
                }
            }
        }

        self.recreate_bind_group(device)?;
        if std::env::var("MC_STATS").is_ok() {
            let items = self
                .entries
                .keys()
                .filter(|k| k.starts_with("minecraft_textures_item_"))
                .count();
            eprintln!(
                "[ATLAS] {} textures (animées: {}, ignorées: {}, items: {} PNG, registre d'items: {})",
                self.entries.len(),
                self.animated.len(),
                skipped,
                items,
                crate::minecraft_data::item_registry_len()
            );
        }
        Ok(loaded)
    }

    pub fn add_texture(
        &mut self,
        _device: &wgpu::Device,
        queue: &wgpu::Queue,
        name: &str,
        path: &Path,
    ) -> Result<UvRect, String> {
        let sprite = load_sprite(path)?;
        let (width, height) = sprite.frame_size();
        let (x, y) = self.packer.alloc(width, height)?;

        if sprite.is_animated() {
            // Première frame de la séquence d'animation (pas forcément la
            // frame 0 du spritesheet, cf. `fire_0` qui commence à 16).
            upload_sprite_mips(
                queue,
                &self.texture,
                x,
                y,
                sprite.frame_bytes(sprite.sequence[0]),
                width,
                height,
            );
        } else {
            upload_sprite_mips(queue, &self.texture, x, y, &sprite.sheet, width, height);
        }

        // UVs = **contenu uniquement** : la gouttière (répétition des bords)
        // n'est jamais échantillonnée directement, elle ne sert qu'à absorber
        // le filtrage bilinéaire/trilinéaire et les mips.
        let uv = UvRect::new(x, y, width, height, self.size.0, self.size.1);

        self.entries.insert(
            name.to_string(),
            AtlasEntry {
                name: name.to_string(),
                uv,
                width,
                height,
            },
        );

        if sprite.is_animated() {
            let frametime = sprite
                .meta
                .as_ref()
                .map(|m| m.frametime)
                .unwrap_or(DEFAULT_FRAMETIME);
            let frame_times = sprite.meta.as_ref().and_then(|m| m.frame_times.clone());
            self.animated.push(AnimatedTexture::new(
                name.to_string(),
                x,
                y,
                width,
                height,
                sprite.sheet,
                sprite.sequence,
                frame_times,
                frametime,
            ));
        }

        Ok(uv)
    }

    /// Réserve (à la première utilisation) puis met à jour une texture
    /// dynamique dans l'atlas (`MapRenderer.MapInstance.updateTexture` côté
    /// Vanilla) : la région est packée une seule fois, puis seuls ses mips
    /// sont ré-uploadés à chaque mise à jour. Retourne son [`UvRect`].
    pub fn set_dynamic_texture(
        &mut self,
        queue: &wgpu::Queue,
        name: &str,
        width: u32,
        height: u32,
        rgba: &[u8],
    ) -> Result<UvRect, String> {
        if rgba.len() != (width * height * 4) as usize {
            return Err(format!(
                "texture dynamique {name}: {} octets pour {width}×{height}",
                rgba.len()
            ));
        }
        let (x, y, uv) = if let Some(entry) = self.entries.get(name) {
            if entry.width != width || entry.height != height {
                return Err(format!(
                    "texture dynamique {name}: taille {}×{} ≠ {width}×{height}",
                    entry.width, entry.height
                ));
            }
            let x = (entry.uv.u_min * self.size.0 as f32).round() as u32;
            let y = (entry.uv.v_min * self.size.1 as f32).round() as u32;
            (x, y, entry.uv)
        } else {
            let (x, y) = self.packer.alloc(width, height)?;
            let uv = UvRect::new(x, y, width, height, self.size.0, self.size.1);
            self.entries.insert(
                name.to_string(),
                AtlasEntry {
                    name: name.to_string(),
                    uv,
                    width,
                    height,
                },
            );
            (x, y, uv)
        };
        upload_sprite_mips(queue, &self.texture, x, y, rgba, width, height);
        Ok(uv)
    }

    /// Avance toutes les textures animées de `elapsed_seconds` (ticks de
    /// 50 ms, comme `TextureAtlasSprite.tick`) et ne ré-uploade que les régions
    /// dont la frame affichée a changé. Retourne le nombre de régions
    /// ré-uploadées.
    pub fn tick_animated(&mut self, queue: &wgpu::Queue, elapsed_seconds: f32) -> usize {
        let mut uploads = 0;
        for anim in &mut self.animated {
            if anim.advance(elapsed_seconds) {
                anim.upload_frame(queue, &self.texture);
                uploads += 1;
            }
        }
        uploads
    }

    /// Nombre de textures animées chargées (diagnostic/tests).
    pub fn animated_count(&self) -> usize {
        self.animated.len()
    }

    fn recreate_bind_group(&mut self, device: &wgpu::Device) -> Result<(), String> {
        self.view = self
            .texture
            .create_view(&wgpu::TextureViewDescriptor::default());
        self.bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Atlas Bind Group"),
            layout: &self.bind_group_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&self.view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&self.sampler),
                },
            ],
        });
        Ok(())
    }

    pub fn get_uv(&self, name: &str) -> Option<UvRect> {
        self.entries.get(name).map(|e| e.uv)
    }

    pub fn bind_group_layout(&self) -> &wgpu::BindGroupLayout {
        &self.bind_group_layout
    }

    pub fn bind_group(&self) -> &wgpu::BindGroup {
        &self.bind_group
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Chemin d'une texture de `assets/minecraft/textures/` (indépendant du
    /// répertoire courant des tests).
    fn asset(rel: &str) -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("assets/minecraft/textures")
            .join(rel)
    }

    /// Texture animée synthétique pour tester l'horloge sans GPU.
    fn fake_animated(
        frametime: u32,
        sequence_len: usize,
        frame_times: Option<Vec<u32>>,
    ) -> AnimatedTexture {
        let sheet = vec![0u8; 16 * 16 * 4 * sequence_len];
        AnimatedTexture::new(
            "test".into(),
            0,
            0,
            16,
            16,
            sheet,
            (0..sequence_len as u32).collect(),
            frame_times,
            frametime,
        )
    }

    /// Comptage de frames par texture : `hauteur / largeur` du PNG pour les
    /// spritesheets sans liste explicite, taille de la liste sinon.
    #[test]
    fn comptage_frames_par_dimensions_png() {
        // (fichier, frames du spritesheet, longueur de la séquence d'animation)
        let cas: &[(&str, u32, usize)] = &[
            ("block/water_still.png", 32, 32),
            ("block/water_flow.png", 32, 32),
            ("block/lava_still.png", 20, 38),
            ("block/lava_flow.png", 16, 16),
            ("block/fire_0.png", 32, 32),
            ("block/fire_1.png", 32, 32),
            ("block/nether_portal.png", 32, 32),
            ("block/magma.png", 3, 3),
            ("block/prismarine.png", 4, 22),
            ("entity/conduit/wind.png", 11, 11),
            ("particle/vibration.png", 7, 7),
        ];
        for &(file, sheet_frames, sequence_len) in cas {
            let sprite = load_sprite(&asset(file)).unwrap_or_else(|e| panic!("{file}: {e}"));
            assert!(sprite.is_animated(), "{file} devrait être animée");
            assert_eq!(
                sprite.sheet_frames, sheet_frames,
                "{file}: frames spritesheet"
            );
            assert_eq!(
                sprite.sequence.len(),
                sequence_len,
                "{file}: longueur séquence"
            );
            assert_eq!(
                sprite.sheet.len(),
                (sprite.width * sprite.height * 4) as usize,
                "{file}: taille RGBA"
            );
            assert_eq!(
                sprite.frame_size(),
                (sprite.width, sprite.width),
                "{file}: frame carrée"
            );
            for &f in &sprite.sequence {
                assert!(
                    f < sprite.sheet_frames,
                    "{file}: frame {f} hors spritesheet"
                );
            }
        }
    }

    /// **Régression** : une spritesheet verticale **sans** `.mcmeta animation`
    /// n'est pas animée (icône d'accessibilité 32×64 = états normal/survol,
    /// `witch.png` 64×128…) — sinon elle clignote et se fait tronquer à une
    /// frame.
    #[test]
    fn spritesheet_sans_mcmeta_reste_statique() {
        assert!(
            resolve_sequence(2, None).is_empty(),
            "pas de .mcmeta → statique"
        );
        let sprite = load_sprite(&asset("gui/accessibility.png")).expect("accessibility.png");
        assert!(!sprite.is_animated(), "accessibility.png statique");
        assert_eq!(sprite.frame_size(), (32, 64), "texture entière (2 états)");
        let witch = load_sprite(&asset("entity/witch.png")).expect("witch.png");
        assert!(!witch.is_animated(), "witch.png statique");
        assert_eq!(
            witch.frame_size(),
            (witch.width, witch.height),
            "non tronquée"
        );
    }

    /// Avancement selon `frametime` (ticks de 50 ms) : la frame ne change
    /// qu'après `frametime` ticks, et `advance` ne signale un changement que
    /// dans ce cas (donc un ré-upload uniquement à ce moment-là).
    #[test]
    fn avancement_selon_frametime() {
        // frametime = 2 : 1 tick ne suffit pas, 2 ticks avancent.
        let mut anim = fake_animated(2, 4, None);
        assert!(!anim.advance(0.05), "1 tick < frametime 2");
        assert_eq!(anim.current, 0);
        assert!(anim.advance(0.05), "2 ticks = frametime 2");
        assert_eq!((anim.current, anim.tick_count), (1, 0));

        // frametime = 1 : avance à chaque tick (défaut Vanilla).
        let mut anim = fake_animated(1, 3, None);
        assert!(anim.advance(0.05));
        assert_eq!(anim.current, 1);

        // frametime = 300 (prismarine) : 299 ticks sans changement.
        let mut anim = fake_animated(300, 4, None);
        assert!(!anim.advance(299.0 * TICK_SECONDS));
        assert_eq!(anim.current, 0);
        assert!(anim.advance(TICK_SECONDS));

        // Un dt fractionnaire s'accumule : 2 × 0,025 s = 1 tick.
        let mut anim = fake_animated(1, 3, None);
        assert!(!anim.advance(0.025));
        assert!(anim.advance(0.025));

        // Bouclage : 3 ticks sur une séquence de 3 revient à la frame 0.
        let mut anim = fake_animated(1, 3, None);
        assert!(anim.advance(0.15));
        assert_eq!(anim.current, 0);

        // Durée explicite par frame (`time`) prioritaire sur `frametime`.
        let mut anim = fake_animated(1, 3, Some(vec![10, 0, 0]));
        assert!(!anim.advance(9.0 * TICK_SECONDS));
        assert!(
            anim.advance(TICK_SECONDS),
            "time = 10 ticks pour la frame 0"
        );

        // Séquence d'une seule frame : jamais de changement.
        let mut anim = fake_animated(1, 1, None);
        assert!(!anim.advance(1.0));
    }

    /// Liste de frames explicites des `.mcmeta` Vanilla (ordre et valeurs
    /// exacts, y compris les frames répétées/miroir).
    #[test]
    fn liste_de_frames_explicites_mcmeta() {
        // lava_still : 0..19 puis miroir 18..1 (38 entrées, frametime 2).
        let lava = load_sprite(&asset("block/lava_still.png")).unwrap();
        let meta = lava.meta.clone().unwrap();
        assert_eq!(meta.frametime, 2);
        let attendu: Vec<u32> = (0..20).chain((1..19).rev()).collect();
        assert_eq!(meta.frames.as_deref(), Some(attendu.as_slice()));
        assert_eq!(lava.sequence, attendu);

        // fire_0 : séquence 16..31 puis 0..15 (défaut frametime 1).
        let fire = load_sprite(&asset("block/fire_0.png")).unwrap();
        let meta = fire.meta.clone().unwrap();
        assert_eq!(meta.frametime, DEFAULT_FRAMETIME);
        let attendu: Vec<u32> = (16..32).chain(0..16).collect();
        assert_eq!(meta.frames.as_deref(), Some(attendu.as_slice()));

        // prismarine : frametime 300, 22 entrées mêlant les 4 frames.
        let prismarine = load_sprite(&asset("block/prismarine.png")).unwrap();
        let meta = prismarine.meta.clone().unwrap();
        assert_eq!(meta.frametime, 300);
        assert!(meta.interpolate);
        assert_eq!(
            meta.frames.as_deref(),
            Some([0, 1, 0, 2, 0, 3, 0, 1, 2, 1, 3, 1, 0, 2, 1, 2, 3, 2, 0, 3, 1, 3].as_slice())
        );

        // magma : frames [0,1,2], frametime 8, interpolate.
        let magma = load_sprite(&asset("block/magma.png")).unwrap();
        let meta = magma.meta.clone().unwrap();
        assert_eq!((meta.frametime, meta.interpolate), (8, true));
        assert_eq!(meta.frames.as_deref(), Some([0, 1, 2].as_slice()));

        // water_still : frametime 2 sans liste ; water_flow : animation vide
        // → défaut frametime 1, toutes les frames.
        let still = load_sprite(&asset("block/water_still.png")).unwrap();
        assert_eq!(still.meta.as_ref().unwrap().frametime, 2);
        assert!(still.meta.as_ref().unwrap().frames.is_none());
        let flow = load_sprite(&asset("block/water_flow.png")).unwrap();
        assert_eq!(flow.meta.as_ref().unwrap().frametime, DEFAULT_FRAMETIME);
        assert!(flow.meta.as_ref().unwrap().frames.is_none());
    }

    /// Parse du format `.mcmeta` : objets `{"index", "time"}`, `frametime`,
    /// `interpolate`, et absence de section `animation`.
    #[test]
    fn parse_mcmeta_format_vanilla() {
        let meta = parse_animation_meta(r#"{"animation": {"frametime": 4, "interpolate": true}}"#)
            .unwrap();
        assert_eq!((meta.frametime, meta.interpolate), (4, true));
        assert!(meta.frames.is_none() && meta.frame_times.is_none());

        // `animation: {}` → défauts Vanilla.
        let meta = parse_animation_meta(r#"{"animation": {}}"#).unwrap();
        assert_eq!(meta, AnimationMeta::default());

        // Frames sous forme d'objets (format Vanilla `{"index", "time"}`).
        let meta = parse_animation_meta(
            r#"{"animation": {"frames": [{"index": 2, "time": 10}, {"index": 0}]}}"#,
        )
        .unwrap();
        assert_eq!(meta.frames.as_deref(), Some([2, 0].as_slice()));
        assert_eq!(meta.frame_times.as_deref(), Some([10, 0].as_slice()));

        // `.mcmeta` sans animation (villager/texture) ou JSON invalide.
        assert!(parse_animation_meta(r#"{"villager": {"hat": "x"}}"#).is_none());
        assert!(parse_animation_meta(r#"{"texture": {"blur": true}}"#).is_none());
        assert!(parse_animation_meta("pas du json").is_none());
    }

    /// Une séquence explicite invalide (indice hors spritesheet) retombe sur
    /// toutes les frames ; une texture non multiple de la largeur reste statique.
    #[test]
    fn sequence_invalide_retombe_sur_defaut() {
        let hors_limites = AnimationMeta {
            frames: Some(vec![0, 5]),
            ..Default::default()
        };
        assert_eq!(resolve_sequence(4, Some(&hors_limites)), vec![0, 1, 2, 3]);

        let valide = AnimationMeta {
            frames: Some(vec![3, 1]),
            ..Default::default()
        };
        assert_eq!(resolve_sequence(4, Some(&valide)), vec![3, 1]);

        // Une seule frame de spritesheet : pas d'animation.
        assert!(resolve_sequence(1, None).is_empty());
        assert!(resolve_sequence(1, Some(&valide)).is_empty());
    }

    /// Textures statiques : PNG simple, et `.mcmeta` non-animation (villager).
    #[test]
    fn textures_statiques_non_animees() {
        let stone = load_sprite(&asset("block/stone.png")).unwrap();
        assert!(!stone.is_animated());
        assert_eq!(stone.frame_size(), (16, 16));

        let butcher = load_sprite(&asset("entity/villager/profession/butcher.png")).unwrap();
        assert!(butcher.meta.is_none(), "mcmeta villager sans animation");
        assert!(!butcher.is_animated());
        assert_eq!(butcher.frame_size(), (64, 64));
    }

    /// Row packing : les régions restent dans l'atlas, erreur quand il est
    /// plein (aucun débordement). Chaque sprite réserve sa gouttière.
    #[test]
    fn pas_de_debordement_atlas() {
        // Un sprite 16×16 occupe 32×32 (8 px de gouttière de chaque côté) :
        // 2 par ligne dans un atlas 64×64, contenu à (8, 8), (40, 8)…
        let mut packer = RowPacker::new((64, 64));
        assert_eq!(packer.alloc(16, 16).unwrap(), (MIP_GUTTER, MIP_GUTTER));
        assert_eq!(packer.alloc(16, 16).unwrap(), (MIP_GUTTER + 32, MIP_GUTTER));
        assert_eq!(packer.alloc(16, 16).unwrap(), (MIP_GUTTER, MIP_GUTTER + 32));
        assert_eq!(
            packer.alloc(16, 16).unwrap(),
            (MIP_GUTTER + 32, MIP_GUTTER + 32)
        );
        assert!(packer.alloc(16, 16).is_err(), "atlas plein");

        // Texture dont la région padded dépasse l'atlas.
        let mut packer = RowPacker::new((16, 16));
        assert!(packer.alloc(32, 32).is_err());
        assert!(packer.alloc(32, 4).is_err());
        assert!(packer.alloc(4, 32).is_err());

        // Les régions padded (contenu + gouttière) ne dépassent jamais les bords.
        let mut packer = RowPacker::new((64, 48));
        let mut rects = Vec::new();
        while let Ok((x, y)) = packer.alloc(16, 12) {
            rects.push((x, y));
        }
        assert!(!rects.is_empty());
        let (padded_w, padded_h) = padded_dimensions(16, 12);
        for (x, y) in rects {
            let (px, py) = padded_origin(x, y);
            assert!(
                px + padded_w <= 64 && py + padded_h <= 48,
                "région padded ({px},{py}) hors atlas"
            );
            assert!(
                x >= MIP_GUTTER && y >= MIP_GUTTER,
                "le contenu doit être décalé par la gouttière"
            );
        }
    }

    /// Les UVs décrivent le **contenu** uniquement : la gouttière n'est jamais
    /// incluse (ni à gauche/haut, ni à droite/bas).
    #[test]
    fn uv_excluent_les_gouttieres() {
        let (w, h) = (16u32, 16u32);
        let mut packer = RowPacker::new((64, 64));
        let (x, y) = packer.alloc(w, h).unwrap();
        let uv = UvRect::new(x, y, w, h, 64, 64);

        // Bornes UV -> texels : exactement la région de contenu.
        assert_eq!((uv.u_min * 64.0).round() as u32, x);
        assert_eq!((uv.v_min * 64.0).round() as u32, y);
        assert_eq!((uv.u_max * 64.0).round() as u32, x + w);
        assert_eq!((uv.v_max * 64.0).round() as u32, y + h);

        // Et surtout : la gouttière droite/bas est exclue.
        let (padded_w, padded_h) = padded_dimensions(w, h);
        assert_eq!((uv.u_max * 64.0).round() as u32, x + w);
        assert!((uv.u_max * 64.0) < (x + w + MIP_GUTTER) as f32);
        let (px, py) = padded_origin(x, y);
        assert_eq!((px, py), (0, 0));
        assert_eq!((padded_w, padded_h), (32, 32));
        assert_eq!((x, y), (MIP_GUTTER, MIP_GUTTER));
    }

    /// Nombre de niveaux de mip : plafonné à 4, au moins 1, et jamais plus que
    /// la taille de la texture ne le permet.
    #[test]
    fn nombre_de_niveaux_de_mip() {
        assert_eq!(MAX_MIP_LEVELS, 4);
        assert_eq!(mip_levels_for(4096, 4), 4);
        assert_eq!(mip_levels_for(4096, 0), 1);
        assert_eq!(mip_levels_for(4096, 2), 2);
        assert_eq!(mip_levels_for(4096, 99), 4);
        // Une texture de 2 px ne peut fournir que 2 niveaux (2×2, 1×1).
        assert_eq!(mip_levels_for(2, 4), 2);
        assert_eq!(mip_levels_for(1, 4), 1);

        // Chaîne d'un sprite 16×16 : padded 32×32 -> 32, 16, 8, 4.
        let padded = vec![0u8; 32 * 32 * 4];
        let chain = sprite_mip_chain(&padded, 32, 32, MAX_MIP_LEVELS);
        let dims: Vec<(u32, u32)> = chain.iter().map(|(w, h, _)| (*w, *h)).collect();
        assert_eq!(dims, vec![(32, 32), (16, 16), (8, 8), (4, 4)]);
        // Chaque niveau a la taille RGBA attendue.
        for (w, h, data) in chain {
            assert_eq!(data.len(), (w * h * 4) as usize);
        }
    }

    /// La gouttière répète les pixels de bord du sprite (edge repeat), y compris
    /// dans les colonnes ajoutées par l'alignement.
    #[test]
    fn gouttieres_repetent_les_bords() {
        // Sprite 4×4 dont chaque pixel a une valeur distincte.
        let (w, h) = (4u32, 4u32);
        let mut rgba = Vec::new();
        for y in 0..h {
            for x in 0..w {
                rgba.extend_from_slice(&[x as u8, y as u8, 7, 255]);
            }
        }
        let (pw, ph) = padded_dimensions(w, h);
        assert_eq!((pw, ph), (24, 24));
        let padded = pad_sprite(&rgba, w, h, pw, ph);
        let px = |x: u32, y: u32| -> [u8; 4] {
            let i = ((y * pw + x) * 4) as usize;
            [padded[i], padded[i + 1], padded[i + 2], padded[i + 3]]
        };

        // Coin haut-gauche = pixel (0,0) ; toute la gouttière gauche répète la
        // colonne 0, toute la gouttière haute répète la ligne 0.
        for y in 0..ph {
            for x in 0..MIP_GUTTER {
                let sx = 0;
                let sy = (y as i64 - MIP_GUTTER as i64).clamp(0, h as i64 - 1) as u32;
                assert_eq!(px(x, y), [sx as u8, sy as u8, 7, 255]);
            }
        }
        for x in 0..pw {
            for y in 0..MIP_GUTTER {
                let sy = 0;
                let sx = (x as i64 - MIP_GUTTER as i64).clamp(0, w as i64 - 1) as u32;
                assert_eq!(px(x, y), [sx as u8, sy as u8, 7, 255]);
            }
        }
        // Bord droit/bas : dernière colonne/ligne du contenu.
        for y in 0..ph {
            let sy = (y as i64 - MIP_GUTTER as i64).clamp(0, h as i64 - 1) as u32;
            assert_eq!(px(pw - 1, y), [(w - 1) as u8, sy as u8, 7, 255]);
        }
    }

    /// **Mips Vanilla (`MipmapGenerator` 1.20.1)** : un sprite avec pixel
    /// transparent utilise `alphaBlend` (moyenne gamma divisée par 4, seuil
    /// alpha 96, canaux assombris près des cutouts) ; un sprite opaque utilise
    /// `gammaBlend`. Valeurs de référence calculées depuis la formule Java.
    #[test]
    fn mips_vanilla_alpha_blend_et_gamma_blend() {
        // 2×2 avec deux pixels opaques (rouge, bleu) et deux transparents.
        let transparent = [
            255, 0, 0, 255, // (0,0)
            0, 0, 255, 255, // (1,0)
            0, 0, 0, 0, // (0,1)
            0, 0, 0, 0, // (1,1)
        ];
        assert_eq!(
            downsample_mip(&transparent, 2, 2),
            vec![135, 0, 135, 186],
            "alphaBlend : canaux gamma /4 et alpha 186"
        );
        // Un seul pixel opaque : les canaux restent atténués (÷4 avant gamma),
        // l'alpha reste > 0 (135 > seuil 96).
        let one = [
            255, 0, 0, 255, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
        ];
        assert_eq!(downsample_mip(&one, 2, 2), vec![135, 0, 0, 135]);
        // Alpha résultant < 96 → ramené à 0 (ALPHA_CUTOUT_CUTOFF).
        let cutoff = [
            255, 0, 0, 64, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
        ];
        assert_eq!(
            downsample_mip(&cutoff, 2, 2)[3],
            0,
            "alpha sous 96 coupé à 0"
        );
        // Sprite entièrement opaque : gammaBlend, alpha 255 conservé.
        let opaque = [
            255, 0, 0, 255, 0, 0, 255, 255, 0, 0, 0, 255, 255, 255, 255, 255,
        ];
        assert_eq!(downsample_mip(&opaque, 2, 2), vec![186, 135, 186, 255]);
        // Le drapeau transparent est figé au niveau 0 pour toute la chaîne.
        let (pw, ph) = padded_dimensions(2, 2);
        let padded = pad_sprite(&one, 2, 2, pw, ph);
        let chain = sprite_mip_chain(&padded, pw, ph, MAX_MIP_LEVELS);
        for (_, _, data) in chain.iter().skip(1) {
            assert!(data.chunks_exact(4).any(|p| p[3] == 0));
        }
    }

    /// **Non-bleeding** : un damier rouge/bleu voisin d'un sprite vert uni ne
    /// contient aucune trace de vert à aucun niveau de mip (la gouttière absorbe
    /// le filtrage). Vérifie aussi que le voisin reste entièrement vert.
    #[test]
    fn damier_sans_bleeding_aux_mips() {
        const ATLAS: u32 = 256;
        let (w, h) = (8u32, 8u32);

        // Damier 1 px rouge/bleu.
        let mut checker = Vec::with_capacity((w * h * 4) as usize);
        for y in 0..h {
            for x in 0..w {
                if (x + y) % 2 == 0 {
                    checker.extend_from_slice(&[255, 0, 0, 255]);
                } else {
                    checker.extend_from_slice(&[0, 0, 255, 255]);
                }
            }
        }
        let green = vec![0u8, 255, 0, 255].repeat((w * h) as usize);

        let mut packer = RowPacker::new((ATLAS, ATLAS));
        let (cx, cy) = packer.alloc(w, h).unwrap();
        let (gx, gy) = packer.alloc(w, h).unwrap();
        assert!(gx > cx, "sprites côte à côte");

        // Compose chaque niveau de mip de l'atlas comme le fait l'upload GPU.
        let chain_c = {
            let (pw, ph) = padded_dimensions(w, h);
            let padded = pad_sprite(&checker, w, h, pw, ph);
            sprite_mip_chain(&padded, pw, ph, MAX_MIP_LEVELS)
        };
        let chain_g = {
            let (pw, ph) = padded_dimensions(w, h);
            let padded = pad_sprite(&green, w, h, pw, ph);
            sprite_mip_chain(&padded, pw, ph, MAX_MIP_LEVELS)
        };

        for level in 0..MAX_MIP_LEVELS {
            let size = ATLAS >> level;
            let mut atlas = vec![0u8; (size * size * 4) as usize];
            let blit = |atlas: &mut Vec<u8>, origin: (u32, u32), src: &(u32, u32, Vec<u8>)| {
                let (sw, sh, data) = src;
                for y in 0..*sh {
                    let dst = (((origin.1 >> level) + y) * size + (origin.0 >> level)) as usize * 4;
                    let src_i = (y * sw) as usize * 4;
                    atlas[dst..dst + (*sw as usize * 4)]
                        .copy_from_slice(&data[src_i..src_i + *sw as usize * 4]);
                }
            };
            blit(&mut atlas, padded_origin(cx, cy), &chain_c[level as usize]);
            blit(&mut atlas, padded_origin(gx, gy), &chain_g[level as usize]);

            // Région padded du damier : uniquement des mélanges rouge/bleu
            // (canal vert nul), jamais de vert du voisin.
            let (pw, ph) = padded_dimensions(w, h);
            let (px, py) = padded_origin(cx, cy);
            for y in 0..(ph >> level) {
                for x in 0..(pw >> level) {
                    let i = (((py >> level) + y) * size + (px >> level) + x) as usize * 4;
                    assert_eq!(
                        atlas[i + 1],
                        0,
                        "niveau {level}: vert (bleeding) en ({x},{y})"
                    );
                    assert_eq!(atlas[i + 3], 255, "niveau {level}: alpha du damier");
                    assert!(atlas[i] > 0 || atlas[i + 2] > 0);
                }
            }
            // Région padded du voisin : uniquement vert.
            let (gpx, gpy) = padded_origin(gx, gy);
            for y in 0..(ph >> level) {
                for x in 0..(pw >> level) {
                    let i = (((gpy >> level) + y) * size + (gpx >> level) + x) as usize * 4;
                    assert_eq!(
                        (atlas[i], atlas[i + 1], atlas[i + 2]),
                        (0, 255, 0),
                        "niveau {level}: voisin altéré en ({x},{y})"
                    );
                }
            }
        }
    }

    /// **Capacité de l'atlas** : avec la gouttière de 8 px et l'alignement des
    /// régions (nécessaires aux mips sans bleeding), toutes les textures
    /// namespacées — hors faces du panorama, chargées par `render::panorama` —
    /// tiennent dans l'atlas 4096². Verrouille la marge restante (~750 px).
    #[test]
    fn atlas_4096_avec_gouttieres_contient_toutes_les_textures() {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("assets");
        let mut packer = RowPacker::new((4096, 4096));
        let mut sprites: Vec<(u32, u32)> = Vec::new();
        for entry in WalkDir::new(&root).into_iter().filter_map(|e| e.ok()) {
            let path = entry.path();
            if !path.extension().is_some_and(|e| e == "png") {
                continue;
            }
            let Ok(rel) = path.strip_prefix(&root) else {
                continue;
            };
            let parts: Vec<String> = rel
                .components()
                .map(|c| c.as_os_str().to_string_lossy().into_owned())
                .collect();
            let flat_mirror = parts.len() >= 2
                && parts[0] != "minecraft"
                && parts[0] != "realms"
                && root.join("minecraft/textures").join(rel).exists();
            let panorama = parts.len() >= 6
                && parts[0] == "minecraft"
                && parts[1] == "textures"
                && parts[2] == "gui"
                && parts[3] == "title"
                && parts[4] == "background"
                && parts[5].starts_with("panorama_");
            if flat_mirror || panorama || parts.first().is_some_and(|d| d == "realms") {
                continue;
            }
            let Ok((w, h)) = image::image_dimensions(path) else {
                continue;
            };
            // Une spritesheet `.mcmeta animation` ne réserve qu'une frame carrée.
            let (w, h) = if read_mcmeta(path).is_some() {
                (w, w)
            } else {
                (w, h)
            };
            if w == 0 || h == 0 {
                continue;
            }
            sprites.push((w, h));
        }
        // Même tri que `load_all_textures` : hauteur de frame décroissante.
        sprites.sort_by_key(|&(w, h)| std::cmp::Reverse(source_frame_size(w, h).1));
        for (w, h) in &sprites {
            let allocated = packer.alloc(*w, *h);
            assert!(
                allocated.is_ok(),
                "atlas 4096² plein pour {w}×{h}: {:?}",
                allocated.err()
            );
        }
        let total = sprites.len();
        assert!(
            total >= 2400,
            "seulement {total} textures namespacées trouvées"
        );
    }

    /// Toutes les animations déclarées dans les `.mcmeta` des assets sont
    /// cohérentes : détectées, indices de frames valides, hauteur multiple de
    /// la largeur. La liste prioritaire (eau, lave, feu, portail, magma,
    /// prismarine) en fait partie.
    #[test]
    fn toutes_les_animations_des_assets_sont_coherentes() {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("assets");
        let mut noms = std::collections::HashSet::new();
        let mut total = 0usize;
        for entry in WalkDir::new(&root).into_iter().filter_map(|e| e.ok()) {
            let path = entry.path();
            let Some(path_str) = path.to_str() else {
                continue;
            };
            let Some(png_str) = path_str.strip_suffix(".mcmeta") else {
                continue;
            };
            let png = PathBuf::from(png_str);
            if !png.exists() || read_mcmeta(&png).is_none() {
                continue;
            }
            let sprite = load_sprite(&png).unwrap_or_else(|e| panic!("{}: {e}", png.display()));
            assert!(
                sprite.is_animated(),
                "{}: animation non détectée",
                png.display()
            );
            assert_eq!(
                sprite.height % sprite.width,
                0,
                "{}: hauteur non multiple de la largeur",
                png.display()
            );
            for &f in &sprite.sequence {
                assert!(
                    f < sprite.sheet_frames,
                    "{}: frame {f} >= {}",
                    png.display(),
                    sprite.sheet_frames
                );
            }
            total += 1;
            noms.insert(png.file_name().unwrap().to_string_lossy().into_owned());
        }
        assert!(
            total >= 40,
            "seulement {total} textures animées dans les assets"
        );
        for prioritaire in [
            "water_still.png",
            "water_flow.png",
            "lava_still.png",
            "lava_flow.png",
            "fire_0.png",
            "fire_1.png",
            "nether_portal.png",
            "magma.png",
            "prismarine.png",
        ] {
            assert!(
                noms.contains(prioritaire),
                "{prioritaire} devrait être animée"
            );
        }
    }

    /// **Feu de camp** (« texture qui bouge, noire et carrée ») :
    /// - le PNG `campfire_fire.png` est une spritesheet 16×128 de 8 frames
    ///   colorées (aucune frame noire) ;
    /// - le modèle `block/campfire` référence cette texture avec un UV plein
    ///   cadre (16×16) sur ses deux plans ;
    /// - la couche de rendu du bloc est `cutout` : sans le test d'alpha, les
    ///   texels transparents du plan de flammes s'affichent en carré noir
    ///   (`ItemBlockRenderTypes.java:230-231`).
    #[test]
    fn campfire_fire_animee_cutout_et_couleurs() {
        let sprite = load_sprite(&asset("block/campfire_fire.png")).expect("campfire_fire.png");
        assert!(sprite.is_animated(), "campfire_fire animée");
        assert_eq!(
            (sprite.width, sprite.height, sprite.sheet_frames),
            (16, 128, 8),
            "8 frames de 16×16"
        );
        assert_eq!(sprite.frame_size(), (16, 16));
        assert_eq!(sprite.sequence, (0..8).collect::<Vec<u32>>());
        for &frame in &sprite.sequence {
            let bytes = sprite.frame_bytes(frame);
            let mut sum = [0u64; 3];
            let mut opaque = 0u64;
            for px in bytes.chunks_exact(4) {
                if px[3] > 25 {
                    sum[0] += u64::from(px[0]);
                    sum[1] += u64::from(px[1]);
                    sum[2] += u64::from(px[2]);
                    opaque += 1;
                }
            }
            assert!(opaque > 0, "frame {frame} sans pixel opaque");
            let (r, g, b) = (sum[0] / opaque, sum[1] / opaque, sum[2] / opaque);
            assert!(
                r > 100 && r > g && g >= b,
                "frame {frame} non colorée (r={r}, g={g}, b={b})"
            );
        }

        let model = crate::world::block_model::load_block_model("minecraft:block/campfire")
            .expect("modèle block/campfire");
        let flames: Vec<_> = model
            .boxes
            .iter()
            .flat_map(|b| b.faces.iter())
            .filter(|f| f.texture == "minecraft_textures_block_campfire_fire")
            .collect();
        assert_eq!(flames.len(), 4, "2 plans × 2 faces");
        for face in flames {
            assert_eq!(face.uv, [0.0, 0.0, 16.0, 16.0], "UV plein cadre 16×16");
        }

        assert!(crate::minecraft_data::init(), "registre de blocs requis");
        for name in ["campfire", "soul_campfire"] {
            let id = crate::minecraft_data::id_by_name(name).unwrap_or_else(|| panic!("{name}"));
            assert_eq!(
                crate::world::mesher::render_layer(id),
                crate::registry::RenderLayer::Cutout,
                "{name} doit être en cutout (alpha discard)"
            );
        }
    }

    /// Toutes les textures référencées par les modèles JSON des blocs existent
    /// dans l'atlas (mêmes clés que `load_all_textures`) : une clé absente fait
    /// retomber la face sur le rectangle (0,0,16,16) — un carré noir/invisible
    /// pour « beaucoup de blocs ».
    #[test]
    fn textures_des_modeles_de_bloc_presentes_dans_atlas() {
        assert!(crate::minecraft_data::init(), "registre de blocs requis");
        let assets = std::path::Path::new("./assets");
        // Mêmes règles de nommage/skip que `DynamicTextureAtlas::load_all_textures`.
        let mut keys = std::collections::HashSet::new();
        for entry in WalkDir::new(assets).into_iter().filter_map(|e| e.ok()) {
            let path = entry.path();
            if !path.extension().is_some_and(|e| e == "png") {
                continue;
            }
            let Ok(rel) = path.strip_prefix(assets) else {
                continue;
            };
            let parts: Vec<String> = rel
                .components()
                .map(|c| c.as_os_str().to_string_lossy().into_owned())
                .collect();
            let flat_mirror = parts.len() >= 2
                && parts[0] != "minecraft"
                && parts[0] != "realms"
                && assets.join("minecraft/textures").join(rel).exists();
            let panorama = parts.len() >= 6
                && parts[0] == "minecraft"
                && parts[1] == "textures"
                && parts[2] == "gui"
                && parts[3] == "title"
                && parts[4] == "background"
                && parts[5].starts_with("panorama_");
            if flat_mirror || panorama || parts.first().is_some_and(|d| d == "realms") {
                continue;
            }
            keys.insert(
                rel.to_string_lossy()
                    .replace(".png", "")
                    .replace('\\', "/")
                    .replace('/', "_"),
            );
        }
        let mut missing = Vec::new();
        for id in 0..crate::minecraft_data::block_count() as u16 {
            let Some(block) = crate::minecraft_data::block_by_id(id) else {
                continue;
            };
            let Some(model_name) = crate::world::block_model::default_model(&block.name) else {
                continue;
            };
            let Some(model) = crate::world::block_model::load_block_model(&model_name) else {
                continue;
            };
            for face in model.boxes.iter().flat_map(|b| b.faces.iter()) {
                if !keys.contains(&face.texture) && missing.len() < 40 {
                    missing.push(format!("{} → {}", block.name, face.texture));
                }
            }
        }
        assert!(
            missing.is_empty(),
            "textures de modèles absentes de l'atlas : {missing:#?}"
        );
    }
    /// **Kelp animé** : `block/kelp.png` et `block/kelp_plant.png` sont des
    /// spritesheets verticales 16×320 (20 frames 16×16) avec `.mcmeta`
    /// `frametime: 2`. La région réservée dans l'atlas doit être une frame
    /// 16×16 (pas 16×320), la séquence 0..20, et l'horloge avancer d'une frame
    /// tous les 2 ticks (50 ms).
    #[test]
    fn kelp_et_kelp_plant_animes_20_frames_16x16() {
        for (file, name) in [
            ("block/kelp.png", "kelp"),
            ("block/kelp_plant.png", "kelp_plant"),
        ] {
            let sprite = load_sprite(&asset(file)).unwrap_or_else(|e| panic!("{file}: {e}"));
            assert!(sprite.is_animated(), "{name} doit être animée");
            assert_eq!(
                (sprite.width, sprite.height, sprite.sheet_frames),
                (16, 320, 20),
                "{name}: spritesheet 16×320 = 20 frames"
            );
            assert_eq!(sprite.frame_size(), (16, 16), "{name}: une frame 16×16");
            assert_eq!(
                sprite.frame_bytes(0).len(),
                16 * 16 * 4,
                "{name}: bytes de frame = 16×16 RGBA"
            );
            assert_eq!(
                sprite.sequence,
                (0..20).collect::<Vec<u32>>(),
                "{name}: séquence 0..20"
            );
            let meta = sprite.meta.as_ref().expect("mcmeta animation");
            assert_eq!(meta.frametime, 2, "{name}: frametime 2");

            let mut anim = AnimatedTexture::new(
                format!("minecraft_textures_block_{name}"),
                0,
                0,
                16,
                16,
                sprite.sheet.clone(),
                sprite.sequence.clone(),
                meta.frame_times.clone(),
                meta.frametime,
            );
            // Frametime 2 : 1 tick ne change rien, 2 ticks avancent d'une frame.
            assert!(!anim.advance(0.05), "{name}: 1 tick < frametime 2");
            assert_eq!(anim.frame_index(), 0);
            assert!(anim.advance(0.05), "{name}: 2 ticks = frametime 2");
            assert_eq!(anim.current, 1, "{name}: frame suivante");
            assert_eq!(anim.frame_index(), 1);
        }

        // Modèle `block/kelp` : croix avec UV plein cadre 16×16 (une frame).
        for (model_name, tex) in [
            ("minecraft:block/kelp", "minecraft_textures_block_kelp"),
            (
                "minecraft:block/kelp_plant",
                "minecraft_textures_block_kelp_plant",
            ),
        ] {
            let model = crate::world::block_model::load_block_model(model_name)
                .unwrap_or_else(|| panic!("{model_name}"));
            let faces: Vec<_> = model
                .boxes
                .iter()
                .flat_map(|b| b.faces.iter())
                .filter(|f| f.texture == tex)
                .collect();
            assert_eq!(faces.len(), 4, "{model_name}: 2 plans × 2 faces");
            assert!(
                faces.iter().all(|f| f.uv == [0.0, 0.0, 16.0, 16.0]),
                "{model_name}: UV 16×16 (frame unique)"
            );
        }
    }

    /// **Item kelp** : `textures/item/kelp.png` (16×16 statique) et
    /// `textures/block/kelp.png` produisent des clés d'atlas distinctes ; les
    /// miroirs plats `assets/item/kelp.png` / `assets/block/kelp.png` sont
    /// ignorés et ne peuvent pas écraser la texture d'item.
    #[test]
    fn item_et_bloc_kelp_presents_dans_atlas_sans_collision() {
        let assets = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("assets");
        let entries = collect_texture_files(&assets).expect("collecte des PNG d'assets");
        let names: std::collections::HashSet<&str> =
            entries.iter().map(|(_, _, name)| name.as_str()).collect();
        assert!(
            names.contains("minecraft_textures_item_kelp"),
            "l'icône d'item kelp doit être chargée dans l'atlas"
        );
        assert!(names.contains("minecraft_textures_block_kelp"));
        assert!(names.contains("minecraft_textures_block_kelp_plant"));
        assert!(
            !names.contains("item_kelp") && !names.contains("block_kelp"),
            "les miroirs plats doivent être ignorés (anti-doublons)"
        );
        let item = load_sprite(&asset("item/kelp.png")).expect("item/kelp.png");
        assert!(!item.is_animated(), "item/kelp.png statique");
        assert_eq!(item.frame_size(), (16, 16));
    }

}
