//! Fenêtre « Paramètres » globale façon Prism (`PageDialog`) : catégories à
//! gauche, page à droite, boutons Aide / OK / Annuler en bas.

use egui::RichText;

use launcher_core::settings::{InstanceSort, Language, LauncherSettings, ProxyType, UiTheme};

use crate::app::LauncherApp;
use crate::state::SettingsTab;
use crate::ui::prism_icons::{self, Icon};
use crate::ui::settings::path_field;
use crate::ui::{ALTERNATE, BASE, ERROR, MUTED, SUCCESS, WARNING};

impl LauncherApp {
    /// Affiche la fenêtre modale « Paramètres ».
    pub fn settings_dialog(&mut self, ctx: &egui::Context) {
        if !self.settings_open {
            return;
        }
        let tr = self.tr;
        let mut open = true;
        let mut ok = false;
        let mut cancel = false;
        let mut open_help = false;
        let mut new_tab: Option<SettingsTab> = None;
        let current = self.settings_tab;

        egui::Window::new(tr.t("prism_settings_title"))
            .id(egui::Id::new("prism-settings-dialog"))
            .open(&mut open)
            .default_size([760.0, 540.0])
            .min_size([560.0, 380.0])
            .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
            .resizable(true)
            .collapsible(false)
            .frame(
                egui::Frame::new()
                    .fill(BASE())
                    .inner_margin(egui::Margin::same(0)),
            )
            .show(ctx, |ui| {
                let body_h = (ui.available_height() - 40.0).clamp(260.0, 390.0);
                ui.allocate_ui_with_layout(
                    egui::vec2(ui.available_width(), body_h),
                    egui::Layout::left_to_right(egui::Align::Min),
                    |ui| {
                    ui.spacing_mut().item_spacing.x = 0.0;
                    egui::Frame::new()
                        .fill(crate::ui::PANEL())
                        .inner_margin(egui::Margin::symmetric(4, 6))
                        .show(ui, |ui| {
                            ui.with_layout(egui::Layout::top_down(egui::Align::Min), |ui| {
                            ui.set_width(176.0);
                            ui.set_min_height(body_h);
                            ui.set_max_height(body_h);
                            ui.spacing_mut().item_spacing.y = 2.0;
                            for tab in SettingsTab::ALL {
                                let active = tab == current;
                                let (rect, resp) = ui.allocate_exact_size(
                                    egui::vec2(ui.available_width(), 28.0),
                                    egui::Sense::click(),
                                );
                                let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
                                let painter = ui.painter();
                                if active {
                                    painter.rect_filled(
                                        rect,
                                        egui::CornerRadius::same(2),
                                        crate::ui::ACCENT().gamma_multiply(0.28),
                                    );
                                } else if resp.hovered() {
                                    painter.rect_filled(
                                        rect,
                                        egui::CornerRadius::same(2),
                                        crate::ui::SURFACE_HOVER(),
                                    );
                                }
                                let icon = match tab {
                                    SettingsTab::Accounts => Icon::Accounts,
                                    SettingsTab::Appearance => Icon::Cat,
                                    SettingsTab::Language => Icon::Notes,
                                    SettingsTab::Java => Icon::Settings,
                                    SettingsTab::Minecraft => Icon::Version,
                                    SettingsTab::Launcher => Icon::Folder,
                                    SettingsTab::Api => Icon::Servers,
                                    SettingsTab::Proxy => Icon::Worlds,
                                    SettingsTab::Tools => Icon::Mods,
                                };
                                let icon_rect = egui::Rect::from_center_size(
                                    egui::pos2(rect.left() + 16.0, rect.center().y),
                                    egui::vec2(16.0, 16.0),
                                );
                                prism_icons::paint(
                                    painter,
                                    icon_rect,
                                    icon,
                                    if active { crate::ui::ACCENT() } else { crate::ui::TEXT() },
                                );
                                painter.text(
                                    egui::pos2(rect.left() + 32.0, rect.center().y),
                                    egui::Align2::LEFT_CENTER,
                                    tr.t(tab.label_key()),
                                    egui::FontId::proportional(12.5),
                                    crate::ui::TEXT(),
                                );
                                if resp.clicked() && !active {
                                    new_tab = Some(tab);
                                }
                            }
                            });
                        });
                    egui::Frame::new()
                        .fill(BASE())
                        .inner_margin(egui::Margin::symmetric(12, 8))
                        .show(ui, |ui| {
                            ui.with_layout(egui::Layout::top_down(egui::Align::Min), |ui| {
                            ui.set_min_width(ui.available_width().max(360.0));
                            ui.set_min_height(body_h);
                            ui.set_max_height(body_h);
                            ui.label(
                                RichText::new(tr.t(current.label_key()))
                                    .size(15.0)
                                    .strong(),
                            );
                            ui.add_space(4.0);
                            ui.separator();
                            ui.add_space(6.0);
                            egui::ScrollArea::vertical()
                                .id_salt(("settings-page-scroll", current as u8))
                                .max_height(body_h - 34.0)
                                .auto_shrink([false, false])
                                .show(ui, |ui| self.settings_tab_content(ui, current));
                            });
                        });
                    },
                );
                ui.separator();
                ui.horizontal(|ui| {
                    ui.add_space(6.0);
                    if ui.button(tr.t("prism_help")).clicked() {
                        open_help = true;
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.add_space(6.0);
                        if ui
                            .add(egui::Button::new(RichText::new(tr.t("prism_ok")).strong()))
                            .clicked()
                        {
                            ok = true;
                        }
                        if ui.button(tr.t("prism_cancel")).clicked() {
                            cancel = true;
                        }
                    });
                });
            });

        if let Some(tab) = new_tab {
            self.settings_tab = tab;
        }
        if open_help {
            ctx.open_url(egui::OpenUrl::new_tab("https://prismlauncher.org/wiki/"));
        }
        if cancel || !open {
            self.cancel_settings();
        }
        if ok {
            self.settings_open = false;
            self.save_settings_only();
        }
    }

    fn settings_tab_content(&mut self, ui: &mut egui::Ui, tab: SettingsTab) {
        let tr = self.tr;
        match tab {
            SettingsTab::Accounts => {
                self.accounts_page(ui);
            }
            SettingsTab::Appearance => {
                ui.label(RichText::new(tr.t("prism_theme")).strong());
                ui.radio_value(
                    &mut self.settings_draft.ui_theme,
                    UiTheme::System,
                    tr.t("prism_theme_system"),
                );
                ui.radio_value(
                    &mut self.settings_draft.ui_theme,
                    UiTheme::Dark,
                    tr.t("prism_theme_dark"),
                );
                ui.radio_value(
                    &mut self.settings_draft.ui_theme,
                    UiTheme::Bright,
                    tr.t("prism_theme_bright"),
                );
                ui.add_space(8.0);
                let mut show_cat = self.settings_draft.show_cat;
                if ui
                    .checkbox(&mut show_cat, tr.t("prism_show_cat"))
                    .changed()
                {
                    self.settings_draft.show_cat = show_cat;
                }
                ui.checkbox(
                    &mut self.settings_draft.show_game_time,
                    tr.t("prism_show_game_time"),
                );
                ui.add_space(8.0);
                ui.label(RichText::new(format!("Thème des icônes : pe_colored (Prism)")).color(MUTED()));
            }
            SettingsTab::Language => {
                ui.radio_value(
                    &mut self.settings_draft.language,
                    Language::Fr,
                    "Français",
                );
                ui.radio_value(
                    &mut self.settings_draft.language,
                    Language::En,
                    "English",
                );
            }
            SettingsTab::Java => {
                if let Some(java) = &self.state.java {
                    ui.label(RichText::new(&java.path).monospace());
                    ui.label(
                        RichText::new(format!(
                            "Java {} ({})",
                            java.major
                                .map(|m| m.to_string())
                                .unwrap_or_else(|| "?".into()),
                            java.source
                        ))
                        .small()
                        .color(MUTED()),
                    );
                } else {
                    ui.label(RichText::new(tr.t("java_not_detected")).color(MUTED()));
                }
                ui.add_space(6.0);
                ui.label(tr.t("settings_java_path"));
                path_field(ui, &mut self.settings_draft.java_path, "/usr/bin/java");
                ui.label(
                    RichText::new(tr.t("settings_java_hint"))
                        .small()
                        .color(MUTED()),
                );
                ui.add_space(8.0);
                ui.checkbox(
                    &mut self.settings_draft.auto_java_download,
                    tr.t("prism_auto_java_download"),
                );
                ui.checkbox(
                    &mut self.settings_draft.auto_java_switch,
                    tr.t("prism_auto_java_switch"),
                );
                ui.add_space(8.0);
                let mut open_java = false;
                if ui.button(tr.t("java_open_dir")).clicked() {
                    open_java = true;
                }
                if open_java {
                    self.open_folder(self.paths.java_dir());
                }
            }
            SettingsTab::Minecraft => {
                ui.label(RichText::new(tr.t("prism_min_memory")).strong());
                ui.add(
                    egui::Slider::new(&mut self.settings_draft.min_memory_mb, 256..=8192)
                        .suffix(" Mio"),
                );
                ui.add_space(6.0);
                ui.label(RichText::new(tr.t("prism_max_memory")).strong());
                ui.add(
                    egui::Slider::new(&mut self.settings_draft.max_memory_mb, 512..=65536)
                        .suffix(" Mio"),
                );
                ui.add_space(8.0);
                ui.label(
                    RichText::new(format!(
                        "Version par défaut : {} · résolution {}×{}",
                        launcher_core::SUPPORTED_VERSION,
                        self.instance.width,
                        self.instance.height
                    ))
                    .small()
                    .color(MUTED()),
                );
            }
            SettingsTab::Launcher => {
                let env_forced = LauncherSettings::data_dir_forced_by_env();
                ui.label(tr.t("settings_data_dir"));
                ui.horizontal(|ui| {
                    ui.add_enabled_ui(!env_forced, |ui| {
                        path_field(
                            ui,
                            &mut self.settings_draft.data_dir,
                            "/home/moi/.local/share/mcrs-launcher",
                        );
                    });
                    if env_forced {
                        ui.colored_label(WARNING(), tr.t("settings_data_dir_env"));
                    }
                });
                ui.label(
                    RichText::new(format!("Dossier actif : {}", self.paths.root().display()))
                        .small()
                        .color(MUTED()),
                );
                ui.add_space(8.0);
                ui.label(RichText::new(tr.t("prism_sort_mode")).strong());
                ui.radio_value(
                    &mut self.settings_draft.sort_mode,
                    InstanceSort::Name,
                    tr.t("prism_sort_name"),
                );
                ui.radio_value(
                    &mut self.settings_draft.sort_mode,
                    InstanceSort::LastLaunched,
                    tr.t("prism_sort_last"),
                );
                ui.radio_value(
                    &mut self.settings_draft.sort_mode,
                    InstanceSort::Playtime,
                    tr.t("prism_sort_playtime"),
                );
                ui.add_space(8.0);
                ui.checkbox(
                    &mut self.settings_draft.edit_instance_on_double_click,
                    tr.t("prism_double_click_edit"),
                );
                ui.checkbox(
                    &mut self.settings_draft.menu_bar_instead_of_toolbar,
                    tr.t("prism_menu_bar"),
                );
                ui.checkbox(
                    &mut self.settings_draft.show_console,
                    tr.t("prism_show_console"),
                );
            }
            SettingsTab::Api => {
                ui.label(tr.t("settings_ms_client_id"));
                ui.add(
                    egui::TextEdit::singleline(&mut self.settings_draft.microsoft_client_id)
                        .desired_width(360.0)
                        .hint_text("00000000-0000-0000-0000-000000000000"),
                );
                ui.label(RichText::new(tr.t("settings_ms_hint")).small().color(MUTED()));
                ui.add_space(8.0);
                ui.label(tr.t("settings_curseforge_key"));
                ui.add(
                    egui::TextEdit::singleline(&mut self.settings_draft.curseforge_api_key)
                        .desired_width(360.0)
                        .password(true)
                        .hint_text("$2a$10$…"),
                );
                ui.label(
                    RichText::new(tr.t("settings_curseforge_hint"))
                        .small()
                        .color(MUTED()),
                );
                ui.add_space(8.0);
                ui.label(tr.t("prism_modrinth_token"));
                ui.add(
                    egui::TextEdit::singleline(&mut self.settings_draft.modrinth_token)
                        .desired_width(360.0)
                        .password(true),
                );
            }
            SettingsTab::Proxy => {
                ui.label(
                    RichText::new(tr.t("prism_proxy_warning"))
                        .small()
                        .color(MUTED()),
                );
                ui.add_space(6.0);
                ui.label(RichText::new(tr.t("prism_proxy_type")).strong());
                ui.radio_value(
                    &mut self.settings_draft.proxy_type,
                    ProxyType::System,
                    tr.t("prism_proxy_system"),
                );
                ui.radio_value(
                    &mut self.settings_draft.proxy_type,
                    ProxyType::None,
                    tr.t("prism_proxy_none"),
                );
                ui.radio_value(
                    &mut self.settings_draft.proxy_type,
                    ProxyType::Socks5,
                    tr.t("prism_proxy_socks5"),
                );
                ui.radio_value(
                    &mut self.settings_draft.proxy_type,
                    ProxyType::Http,
                    tr.t("prism_proxy_http"),
                );
                ui.add_space(8.0);
                let manual = matches!(
                    self.settings_draft.proxy_type,
                    ProxyType::Socks5 | ProxyType::Http
                );
                ui.add_enabled_ui(manual, |ui| {
                    ui.label(RichText::new(tr.t("prism_proxy_address_port")).strong());
                    ui.horizontal(|ui| {
                        ui.add(
                            egui::TextEdit::singleline(&mut self.settings_draft.proxy_host)
                                .desired_width(220.0)
                                .hint_text("127.0.0.1"),
                        );
                        ui.add(
                            egui::DragValue::new(&mut self.settings_draft.proxy_port)
                                .range(1..=65535),
                        );
                    });
                    ui.add_space(6.0);
                    ui.label(RichText::new(tr.t("prism_proxy_auth")).strong());
                    egui::Grid::new("proxy-auth-grid")
                        .num_columns(2)
                        .spacing([8.0, 4.0])
                        .show(ui, |ui| {
                            ui.label(tr.t("prism_proxy_username"));
                            ui.add(
                                egui::TextEdit::singleline(&mut self.settings_draft.proxy_user)
                                    .desired_width(220.0),
                            );
                            ui.end_row();
                            ui.label(tr.t("prism_proxy_password"));
                            ui.add(
                                egui::TextEdit::singleline(&mut self.settings_draft.proxy_pass)
                                    .desired_width(220.0)
                                    .password(true),
                            );
                            ui.end_row();
                        });
                    ui.add_space(4.0);
                    ui.label(
                        RichText::new(tr.t("prism_proxy_plain_warning"))
                            .small()
                            .color(MUTED()),
                    );
                });
            }
            SettingsTab::Tools => {
                ui.label(RichText::new(tr.t("prism_tools_editors")).strong());
                ui.label(tr.t("prism_tools_text_editor"));
                path_field(ui, &mut self.settings_draft.text_editor, "/usr/bin/gedit");
                ui.label(
                    RichText::new(tr.t("prism_tools_text_editor_hint"))
                        .small()
                        .color(MUTED()),
                );
                ui.add_space(10.0);
                ui.label(RichText::new(tr.t("prism_tools_profilers")).strong());
                ui.label(
                    RichText::new(tr.t("prism_tools_profilers_hint"))
                        .small()
                        .color(MUTED()),
                );
                ui.add_space(4.0);
                ui.label("JProfiler");
                ui.horizontal(|ui| {
                    path_field(
                        ui,
                        &mut self.settings_draft.jprofiler_path,
                        "JProfiler",
                    );
                    if ui.button(tr.t("prism_tools_check")).clicked() {}
                    match &self.settings_draft.jprofiler_path {
                        Some(p) if p.is_file() => {
                            ui.colored_label(SUCCESS(), tr.t("prism_tools_path_ok"));
                        }
                        Some(_) => {
                            ui.colored_label(ERROR(), tr.t("prism_tools_path_missing"));
                        }
                        None => {}
                    }
                    if ui.link(tr.t("prism_help_website")).clicked() {
                        ui.ctx().open_url(egui::OpenUrl::new_tab(
                            "https://www.ej-technologies.com/products/jprofiler/overview.html",
                        ));
                    }
                });
                ui.label("VisualVM");
                ui.horizontal(|ui| {
                    path_field(ui, &mut self.settings_draft.visualvm_path, "VisualVM");
                    if ui.button(tr.t("prism_tools_check")).clicked() {}
                    match &self.settings_draft.visualvm_path {
                        Some(p) if p.is_file() => {
                            ui.colored_label(SUCCESS(), tr.t("prism_tools_path_ok"));
                        }
                        Some(_) => {
                            ui.colored_label(ERROR(), tr.t("prism_tools_path_missing"));
                        }
                        None => {}
                    }
                    if ui.link(tr.t("prism_help_website")).clicked() {
                        ui.ctx()
                            .open_url(egui::OpenUrl::new_tab("https://visualvm.github.io/"));
                    }
                });
                ui.add_space(10.0);
                ui.label(RichText::new(tr.t("prism_tools_world_tools")).strong());
                ui.label(
                    RichText::new(tr.t("prism_tools_world_hint"))
                        .small()
                        .color(MUTED()),
                );
            }
        }
        let _ = (ALTERNATE(), ERROR(), SUCCESS());
    }
}
