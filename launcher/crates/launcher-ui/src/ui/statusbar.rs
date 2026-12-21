//! Barre de statut inférieure : état de la session, progression, nombre
//! d'instances, sélection courante et version du launcher.

use egui::RichText;

use crate::app::LauncherApp;
use crate::state::GamePhase;
use crate::ui::{phase_badge, ERROR, MUTED};

impl LauncherApp {
    /// Barre de statut affichée en bas de fenêtre.
    pub fn status_bar(&mut self, ui: &mut egui::Ui) {
        let tr = self.tr;
        let snapshot = self.state.status_bar_snapshot();

        ui.horizontal(|ui| {
            phase_badge(ui, &self.state, tr);
            if matches!(self.state.phase, GamePhase::Failed(_)) {
                if let Some(detail) = &snapshot.phase_detail {
                    ui.colored_label(ERROR, detail).on_hover_text(detail);
                }
            }
            if let Some((done, total)) = snapshot.progress {
                ui.add_space(6.0);
                let fraction = if total > 0 {
                    done as f32 / total as f32
                } else {
                    0.0
                };
                ui.add(
                    egui::ProgressBar::new(fraction.clamp(0.0, 1.0))
                        .desired_width(120.0),
                );
                let text = tr
                    .t("status_progress")
                    .replace("{done}", &done.to_string())
                    .replace("{total}", &total.to_string());
                ui.label(RichText::new(text).small().color(MUTED));
            }

            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let version = tr
                    .t("status_version")
                    .replace("{version}", env!("CARGO_PKG_VERSION"));
                ui.label(RichText::new(version).small().color(MUTED));
                ui.separator();

                let selected = match &snapshot.selected {
                    Some(name) => tr.t("status_selected").replace("{name}", name),
                    None => tr.t("status_no_selection").to_string(),
                };
                ui.label(RichText::new(selected).small().color(MUTED));
                ui.separator();

                let count = tr
                    .t("status_instances")
                    .replace("{count}", &snapshot.instances.to_string());
                ui.label(RichText::new(count).small().color(MUTED));
                if snapshot.active {
                    ui.add(egui::Spinner::new().size(12.0));
                }
            });
        });
    }
}
