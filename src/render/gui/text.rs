// render/gui/text.rs - Police bitmap Minecraft : glyphes, texte et largeurs
use super::GuiRenderer;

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

impl GuiRenderer {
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
            let code = cp437_code(ch) as u32;
            let col = code % 16;
            let row = code / 16;
            let w = self.font_widths[code as usize].max(1.0);
            // Vanilla dessine la **cellule complète de 8 px** (`BakedGlyph.right`
            // = pixelWidth/oversample = 8) et n'avance que de `advance`
            // (= largeur d'encre + 1). Découper le quad à la largeur d'encre
            // décalait les texels et déformait les glyphes.
            let src = [(col * 8) as f32, (row * 8) as f32, 8.0, 8.0];
            if let Some(region) = self.regions.get("minecraft_textures_font_ascii").copied() {
                let tex_w = region.tex_w.max(1.0);
                let tex_h = region.tex_h.max(1.0);
                let s0 = [src[0] / tex_w, src[1] / tex_h];
                let s1 = [(src[0] + src[2]) / tex_w, (src[1] + src[3]) / tex_h];
                let lerp = |a: [f32; 2], b: [f32; 2], t: [f32; 2]| {
                    [a[0] + (b[0] - a[0]) * t[0], a[1] + (b[1] - a[1]) * t[1]]
                };
                let uv_min = lerp(region.uv_min, region.uv_max, s0);
                let uv_max = lerp(region.uv_min, region.uv_max, s1);
                self.push_quad_rot(
                    [cx, y, 8.0 * scale, 8.0 * scale],
                    [0.0, 0.0],
                    uv_min,
                    uv_max,
                    [1.0, 1.0],
                    color,
                    angle,
                    pivot,
                );
            }
            cx += (w + 1.0) * scale;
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

    fn draw_text_raw(&mut self, text: &str, x: f32, y: f32, scale: f32, color: [f32; 4]) -> f32 {
        let widths = self.font_widths;
        self.draw_text_raw_region(
            text,
            x,
            y,
            scale,
            color,
            &widths,
            "minecraft_textures_font_ascii",
        )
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
        for ch in text.chars() {
            let code = cp437_code(ch) as u32;
            let col = code % 16;
            let row = code / 16;
            let w = widths[code as usize].max(1.0);
            let src = [(col * 8) as f32, (row * 8) as f32, 8.0, 8.0];
            let clipped = [src[0], src[1], 8.0, 8.0];
            let gx = cx.round();
            self.draw_region(
                region,
                [gx, y, (8.0 * scale).round(), (8.0 * scale).round()],
                clipped,
                color,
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
}
