//! Page « Journaux » : sortie live du jeu et arrêt.

use egui::{Color32, RichText};

use crate::app::LauncherApp;
use crate::state::LogLevel;
use crate::ui::{page_header, ERROR, INFO, MUTED, WARNING};

impl LauncherApp {
    /// Contenu de la page Journaux.
    pub fn logs_page(&mut self, ui: &mut egui::Ui) {
        let tr = self.tr;
        let mut stop = false;
        let mut clear = false;
        let log_path = self.instance.log_path(&self.paths);
        let count = self.state.console.len();
        let subtitle = tr.t("logs_lines").replace("{count}", &count.to_string());
        page_header(ui, tr.t("page_logs"), Some(&subtitle));

        ui.horizontal(|ui| {
            let active = self.state.phase.is_active();
            if ui
                .add_enabled(active, egui::Button::new(tr.t("btn_stop")))
                .clicked()
            {
                stop = true;
            }
            if ui.button(tr.t("btn_clear")).clicked() {
                clear = true;
            }
            ui.checkbox(
                &mut self.state.console.autoscroll,
                tr.t("console_autoscroll"),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(
                    RichText::new(format!("{} : {}", tr.t("log_file"), log_path.display()))
                        .small()
                        .color(MUTED()),
                );
            });
        });
        ui.separator();

        if self.state.console.is_empty() {
            ui.label(RichText::new(tr.t("console_empty")).weak());
        }
        let autoscroll = self.state.console.autoscroll;
        egui::ScrollArea::vertical()
            .id_salt("console-scroll")
            .auto_shrink([false, false])
            .stick_to_bottom(autoscroll)
            .show(ui, |ui| {
                for line in self.state.console.iter() {
                    let color = match line.level {
                        LogLevel::Info => Color32::from_gray(200),
                        LogLevel::Warn => WARNING(),
                        LogLevel::Error => ERROR(),
                        LogLevel::System => INFO(),
                    };
                    ui.label(RichText::new(&line.text).monospace().small().color(color));
                }
            });

        if stop {
            self.backend.stop_game();
            self.state.set_stopping();
        }
        if clear {
            self.state.console.clear();
        }
    }
}
