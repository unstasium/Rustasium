//! Barre d'outils supérieure façon Prism : instance, lancement, dossier,
//! comptes, réglages et bouton de mise à jour toujours visible.

use egui::RichText;

use crate::app::LauncherApp;
use crate::state::{Page, UpdateAction};
use crate::ui::{phase_badge, ACCENT, SUCCESS, WARNING};

impl LauncherApp {
    /// Barre d'outils et bandeau de mise à jour.
    pub fn toolbar(&mut self, ui: &mut egui::Ui) {
        let tr = self.tr;
        let mut add_instance = false;
        let mut launch = false;
        let mut stop = false;
        let mut open_folder = false;
        let mut go_accounts = false;
        let mut go_settings = false;
        let mut update: Option<UpdateAction> = None;

        ui.horizontal(|ui| {
            ui.label(RichText::new("Rustasium").size(17.0).strong().color(ACCENT));
            ui.label(
                RichText::new(format!("v{}", env!("CARGO_PKG_VERSION")))
                    .small()
                    .color(crate::ui::MUTED),
            );
            ui.separator();

            if ui
                .button(tr.t("toolbar_add_instance"))
                .on_hover_text(tr.t("add_instance_hint"))
                .clicked()
            {
                add_instance = true;
            }

            let active = self.state.phase.is_active();
            let launch_label = if active {
                tr.t("toolbar_stop")
            } else {
                tr.t("toolbar_launch")
            };
            let launch_color = if active { WARNING } else { SUCCESS };
            if ui
                .add(
                    egui::Button::new(RichText::new(launch_label).strong().color(launch_color))
                        .min_size(egui::vec2(94.0, 28.0)),
                )
                .clicked()
            {
                if active {
                    stop = true;
                } else {
                    launch = true;
                }
            }

            if ui.button(tr.t("toolbar_folder")).clicked() {
                open_folder = true;
            }

            ui.separator();
            if ui.button(tr.t("toolbar_accounts")).clicked() {
                go_accounts = true;
            }
            if ui.button(tr.t("toolbar_settings")).clicked() {
                go_settings = true;
            }

            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                phase_badge(ui, &self.state, tr);
                ui.separator();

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
                            .desired_width(120.0)
                            .show_percentage(),
                    );
                }
            });
        });

        let mut apply_from_banner = false;
        self.update_banner(ui, &mut apply_from_banner);

        if add_instance {
            self.request_add_instance();
        }
        if launch {
            self.launch();
        }
        if stop {
            self.backend.stop_game();
            self.state.set_stopping();
        }
        if open_folder {
            self.open_instance_folder();
        }
        if go_accounts {
            self.state.open_page(Page::Accounts);
        }
        if go_settings {
            self.state.open_page(Page::Settings);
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
