//! Barre d'outils principale façon Prism Launcher (`MainWindow.ui`) :
//! Ajouter une instance…, Dossiers, Paramètres…, Aide, Mettre à jour…,
//! Miaou et Comptes à droite.

use egui::RichText;

use crate::app::LauncherApp;
use crate::state::{InstanceAction, SettingsTab, UpdateAction};
use crate::ui::prism_icons::{self, Icon};
use crate::ui::{ACCENT, ERROR, MUTED, SUCCESS, WARNING};
use launcher_core::settings::UiTheme;

impl LauncherApp {
    /// Barre de menus classique (`MainWindow.ui` → `menuBar`, option
    /// « Remplacer la barre d'outils par une barre de menus ») : Fichier,
    /// Édition, Affichage, Dossiers, Comptes, Aide.
    pub fn menu_bar(&mut self, ui: &mut egui::Ui) {
        let tr = self.tr;
        let selected = self.state.selected_instance().cloned();
        let active = self.state.phase.is_active();
        let mut add_instance = false;
        let mut action: Option<InstanceAction> = None;
        let mut change_group = false;
        let mut shortcut = false;
        let mut open_settings: Option<SettingsTab> = None;
        let mut open_about = false;
        let mut open_folder: Option<std::path::PathBuf> = None;
        let mut open_url: Option<String> = None;
        let mut update_check = false;
        let mut toggle_cat = false;
        let mut force_menu_bar: Option<bool> = None;
        let mut set_theme: Option<UiTheme> = None;
        let mut sign_out = false;

        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            let top_menu = |ui: &mut egui::Ui, label: &str| -> egui::Response {
                ui.add(
                    egui::Button::new(RichText::new(label).size(12.5))
                        .frame(false),
                )
                .on_hover_cursor(egui::CursorIcon::PointingHand)
            };

            let file = top_menu(ui, tr.t("prism_menu_file"));
            egui::Popup::menu(&file).show(|ui| {
                ui.set_min_width(230.0);
                if ui.button(tr.t("prism_add_instance")).clicked() {
                    add_instance = true;
                    ui.close();
                }
                ui.separator();
                let has = selected.is_some();
                if ui
                    .add_enabled(has && !active, egui::Button::new(tr.t("prism_launch")))
                    .clicked()
                {
                    action = Some(InstanceAction::Launch);
                    ui.close();
                }
                if ui
                    .add_enabled(has && active, egui::Button::new(tr.t("prism_kill")))
                    .clicked()
                {
                    action = Some(InstanceAction::Stop);
                    ui.close();
                }
                ui.separator();
                if ui
                    .add_enabled(has, egui::Button::new(tr.t("prism_edit")))
                    .clicked()
                {
                    action = Some(InstanceAction::Edit);
                    ui.close();
                }
                if ui
                    .add_enabled(has, egui::Button::new(tr.t("prism_change_group")))
                    .clicked()
                {
                    change_group = true;
                    ui.close();
                }
                if ui
                    .add_enabled(has, egui::Button::new(tr.t("prism_folder")))
                    .clicked()
                {
                    action = Some(InstanceAction::OpenFolder);
                    ui.close();
                }
                if ui
                    .add_enabled(has, egui::Button::new(tr.t("prism_export_zip")))
                    .clicked()
                {
                    action = Some(InstanceAction::Export);
                    ui.close();
                }
                if ui
                    .add_enabled(has, egui::Button::new(tr.t("prism_copy")))
                    .clicked()
                {
                    action = Some(InstanceAction::Duplicate);
                    ui.close();
                }
                if ui
                    .add_enabled(has, egui::Button::new(tr.t("prism_delete")))
                    .clicked()
                {
                    action = Some(InstanceAction::Delete);
                    ui.close();
                }
                if ui
                    .add_enabled(has, egui::Button::new(tr.t("prism_create_shortcut")))
                    .clicked()
                {
                    shortcut = true;
                    ui.close();
                }
                ui.separator();
                if ui.button(tr.t("prism_settings")).clicked() {
                    open_settings = Some(SettingsTab::Launcher);
                    ui.close();
                }
                if ui.button(tr.t("prism_menu_close")).clicked() {
                    ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
                    ui.close();
                }
            });

            let edit = top_menu(ui, tr.t("prism_menu_edit"));
            egui::Popup::menu(&edit).show(|ui| {
                ui.add_enabled(
                    false,
                    egui::Button::new(tr.t("prism_menu_undo_delete")),
                );
            });

            let view = top_menu(ui, tr.t("prism_menu_view"));
            egui::Popup::menu(&view).show(|ui| {
                ui.set_min_width(210.0);
                ui.label(RichText::new(tr.t("prism_menu_change_theme")).small().color(MUTED()));
                for (theme, key) in [
                    (UiTheme::System, "prism_theme_system"),
                    (UiTheme::Dark, "prism_theme_dark"),
                    (UiTheme::Bright, "prism_theme_bright"),
                ] {
                    let label = tr.t(key);
                    if ui
                        .selectable_label(self.settings_draft.ui_theme == theme, label)
                        .clicked()
                    {
                        set_theme = Some(theme);
                        ui.close();
                    }
                }
                ui.separator();
                let mut cat = self.settings.show_cat;
                if ui.checkbox(&mut cat, tr.t("prism_meow")).changed() {
                    toggle_cat = true;
                    ui.close();
                }
                let mut menubar = self.settings.menu_bar_instead_of_toolbar;
                if ui
                    .checkbox(&mut menubar, tr.t("prism_menu_bar"))
                    .changed()
                {
                    force_menu_bar = Some(menubar);
                    ui.close();
                }
                ui.add_enabled(
                    false,
                    egui::Button::new(tr.t("prism_menu_lock_toolbars")),
                );
            });

            let folders = top_menu(ui, tr.t("prism_folders"));
            egui::Popup::menu(&folders).show(|ui| {
                ui.set_min_width(200.0);
                if ui.button(tr.t("prism_menu_launcher_root")).clicked() {
                    open_folder = Some(self.paths.root().to_path_buf());
                    ui.close();
                }
                if ui.button(tr.t("prism_menu_logs")).clicked() {
                    open_folder = Some(self.paths.root().join("logs"));
                    ui.close();
                }
                ui.separator();
                if ui.button(tr.t("prism_menu_instances")).clicked() {
                    open_folder = Some(self.paths.instances_dir());
                    ui.close();
                }
                if ui.button(tr.t("prism_menu_mods")).clicked() {
                    open_folder = Some(self.paths.root().join("mods"));
                    ui.close();
                }
                if ui.button(tr.t("prism_menu_icon_folder")).clicked() {
                    open_folder = Some(self.paths.root().join("icons"));
                    ui.close();
                }
                if ui.button(tr.t("prism_menu_java_folder")).clicked() {
                    open_folder = Some(self.paths.java_dir());
                    ui.close();
                }
            });

            let accounts = top_menu(ui, tr.t("prism_accounts"));
            egui::Popup::menu(&accounts).show(|ui| {
                ui.set_min_width(210.0);
                if ui.button(tr.t("prism_manage_accounts")).clicked() {
                    open_settings = Some(SettingsTab::Accounts);
                    ui.close();
                }
                if self.state.account.is_some() && ui.button(tr.t("btn_sign_out")).clicked() {
                    sign_out = true;
                    ui.close();
                }
            });

            let help = top_menu(ui, tr.t("prism_help"));
            egui::Popup::menu(&help).show(|ui| {
                ui.set_min_width(220.0);
                if ui.button(tr.t("prism_help_about")).clicked() {
                    open_about = true;
                    ui.close();
                }
                if ui.button(tr.t("prism_help_logs")).clicked() {
                    open_folder = Some(self.paths.root().join("logs"));
                    ui.close();
                }
                if ui.button(tr.t("prism_help_report")).clicked() {
                    open_url = Some(
                        "https://github.com/PrismLauncher/PrismLauncher/issues".into(),
                    );
                    ui.close();
                }
                ui.separator();
                if ui.button(tr.t("prism_help_discord")).clicked() {
                    open_url = Some("https://discord.gg/prismlauncher".into());
                    ui.close();
                }
                if ui.button(tr.t("prism_help_website")).clicked() {
                    open_url = Some("https://prismlauncher.org/".into());
                    ui.close();
                }
                ui.separator();
                if ui.button(tr.t("prism_update")).clicked() {
                    update_check = true;
                    ui.close();
                }
            });
        });

        if let Some(id) = selected.map(|s| s.id) {
            if let Some(a) = action {
                self.perform_instance_action(a, &id);
            }
            if change_group {
                self.request_change_group(id.clone());
            }
            if shortcut {
                self.create_instance_shortcut(&id);
            }
        }
        if add_instance {
            self.request_add_instance();
        }
        if let Some(tab) = open_settings {
            self.open_settings(tab);
        }
        if open_about {
            self.about_open = true;
        }
        if let Some(path) = open_folder {
            let _ = std::fs::create_dir_all(&path);
            self.open_folder(path);
        }
        if let Some(url) = open_url {
            ui.ctx().open_url(egui::OpenUrl::new_tab(url));
        }
        if toggle_cat {
            self.settings.show_cat = !self.settings.show_cat;
            self.settings_draft.show_cat = self.settings.show_cat;
            self.backend
                .save_settings(self.settings_draft.clone(), self.settings_path.clone());
        }
        if let Some(enabled) = force_menu_bar {
            self.settings.menu_bar_instead_of_toolbar = enabled;
            self.settings_draft.menu_bar_instead_of_toolbar = enabled;
            self.backend
                .save_settings(self.settings_draft.clone(), self.settings_path.clone());
        }
        if let Some(theme) = set_theme {
            self.settings.ui_theme = theme;
            self.settings_draft.ui_theme = theme;
            self.backend
                .save_settings(self.settings_draft.clone(), self.settings_path.clone());
        }
        if sign_out {
            self.backend.logout_account(self.paths.root().to_path_buf());
            self.ms_account = None;
            self.state.account = None;
            self.state.account_storage = None;
            self.state.account_warning = None;
            self.state.use_microsoft = false;
        }
        if update_check {
            self.check_update(true);
        }
    }

    /// Barre d'outils supérieure Prism.
    pub fn toolbar(&mut self, ui: &mut egui::Ui) {
        let tr = self.tr;
        let mut add_instance = false;
        let mut open_settings = None;
        let mut open_about = false;
        let mut open_folder: Option<std::path::PathBuf> = None;
        let mut open_url: Option<String> = None;
        let mut update_action: Option<UpdateAction> = None;
        let mut toggle_cat = false;
        let mut sign_out = false;

        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 2.0;

            // Icône Rustasium : ouvre « À propos de Rustasium ».
            if let Some(logo) = self.logo.clone() {
                let resp = logo_button(ui, &logo, 24.0)
                    .on_hover_text(format!("Rustasium Launcher v{}", env!("CARGO_PKG_VERSION")));
                if resp.clicked() {
                    open_about = true;
                }
                ui.add_space(3.0);
                ui.separator();
                ui.add_space(3.0);
            }

            if prism_icons::tool_button(
                ui,
                Icon::New,
                tr.t("prism_add_instance"),
                true,
                false,
                false,
            )
            .on_hover_text(tr.t("add_instance_hint"))
            .clicked()
            {
                add_instance = true;
            }

            ui.add_space(3.0);
            ui.separator();
            ui.add_space(3.0);

            let folders = prism_icons::tool_button(
                ui,
                Icon::Folder,
                tr.t("prism_folders"),
                true,
                false,
                true,
            )
            .on_hover_text(tr.t("toolbar_folder_hint"));
            egui::Popup::menu(&folders).show(|ui| {
                ui.set_min_width(190.0);
                if ui.button(tr.t("prism_menu_instances")).clicked() {
                    open_folder = Some(self.paths.instances_dir());
                    ui.close();
                }
                if ui.button(tr.t("prism_menu_launcher_root")).clicked() {
                    open_folder = Some(self.paths.root().to_path_buf());
                    ui.close();
                }
                if ui.button(tr.t("prism_menu_logs")).clicked() {
                    open_folder = Some(self.paths.root().join("logs"));
                    ui.close();
                }
                ui.separator();
                if ui.button(tr.t("prism_menu_mods")).clicked() {
                    open_folder = Some(self.paths.root().join("mods"));
                    ui.close();
                }
                if ui.button(tr.t("prism_menu_icon_folder")).clicked() {
                    open_folder = Some(self.paths.root().join("icons"));
                    ui.close();
                }
                if ui.button(tr.t("prism_menu_java_folder")).clicked() {
                    open_folder = Some(self.paths.java_dir());
                    ui.close();
                }
            });

            if prism_icons::tool_button(
                ui,
                Icon::Settings,
                tr.t("prism_settings"),
                true,
                false,
                false,
            )
            .on_hover_text(tr.t("page_settings"))
            .clicked()
            {
                open_settings = Some(SettingsTab::Launcher);
            }

            let help = prism_icons::tool_button(
                ui,
                Icon::Help,
                tr.t("prism_help"),
                true,
                false,
                true,
            )
            .on_hover_text(tr.t("toolbar_about"));
            egui::Popup::menu(&help).show(|ui| {
                ui.set_min_width(220.0);
                if ui.button(tr.t("prism_help_about")).clicked() {
                    open_about = true;
                    ui.close();
                }
                if ui.button(tr.t("prism_help_logs")).clicked() {
                    open_folder = Some(self.paths.root().join("logs"));
                    ui.close();
                }
                ui.separator();
                if ui.button(tr.t("prism_help_report")).clicked() {
                    open_url = Some("https://github.com/PrismLauncher/PrismLauncher/issues".into());
                    ui.close();
                }
                if ui.button(tr.t("prism_help_discord")).clicked() {
                    open_url = Some("https://discord.gg/prismlauncher".into());
                    ui.close();
                }
                if ui.button(tr.t("prism_help_website")).clicked() {
                    open_url = Some("https://prismlauncher.org/".into());
                    ui.close();
                }
            });

            let update = self.state.update_action();
            let update_label = match update {
                UpdateAction::Check => tr.t("prism_update"),
                UpdateAction::Apply => tr.t("prism_update"),
                UpdateAction::Restart => tr.t("update_restart_now"),
                UpdateAction::Wait => tr.t("update_busy"),
            };
            if self.state.update_busy {
                ui.add(egui::Spinner::new().size(14.0));
            }
            if prism_icons::tool_button(
                ui,
                Icon::Update,
                update_label,
                update.enabled(),
                update == UpdateAction::Apply,
                false,
            )
            .on_hover_text(tr.t("btn_check_update"))
            .clicked()
            {
                update_action = Some(update);
            }

            if prism_icons::tool_button(
                ui,
                Icon::Cat,
                tr.t("prism_meow"),
                true,
                self.settings.show_cat,
                false,
            )
            .on_hover_text("C'est un chaton tout doux :3")
            .clicked()
            {
                toggle_cat = true;
            }

            // Espace flexible puis bouton Comptes à droite.
            let right = ui.available_width();
            if right > 130.0 {
                ui.add_space(right - 125.0);
            }
            let account_label = self
                .state
                .account
                .as_ref()
                .map(|a| a.name.clone())
                .unwrap_or_else(|| tr.t("prism_accounts").to_string());
            let accounts = prism_icons::tool_button(
                ui,
                Icon::Accounts,
                &account_label,
                true,
                false,
                true,
            )
            .on_hover_text(tr.t("prism_manage_accounts"));
            egui::Popup::menu(&accounts).show(|ui| {
                ui.set_min_width(220.0);
                match &self.state.account {
                    Some(account) => {
                        ui.label(RichText::new(format!("Microsoft · {}", account.name)).small());
                    }
                    None => {
                        ui.label(
                            RichText::new(format!(
                                "{} · {}",
                                tr.t("account_offline"),
                                self.instance_draft.offline_username
                            ))
                            .small(),
                        );
                    }
                }
                ui.separator();
                if ui.button(tr.t("prism_manage_accounts")).clicked() {
                    open_settings = Some(SettingsTab::Accounts);
                    ui.close();
                }
                if self.state.account.is_some() && ui.button(tr.t("btn_sign_out")).clicked() {
                    sign_out = true;
                    ui.close();
                }
            });
        });

        // Bandeau de mise à jour discret (erreur / progression).
        let mut apply = false;
        if self.state.update_available.is_some()
            || self.state.update_busy
            || self.state.update_applied
        {
            ui.horizontal(|ui| {
                ui.add_space(6.0);
                if let Some(view) = &self.state.update_available {
                    let text = tr.t("update_available").replace("{version}", &view.version);
                    ui.colored_label(WARNING(), text);
                    if !self.state.update_busy && ui.small_button(tr.t("btn_update")).clicked() {
                        apply = true;
                    }
                } else if self.state.update_busy {
                    ui.add(egui::Spinner::new().size(12.0));
                    ui.label(RichText::new(tr.t("update_checking")).small().color(MUTED()));
                } else if self.state.update_applied {
                    ui.colored_label(SUCCESS(), tr.t("update_restart"));
                }
                if let Some(err) = &self.state.update_error {
                    if !self.state.update_busy {
                        ui.colored_label(ERROR(), format!("{} : {err}", tr.t("err_update")));
                    }
                }
            });
        }

        if add_instance {
            self.request_add_instance();
        }
        if let Some(tab) = open_settings {
            self.open_settings(tab);
        }
        if open_about {
            self.about_open = true;
        }
        if let Some(path) = open_folder {
            let _ = std::fs::create_dir_all(&path);
            self.open_folder(path);
        }
        if let Some(url) = open_url {
            ui.ctx().open_url(egui::OpenUrl::new_tab(url));
        }
        if toggle_cat {
            self.settings.show_cat = !self.settings.show_cat;
            self.settings_draft.show_cat = self.settings.show_cat;
            self.backend
                .save_settings(self.settings_draft.clone(), self.settings_path.clone());
        }
        if sign_out {
            self.backend.logout_account(self.paths.root().to_path_buf());
            self.ms_account = None;
            self.state.account = None;
            self.state.account_storage = None;
            self.state.account_warning = None;
            self.state.use_microsoft = false;
        }
        if let Some(action) = update_action {
            match action {
                UpdateAction::Check => self.check_update(true),
                UpdateAction::Apply => self.apply_update(),
                UpdateAction::Restart => self.restart_launcher(),
                UpdateAction::Wait => {}
            }
        }
        if apply {
            self.apply_update();
        }
        let _ = ACCENT();
    }
}

/// Bouton image du logo Rustasium dans la barre d'outils.
fn logo_button(ui: &mut egui::Ui, texture: &egui::TextureHandle, size: f32) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(
        egui::vec2(size + 4.0, 26.0),
        egui::Sense::click(),
    );
    let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
    let painter = ui.painter();
    if response.hovered() {
        painter.rect_filled(
            rect,
            egui::CornerRadius::same(5),
            crate::ui::SURFACE_HOVER(),
        );
    }
    let img_rect = egui::Rect::from_center_size(rect.center(), egui::vec2(size, size));
    painter.image(
        texture.id(),
        img_rect,
        egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
        egui::Color32::WHITE,
    );
    response
}
