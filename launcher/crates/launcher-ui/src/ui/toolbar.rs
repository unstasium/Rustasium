//! Barre d'outils supérieure façon Prism : marque Rustasium, ajout/import
//! d'instance, dossier des instances, comptes, réglages, aide, lancement et
//! mise à jour.

use egui::RichText;

use crate::app::LauncherApp;
use crate::state::{ImportKind, Page, UpdateAction};
use crate::ui::{ACCENT, MUTED, WARNING};

impl LauncherApp {
    /// Barre d'outils et bandeau de mise à jour.
    pub fn toolbar(&mut self, ui: &mut egui::Ui) {
        let tr = self.tr;
        let mut add_instance = false;
        let mut import_kind: Option<ImportKind> = None;
        let mut launch = false;
        let mut stop = false;
        let mut open_instances_folder = false;
        let mut target_page: Option<Page> = None;
        let mut update: Option<UpdateAction> = None;

        ui.horizontal(|ui| {
            if let Some(logo) = &self.logo {
                logo_image(ui, logo, 26.0);
                ui.add_space(2.0);
            }
            ui.label(RichText::new("Rustasium").size(18.0).strong().color(ACCENT));
            ui.label(
                RichText::new(format!("v{}", env!("CARGO_PKG_VERSION")))
                    .small()
                    .color(MUTED),
            );
            ui.separator();

            if ui
                .add(egui::Button::new(
                    RichText::new(tr.t("toolbar_add_instance")).strong(),
                ))
                .on_hover_text(tr.t("add_instance_hint"))
                .clicked()
            {
                add_instance = true;
            }

            ui.menu_button(tr.t("toolbar_import"), |ui| {
                for kind in ImportKind::ALL {
                    if ui.button(kind.label()).clicked() {
                        import_kind = Some(kind);
                        ui.close();
                    }
                }
            })
            .response
            .on_hover_text(tr.t("import_hint"));

            if ui
                .button(tr.t("toolbar_folder"))
                .on_hover_text(tr.t("toolbar_folder_hint"))
                .clicked()
            {
                open_instances_folder = true;
            }

            ui.separator();
            if ui.button(tr.t("toolbar_accounts")).clicked() {
                target_page = Some(Page::Accounts);
            }
            if ui.button(tr.t("toolbar_settings")).clicked() {
                target_page = Some(Page::Settings);
            }
            if ui
                .button(tr.t("toolbar_help"))
                .on_hover_text(tr.t("toolbar_about"))
                .clicked()
            {
                target_page = Some(Page::About);
            }

            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                // Bouton visible en permanence : vérifier / appliquer / redémarrer.
                let action = self.state.update_action();
                let label = tr.t(action.label_key());
                let mut button = egui::Button::new(RichText::new(label).strong());
                if action == UpdateAction::Apply || action == UpdateAction::Restart {
                    button = button.fill(ACCENT);
                }
                let response = ui.add_enabled(action.enabled(), button);
                let response = if action == UpdateAction::Check {
                    response.on_hover_text(tr.t("btn_check_update"))
                } else {
                    response
                };
                if response.clicked() {
                    update = Some(action);
                }

                if self.state.update_busy {
                    let progress = &self.state.update_progress;
                    ui.add(
                        egui::ProgressBar::new(progress.fraction())
                            .desired_width(110.0)
                            .show_percentage(),
                    );
                }

                ui.separator();

                let active = self.state.phase.is_active();
                let launch_label = if active {
                    tr.t("toolbar_stop")
                } else {
                    tr.t("toolbar_launch")
                };
                let fill = if active { WARNING } else { ACCENT };
                let text_color = egui::Color32::from_rgb(0x14, 0x10, 0x0c);
                if ui
                    .add(
                        egui::Button::new(
                            RichText::new(launch_label)
                                .strong()
                                .color(text_color),
                        )
                        .fill(fill)
                        .min_size(egui::vec2(104.0, 30.0)),
                    )
                    .clicked()
                {
                    if active {
                        stop = true;
                    } else {
                        launch = true;
                    }
                }
            });
        });

        let mut apply_from_banner = false;
        self.update_banner(ui, &mut apply_from_banner);

        if add_instance {
            self.request_add_instance();
        }
        if let Some(kind) = import_kind {
            self.request_import_instance(kind);
        }
        if open_instances_folder {
            let dir = self.paths.instances_dir();
            let _ = std::fs::create_dir_all(&dir);
            self.open_folder(dir);
        }
        if launch {
            self.launch();
        }
        if stop {
            self.backend.stop_game();
            self.state.set_stopping();
        }
        if let Some(page) = target_page {
            self.state.open_page(page);
        }
        if let Some(action) = update {
            match action {
                UpdateAction::Check => self.check_update(true),
                UpdateAction::Apply => self.apply_update(),
                UpdateAction::Restart => self.restart_launcher(),
                UpdateAction::Wait => {}
            }
        }
        if apply_from_banner {
            self.apply_update();
        }
    }
}

/// Dessine le logo Rustasium (texture embarquée) à la taille demandée.
fn logo_image(ui: &mut egui::Ui, texture: &egui::TextureHandle, size: f32) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(size, size), egui::Sense::hover());
    ui.painter().image(
        texture.id(),
        rect,
        egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
        egui::Color32::WHITE,
    );
}
