// ui/screens/options.rs — écran Options (OptionsScreen) et sous-écrans à layout direct.
use crate::gui_layout::{align_in_rectangle, Element, Grid, Settings};
use crate::options::{self as opts, Cell, SubScreen, Widget};
use crate::render::gui::GuiRenderer;
use crate::ui::{draw_button_labeled, draw_list_area, hit, rect_u, WHITE};

/// Layout des options
pub struct SettingsLayout {
    pub rdist: [f32; 4],
    pub sens: [f32; 4],
    pub fov: [f32; 4],
    pub done: [f32; 4],
}

impl SettingsLayout {
    pub fn new(gw: f32, gh: f32, scale: f32) -> Self {
        let cx = gw / 2.0;
        let i = gh / 4.0 + 16.0;
        let bw = 200.0;
        let bh = 20.0;
        Self {
            rdist: rect_u(cx - bw / 2.0, i, bw, bh, scale),
            sens: rect_u(cx - bw / 2.0, i + 24.0, bw, bh, scale),
            fov: rect_u(cx - bw / 2.0, i + 48.0, bw, bh, scale),
            done: rect_u(cx - bw / 2.0, i + 96.0, bw, bh, scale),
        }
    }
}

// ───────────────────── Options (OptionsScreen Vanilla) ───────────────────────

/// Layout de l'écran Options (grille 2 colonnes Vanilla).
pub struct OptionsLayout {
    pub fov: [f32; 4],
    pub online: [f32; 4],
    pub buttons: [[f32; 4]; 10], // Skin, Sounds, Video, Controls, Language, Chat, Packs, Accessibility, Telemetry, Credits
    pub done: [f32; 4],
    pub title_y: f32,
}

/// Reproduit `OptionsScreen.init()` : GridLayout à 2 colonnes, padding
/// horizontal 5 / bas 4, alignement horizontal centré ; FOV + Online en haut,
/// spacer 26, 10 boutons d'écran, puis Done (200×20, span 2, padding haut 6).
/// Alignement final : `FrameLayout.alignInRectangle(..., 0.5, 0.0)` à `height/6−12`.
pub fn options_layout(gw: f32, gh: f32, scale: f32) -> OptionsLayout {
    let mut g = Grid::new(2);
    let cell = Settings {
        padding_left: 5,
        padding_right: 5,
        padding_top: 0,
        padding_bottom: 4,
        x_alignment: 0.5,
        y_alignment: 0.0,
    };
    {
        let s = g.default_cell_setting();
        *s = cell;
    }
    g.add(Element::new(150, 20)); // FOV (slider 150)
    g.add(Element::new(150, 20)); // Online...
    g.add_span(Element::new(0, 26), 2, cell); // spacer (hérite des settings de cellule)
    for _ in 0..10 {
        g.add(Element::new(150, 20));
    }
    let done_s = Settings {
        padding_top: 6,
        ..cell
    }; // newCellSettings().paddingTop(6)
    g.add_span(Element::new(200, 20), 2, done_s);

    let (pos, w, h) = g.arrange(0, 0);
    let (ox, oy) = align_in_rectangle(0, gh as i32 / 6 - 12, gw as i32, gh as i32, w, h, 0.5, 0.0);

    let rect = |i: usize, bw: f32, bh: f32| -> [f32; 4] {
        let (x, y) = pos[i];
        [
            (ox + x) as f32 * scale,
            (oy + y) as f32 * scale,
            bw * scale,
            bh * scale,
        ]
    };

    let mut buttons = [[0.0f32; 4]; 10];
    for (k, b) in buttons.iter_mut().enumerate() {
        *b = rect(3 + k, 150.0, 20.0);
    }

    OptionsLayout {
        fov: rect(0, 150.0, 20.0),
        online: rect(1, 150.0, 20.0),
        buttons,
        done: rect(13, 200.0, 20.0),
        title_y: 15.0 * scale,
    }
}

/// Slider Vanilla (`AbstractSliderButton`) : piste + poignée `slider.png` 8 px, texte centré.
pub fn draw_slider(
    gui: &mut GuiRenderer,
    scale: f32,
    rect: [f32; 4],
    value: f32,
    label: &str,
    hovered: bool,
) {
    gui.draw_slider_vanilla(rect, value, hovered, scale);
    let tw = gui.text_width(label, scale);
    let hg = rect[3] / scale;
    let ty = rect[1] + (((hg - 9.0) / 2.0).floor() + 1.0) * scale;
    gui.draw_text(label, rect[0] + (rect[2] - tw) / 2.0, ty, scale, WHITE);
}

/// Titre d'écran Vanilla (OptionsScreen) : centré en (width/2, 15).
pub fn draw_options_title(gui: &mut GuiRenderer, title: &str, scale: f32, y: f32) {
    let (w, _) = gui.screen;
    let tw = gui.text_width(title, scale);
    gui.draw_text(title, (w - tw) / 2.0, y, scale, [1.0, 1.0, 1.0, 1.0]);
}

/// Dessine un sous-écran d'options (OptionsList Vanilla : liste + scrollbar + Done).
pub fn draw_options_sub(
    gui: &mut GuiRenderer,
    scale: f32,
    gw: f32,
    gh: f32,
    title: &str,
    title_y: f32,
    entries: &[crate::options::Entry],
    scroll: f64,
    mouse: (f32, f32),
    two_footer: bool,
    in_game: bool,
) {
    use crate::options as opt;
    let width = gw as i32;
    let height = gh as i32;
    let (sw, _sh) = gui.screen;

    crate::ui::draw_screen_background(gui, scale, in_game);
    let y0 = opt::list_y0() as f32 * scale;
    let y1 = opt::list_y1(height) as f32 * scale;
    draw_list_area(gui, scale, [0.0, y0, sw, y1 - y0]);

    // Titre (position selon l'écran : y=20 sauf Mouse Settings y=5)
    let tw = gui.text_width(title, scale);
    gui.draw_text(title, (sw - tw) / 2.0, title_y * scale, scale, WHITE);

    // Entrées
    for (i, e) in entries.iter().enumerate() {
        let top = opt::row_top(scroll, i, height);
        if top + opt::ITEM_HEIGHT < opt::list_y0() || top > opt::list_y1(height) {
            continue;
        }
        let rects = opt::widget_rects(e, width, top);
        for (ci, r) in rects.iter().enumerate() {
            if let Some(c) = opt::cell_at_ref(e, ci) {
                let pr = [r[0] * scale, r[1] * scale, r[2] * scale, r[3] * scale];
                let hovered = hit(pr, mouse.0, mouse.1);
                match &c.widget {
                    crate::options::Widget::Slider { .. } => {
                        draw_slider(gui, scale, pr, c.fraction() as f32, &c.label(), hovered)
                    }
                    _ => draw_button_labeled(
                        gui,
                        pr,
                        &c.label(),
                        hovered,
                        !crate::options::option_enabled(c.opt),
                        scale,
                    ),
                }
            }
        }
    }

    // Scrollbar (Vanilla)
    let n = entries.len();
    let ms = opt::max_scroll(n, height);
    if ms > 0.0 {
        let sbx = opt::scrollbar_x(width) as f32 * scale;
        gui.draw_rect([sbx, y0, 6.0 * scale, y1 - y0], [0.0, 0.0, 0.0, 1.0]);
        let inner = (opt::list_y1(height) - opt::list_y0()) as f32;
        let max_pos = (n as f32) * opt::ITEM_HEIGHT as f32;
        let mut thumb = (inner * inner) / max_pos.max(1.0);
        thumb = thumb.clamp(32.0, inner - 8.0);
        let k = (scroll as f32) * (inner - thumb) / ms as f32 + opt::list_y0() as f32;
        let k = k.max(opt::list_y0() as f32);
        gui.draw_rect(
            [sbx, k * scale, 6.0 * scale, thumb * scale],
            [0.5, 0.5, 0.5, 1.0],
        );
        gui.draw_rect(
            [sbx, k * scale, 5.0 * scale, (thumb - 1.0).max(1.0) * scale],
            [0.75, 0.75, 0.75, 1.0],
        );
    }

    // Pied de page : 1 bouton Done (200×20) ou 2 boutons (Accessibility).
    if two_footer {
        let guide = [
            (gw / 2.0 - 155.0) * scale,
            (gh - 27.0) * scale,
            150.0 * scale,
            20.0 * scale,
        ];
        let done = [
            (gw / 2.0 + 5.0) * scale,
            (gh - 27.0) * scale,
            150.0 * scale,
            20.0 * scale,
        ];
        draw_button_labeled(
            gui,
            guide,
            &crate::ui::lang_or("options.accessibility.link", "Accessibility Guide..."),
            hit(guide, mouse.0, mouse.1),
            false,
            scale,
        );
        draw_button_labeled(
            gui,
            done,
            &crate::ui::lang_or("gui.done", "Done"),
            hit(done, mouse.0, mouse.1),
            false,
            scale,
        );
    } else {
        let done = [
            (gw / 2.0 - 100.0) * scale,
            (gh - 27.0) * scale,
            200.0 * scale,
            20.0 * scale,
        ];
        draw_button_labeled(
            gui,
            done,
            &crate::ui::lang_or("gui.done", "Done"),
            hit(done, mouse.0, mouse.1),
            false,
            scale,
        );
    }
}

// ───────────────── Sous-écrans à layout direct (Skin / Controls) ─────────────

/// Un widget positionné directement (Skin / Controls).
pub struct DirectWidget {
    pub rect: [f32; 4],
    pub cell: Cell,
}

/// Layout direct d'un sous-écran.
pub struct DirectLayout {
    pub widgets: Vec<DirectWidget>,
    pub done: [f32; 4],
    /// Boutons de navigation : (rect, label, action_id).
    pub nav: Vec<([f32; 4], String, u8)>,
    pub title: &'static str,
    pub title_y: f32,
}

/// Reproduit `SkinCustomizationScreen.init()` et `ControlsScreen.init()`.
pub fn direct_layout(
    sub: SubScreen,
    gw: f32,
    gh: f32,
    scale: f32,
    s: &opts::OptionsState,
) -> DirectLayout {
    let mk = |opt, x: f32, y: f32, w: f32| DirectWidget {
        rect: [x * scale, y * scale, w * scale, 20.0 * scale],
        cell: Cell {
            opt,
            caption: opts::caption(opt),
            widget: opts::widget(opt, s),
        },
    };
    let mut widgets = Vec::new();
    let mut nav: Vec<([f32; 4], String, u8)> = Vec::new();
    let done;

    match sub {
        SubScreen::Skin => {
            // 7 parties du modèle + Main Hand, en 2 colonnes (pas de 24 en Y).
            let parts = [
                opts::Opt::Cape,
                opts::Opt::Jacket,
                opts::Opt::LeftSleeve,
                opts::Opt::RightSleeve,
                opts::Opt::LeftPantsLeg,
                opts::Opt::RightPantsLeg,
                opts::Opt::Hat,
            ];
            let mut all: Vec<opts::Opt> = parts.to_vec();
            all.push(opts::Opt::MainHand);
            for (idx, opt) in all.iter().enumerate() {
                let col = (idx % 2) as f32;
                let row = (idx / 2) as f32;
                widgets.push(mk(
                    *opt,
                    gw / 2.0 - 155.0 + col * 160.0,
                    gh / 6.0 + 24.0 * row,
                    150.0,
                ));
            }
            let mut i = all.len();
            if i % 2 == 1 {
                i += 1;
            }
            done = [
                (gw / 2.0 - 100.0) * scale,
                (gh / 6.0 + 24.0 * (i / 2) as f32) * scale,
                200.0 * scale,
                20.0 * scale,
            ];
        }
        SubScreen::Controls => {
            let left = gw / 2.0 - 155.0;
            let right = left + 160.0;
            let mut k = gh / 6.0 - 12.0;
            nav.push((
                [left * scale, k * scale, 150.0 * scale, 20.0 * scale],
                crate::ui::lang_or("options.mouse_settings", "Mouse Settings..."),
                1,
            ));
            nav.push((
                [right * scale, k * scale, 150.0 * scale, 20.0 * scale],
                crate::ui::lang_or("controls.keybinds", "Key Binds..."),
                2,
            ));
            k += 24.0;
            widgets.push(mk(opts::Opt::ToggleCrouch, left, k, 150.0));
            widgets.push(mk(opts::Opt::ToggleSprint, right, k, 150.0));
            k += 24.0;
            widgets.push(mk(opts::Opt::AutoJump, left, k, 150.0));
            widgets.push(mk(opts::Opt::OperatorItemsTab, right, k, 150.0));
            k += 24.0;
            done = [
                (gw / 2.0 - 100.0) * scale,
                k * scale,
                200.0 * scale,
                20.0 * scale,
            ];
        }
        _ => {
            done = [0.0; 4];
        }
    }

    DirectLayout {
        widgets,
        done,
        nav,
        title: sub.title(),
        title_y: sub.title_y(),
    }
}

/// Dessine un sous-écran à layout direct.
pub fn draw_direct(
    gui: &mut GuiRenderer,
    scale: f32,
    layout: &DirectLayout,
    mouse: (f32, f32),
    in_game: bool,
) {
    crate::ui::draw_screen_background(gui, scale, in_game);
    let (sw, _) = gui.screen;
    let tw = gui.text_width(layout.title, scale);
    gui.draw_text(
        layout.title,
        (sw - tw) / 2.0,
        layout.title_y * scale,
        scale,
        WHITE,
    );
    for w in &layout.widgets {
        let hovered = hit(w.rect, mouse.0, mouse.1);
        match &w.cell.widget {
            Widget::Slider { .. } => draw_slider(
                gui,
                scale,
                w.rect,
                w.cell.fraction() as f32,
                &w.cell.label(),
                hovered,
            ),
            _ => draw_button_labeled(
                gui,
                w.rect,
                &w.cell.label(),
                hovered,
                !opts::option_enabled(w.cell.opt),
                scale,
            ),
        }
    }
    for (r, label, _) in &layout.nav {
        draw_button_labeled(gui, *r, label, hit(*r, mouse.0, mouse.1), false, scale);
    }
    draw_button_labeled(
        gui,
        layout.done,
        &crate::ui::lang_or("gui.done", "Done"),
        hit(layout.done, mouse.0, mouse.1),
        false,
        scale,
    );
}
