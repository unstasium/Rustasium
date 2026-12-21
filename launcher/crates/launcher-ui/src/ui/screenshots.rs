//! Page « Captures » : captures d'écran de l'instance (`screenshots/`).

use egui::RichText;

use crate::app::LauncherApp;
use crate::state::{format_unix_time, human_file_size};
use crate::ui::{card, page_header, section, ERROR, MUTED, SUCCESS};

/// Action différée de la page Captures.
enum ScreenshotsAction {
    Delete(String),
}

impl LauncherApp {
    /// Contenu de la page Captures d'écran.
    pub fn screenshots_page(&mut self, ui: &mut egui::Ui) {
        let tr = self.tr;
        let screenshots_dir = self.instance.game_dir(&self.paths).join("screenshots");
        let mut open = false;
        let mut refresh = false;
        let mut actions: Vec<ScreenshotsAction> = Vec::new();

        let screenshots = self.state.content.snapshot.screenshots.clone();
        let scan_error = self.state.content.snapshot.screenshots_error.clone();
        let loading = self.state.content.loading;
        let action_error = self.state.content.action_error.clone();
        let status = self.state.content.status.clone();

        egui::ScrollArea::vertical()
            .id_salt("screenshots-scroll")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                page_header(ui, tr.t("page_screenshots"), Some(&self.instance.name));

                ui.horizontal(|ui| {
                    if ui.button(tr.t("screenshots_open")).clicked() {
                        open = true;
                    }
                    if ui.button(tr.t("btn_refresh")).clicked() {
                        refresh = true;
                    }
                    if loading {
                        ui.spinner();
                    }
                });

                if let Some(error) = &action_error {
                    ui.colored_label(ERROR, format!("{} : {error}", tr.t("content_action_failed")));
                }
                if !status.is_empty() {
                    ui.colored_label(SUCCESS, &status);
                }

                section(ui, tr.t("page_screenshots"));
                if let Some(error) = &scan_error {
                    ui.colored_label(
                        ERROR,
                        format!("{} : {error}", tr.t("screenshots_scan_failed")),
                    );
                }
                card(ui, |ui| {
                    if screenshots.is_empty() {
                        if scan_error.is_none() {
                            ui.label(RichText::new(tr.t("screenshots_empty")).color(MUTED));
                        }
                    }
                    for shot in &screenshots {
                        ui.horizontal(|ui| {
                            ui.label("🖼");
                            ui.label(RichText::new(&shot.name).strong());
                            ui.label(
                                RichText::new(human_file_size(shot.size_bytes))
                                    .small()
                                    .color(MUTED),
                            );
                            let modified = tr
                                .t("screenshots_modified")
                                .replace("{date}", &format_unix_time(shot.modified));
                            ui.label(RichText::new(modified).small().color(MUTED));
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if ui
                                        .small_button(RichText::new(tr.t("screenshots_delete")).color(ERROR))
                                        .clicked()
                                    {
                                        actions.push(ScreenshotsAction::Delete(shot.name.clone()));
                                    }
                                },
                            );
                        });
                        ui.separator();
                    }
                });
                ui.label(
                    RichText::new(screenshots_dir.display().to_string())
                        .monospace()
                        .small()
                        .color(MUTED),
                );
            });

        if refresh {
            self.refresh_content();
        }
        if open {
            self.open_folder(screenshots_dir);
        }
        for action in actions {
            match action {
                ScreenshotsAction::Delete(name) => self.delete_screenshot(name),
            }
        }
    }
}
