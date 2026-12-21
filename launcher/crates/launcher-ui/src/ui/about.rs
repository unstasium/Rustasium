//! Page « À propos » : versions, mises à jour et chemins de données.

use egui::RichText;

use crate::app::LauncherApp;
use crate::state::UpdateAction;
use crate::ui::{card, page_header, section, ERROR, INFO, MUTED, SUCCESS, WARNING};

impl LauncherApp {
    /// Contenu de la page À propos / mises à jour.
    pub fn about_page(&mut self, ui: &mut egui::Ui) {
        let tr = self.tr;
        let mut action: Option<UpdateAction> = None;

        egui::ScrollArea::vertical()
            .id_salt("about-scroll")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    if let Some(logo) = &self.logo {
                        let (rect, _) = ui.allocate_exact_size(
                            egui::vec2(52.0, 52.0),
                            egui::Sense::hover(),
                        );
                        ui.painter().image(
                            logo.id(),
                            rect,
                            egui::Rect::from_min_max(
                                egui::pos2(0.0, 0.0),
                                egui::pos2(1.0, 1.0),
                            ),
                            egui::Color32::WHITE,
                        );
                        ui.add_space(10.0);
                    }
                    ui.vertical(|ui| {
                        page_header(ui, tr.t("about_title"), Some(tr.t("about_tagline")));
                    });
                });

                card(ui, |ui| {
                    egui::Grid::new("about-meta")
                        .num_columns(2)
                        .spacing([18.0, 8.0])
                        .show(ui, |ui| {
                            ui.label(RichText::new(tr.t("update_current")).color(MUTED()));
                            ui.label(format!("Rustasium Launcher v{}", env!("CARGO_PKG_VERSION")));
                            ui.end_row();
                            ui.label(RichText::new(tr.t("about_minecraft")).color(MUTED()));
                            ui.label(launcher_core::SUPPORTED_VERSION);
                            ui.end_row();
                        });
                });

                section(ui, tr.t("about_update_section"));
                card(ui, |ui| {
                    if let Some(view) = &self.state.update_available {
                        let text = tr.t("update_available").replace("{version}", &view.version);
                        ui.colored_label(WARNING(), text);
                        if let Some(date) = &view.date {
                            ui.label(RichText::new(date).small().color(MUTED()));
                        }
                        if let Some(size) = view.size {
                            ui.label(
                                RichText::new(crate::state::InstallProgress::human_bytes(size))
                                    .small()
                                    .color(MUTED()),
                            );
                        }
                        if let Some(notes) = &view.notes {
                            ui.add_space(4.0);
                            ui.label(RichText::new(tr.t("update_notes")).strong());
                            ui.label(RichText::new(notes).small());
                        }
                    } else if !self.state.update_busy {
                        ui.label(RichText::new(tr.t("update_none")).color(MUTED()));
                    }

                    if self.state.update_busy {
                        let progress = &self.state.update_progress;
                        ui.add(
                            egui::ProgressBar::new(progress.fraction())
                                .show_percentage()
                                .animate(true),
                        );
                        let message = if progress.message.is_empty() {
                            tr.t("update_downloading")
                        } else {
                            &progress.message
                        };
                        ui.label(RichText::new(message).small().color(MUTED()));
                    }

                    if self.state.update_applied {
                        ui.colored_label(SUCCESS(), tr.t("update_restart"));
                    }
                    if let Some(error) = &self.state.update_error {
                        ui.colored_label(ERROR(), format!("{} : {error}", tr.t("err_update")));
                    }

                    ui.add_space(8.0);
                    let current = self.state.update_action();
                    let mut button =
                        egui::Button::new(RichText::new(tr.t(current.label_key())).strong());
                    if current == UpdateAction::Apply || current == UpdateAction::Restart {
                        button = button.fill(INFO());
                    }
                    if ui.add_enabled(current.enabled(), button).clicked() {
                        action = Some(current);
                    }
                });

                section(ui, tr.t("about_paths"));
                ui.label(
                    RichText::new(format!(
                        "instance : {}\nassets : {}\nlibraries : {}\njava : {}\nlogs : {}",
                        self.paths
                            .instance_dir_for(&self.instance.effective_id())
                            .display(),
                        self.paths.assets_dir().display(),
                        self.paths.libraries_dir().display(),
                        self.paths.java_dir().display(),
                        self.instance.log_path(&self.paths).display()
                    ))
                    .small()
                    .color(MUTED()),
                );

                section(ui, tr.t("about_shortcuts"));
                ui.label(
                    RichText::new(tr.t("about_shortcuts_hint"))
                        .small()
                        .color(MUTED()),
                );
            });

        if let Some(action) = action {
            match action {
                UpdateAction::Check => self.check_update(true),
                UpdateAction::Apply => self.apply_update(),
                UpdateAction::Restart => self.restart_launcher(),
                UpdateAction::Wait => {}
            }
        }
    }
}
