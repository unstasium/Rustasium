// render/gui/text.rs - Police bitmap Minecraft : glyphes, texte et largeurs
use super::GuiRenderer;
use std::collections::HashMap;
use std::hash::BuildHasherDefault;
use crate::world::world::ChunkHasher;

/// Table `char -> glyphe` de la police bitmap (consultée par caractère et par
/// frame pour le GUI et les panneaux) à hachage rapide.
pub type GlyphMap = HashMap<char, FontGlyph, BuildHasherDefault<ChunkHasher>>;

/// Calcule les largeurs réelles des glyphes depuis assets/minecraft/textures/font/ascii.png
pub(super) fn compute_font_widths() -> [f32; 256] {
    compute_font_widths_from("assets/minecraft/textures/font/ascii.png")
}

/// Police `minecraft:alt` (SGA) : même grille 16×16 que `ascii.png`, glyphes
/// dans `assets/minecraft/textures/font/ascii_sga.png` (`font/alt.json`).
pub(super) fn compute_sga_font_widths() -> [f32; 256] {
    compute_font_widths_from("assets/minecraft/textures/font/ascii_sga.png")
}

/// Avance de chaque glyphe (largeur d'encre + 1, comme `BitmapProvider`).
fn compute_font_widths_from(path: &str) -> [f32; 256] {
    let mut widths = [5.0f32; 256];
    if let Ok(img) = image::open(path) {
        let img = img.to_rgba8();
        let (w, h) = img.dimensions();
        if w == 128 && h == 128 {
            for code in 0..256u32 {
                let cx = (code % 16) * 8;
                let cy = (code / 16) * 8;
                let mut right: i32 = -1;
                for y in 0..8u32 {
                    for x in 0..8u32 {
                        if img.get_pixel(cx + x, cy + y)[3] > 8 {
                            right = right.max(x as i32);
                        }
                    }
                }
                // largeur d'ink + 1 (espacement) ; min 1 pour les glyphes vides
                widths[code as usize] = if right < 0 { 0.0 } else { right as f32 + 1.0 };
            }
        }
    }
    widths[32] = 3.0; // espace (avance 4)
    widths
}

/// Couleur commune
pub const WHITE: [f32; 4] = [1.0, 1.0, 1.0, 1.0];

/// Régions d'atlas des trois planches bitmap de la police par défaut 1.20.1
/// (`font/default.json` → `include/default.json`).
pub(super) const REGION_NONLATIN: &str = "minecraft_textures_font_nonlatin_european";
pub(super) const REGION_ACCENTED: &str = "minecraft_textures_font_accented";
pub(super) const REGION_ASCII: &str = "minecraft_textures_font_ascii";

/// Un glyphe de la police bitmap par défaut (équivalent de `BitmapProvider.Glyph`).
#[derive(Clone, Copy, Debug)]
pub struct FontGlyph {
    /// Région d'atlas contenant la planche (`""` pour un espace sans glyphe).
    pub region: &'static str,
    /// Cellule source [x, y, largeur, hauteur] en pixels de la planche.
    pub src: [f32; 4],
    /// Taille dessinée [largeur, hauteur] en pixels GUI (`pixelWidth * f`).
    pub size: [f32; 2],
    /// Décalage vertical en pixels GUI (`7 − ascent`, comme `BakedGlyph`).
    pub y_offset: f32,
    /// Avance en pixels GUI (`(int)(0.5 + inkWidth * f) + 1`).
    pub advance: f32,
    /// Dimensions de la planche source en pixels (`ascii.png` : 128×128) :
    /// sert à convertir [`Self::src`] en UV relatives à la région d'atlas.
    pub tex_size: [f32; 2],
}

impl FontGlyph {
    /// Glyphe de repli `?` (cellule ASCII 0x3F de `ascii.png`).
    fn fallback() -> Self {
        Self {
            region: REGION_ASCII,
            src: [(b'?' as u32 % 16 * 8) as f32, (b'?' as u32 / 16 * 8) as f32, 8.0, 8.0],
            size: [8.0, 8.0],
            y_offset: 0.0,
            advance: 6.0,
            tex_size: [128.0, 128.0],
        }
    }
}

/// Planche ASCII seule (repli hors installation avec `assets/`).
fn default_ascii_glyphs() -> GlyphMap {
    let widths = compute_font_widths();
    let mut glyphs: GlyphMap = GlyphMap::default();
    for code in 0x20u32..=0x7Eu32 {
        let ch = char::from_u32(code).unwrap();
        glyphs.insert(
            ch,
            FontGlyph {
                region: REGION_ASCII,
                src: [
                    (code % 16 * 8) as f32,
                    (code / 16 * 8) as f32,
                    8.0,
                    8.0,
                ],
                size: [8.0, 8.0],
                y_offset: 0.0,
                advance: widths[code as usize].max(1.0) + 1.0,
                tex_size: [128.0, 128.0],
            },
        );
    }
    glyphs
}

/// Résout un fichier `minecraft:font/x.png` vers sa région d'atlas statique.
fn font_region_and_path(file: &str) -> Option<(&'static str, String)> {
    let rel = file.strip_prefix("minecraft:").unwrap_or(file);
    let region = match rel {
        "font/nonlatin_european.png" => REGION_NONLATIN,
        "font/accented.png" => REGION_ACCENTED,
        "font/ascii.png" => REGION_ASCII,
        _ => return None,
    };
    Some((region, format!("assets/minecraft/textures/{rel}")))
}

/// Charge un provider `bitmap` de `include/default.json` (grille 16 colonnes de
/// codepoints) : largeur d'encre et avance comme `BitmapProvider.load`.
fn load_bitmap_provider(provider: &serde_json::Value, out: &mut GlyphMap) {
    let Some(file) = provider.get("file").and_then(|v| v.as_str()) else {
        return;
    };
    let Some((region, path)) = font_region_and_path(file) else {
        return;
    };
    let rows: Vec<Vec<char>> = provider
        .get("chars")
        .and_then(|v| v.as_array())
        .map(|rows| {
            rows.iter()
                .map(|r| r.as_str().map(|s| s.chars().collect()).unwrap_or_default())
                .collect()
        })
        .unwrap_or_default();
    if rows.is_empty() || rows[0].is_empty() {
        return;
    }
    let cols = rows[0].len();
    let cell_h_px_json = provider
        .get("height")
        .and_then(|v| v.as_u64())
        .unwrap_or(8) as f32;
    let ascent = provider
        .get("ascent")
        .and_then(|v| v.as_u64())
        .unwrap_or(7) as f32;
    let img = match image::open(&path) {
        Ok(img) => img.to_rgba8(),
        Err(_) => return,
    };
    let (img_w, img_h) = img.dimensions();
    let row_count = rows.len() as u32;
    let cell_w = img_w / cols as u32;
    let cell_h = img_h / row_count;
    if cell_w == 0 || cell_h == 0 {
        return;
    }
    // `BitmapProvider` : f = height / hauteur de cellule.
    let f = cell_h_px_json / cell_h as f32;
    let y_offset = 7.0 - ascent;
    for (row_idx, row) in rows.iter().enumerate() {
        for (col_idx, &ch) in row.iter().enumerate() {
            if ch == '\0' || out.contains_key(&ch) {
                continue;
            }
            let ox = col_idx as u32 * cell_w;
            let oy = row_idx as u32 * cell_h;
            // `getActualGlyphWidth` : dernière colonne contenant un pixel non transparent.
            let mut ink_w = 0u32;
            for x in (0..cell_w).rev() {
                let mut has_ink = false;
                for y in 0..cell_h {
                    if img.get_pixel(ox + x, oy + y)[3] != 0 {
                        has_ink = true;
                        break;
                    }
                }
                if has_ink {
                    ink_w = x + 1;
                    break;
                }
            }
            let advance = (0.5 + ink_w as f32 * f) as i32 as f32 + 1.0;
            out.insert(
                ch,
                FontGlyph {
                    region,
                    src: [ox as f32, oy as f32, cell_w as f32, cell_h as f32],
                    size: [cell_w as f32 * f, cell_h as f32 * f],
                    y_offset,
                    advance,
                    tex_size: [img_w as f32, img_h as f32],
                },
            );
        }
    }
}

/// Charge les providers d'un fichier `include/*.json`.
fn load_bitmap_include(path: &str, out: &mut GlyphMap) {
    let Ok(text) = std::fs::read_to_string(path) else {
        return;
    };
    let Ok(json) = serde_json::from_str::<serde_json::Value>(&text) else {
        return;
    };
    let Some(providers) = json.get("providers").and_then(|v| v.as_array()) else {
        return;
    };
    for provider in providers {
        if provider.get("type").and_then(|v| v.as_str()) == Some("bitmap") {
            load_bitmap_provider(provider, out);
        }
    }
}

/// Charge la table complète des glyphes (`font/default.json` → `include/space`
/// + `include/default` : nonlatin_european, accented, ascii ; ordre Vanilla,
/// le premier provider qui déclare un codepoint gagne).
pub(super) fn load_font_glyphs() -> GlyphMap {
    let mut glyphs: GlyphMap = GlyphMap::default();
    if let Ok(text) = std::fs::read_to_string("assets/minecraft/font/default.json") {
        if let Ok(json) = serde_json::from_str::<serde_json::Value>(&text) {
            if let Some(providers) = json.get("providers").and_then(|v| v.as_array()) {
                for provider in providers {
                    let ty = provider.get("type").and_then(|v| v.as_str()).unwrap_or("");
                    match ty {
                        "reference" => {
                            let id = provider.get("id").and_then(|v| v.as_str()).unwrap_or("");
                            if id.ends_with("include/space") {
                                glyphs.entry(' ').or_insert(FontGlyph {
                                    region: "",
                                    src: [0.0; 4],
                                    size: [0.0; 2],
                                    y_offset: 0.0,
                                    advance: 4.0,
                                    tex_size: [0.0, 0.0],
                                });
                                glyphs.entry('\u{200c}').or_insert(FontGlyph {
                                    region: "",
                                    src: [0.0; 4],
                                    size: [0.0; 2],
                                    y_offset: 0.0,
                                    advance: 0.0,
                                    tex_size: [0.0, 0.0],
                                });
                            } else if id.ends_with("include/default") {
                                load_bitmap_include(
                                    "assets/minecraft/font/include/default.json",
                                    &mut glyphs,
                                );
                            }
                            // include/unifont : non chargé (pas de planche bitmap).
                        }
                        "bitmap" => load_bitmap_provider(provider, &mut glyphs),
                        _ => {}
                    }
                }
            }
        }
    }
    if glyphs.is_empty() {
        return default_ascii_glyphs();
    }
    // Garantit un repli `?` et les caractères ASCII de base.
    for (ch, glyph) in default_ascii_glyphs() {
        glyphs.entry(ch).or_insert(glyph);
    }
    glyphs
}

/// Table dense des glyphes ASCII (`0..128`) : miroir exact de
/// [`GlyphMap`] avec le repli `?` déjà appliqué, pour éviter un hachage
/// `HashMap` par caractère dans les chemins chauds (`text_width`,
/// `draw_text_raw`, `glyph_for`) où l'immense majorité du texte est ASCII.
pub(super) type AsciiGlyphs = [FontGlyph; 128];

/// Construit la table dense ASCII depuis la table de glyphes : pour chaque
/// code `0..128`, le glyphe déclaré ou, à défaut, le repli `?` (puis
/// [`FontGlyph::fallback`]) — exactement la résolution de `glyph_for`.
pub(super) fn build_ascii_glyph_table(map: &GlyphMap) -> AsciiGlyphs {
    let fallback = map
        .get(&'?')
        .copied()
        .unwrap_or_else(FontGlyph::fallback);
    let mut table = [fallback; 128];
    for (code, slot) in table.iter_mut().enumerate() {
        let ch = char::from_u32(code as u32).unwrap_or('?');
        *slot = map.get(&ch).copied().unwrap_or(fallback);
    }
    table
}

/// Table des glyphes partagée (chargée une seule fois) : utilisée par le GUI
/// et par le texte des panneaux (`SignRenderer.renderSignText`).
pub(crate) fn cached_font_glyphs() -> &'static GlyphMap {
    static GLYPHS: std::sync::OnceLock<GlyphMap> = std::sync::OnceLock::new();
    GLYPHS.get_or_init(load_font_glyphs)
}

/// Code CP437 d'un caractère pour `ascii.png` : la texture Vanilla suit la
/// page de codes CP437 (**pas** Unicode/Latin-1), donc `é` = 0x82, `à` = 0x85,
/// `ç` = 0x87… Les caractères absents retombent sur `?` (0x3F) : jamais
/// ignorés, pour que la largeur (`text_width`) et le dessin restent cohérents.
pub(super) fn cp437_code(c: char) -> u8 {
    let cp = c as u32;
    if cp < 0x80 {
        return cp as u8;
    }
    match c {
        'é' => 0x82,
        'â' => 0x83,
        'ä' => 0x84,
        'à' => 0x85,
        'å' => 0x86,
        'ç' => 0x87,
        'ê' => 0x88,
        'ë' => 0x89,
        'è' => 0x8A,
        'ï' => 0x8B,
        'î' => 0x8C,
        'ì' => 0x8D,
        'Ä' => 0x8E,
        'Å' => 0x8F,
        'É' => 0x90,
        'æ' => 0x91,
        'Æ' => 0x92,
        'ô' => 0x93,
        'ö' => 0x94,
        'ò' => 0x95,
        'û' => 0x96,
        'ù' => 0x97,
        'ÿ' => 0x98,
        'Ö' => 0x99,
        'Ü' => 0x9A,
        '¢' => 0x9B,
        '£' => 0x9C,
        '¥' => 0x9D,
        '₧' => 0x9E,
        'ƒ' => 0x9F,
        'á' => 0xA0,
        'í' => 0xA1,
        'ó' => 0xA2,
        'ú' => 0xA3,
        'ñ' => 0xA4,
        'Ñ' => 0xA5,
        'ª' => 0xA6,
        'º' => 0xA7,
        '¿' => 0xA8,
        '¬' => 0xAA,
        '½' => 0xAB,
        '¼' => 0xAC,
        '¡' => 0xAD,
        '«' => 0xAE,
        '»' => 0xAF,
        '°' => 0xF8,
        '·' => 0xFA,
        '²' => 0xFD,
        '\u{00A0}' => 0xFF,
        _ => b'?',
    }
}

/// UV d'atlas d'un glyphe dans sa planche (`draw_region` avec `src = g.src`).
#[inline]
fn glyph_atlas_uv(g: &FontGlyph, region: super::AtlasRegion) -> ([f32; 2], [f32; 2]) {
    let tex_w = region.tex_w.max(1.0);
    let tex_h = region.tex_h.max(1.0);
    let s0 = [g.src[0] / tex_w, g.src[1] / tex_h];
    let s1 = [(g.src[0] + g.src[2]) / tex_w, (g.src[1] + g.src[3]) / tex_h];
    let lerp = |a: [f32; 2], b: [f32; 2], t: [f32; 2]| {
        [a[0] + (b[0] - a[0]) * t[0], a[1] + (b[1] - a[1]) * t[1]]
    };
    (
        lerp(region.uv_min, region.uv_max, s0),
        lerp(region.uv_min, region.uv_max, s1),
    )
}

impl GuiRenderer {
    /// Région d'atlas d'une planche de police (sans hachage pour les trois
    /// régions connues, résolues une fois à la construction du renderer).
    #[inline]
    fn font_atlas_region(&self, name: &'static str) -> Option<super::AtlasRegion> {
        match name {
            REGION_ASCII => self.font_region_ascii,
            REGION_ACCENTED => self.font_region_accented,
            REGION_NONLATIN => self.font_region_nonlatin,
            other => self.regions.get(other).copied(),
        }
    }

    /// Dessine du texte incliné (pivot = centre du texte)
    pub fn draw_text_rotated(
        &mut self,
        text: &str,
        cx: f32,
        cy: f32,
        scale: f32,
        color: [f32; 4],
        angle_rad: f32,
    ) {
        let tw = self.text_width(text, scale);
        let th = 8.0 * scale;
        let start_x = cx - tw / 2.0;
        let start_y = cy - th / 2.0;
        // ombre
        self.draw_text_rot_raw(
            text,
            start_x + scale,
            start_y + scale,
            scale,
            [0.0, 0.0, 0.0, color[3] * 0.7],
            angle_rad,
            [cx, cy],
        );
        self.draw_text_rot_raw(text, start_x, start_y, scale, color, angle_rad, [cx, cy]);
    }

    /// Glyphe d'un caractère avec repli `?` (jamais ignoré).
    ///
    /// Chemin rapide ASCII (`0..128`) par table dense sans hachage ; les
    /// caractères non ASCII passent par la table complète (accents, nonlatin).
    #[inline]
    pub(super) fn glyph_for(&self, ch: char) -> FontGlyph {
        let cp = ch as u32;
        if cp < 128 {
            return self.ascii_glyphs[cp as usize];
        }
        self.font_glyphs
            .get(&ch)
            .copied()
            .or_else(|| self.font_glyphs.get(&'?').copied())
            .unwrap_or_else(FontGlyph::fallback)
    }

    fn draw_text_rot_raw(
        &mut self,
        text: &str,
        x: f32,
        y: f32,
        scale: f32,
        color: [f32; 4],
        angle: f32,
        pivot: [f32; 2],
    ) {
        let mut cx = x;
        for ch in text.chars() {
            let g = self.glyph_for(ch);
            if let Some(region) = self.regions.get(g.region).copied() {
                let tex_w = region.tex_w.max(1.0);
                let tex_h = region.tex_h.max(1.0);
                let s0 = [g.src[0] / tex_w, g.src[1] / tex_h];
                let s1 = [(g.src[0] + g.src[2]) / tex_w, (g.src[1] + g.src[3]) / tex_h];
                let lerp = |a: [f32; 2], b: [f32; 2], t: [f32; 2]| {
                    [a[0] + (b[0] - a[0]) * t[0], a[1] + (b[1] - a[1]) * t[1]]
                };
                let uv_min = lerp(region.uv_min, region.uv_max, s0);
                let uv_max = lerp(region.uv_min, region.uv_max, s1);
                self.push_quad_rot(
                    [
                        cx,
                        y + g.y_offset * scale,
                        g.size[0] * scale,
                        g.size[1] * scale,
                    ],
                    [0.0, 0.0],
                    uv_min,
                    uv_max,
                    [1.0, 1.0],
                    color,
                    angle,
                    pivot,
                );
            }
            cx += g.advance * scale;
        }
    }

    /// Dessine du texte bitmap (font/ascii.png). Retourne la largeur en pixels.
    pub fn draw_text(&mut self, text: &str, x: f32, y: f32, scale: f32, color: [f32; 4]) -> f32 {
        // Ombre portée Vanilla (`Font.renderChar`) : `(color & 0xFCFCFC) >> 2`
        // soit ~0.247 de la couleur, opaque (pas du noir translucide).
        let shadow = [
            color[0] * (63.0 / 255.0),
            color[1] * (63.0 / 255.0),
            color[2] * (63.0 / 255.0),
            color[3],
        ];
        self.draw_text_raw(text, x + scale, y + scale, scale, shadow);
        self.draw_text_raw(text, x, y, scale, color)
    }

    /// Texte **sans** ombre portée (`drawString(..., shadow = false)`), utilisé
    /// par le sidebar du scoreboard et le texte de la liste des joueurs.
    pub fn draw_text_no_shadow(
        &mut self,
        text: &str,
        x: f32,
        y: f32,
        scale: f32,
        color: [f32; 4],
    ) -> f32 {
        self.draw_text_raw(text, x, y, scale, color)
    }

    /// Texte bitmap (police par défaut Vanilla : ascii + accented + nonlatin_european).
    fn draw_text_raw(&mut self, text: &str, x: f32, y: f32, scale: f32, color: [f32; 4]) -> f32 {
        // Chaque glyphe est échantillonné en Nearest : arrondir la position
        // physique évite les colonnes de texels étirées.
        let y = y.round();
        let mut cx = x.round();
        let start = cx;
        // Conversion sRGB → linéaire et régions d'atlas faites une seule fois
        // pour toute la chaîne (au lieu d'un hachage + 3 `powf` par glyphe).
        let linear = super::shapes::srgb_to_linear(color);
        for ch in text.chars() {
            let g = self.glyph_for(ch);
            if !g.region.is_empty() {
                if let Some(region) = self.font_atlas_region(g.region) {
                    let gx = cx.round();
                    let gy = (y + g.y_offset * scale).round();
                    let (uv_min, uv_max) = glyph_atlas_uv(&g, region);
                    self.push_quad_linear(
                        [
                            gx,
                            gy,
                            (g.size[0] * scale).round(),
                            (g.size[1] * scale).round(),
                        ],
                        [0.0, 0.0],
                        uv_min,
                        uv_max,
                        [1.0, 1.0],
                        linear,
                    );
                }
            }
            cx += g.advance * scale;
        }
        cx - start
    }

    /// Texte en alphabet galactique standard (`minecraft:alt`,
    /// `font/ascii_sga.png`), **sans** ombre portée : `EnchantmentScreen`
    /// dessine les noms de boutons avec `drawWordWrap(..., shadow = false)`.
    pub fn draw_text_sga(&mut self, text: &str, x: f32, y: f32, scale: f32, color: [f32; 4]) -> f32 {
        let widths = self.font_widths_sga;
        self.draw_text_raw_region(
            text,
            x,
            y,
            scale,
            color,
            &widths,
            "minecraft_textures_font_ascii_sga",
        )
    }

    fn draw_text_raw_region(
        &mut self,
        text: &str,
        x: f32,
        y: f32,
        scale: f32,
        color: [f32; 4],
        widths: &[f32; 256],
        region: &str,
    ) -> f32 {
        // `Font.draw` avance sur la grille GUI entière et chaque glyphe est
        // échantillonné en Nearest : arrondir la position physique évite les
        // colonnes de texels étirées (texte « flou »/irrégulier).
        let y = y.round();
        let mut cx = x.round();
        let start = cx;
        let Some(atlas) = self.regions.get(region).copied() else {
            return 0.0;
        };
        let linear = super::shapes::srgb_to_linear(color);
        let tex_w = atlas.tex_w.max(1.0);
        let tex_h = atlas.tex_h.max(1.0);
        for ch in text.chars() {
            let code = cp437_code(ch) as u32;
            let col = code % 16;
            let row = code / 16;
            let w = widths[code as usize].max(1.0);
            let src = [(col * 8) as f32, (row * 8) as f32, 8.0, 8.0];
            let s0 = [src[0] / tex_w, src[1] / tex_h];
            let s1 = [(src[0] + 8.0) / tex_w, (src[1] + 8.0) / tex_h];
            let lerp = |a: [f32; 2], b: [f32; 2], t: [f32; 2]| {
                [a[0] + (b[0] - a[0]) * t[0], a[1] + (b[1] - a[1]) * t[1]]
            };
            let uv_min = lerp(atlas.uv_min, atlas.uv_max, s0);
            let uv_max = lerp(atlas.uv_min, atlas.uv_max, s1);
            let gx = cx.round();
            self.push_quad_linear(
                [gx, y, (8.0 * scale).round(), (8.0 * scale).round()],
                [0.0, 0.0],
                uv_min,
                uv_max,
                [1.0, 1.0],
                linear,
            );
            cx += (w + 1.0) * scale;
        }
        cx - start
    }
}

/// `StringSplitter.headByWidth` : plus long préfixe dont la largeur cumulée
/// (avances de glyphes) tient dans `max_width`. Coupe au caractère, comme
/// `WidthLimitedCharSink`.
pub fn head_by_width(text: &str, max_width: f32, widths: &[f32; 256]) -> String {
    let mut used = 0.0;
    let mut end = 0;
    for (index, ch) in text.char_indices() {
        let advance = widths[cp437_code(ch) as usize].max(1.0) + 1.0;
        used += advance;
        if used > max_width {
            break;
        }
        end = index + ch.len_utf8();
    }
    text[..end].to_string()
}

/// Largeur d'un glyphe (en pixels) pour la police par défaut de Minecraft.
#[allow(dead_code)]
pub fn char_width(c: char) -> u32 {
    match c {
        ' ' => 4,
        '!' => 2,
        '"' => 4,
        '#' => 6,
        '$' => 6,
        '%' => 6,
        '&' => 6,
        '\'' => 2,
        '(' => 4,
        ')' => 4,
        '*' => 4,
        '+' => 6,
        ',' => 2,
        '-' => 6,
        '.' => 2,
        '/' => 6,
        '0'..='9' => 6,
        ':' => 2,
        ';' => 2,
        '<' => 5,
        '=' => 6,
        '>' => 5,
        '?' => 6,
        '@' => 7,
        'A' => 6,
        'B' => 6,
        'C' => 6,
        'D' => 6,
        'E' => 6,
        'F' => 6,
        'G' => 7,
        'H' => 6,
        'I' => 4,
        'J' => 6,
        'K' => 6,
        'L' => 6,
        'M' => 8,
        'N' => 6,
        'O' => 7,
        'P' => 6,
        'Q' => 7,
        'R' => 6,
        'S' => 6,
        'T' => 6,
        'U' => 6,
        'V' => 6,
        'W' => 8,
        'X' => 6,
        'Y' => 6,
        'Z' => 6,
        '[' => 4,
        '\\' => 6,
        ']' => 4,
        '^' => 6,
        '_' => 6,
        '`' => 3,
        'a' => 6,
        'b' => 6,
        'c' => 6,
        'd' => 6,
        'e' => 6,
        'f' => 5,
        'g' => 6,
        'h' => 6,
        'i' => 2,
        'j' => 4,
        'k' => 5,
        'l' => 2,
        'm' => 8,
        'n' => 6,
        'o' => 6,
        'p' => 6,
        'q' => 6,
        'r' => 5,
        's' => 6,
        't' => 4,
        'u' => 6,
        'v' => 6,
        'w' => 8,
        'x' => 6,
        'y' => 6,
        'z' => 6,
        '{' => 4,
        '|' => 2,
        '}' => 4,
        '~' => 7,
        _ => 6,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// La police Vanilla suit CP437 : les accents français doivent pointer sur
    /// leurs cellules exactes, et tout caractère absent retombe sur `?`
    /// (jamais ignoré — largeur et dessin restent cohérents).
    #[test]
    fn cp437_mappe_les_accents_francais() {
        assert_eq!(cp437_code('é'), 0x82);
        assert_eq!(cp437_code('à'), 0x85);
        assert_eq!(cp437_code('ç'), 0x87);
        assert_eq!(cp437_code('ô'), 0x93);
        assert_eq!(cp437_code('û'), 0x96);
        assert_eq!(cp437_code('«'), 0xAE);
        assert_eq!(cp437_code('»'), 0xAF);
        assert_eq!(cp437_code('°'), 0xF8);
        // ASCII inchangé.
        assert_eq!(cp437_code('A'), b'A');
        assert_eq!(cp437_code('~'), b'~');
        // Absent de CP437 → '?', jamais ignoré.
        assert_eq!(cp437_code('Ж'), b'?');
        assert_eq!(cp437_code('漢'), b'?');
    }

    /// Repli ASCII (hors `assets/`) : espace 4 px, glyphes dessinables.
    #[test]
    fn glyphes_ascii_par_defaut() {
        let glyphs = default_ascii_glyphs();
        assert_eq!(glyphs[&' '].advance, 4.0);
        assert!(glyphs[&'A'].advance >= 5.0);
        assert_eq!(glyphs[&'?'].region, REGION_ASCII);
        let fallback = FontGlyph::fallback();
        assert_eq!(fallback.advance, 6.0);
    }

    /// La police SGA (`ascii_sga.png`, grille identique à `alt.json`) fournit
    /// les mêmes avances que `BitmapProvider` et `headByWidth` coupe au
    /// caractère sans dépasser la largeur.
    #[test]
    fn sga_font_widths_and_head_by_width() {
        let widths = compute_sga_font_widths();
        // Espace : provider `include/space` → avance 4 (3 + 1).
        assert_eq!(widths[32], 3.0);
        // 'a' est dessiné dans la grille ASCII (97 = ligne 6, colonne 1).
        assert!(widths[b'a' as usize] >= 1.0);
        let full = "the elder scrolls";
        let full_width: f32 = full
            .chars()
            .map(|c| widths[cp437_code(c) as usize].max(1.0) + 1.0)
            .sum();
        assert_eq!(head_by_width(full, full_width, &widths), full);
        let cut = head_by_width(full, full_width - 1.0, &widths);
        assert!(full.starts_with(&cut));
        assert!(cut.len() < full.len());
        let cut_width: f32 = cut
            .chars()
            .map(|c| widths[cp437_code(c) as usize].max(1.0) + 1.0)
            .sum();
        assert!(cut_width <= full_width - 1.0);
    }

    /// La table dense ASCII reproduit exactement la résolution de `glyph_for`
    /// (glyphe déclaré, sinon repli `?`, sinon `FontGlyph::fallback`) pour
    /// chaque code `0..128`, y compris dans une table partielle.
    #[test]
    fn table_ascii_equivalente_a_glyph_for() {
        let old = |map: &GlyphMap, ch: char| {
            map.get(&ch)
                .copied()
                .or_else(|| map.get(&'?').copied())
                .unwrap_or_else(FontGlyph::fallback)
        };
        for map in [default_ascii_glyphs(), {
            let mut partial: GlyphMap = GlyphMap::default();
            partial.insert('?', FontGlyph::fallback());
            partial.insert('A', FontGlyph::fallback());
            partial
        }] {
            let table = build_ascii_glyph_table(&map);
            for code in 0..128u32 {
                let ch = char::from_u32(code).unwrap();
                let a = table[code as usize];
                let b = old(&map, ch);
                assert_eq!(a.advance.to_bits(), b.advance.to_bits(), "code {code}");
                assert_eq!(a.region, b.region, "code {code}");
                assert_eq!(a.src, b.src, "code {code}");
                assert_eq!(a.size, b.size, "code {code}");
                assert_eq!(a.y_offset, b.y_offset, "code {code}");
            }
        }
    }

    /// **Mesure reproductible** (`#[ignore]`) : 400 000 résolutions de glyphe
    /// ASCII, `HashMap` (`font_glyphs.get`) contre table dense
    /// `ascii_glyphs`. `cargo test --bin minecraft_rs --profile test
    /// bench_lookup_glyphe_ascii -- --ignored --nocapture`.
    /// Le chemin rapide texte (`glyph_atlas_uv` + quad direct) reproduit
    /// exactement les UV de `draw_region` pour un glyphe et une région donnés.
    #[test]
    fn glyph_atlas_uv_identique_a_draw_region() {
        let region = super::super::AtlasRegion {
            uv_min: [0.125, 0.25],
            uv_max: [0.5, 0.75],
            tex_w: 128.0,
            tex_h: 128.0,
        };
        let g = FontGlyph {
            region: REGION_ASCII,
            src: [16.0, 8.0, 8.0, 8.0],
            size: [8.0, 8.0],
            y_offset: 0.0,
            advance: 6.0,
            tex_size: [128.0, 128.0],
        };
        let (got_min, got_max) = glyph_atlas_uv(&g, region);
        let s0 = [g.src[0] / region.tex_w, g.src[1] / region.tex_h];
        let s1 = [
            (g.src[0] + g.src[2]) / region.tex_w,
            (g.src[1] + g.src[3]) / region.tex_h,
        ];
        let want_min = [
            region.uv_min[0] + (region.uv_max[0] - region.uv_min[0]) * s0[0],
            region.uv_min[1] + (region.uv_max[1] - region.uv_min[1]) * s0[1],
        ];
        let want_max = [
            region.uv_min[0] + (region.uv_max[0] - region.uv_min[0]) * s1[0],
            region.uv_min[1] + (region.uv_max[1] - region.uv_min[1]) * s1[1],
        ];
        assert_eq!(got_min, want_min);
        assert_eq!(got_max, want_max);
    }

    #[test]
    #[ignore]
    fn bench_lookup_glyphe_ascii() {
        use std::time::Instant;
        let map = default_ascii_glyphs();
        let table = build_ascii_glyph_table(&map);
        let text = "The quick brown fox jumps over the lazy dog 0123456789 - Editeur de monde";
        let chars: Vec<char> = text.chars().collect();
        let fallback = map
            .get(&'?')
            .copied()
            .unwrap_or_else(FontGlyph::fallback);
        const N: usize = 400_000;
        let mut acc_bits = 0u32;
        let mut best_hash = f64::MAX;
        let mut best_table = f64::MAX;
        for _ in 0..3 {
            let t = Instant::now();
            let mut acc = 0u32;
            for i in 0..N {
                let ch = chars[i % chars.len()];
                let g = map
                    .get(&ch)
                    .copied()
                    .or_else(|| map.get(&'?').copied())
                    .unwrap_or_else(FontGlyph::fallback);
                acc ^= g.advance.to_bits() ^ g.src[0].to_bits();
            }
            best_hash = best_hash.min(t.elapsed().as_secs_f64() * 1000.0);
            acc_bits ^= acc;
            let t = Instant::now();
            let mut acc = 0u32;
            for i in 0..N {
                let ch = chars[i % chars.len()];
                let cp = ch as u32;
                let g = if cp < 128 {
                    table[cp as usize]
                } else {
                    map.get(&ch).copied().unwrap_or(fallback)
                };
                acc ^= g.advance.to_bits() ^ g.src[0].to_bits();
            }
            best_table = best_table.min(t.elapsed().as_secs_f64() * 1000.0);
            acc_bits ^= acc;
        }
        std::hint::black_box(acc_bits);
        println!(
            "[bench_glyphe_ascii] {N} résolutions : HashMap {best_hash:.3} ms → table dense {best_table:.3} ms (×{:.2})",
            best_hash / best_table.max(1e-9)
        );
        assert!(best_table < best_hash);
    }
}
