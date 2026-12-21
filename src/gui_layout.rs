// gui_layout.rs - Portage du moteur de layout Vanilla (Minecraft 1.20.1).
//
// Traduction fidèle de :
//   - `client/gui/layouts/LayoutSettings.java`
//   - `client/gui/layouts/GridLayout.java` (+ `RowHelper`, `AbstractChildWrapper` d'`AbstractLayout`)
//   - `client/gui/layouts/LinearLayout.java`
//   - `client/gui/layouts/FrameLayout.java` (`alignInRectangle`)
//
// Les écrans Vanilla construisent leur interface via ces layouts ; les reproduire
// garantit des positions identiques au pixel près, indépendamment de la résolution.

/// `Divisor` de Mojang : répartit `numerator` en `denominator` parts (les premières
/// reçoivent la part excédentaire).
struct Divisor {
    quotient: i32,
    modulo: i32,
    pos: i32,
}

impl Divisor {
    fn new(numerator: i32, denominator: i32) -> Self {
        debug_assert!(denominator >= 1);
        Self {
            quotient: numerator / denominator,
            modulo: numerator % denominator,
            pos: 0,
        }
    }
    fn next_int(&mut self) -> i32 {
        let mut i = self.quotient;
        if self.pos < self.modulo {
            i += 1;
        }
        self.pos += 1;
        i
    }
}

/// `LayoutSettings.LayoutSettingsImpl` : padding + alignement d'un enfant.
#[derive(Clone, Copy)]
pub struct Settings {
    pub padding_left: i32,
    pub padding_top: i32,
    pub padding_right: i32,
    pub padding_bottom: i32,
    pub x_alignment: f32,
    pub y_alignment: f32,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            padding_left: 0,
            padding_top: 0,
            padding_right: 0,
            padding_bottom: 0,
            x_alignment: 0.0,
            y_alignment: 0.0,
        }
    }
}

impl Settings {
    pub fn defaults() -> Self {
        Self::default()
    }
    pub fn padding_horizontal(mut self, v: i32) -> Self {
        self.padding_left = v;
        self.padding_right = v;
        self
    }
    pub fn padding_vertical(mut self, v: i32) -> Self {
        self.padding_top = v;
        self.padding_bottom = v;
        self
    }
    pub fn padding_bottom(mut self, v: i32) -> Self {
        self.padding_bottom = v;
        self
    }
    pub fn padding_top(mut self, v: i32) -> Self {
        self.padding_top = v;
        self
    }
    pub fn align_horizontally_center(mut self) -> Self {
        self.x_alignment = 0.5;
        self
    }
    pub fn align(mut self, x: f32, y: f32) -> Self {
        self.x_alignment = x;
        self.y_alignment = y;
        self
    }
}

/// Taille + settings d'un élément de layout (le widget lui-même).
#[derive(Clone, Copy)]
pub struct Element {
    pub width: i32,
    pub height: i32,
    pub settings: Settings,
}

impl Element {
    pub fn new(width: i32, height: i32) -> Self {
        Self {
            width,
            height,
            settings: Settings::defaults(),
        }
    }
    pub fn with_settings(width: i32, height: i32, settings: Settings) -> Self {
        Self {
            width,
            height,
            settings,
        }
    }
}

fn lerp(t: f32, a: f32, b: f32) -> f32 {
    a + t * (b - a)
}

/// `AbstractChildWrapper.setX` : applique padding + alignement horizontal.
fn child_x(pos: i32, cell_width: i32, el: &Element) -> i32 {
    let a = el.settings.padding_left as f32;
    let b = (cell_width - el.width - el.settings.padding_right) as f32;
    lerp(el.settings.x_alignment, a, b) as i32 + pos
}

/// `AbstractChildWrapper.setY`.
fn child_y(pos: i32, cell_height: i32, el: &Element) -> i32 {
    let a = el.settings.padding_top as f32;
    let b = (cell_height - el.height - el.settings.padding_bottom) as f32;
    lerp(el.settings.y_alignment, a, b).round() as i32 + pos
}

/// Une cellule d'un `GridLayout`.
struct Cell {
    element: Element,
    row: i32,
    col: i32,
    occ_rows: i32,
    occ_cols: i32,
}

/// `GridLayout` avec `RowHelper(columns)`.
pub struct Grid {
    columns: i32,
    index: i32,
    cells: Vec<Cell>,
    default_settings: Settings,
    column_spacing: i32,
    row_spacing: i32,
}

impl Grid {
    pub fn new(columns: i32) -> Self {
        Self {
            columns,
            index: 0,
            cells: Vec::new(),
            default_settings: Settings::defaults(),
            column_spacing: 0,
            row_spacing: 0,
        }
    }

    pub fn spacing(mut self, v: i32) -> Self {
        self.column_spacing = v;
        self.row_spacing = v;
        self
    }

    pub fn default_cell_setting(&mut self) -> &mut Settings {
        &mut self.default_settings
    }

    /// `RowHelper.addChild` : place l'élément à la suite, éventuellement sur
    /// plusieurs colonnes.
    pub fn add(&mut self, el: Element) {
        self.add_span(el, 1, self.default_settings);
    }
    pub fn add_span(&mut self, el: Element, occ_cols: i32, settings: Settings) {
        let mut i = self.index / self.columns;
        let mut j = self.index % self.columns;
        if j + occ_cols > self.columns {
            i += 1;
            j = 0;
            self.index = round_toward(self.index, self.columns);
        }
        self.index += occ_cols;
        self.cells.push(Cell {
            element: Element { settings, ..el },
            row: i,
            col: j,
            occ_rows: 1,
            occ_cols,
        });
    }

    /// `GridLayout.arrangeElements` depuis une position (gx, gy). Retourne la
    /// position `(x, y)` de chaque élément ajouté, puis la taille du grid.
    pub fn arrange(&self, gx: i32, gy: i32) -> (Vec<(i32, i32)>, i32, i32) {
        let max_row = self
            .cells
            .iter()
            .map(|c| c.row + c.occ_rows - 1)
            .max()
            .unwrap_or(0);
        let max_col = self
            .cells
            .iter()
            .map(|c| c.col + c.occ_cols - 1)
            .max()
            .unwrap_or(0);
        let ncol = (max_col + 1) as usize;
        let nrow = (max_row + 1) as usize;
        let mut col_w = vec![0i32; ncol];
        let mut row_h = vec![0i32; nrow];

        for c in &self.cells {
            let full_w = c.element.width
                + c.element.settings.padding_left
                + c.element.settings.padding_right;
            let full_h = c.element.height
                + c.element.settings.padding_top
                + c.element.settings.padding_bottom;
            let kw = full_w - (c.occ_cols - 1) * self.column_spacing;
            let kh = full_h - (c.occ_rows - 1) * self.row_spacing;
            let mut d = Divisor::new(kh, c.occ_rows);
            for r in c.row..=c.row + c.occ_rows - 1 {
                row_h[r as usize] = row_h[r as usize].max(d.next_int());
            }
            let mut d2 = Divisor::new(kw, c.occ_cols);
            for cc in c.col..=c.col + c.occ_cols - 1 {
                col_w[cc as usize] = col_w[cc as usize].max(d2.next_int());
            }
        }

        let mut col_pos = vec![0i32; ncol];
        let mut row_pos = vec![0i32; nrow];
        for j in 1..ncol {
            col_pos[j] = col_pos[j - 1] + col_w[j - 1] + self.column_spacing;
        }
        for i in 1..nrow {
            row_pos[i] = row_pos[i - 1] + row_h[i - 1] + self.row_spacing;
        }

        let mut out = Vec::with_capacity(self.cells.len());
        for c in &self.cells {
            let base_x = gx + col_pos[c.col as usize];
            let base_y = gy + row_pos[c.row as usize];
            let cell_width: i32 = (c.col..=c.col + c.occ_cols - 1)
                .map(|j| col_w[j as usize])
                .sum::<i32>()
                + self.column_spacing * (c.occ_cols - 1);
            let cell_height: i32 = (c.row..=c.row + c.occ_rows - 1)
                .map(|i| row_h[i as usize])
                .sum::<i32>()
                + self.row_spacing * (c.occ_rows - 1);
            out.push((
                child_x(base_x, cell_width, &c.element),
                child_y(base_y, cell_height, &c.element),
            ));
        }

        let width = col_pos[ncol - 1] + col_w[ncol - 1];
        let height = row_pos[nrow - 1] + row_h[nrow - 1];
        (out, width, height)
    }
}

/// `FrameLayout.alignInRectangle` : place un élément de taille (w,h) dans le
/// rectangle (x0,y0,rw,rh) avec les fractions d'alignement (ax, ay).
pub fn align_in_rectangle(
    x0: i32,
    y0: i32,
    rw: i32,
    rh: i32,
    w: i32,
    h: i32,
    ax: f32,
    ay: f32,
) -> (i32, i32) {
    let x = x0 + lerp(ax, 0.0, (rw - w) as f32) as i32;
    let y = y0 + lerp(ay, 0.0, (rh - h) as f32) as i32;
    (x, y)
}

/// `Mth.roundToward(value, divisor)` : arrondit vers le bas au multiple de divisor.
fn round_toward(value: i32, divisor: i32) -> i32 {
    if divisor <= 0 {
        value
    } else {
        value - value.rem_euclid(divisor)
    }
}

/// `LinearLayout` : disposition HORIZONTALE ou VERTICALE avec espacement réparti.
pub struct Linear {
    pub orientation_horizontal: bool,
    pub children: Vec<Element>,
}

impl Linear {
    pub fn new(horizontal: bool) -> Self {
        Self {
            orientation_horizontal: horizontal,
            children: Vec::new(),
        }
    }
    pub fn add(&mut self, el: Element) {
        self.children.push(el);
    }

    /// `arrangeElements` depuis un rectangle (x, y, w, h) donné (comme
    /// `LinearLayout(x,y,w,h,orientation)`).
    pub fn arrange(&self, x: i32, y: i32, w: i32, h: i32) -> Vec<(i32, i32)> {
        if self.children.is_empty() {
            return Vec::new();
        }
        let primary_len = |e: &Element| {
            if self.orientation_horizontal {
                e.width
            } else {
                e.height
            }
        };
        let secondary_len = |e: &Element| {
            if self.orientation_horizontal {
                e.height
            } else {
                e.width
            }
        };

        let mut total = 0;
        let mut sec = if self.orientation_horizontal { h } else { w };
        for c in &self.children {
            total += primary_len(c);
            sec = sec.max(secondary_len(c));
        }
        let primary_size = if self.orientation_horizontal { w } else { h };
        let extra = primary_size - total;

        let mut out = Vec::with_capacity(self.children.len());
        let mut pos = if self.orientation_horizontal { x } else { y };
        let first = &self.children[0];
        out.push(if self.orientation_horizontal {
            (pos, y)
        } else {
            (x, pos)
        });
        pos += primary_len(first);

        if self.children.len() >= 2 {
            let mut d = Divisor::new(extra, self.children.len() as i32 - 1);
            for c in &self.children[1..] {
                pos += d.next_int();
                out.push(if self.orientation_horizontal {
                    (pos, y)
                } else {
                    (x, pos)
                });
                pos += primary_len(c);
            }
        }

        // Alignement secondaire (par défaut en haut/à gauche).
        for (i, c) in self.children.iter().enumerate() {
            let _ = (sec, c, i);
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn align_center_horizontal() {
        // Élément 320 de large centré dans 640 → x = 160 ; y aligné en haut.
        assert_eq!(
            align_in_rectangle(0, 40, 640, 480, 320, 20, 0.5, 0.0),
            (160, 40)
        );
    }

    #[test]
    fn grid_two_columns_padding() {
        // Reproduit OptionsScreen : 2 colonnes de boutons 150×20,
        // paddingHorizontal(5), paddingBottom(4), alignHorizontallyCenter.
        let mut g = Grid::new(2);
        {
            let s = g.default_cell_setting();
            s.padding_left = 5;
            s.padding_right = 5;
            s.padding_bottom = 4;
            s.x_alignment = 0.5;
        }
        g.add(Element::new(150, 20));
        g.add(Element::new(150, 20));
        let (pos, w, h) = g.arrange(0, 0);
        assert_eq!(pos, vec![(5, 0), (165, 0)]);
        assert_eq!((w, h), (320, 24));
    }

    #[test]
    fn grid_spacer_spans_two_columns() {
        // 2 enfants, puis un spacer de 26 sur 2 colonnes → le 4e va en ligne 2.
        let mut g = Grid::new(2);
        g.add(Element::new(150, 20));
        g.add(Element::new(150, 20));
        g.add_span(Element::new(0, 26), 2, Settings::defaults());
        g.add(Element::new(150, 20));
        let (_, w, h) = g.arrange(0, 0);
        assert_eq!(w, 300);
        // hauteur : ligne0 (20) + ligne1 (26) + ligne2 (20) = 66
        assert_eq!(h, 66);
    }
}
