// render/gui/shapes.rs - Quads 2D : rects, régions, nine-slice, boutons, slider
use super::WHITE;
use super::{GuiRenderer, GuiVertex};

/// Conversion sRGB → linéaire d'un canal (constantes GUI `0xRRGGBB`).
#[inline]
fn srgb_channel_to_linear_slow(c: f32) -> f32 {
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

/// Table des 256 niveaux sRGB 8 bits → linéaire. Les couleurs GUI étant
/// presque toujours des constantes hexadécimales (`0xRRGGBB/255`), ce cache
/// évite trois `powf(2.4)` par quad (texte, HUD, icônes) sans modifier un
/// seul bit du résultat : l'entrée n'est utilisée que si le flottant est
/// exactement `octet / 255.0`.
fn srgb_lut() -> &'static [f32; 256] {
    static LUT: std::sync::OnceLock<[f32; 256]> = std::sync::OnceLock::new();
    LUT.get_or_init(|| {
        let mut t = [0.0f32; 256];
        for (b, slot) in t.iter_mut().enumerate() {
            *slot = srgb_channel_to_linear_slow(b as f32 / 255.0);
        }
        t
    })
}

#[inline]
fn srgb_channel_to_linear(c: f32) -> f32 {
    if c <= 0.0 {
        return 0.0;
    }
    if c >= 1.0 {
        return 1.0;
    }
    if c <= 0.04045 {
        return c / 12.92;
    }
    // Chemin rapide exact : niveau 8 bits (n/255) déjà tabulé.
    let b = (c * 255.0).round();
    if b >= 0.0 && b < 256.0 {
        let byte = b as usize;
        let exact = byte as f32 / 255.0;
        if exact.to_bits() == c.to_bits() {
            return srgb_lut()[byte];
        }
    }
    ((c + 0.055) / 1.055).powf(2.4)
}

/// Les couleurs GUI sont écrites en sRGB (hex Vanilla). L'atlas est échantillonné
/// en linéaire (texture sRGB) et la swapchain est sRGB : sans conversion, un
/// gris `0x404040` ressortait à ~0x898989 (HUD/menus délavés).
#[inline]
pub(super) fn srgb_to_linear(color: [f32; 4]) -> [f32; 4] {
    [
        srgb_channel_to_linear(color[0].clamp(0.0, 1.0)),
        srgb_channel_to_linear(color[1].clamp(0.0, 1.0)),
        srgb_channel_to_linear(color[2].clamp(0.0, 1.0)),
        color[3],
    ]
}

/// `AbstractButton.getTextureY` : `46 + i·20` avec `i = 0` désactivé,
/// `i = 1` normal, `i = 2` survolé. L'ordre des lignes de `widgets.png` est
/// **désactivé, normal, survolé** (les anciennes valeurs 46/66/86 étaient
/// inversées, d'où les boutons sombres au repos et blancs au survol).
fn button_texture_v(disabled: bool, hovered: bool) -> f32 {
    let i = if disabled {
        0
    } else if hovered {
        2
    } else {
        1
    };
    46.0 + i as f32 * 20.0
}

impl GuiRenderer {
    /// Ajoute un quad coloré uni : échantillonne un pixel opaque de `widgets.png`
    /// (le texel (0,0) de l'atlas peut être transparent).
    pub fn draw_rect(&mut self, dst: [f32; 4], color: [f32; 4]) {
        self.draw_region(
            "minecraft_textures_gui_widgets",
            dst,
            [1.0, 1.0, 1.0, 1.0],
            color,
        );
    }

    /// Ajoute un triangle coloré uni (pie chart F3+Maj, `renderFpsMeter`).
    /// Échantillonne le texel blanc de `widgets.png` comme `draw_rect`.
    pub fn draw_triangle(
        &mut self,
        p0: [f32; 2],
        p1: [f32; 2],
        p2: [f32; 2],
        color: [f32; 4],
    ) {
        let Some(region) = self.regions.get("minecraft_textures_gui_widgets").copied() else {
            return;
        };
        let tex_w = region.tex_w.max(1.0);
        let tex_h = region.tex_h.max(1.0);
        let s0 = [1.0 / tex_w, 1.0 / tex_h];
        let s1 = [2.0 / tex_w, 2.0 / tex_h];
        let lerp = |a: [f32; 2], b: [f32; 2], t: [f32; 2]| {
            [a[0] + (b[0] - a[0]) * t[0], a[1] + (b[1] - a[1]) * t[1]]
        };
        let uv_min = lerp(region.uv_min, region.uv_max, s0);
        let uv_max = lerp(region.uv_min, region.uv_max, s1);
        let color = srgb_to_linear(color);
        let mk = |position: [f32; 2]| GuiVertex {
            position,
            uv: [0.5, 0.5],
            uv_min,
            uv_max,
            repeat: [1.0, 1.0],
            color,
        };
        self.vertices
            .extend_from_slice(&[mk(p0), mk(p1), mk(p2)]);
    }

    /// Ajoute un quad texturé depuis une région de l'atlas.
    /// `src_px` = sous-rectangle [x, y, w, h] en pixels de la texture original.
    pub fn draw_region(&mut self, name: &str, dst: [f32; 4], src_px: [f32; 4], color: [f32; 4]) {
        // Icône de bloc isométrique : nom synthétique `block_icon:<id>` (aucune
        // région d'atlas), dessinée en trois faces ombrées comme Vanilla.
        if let Some(id) = crate::render::item_atlas::block_icon_id(name) {
            self.draw_block_icon(dst, id, color);
            return;
        }
        if let Some(id) = crate::render::item_atlas::block_model_icon_id(name) {
            self.draw_block_model_icon(dst, id, color);
            return;
        }
        if let Some(id) = crate::render::item_atlas::item_layers_id(name) {
            self.draw_item_layers(dst, id, color);
            return;
        }
        let Some(region) = self.regions.get(name).copied() else {
            return;
        };
        let tex_w = region.tex_w.max(1.0);
        let tex_h = region.tex_h.max(1.0);

        // fraction dans la texture source
        let s0 = [src_px[0] / tex_w, src_px[1] / tex_h];
        let s1 = [
            (src_px[0] + src_px[2]) / tex_w,
            (src_px[1] + src_px[3]) / tex_h,
        ];

        // mapping dans la sous-région atlas
        let lerp = |a: [f32; 2], b: [f32; 2], t: [f32; 2]| {
            [a[0] + (b[0] - a[0]) * t[0], a[1] + (b[1] - a[1]) * t[1]]
        };
        let uv_min = lerp(region.uv_min, region.uv_max, s0);
        let uv_max = lerp(region.uv_min, region.uv_max, s1);

        self.push_quad(dst, [0.0, 0.0], uv_min, uv_max, [1.0, 1.0], color);
    }

    /// Icône de bloc utilisée par les toasts : modèle d'item 3D du `BlockItem`
    /// (cube compris) avec la transformation `display.gui`. Repli plat sur la
    /// texture du dessus pour les blocs sans modèle 3D (`builtin/generated`).
    pub fn draw_block_icon(&mut self, dst: [f32; 4], block_id: u16, color: [f32; 4]) {
        let quads = crate::render::item_atlas::block_icon_quads(block_id, dst);
        if quads.is_empty() {
            if let Some(tex) = crate::registry::icon(block_id).filter(|t| !t.is_empty()) {
                let t = crate::registry::tint(block_id, 0);
                self.draw_region(
                    tex,
                    dst,
                    [0.0, 0.0, 16.0, 16.0],
                    [color[0] * t[0], color[1] * t[1], color[2] * t[2], color[3]],
                );
            }
            return;
        }
        self.draw_block_quads(&quads, color);
    }

    /// Icône d'un bloc : faces du modèle d'item projetées par `display.gui`
    /// (tri peintre, culling des faces arrière, lumière diffuse GUI).
    pub fn draw_block_model_icon(&mut self, dst: [f32; 4], block_id: u16, color: [f32; 4]) {
        let quads = crate::render::item_atlas::block_model_icon_quads(block_id, dst);
        self.draw_block_quads(&quads, color);
    }

    /// Quads de modèle déjà projetés : la couleur de face (`tint × lumière`)
    /// est en sRGB, comme la couleur d'appelant ; on combine puis convertit une
    /// seule fois vers le linéaire (texture d'atlas sRGB).
    fn draw_block_quads(
        &mut self,
        quads: &[crate::render::item_atlas::BlockIconQuad],
        color: [f32; 4],
    ) {
        for quad in quads {
            let combined = [
                color[0] * quad.color[0],
                color[1] * quad.color[1],
                color[2] * quad.color[2],
                color[3],
            ];
            let face_color = srgb_to_linear(combined);
            self.push_quad_uv(
                quad.uv_min[0],
                quad.uv_min[1],
                quad.uv_max[0],
                quad.uv_max[1],
                quad.positions,
                quad.local,
                face_color,
            );
        }
    }

    /// Icône d'un item à plusieurs couches (`item/generated` `layer0..4`) :
    /// chaque couche reçoit sa teinte `ItemColors` (fond + taches d'œuf, corps
    /// + liseré de cuir, liquide + bouteille…), au lieu de teinter l'icône
    /// entière.
    pub fn draw_item_layers(&mut self, dst: [f32; 4], item_id: u16, color: [f32; 4]) {
        let ctx = crate::render::item_tint::ItemTintContext::new();
        self.draw_item_layers_ctx(dst, item_id, color, &ctx);
    }

    /// Variante de [`GuiRenderer::draw_item_layers`] avec le contexte de teinte
    /// de la pile (couche 0 teintée par `ItemColors` : cuir `display.color`,
    /// potion/`PotionUtils.getColor`, carte, étoile de feu d'artifice…).
    pub fn draw_item_layers_ctx(
        &mut self,
        dst: [f32; 4],
        item_id: u16,
        color: [f32; 4],
        ctx: &crate::render::item_tint::ItemTintContext,
    ) {
        let Some(layers) = crate::render::item_atlas::item_icon_layers(item_id) else {
            return;
        };
        let Some(name) = crate::minecraft_data::item_name_by_id(item_id as u32) else {
            return;
        };
        for layer in layers.iter() {
            let tint = crate::render::item_tint::rgb(
                crate::render::item_tint::item_color_by_name(name, layer.tint_index, &ctx),
            )
            .unwrap_or(WHITE);
            // Multiplication en sRGB (comme `ItemColors` × texture Vanilla) ;
            // `draw_region` convertit le résultat en linéaire.
            self.draw_region(
                &layer.texture,
                dst,
                [0.0, 0.0, 16.0, 16.0],
                [
                    color[0] * tint[0],
                    color[1] * tint[1],
                    color[2] * tint[2],
                    color[3],
                ],
            );
        }
    }

    /// Dessine l'icône d'une **pile** en appliquant sa teinte `ItemColors`
    /// complète (`ItemTintContext::from_meta` : cuir teinté, potion, carte,
    /// étoile de feu d'artifice…). Les items multi-couches (`item/generated`)
    /// sont composés couche par couche avec le contexte ; sinon la première
    /// texture résolue est dessinée. Retourne `true` si une icône a été émise.
    pub fn draw_stack_icon(
        &mut self,
        dst: [f32; 4],
        stack: crate::inventory::ItemStack,
        meta: Option<&crate::minecraft_data::ItemMeta>,
        alpha: f32,
    ) -> bool {
        if stack.is_empty() {
            return false;
        }
        let ctx = crate::render::item_tint::ItemTintContext::from_meta(meta);
        // Icône multi-couches : toutes les couches présentes dans l'atlas.
        if stack.item
            && crate::render::item_atlas::item_icon_layers(stack.id).is_some_and(|layers| {
                layers.iter().all(|l| self.has_region(&l.texture))
            })
        {
            self.draw_item_layers_ctx(dst, stack.id, [1.0, 1.0, 1.0, alpha], &ctx);
            return true;
        }
        let candidates =
            crate::render::item_atlas::stack_icon_candidates_layered_meta(stack, meta, &ctx);
        if let Some((name, tint)) = crate::render::item_atlas::first_present(&candidates, |n| {
            self.has_region(n)
        }) {
            if let Some(id) = crate::render::item_atlas::item_layers_id(&name) {
                self.draw_item_layers_ctx(dst, id, [1.0, 1.0, 1.0, alpha], &ctx);
            } else {
                self.draw_region(
                    &name,
                    dst,
                    [0.0, 0.0, 16.0, 16.0],
                    [tint[0], tint[1], tint[2], tint[3] * alpha],
                );
            }
            true
        } else {
            false
        }
    }

    /// Quad texturé avec coins et UV locales explicites (parallélogrammes de
    /// l'icône isométrique). Ordre des coins : haut-gauche, haut-droit,
    /// bas-droit, bas-gauche.
    #[allow(clippy::too_many_arguments)]
    fn push_quad_uv(
        &mut self,
        uv_min_x: f32,
        uv_min_y: f32,
        uv_max_x: f32,
        uv_max_y: f32,
        positions: [[f32; 2]; 4],
        local: [[f32; 2]; 4],
        color: [f32; 4],
    ) {
        let uv_min = [uv_min_x, uv_min_y];
        let uv_max = [uv_max_x, uv_max_y];
        // Quads isométriques des icônes de blocs : construits sur la pile
        // (aucune `Vec` par quad, chemin chaud du rendu des listes/objets).
        let mk = |i: usize| GuiVertex {
            position: positions[i],
            uv: local[i],
            uv_min,
            uv_max,
            repeat: [1.0, 1.0],
            color,
        };
        let v = [mk(0), mk(1), mk(2), mk(3)];
        self.vertices
            .extend_from_slice(&[v[0], v[1], v[2], v[0], v[2], v[3]]);
    }

    /// Dessine un sprite en 9-slice (bordures fixes, centre étiré).
    /// `src` = sprite complet [x, y, w, h] en px texture ; `src_bx`/`src_by` = bordures en px texture.
    pub fn draw_nine_slice(
        &mut self,
        name: &str,
        dst: [f32; 4],
        src: [f32; 4],
        src_bx: f32,
        src_by: f32,
        color: [f32; 4],
    ) {
        let [x, y, w, h] = dst;
        let [su, sv, sw, sh] = src;
        let sbx = src_bx.min(sw / 2.0);
        let sby = src_by.min(sh / 2.0);
        // bordures converties en pixels destination
        let ix = ((w / sw) * sbx).min(w / 2.0);
        let iy = ((h / sh) * sby).min(h / 2.0);

        // coins
        self.draw_region(name, [x, y, ix, iy], [su, sv, sbx, sby], color);
        self.draw_region(
            name,
            [x + w - ix, y, ix, iy],
            [su + sw - sbx, sv, sbx, sby],
            color,
        );
        self.draw_region(
            name,
            [x, y + h - iy, ix, iy],
            [su, sv + sh - sby, sbx, sby],
            color,
        );
        self.draw_region(
            name,
            [x + w - ix, y + h - iy, ix, iy],
            [su + sw - sbx, sv + sh - sby, sbx, sby],
            color,
        );
        // bords haut/bas
        if w > ix * 2.0 {
            self.draw_region(
                name,
                [x + ix, y, w - ix * 2.0, iy],
                [su + sbx, sv, sw - sbx * 2.0, sby],
                color,
            );
            self.draw_region(
                name,
                [x + ix, y + h - iy, w - ix * 2.0, iy],
                [su + sbx, sv + sh - sby, sw - sbx * 2.0, sby],
                color,
            );
        }
        // bords gauche/droite
        if h > iy * 2.0 {
            self.draw_region(
                name,
                [x, y + iy, ix, h - iy * 2.0],
                [su, sv + sby, sbx, sh - sby * 2.0],
                color,
            );
            self.draw_region(
                name,
                [x + w - ix, y + iy, ix, h - iy * 2.0],
                [su + sw - sbx, sv + sby, sbx, sh - sby * 2.0],
                color,
            );
        }
        // centre
        if w > ix * 2.0 && h > iy * 2.0 {
            self.draw_region(
                name,
                [x + ix, y + iy, w - ix * 2.0, h - iy * 2.0],
                [su + sbx, sv + sby, sw - sbx * 2.0, sh - sby * 2.0],
                color,
            );
        }
    }

    /// Sous-région avec répétition explicite (utilisé par le nine-slice).
    pub fn draw_region_repeat(
        &mut self,
        name: &str,
        dst: [f32; 4],
        src_px: [f32; 4],
        repeat: [f32; 2],
        color: [f32; 4],
    ) {
        let Some(region) = self.regions.get(name).copied() else {
            return;
        };
        let tex_w = region.tex_w.max(1.0);
        let tex_h = region.tex_h.max(1.0);
        let s0 = [src_px[0] / tex_w, src_px[1] / tex_h];
        let s1 = [
            (src_px[0] + src_px[2]) / tex_w,
            (src_px[1] + src_px[3]) / tex_h,
        ];
        let lerp = |a: [f32; 2], b: [f32; 2], t: [f32; 2]| {
            [a[0] + (b[0] - a[0]) * t[0], a[1] + (b[1] - a[1]) * t[1]]
        };
        let uv_min = lerp(region.uv_min, region.uv_max, s0);
        let uv_max = lerp(region.uv_min, region.uv_max, s1);
        self.push_quad(dst, [0.0, 0.0], uv_min, uv_max, repeat, color);
    }

    /// Portage fidèle de `GuiGraphics.blitNineSliced` : bordures clampées à `dst/2`,
    /// remplissage des zones médianes par échantillon centré / répétition
    /// (`blitRepeating`). `dst` en pixels, `scale` = pixels par unité GUI.
    #[allow(clippy::too_many_arguments)]
    pub fn draw_nine_sliced(
        &mut self,
        name: &str,
        dst: [f32; 4],
        u: f32,
        v: f32,
        uw: f32,
        vh: f32,
        border_x: f32,
        border_y: f32,
        scale: f32,
        color: [f32; 4],
    ) {
        let [x, y, w, h] = dst;
        let wg = w / scale;
        let hg = h / scale;
        let bxg = border_x.min(wg / 2.0);
        let byg = border_y.min(hg / 2.0);
        let eq = |a: f32, b: f32| (a - b).abs() < 0.01;

        if eq(wg, uw) && eq(hg, vh) {
            self.draw_region(name, dst, [u, v, uw, vh], color);
        } else if eq(hg, vh) {
            // 3 tranches horizontales
            self.draw_region(name, [x, y, bxg * scale, h], [u, v, bxg, vh], color);
            let mid_w = wg - 2.0 * bxg;
            let mid_src_full = uw - 2.0 * bxg;
            if mid_w > 0.0 && mid_src_full > 0.0 {
                let used = mid_w.min(mid_src_full);
                let off = (mid_src_full - used) / 2.0;
                let repeat = if used > 0.01 { mid_w / used } else { 1.0 };
                self.draw_region_repeat(
                    name,
                    [x + bxg * scale, y, mid_w * scale, h],
                    [u + bxg + off, v, used, vh],
                    [repeat, 1.0],
                    color,
                );
            }
            self.draw_region(
                name,
                [x + (wg - bxg) * scale, y, bxg * scale, h],
                [u + uw - bxg, v, bxg, vh],
                color,
            );
        } else if eq(wg, uw) {
            // 3 tranches verticales
            self.draw_region(name, [x, y, w, byg * scale], [u, v, uw, byg], color);
            let mid_h = hg - 2.0 * byg;
            let mid_src_full = vh - 2.0 * byg;
            if mid_h > 0.0 && mid_src_full > 0.0 {
                let used = mid_h.min(mid_src_full);
                let off = (mid_src_full - used) / 2.0;
                let repeat = if used > 0.01 { mid_h / used } else { 1.0 };
                self.draw_region_repeat(
                    name,
                    [x, y + byg * scale, w, mid_h * scale],
                    [u, v + byg + off, uw, used],
                    [1.0, repeat],
                    color,
                );
            }
            self.draw_region(
                name,
                [x, y + (hg - byg) * scale, w, byg * scale],
                [u, v + vh - byg, uw, byg],
                color,
            );
        } else {
            // Cas général (9 tranches) — non nécessaire aux widgets actuels.
            self.draw_region(name, dst, [u, v, uw, vh], color);
        }
    }

    /// Quad tuilé plein écran (fond)
    pub fn draw_tiled_fullscreen(&mut self, name: &str, tile_px: f32, color: [f32; 4]) {
        let (w, h) = self.screen;
        let repeat = [(w / tile_px).ceil().max(1.0), (h / tile_px).ceil().max(1.0)];
        let Some(region) = self.regions.get(name).copied() else {
            return;
        };
        self.push_quad(
            [0.0, 0.0, w, h],
            [0.0, 0.0],
            region.uv_min,
            region.uv_max,
            repeat,
            color,
        );
    }

    /// Quad tuilé dans un rectangle donné (utilisé pour les zones de liste).
    pub fn draw_tiled_region(&mut self, name: &str, dst: [f32; 4], tile_px: f32, color: [f32; 4]) {
        let repeat = [
            (dst[2] / tile_px).ceil().max(1.0),
            (dst[3] / tile_px).ceil().max(1.0),
        ];
        let Some(region) = self.regions.get(name).copied() else {
            return;
        };
        self.push_quad(dst, [0.0, 0.0], region.uv_min, region.uv_max, repeat, color);
    }

    fn push_quad(
        &mut self,
        dst: [f32; 4],
        uv0: [f32; 2],
        uv_min: [f32; 2],
        uv_max: [f32; 2],
        repeat: [f32; 2],
        color: [f32; 4],
    ) {
        self.push_quad_rot(dst, uv0, uv_min, uv_max, repeat, color, 0.0, [0.0, 0.0]);
    }

    /// Quad droit avec couleur **déjà** convertie en linéaire (chemins texte /
    /// glyphes : la conversion est faite une fois par chaîne, pas par glyphe).
    #[allow(clippy::too_many_arguments)]
    pub(super) fn push_quad_linear(
        &mut self,
        dst: [f32; 4],
        uv0: [f32; 2],
        uv_min: [f32; 2],
        uv_max: [f32; 2],
        repeat: [f32; 2],
        color: [f32; 4],
    ) {
        let [x, y, w, h] = dst;
        let mk = |pos: [f32; 2], uv: [f32; 2]| GuiVertex {
            position: pos,
            uv,
            uv_min,
            uv_max,
            repeat,
            color,
        };
        let v = [
            mk([x, y], [uv0[0], uv0[1]]),
            mk([x + w, y], [uv0[0] + 1.0, uv0[1]]),
            mk([x + w, y + h], [uv0[0] + 1.0, uv0[1] + 1.0]),
            mk([x, y + h], [uv0[0], uv0[1] + 1.0]),
        ];
        self.vertices
            .extend_from_slice(&[v[0], v[1], v[2], v[0], v[2], v[3]]);
    }

    pub(super) fn push_quad_rot(
        &mut self,
        dst: [f32; 4],
        uv0: [f32; 2],
        uv_min: [f32; 2],
        uv_max: [f32; 2],
        repeat: [f32; 2],
        color: [f32; 4],
        angle: f32,
        pivot: [f32; 2],
    ) {
        let color = srgb_to_linear(color);
        let [x, y, w, h] = dst;
        // La quasi-totalité des quads GUI ne sont pas tournés : éviter
        // `sin_cos` et la branche de rotation (même résultat bit à bit).
        if angle == 0.0 {
            self.push_quad_linear(dst, uv0, uv_min, uv_max, repeat, color);
            return;
        }
        let (s, c) = angle.sin_cos();
        let rot = |p: [f32; 2]| -> [f32; 2] {
            let dx = p[0] - pivot[0];
            let dy = p[1] - pivot[1];
            [pivot[0] + dx * c - dy * s, pivot[1] + dx * s + dy * c]
        };
        // coins : top-left, top-right, bottom-right, bottom-left
        let corners = [
            (rot([x, y]), [uv0[0], uv0[1]]),
            (rot([x + w, y]), [uv0[0] + 1.0, uv0[1]]),
            (rot([x + w, y + h]), [uv0[0] + 1.0, uv0[1] + 1.0]),
            (rot([x, y + h]), [uv0[0], uv0[1] + 1.0]),
        ];
        let mk = |(pos, uv): ([f32; 2], [f32; 2])| GuiVertex {
            position: pos,
            uv,
            uv_min,
            uv_max,
            repeat,
            color,
        };
        let v = [
            mk(corners[0]),
            mk(corners[1]),
            mk(corners[2]),
            mk(corners[3]),
        ];
        self.vertices
            .extend_from_slice(&[v[0], v[1], v[2], v[0], v[2], v[3]]);
    }

    /// Dessine un bouton vanilla (widgets.png) avec états normal/hover/désactivé.
    /// `dst` en pixels, `scale` = échelle GUI. Nine-slice 20×4 comme `AbstractButton`.
    pub fn draw_button_state(&mut self, dst: [f32; 4], disabled: bool, hovered: bool, scale: f32) {
        let v = button_texture_v(disabled, hovered);
        self.draw_nine_sliced(
            "minecraft_textures_gui_widgets",
            dst,
            0.0,
            v,
            200.0,
            20.0,
            20.0,
            4.0,
            scale,
            WHITE,
        );
    }

    /// Dessine un bouton vanilla (widgets.png) avec états normal/hover.
    /// `dst` en pixels, `scale` = échelle GUI.
    pub fn draw_button(&mut self, dst: [f32; 4], hovered: bool, scale: f32) {
        self.draw_button_state(dst, false, hovered, scale);
    }

    /// Dessine un slider Vanilla (`slider.png`) : piste + poignée 8 px.
    /// `dst` en pixels, `scale` = échelle GUI.
    pub fn draw_slider_vanilla(&mut self, dst: [f32; 4], value: f32, hovered: bool, scale: f32) {
        let track_v = 0.0; // piste normale (20 = focus)
        self.draw_nine_sliced(
            "minecraft_textures_gui_slider",
            dst,
            0.0,
            track_v,
            200.0,
            20.0,
            20.0,
            4.0,
            scale,
            WHITE,
        );
        let handle_v = if hovered { 60.0 } else { 40.0 };
        let hx = dst[0] + value.clamp(0.0, 1.0) * (dst[2] - 8.0 * scale);
        let hdst = [hx, dst[1], 8.0 * scale, 20.0 * scale];
        self.draw_nine_sliced(
            "minecraft_textures_gui_slider",
            hdst,
            0.0,
            handle_v,
            200.0,
            20.0,
            20.0,
            4.0,
            scale,
            WHITE,
        );
    }

    /// Dessine un panneau (widgets.png) pour les menus / tooltips.
    pub fn draw_panel(&mut self, dst: [f32; 4], border_px: f32) {
        // widgets.png : bordure d'écran à (0,0) 200x20 sprite similaire
        let [x, y, w, h] = dst;
        let b = border_px;
        // On utilise le fond noir générique de widgets pour un panneau simple
        self.draw_rect(dst, [0.0, 0.0, 0.0, 0.6]);
        let _ = (x, y, w, h, b);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `AbstractButton.getTextureY` de 1.20.1 : ligne 46 = désactivé,
    /// 66 = normal, 86 = survolé (et le survol ne s'applique jamais à un
    /// bouton désactivé). L'ancien mapping (normal 46) rendait les boutons
    /// sombres au repos.
    #[test]
    fn button_texture_rows_follow_abstract_button() {
        assert_eq!(button_texture_v(false, false), 66.0, "normal");
        assert_eq!(button_texture_v(false, true), 86.0, "survolé");
        assert_eq!(button_texture_v(true, false), 46.0, "désactivé");
        assert_eq!(
            button_texture_v(true, true),
            46.0,
            "désactivé prioritaire sur le survol"
        );
        // Les trois états doivent rester distincts (régression du mapping
        // inversé normal/désactivé).
        assert_ne!(
            button_texture_v(false, false),
            button_texture_v(true, false)
        );
        assert_ne!(button_texture_v(false, true), button_texture_v(false, false));
    }

    /// Couleurs réellement lues dans `widgets.png` aux lignes utilisées par
    /// `draw_button_state` (nine-slice 20×4 : le centre est échantillonné dans
    /// la zone médiane du sprite) : normal ≈ 111, désactivé ≈ 44, survolé
    /// ≈ 117 avec un liseré ≈ 175.
    #[test]
    fn button_texture_rows_match_widgets_png() {
        let image = image::open("assets/minecraft/textures/gui/widgets.png")
            .expect("widgets.png")
            .to_rgba8();
        // Pixel de remplissage au centre du sprite (x=2 : intérieur du bord
        // gauche ; y = v+5 : zone médiane répétée par le nine-slice).
        let fill = |v: f32| image.get_pixel(2, v as u32 + 5)[0] as i32;
        // Liseré vertical intérieur (x=1, y = v+1 pour normal/désactivé,
        // v+2 pour le survolé qui a un contour blanc en v).
        let bevel = |v: f32, dy: u32| image.get_pixel(1, v as u32 + dy)[0] as i32;

        let disabled = fill(button_texture_v(true, false));
        let normal = fill(button_texture_v(false, false));
        let hovered = fill(button_texture_v(false, true));
        assert!((40..=50).contains(&disabled), "désactivé {disabled}");
        assert!((105..=120).contains(&normal), "normal {normal}");
        assert!((110..=125).contains(&hovered), "survolé {hovered}");

        let normal_bevel = bevel(button_texture_v(false, false), 1);
        let hovered_bevel = bevel(button_texture_v(false, true), 2);
        assert!(
            (165..=180).contains(&normal_bevel),
            "liseré normal {normal_bevel}"
        );
        assert!(
            (168..=182).contains(&hovered_bevel),
            "liseré survolé {hovered_bevel}"
        );
        // Le sprite survolé a un contour blanc, le normal un contour noir.
        assert_eq!(image.get_pixel(0, 86)[0], 255);
        assert_eq!(image.get_pixel(0, 66)[0], 0);
    }

    /// Le chemin rapide sRGB (table 8 bits) donne **exactement** les mêmes
    /// bits que `powf(2.4)` pour les niveaux `n/255`, et les valeurs hors
    /// grille retombent sur la formule lente.
    #[test]
    fn srgb_lut_exacte_et_repli() {
        for b in 0..=255u16 {
            let c = b as f32 / 255.0;
            assert_eq!(
                srgb_channel_to_linear(c).to_bits(),
                srgb_channel_to_linear_slow(c).to_bits(),
                "octet {b}"
            );
        }
        for c in [0.0f32, 1.0, 0.25, 0.5, 0.123_456, 0.650_5, 0.04045, 0.999] {
            assert_eq!(
                srgb_channel_to_linear(c).to_bits(),
                srgb_channel_to_linear_slow(c).to_bits(),
                "c={c}"
            );
        }
        let col = [0x80 as f32 / 255.0, 1.0, 0x20 as f32 / 255.0, 0.7];
        let lin = srgb_to_linear(col);
        assert_eq!(lin[0].to_bits(), srgb_channel_to_linear_slow(col[0]).to_bits());
        assert_eq!(lin[1], 1.0);
        assert_eq!(lin[2].to_bits(), srgb_channel_to_linear_slow(col[2]).to_bits());
        assert_eq!(lin[3], 0.7);
    }

    /// **Mesure reproductible** (`#[ignore]`) : conversion sRGB → linéaire de
    /// 400 000 canaux `n/255` par `powf(2.4)` contre la table 8 bits.
    /// `cargo test --bin minecraft_rs --profile test bench_srgb -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn bench_srgb_lut_vers_powf() {
        use std::time::Instant;
        const N: usize = 400_000;
        let mut best_slow = f64::MAX;
        let mut best_fast = f64::MAX;
        let mut acc = 0u32;
        for _ in 0..3 {
            let t = Instant::now();
            let mut sum = 0.0f32;
            for i in 0..N {
                let b = (i % 255 + 1) as u8;
                sum += srgb_channel_to_linear_slow(b as f32 / 255.0);
            }
            best_slow = best_slow.min(t.elapsed().as_secs_f64() * 1000.0);
            acc ^= sum.to_bits();
            let t = Instant::now();
            let mut sum = 0.0f32;
            for i in 0..N {
                let b = (i % 255 + 1) as u8;
                sum += srgb_channel_to_linear(b as f32 / 255.0);
            }
            best_fast = best_fast.min(t.elapsed().as_secs_f64() * 1000.0);
            acc ^= sum.to_bits();
        }
        std::hint::black_box(acc);
        println!(
            "[bench_srgb] {N} canaux : powf {best_slow:.3} ms → table {best_fast:.3} ms (×{:.2})",
            best_slow / best_fast.max(1e-9)
        );
        assert!(best_fast < best_slow);
    }

    /// La conversion des couleurs GUI vers le linéaire (atlas sRGB + swapchain
    /// sRGB) reproduit bien le gris sRGB Vanilla : 0x404040 ne doit pas
    /// ressortir à ~0x898989.
    #[test]
    fn gui_srgb_color_round_trip() {
        let encode = |c: f32| {
            if c <= 0.003_130_8 {
                c * 12.92
            } else {
                1.055 * c.powf(1.0 / 2.4) - 0.055
            }
        };
        for level in [0x40u8, 0x80, 0xC0] {
            let srgb = level as f32 / 255.0;
            let linear = srgb_channel_to_linear(srgb);
            let displayed = encode(linear);
            assert!(
                (displayed - srgb).abs() * 255.0 < 0.5,
                "gris {level:#04x} → {:.0}",
                displayed * 255.0
            );
            // Sans conversion, la même couleur passée telle quelle dans le
            // shader puis encodée par la swapchain ressort beaucoup plus
            // claire (c'est le « pâle » d'origine).
            let wrong = encode(srgb);
            assert!(
                wrong > srgb + 0.1,
                "0x{level:02x} non converti devrait être délavé"
            );
        }
        // Le facteur d'ombrage 0.65 (face gauche d'un item) doit rester dans
        // la plage sombre attendue, pas devenir ~0.87 (délavé).
        let shaded = encode(srgb_channel_to_linear(0.650_5));
        assert!(
            (shaded - 0.650_5).abs() < 1.0e-5,
            "facteur d'ombrage {shaded}"
        );
    }
}
