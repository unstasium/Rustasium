// app/click_options.rs - clics des ecrans Settings / OptionsSub.
use crate::*;

impl App {
    /// Clics des ecrans Settings et sous-ecrans d'options.
    pub fn on_click_options(&mut self, mx: f32, my: f32, scale: f32, gw: f32, gh: f32) {
        match self.game_state {
            GameState::Settings => {
                let l = menu::options_layout(gw, gh, scale);
                if menu::hit(l.fov, mx, my) {
                    // Slider FOV : valeur selon la position horizontale (handle 8px).
                    let handle_w = 8.0 * scale;
                    let usable = (l.fov[2] - handle_w).max(1.0);
                    let t = ((mx - l.fov[0]) / usable).clamp(0.0, 1.0) as f64;
                    options::set_slider(options::Opt::Fov, &mut self.opts, t);
                    self.dragging_slider = Some((options::Opt::Fov, l.fov));
                    let fov = self.opts.get(options::Opt::Fov) as f32;
                    if let Some(p) = &mut self.player {
                        p.camera.settings.fov_base = fov;
                    }
                } else if menu::hit(l.online, mx, my) {
                    self.options_sub = options::SubScreen::Online;
                    self.options_scroll = 0.0;
                    self.game_state = GameState::OptionsSub;
                } else if menu::hit(l.done, mx, my) {
                    self.game_state = self.prev_game_state.unwrap_or(GameState::MainMenu);
                } else {
                    for (i, b) in l.buttons.iter().enumerate() {
                        if menu::hit(*b, mx, my) {
                            // Bouton 4 = Language… → écran dédié (pas un sous-écran d'options)
                            // Boutons spéciaux (pas des sous-écrans d'options)
                            if i == 4 {
                                self.select_current_language();
                                self.language_prev = GameState::Settings;
                                self.game_state = GameState::Language;
                                break;
                            }
                            if i == 6 {
                                // `OptionsScreen` → `PackSelectionScreen` avec le
                                // repository de packs de ressources (`resourcepacks/`).
                                menu::open_resource_packs();
                                self.packs_return = GameState::Settings;
                                self.game_state = GameState::DataPacks;
                                break;
                            }
                            if i == 8 {
                                self.telemetry_prev = GameState::Settings;
                                self.game_state = GameState::Telemetry;
                                break;
                            }
                            if i == 9 {
                                self.credits_scroll = 0.0;
                                self.credits_prev = GameState::Settings;
                                self.game_state = GameState::Credits;
                                break;
                            }
                            let sub = match i {
                                0 => Some(options::SubScreen::Skin),
                                1 => Some(options::SubScreen::Sound),
                                2 => Some(options::SubScreen::Video),
                                3 => Some(options::SubScreen::Controls),
                                5 => Some(options::SubScreen::Chat),
                                7 => Some(options::SubScreen::Accessibility),
                                _ => None,
                            };
                            if let Some(sub) = sub {
                                self.options_sub = sub;
                                self.options_scroll = 0.0;
                                // Fullscreen Resolution : relit les modes du moniteur
                                // à l'ouverture de l'écran (Vanilla `init()`).
                                if sub == options::SubScreen::Video {
                                    self.refresh_video_modes();
                                }
                                self.game_state = GameState::OptionsSub;
                            }
                            break;
                        }
                    }
                }
            }
            GameState::OptionsSub => {
                // Bouton « Accessibility Guide... » (2 pieds) → lien officiel
                if self.options_sub == options::SubScreen::Accessibility {
                    let guide = [
                        (gw / 2.0 - 155.0) * scale,
                        (gh - 27.0) * scale,
                        150.0 * scale,
                        20.0 * scale,
                    ];
                    if menu::hit(guide, mx, my) {
                        crate::app::settings::open_url("https://aka.ms/MinecraftJavaAccessibility");
                        return;
                    }
                }
                let width = gw as i32;
                let height = gh as i32;
                // Done (rectangle différent si pied de page double)
                let done = if self.options_sub.double_footer() {
                    [
                        (gw / 2.0 + 5.0) * scale,
                        (gh - 27.0) * scale,
                        150.0 * scale,
                        20.0 * scale,
                    ]
                } else {
                    [
                        (gw / 2.0 - 100.0) * scale,
                        (gh - 27.0) * scale,
                        200.0 * scale,
                        20.0 * scale,
                    ]
                };
                if menu::hit(done, mx, my) {
                    self.game_state = GameState::Settings;
                    return;
                }
                // Écrans à layout direct (Skin / Controls)
                if !self.options_sub.uses_list() {
                    let layout = menu::direct_layout(self.options_sub, gw, gh, scale, &self.opts);
                    for (r, _label, action) in &layout.nav {
                        if menu::hit(*r, mx, my) {
                            if *action == 1 {
                                self.options_sub = options::SubScreen::Mouse;
                                self.options_scroll = 0.0;
                            } else if *action == 2 {
                                // Key Binds… → écran dédié
                                self.keybinds_scroll = 0.0;
                                self.keybinds_selected = None;
                                self.keybinds_prev = GameState::OptionsSub;
                                self.game_state = GameState::KeyBinds;
                            }
                            return;
                        }
                    }
                    for w in &layout.widgets {
                        if menu::hit(w.rect, mx, my) {
                            let opt = w.cell.opt;
                            // Option grisée (High Contrast sans pack) : aucun clic.
                            if !options::option_enabled(opt) {
                                return;
                            }
                            match w.cell.widget {
                                options::Widget::Slider { .. } => {
                                    let handle = 8.0 * scale;
                                    let t = ((mx - w.rect[0]) / (w.rect[2] - handle).max(1.0))
                                        .clamp(0.0, 1.0)
                                        as f64;
                                    options::set_slider(opt, &mut self.opts, t);
                                    self.dragging_slider = Some((opt, w.rect));
                                }
                                options::Widget::Cycle { .. } => {
                                    options::cycle(opt, &mut self.opts, true)
                                }
                                options::Widget::Plain => {}
                            }
                            return;
                        }
                    }
                    return;
                }
                // Widgets (liste)
                let entries = options::build(self.options_sub, &self.opts);
                let scroll = self.options_scroll;
                for (i, e) in entries.iter().enumerate() {
                    let top = options::row_top(scroll, i, height);
                    if top + options::ITEM_HEIGHT < options::list_y0()
                        || top > options::list_y1(height)
                    {
                        continue;
                    }
                    let rects = options::widget_rects(e, width, top);
                    for (ci, r) in rects.iter().enumerate() {
                        let pr = [r[0] * scale, r[1] * scale, r[2] * scale, r[3] * scale];
                        if menu::hit(pr, mx, my) {
                            if let Some(c) = options::cell_at_ref(e, ci) {
                                let opt = c.opt;
                                // Option grisée (High Contrast sans pack) : aucun clic.
                                if !options::option_enabled(opt) {
                                    return;
                                }
                                match c.widget {
                                    options::Widget::Slider { .. } => {
                                        let handle = 8.0 * scale;
                                        let t = ((mx - pr[0]) / (pr[2] - handle).max(1.0))
                                            .clamp(0.0, 1.0)
                                            as f64;
                                        options::set_slider(opt, &mut self.opts, t);
                                        self.dragging_slider = Some((opt, pr));
                                    }
                                    options::Widget::Cycle { .. } => {
                                        options::cycle(opt, &mut self.opts, true);
                                        // Vanilla : passer « Graphics » à Fabulous! ouvre un PopupScreen d'avertissement.
                                        if opt == options::Opt::Graphics
                                            && self.opts.index(options::Opt::Graphics) == 2
                                        {
                                            self.open_graphics_warning();
                                            return;
                                        }
                                    }
                                    options::Widget::Plain => {}
                                }
                                return;
                            }
                        }
                    }
                }
            }
            _ => {}
        }
    }
}
