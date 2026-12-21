//! Barre d'état et barre d'actualités inférieures façon Prism Launcher.

use egui::RichText;

use crate::app::LauncherApp;
use crate::state::{format_play_time, GamePhase};
use crate::ui::prism_icons::{self, Icon};
use crate::ui::{ACCENT, ERROR, MUTED, SUCCESS, WARNING};

impl LauncherApp {
    /// Barre d'état Prism : message/progression à gauche, temps de jeu total à droite.
    pub fn status_bar(&mut self, ui: &mut egui::Ui) {
        let tr = self.tr;
        let snapshot = self.state.status_bar_snapshot();
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 5.0;
            match &self.state.phase {
                GamePhase::Idle => {
                    if let Some(s) = self.state.selected_instance() {
                        ui.label(
                            RichText::new(format!(
                                "Minecraft {} ({}) — Prêt.",
                                s.version, s.loader
                            ))
                            .small()
                            .color(MUTED()),
                        );
                    } else {
                        ui.label(RichText::new(tr.t("prism_no_instance")).small().color(MUTED()));
                    }
                }
                GamePhase::Preparing(stage) => {
                    ui.add(egui::Spinner::new().size(12.0).color(WARNING()));
                    ui.label(RichText::new(tr.t(stage)).small().color(WARNING()));
                }
                GamePhase::Running { pid } => {
                    ui.label(
                        RichText::new(format!("{} ({pid})", tr.t("phase_running")))
                            .small()
                            .color(SUCCESS()),
                    );
                    if self.state.selected_instance().is_some() {
                        ui.separator();
                        ui.label(
                            RichText::new(format!(
                                "Minecraft {} ({})",
                                self.instance.effective_version(),
                                self.instance.loader
                            ))
                            .small()
                            .color(MUTED()),
                        );
                    }
                }
                GamePhase::Stopping => {
                    ui.add(egui::Spinner::new().size(12.0).color(WARNING()));
                    ui.label(RichText::new(tr.t("phase_stopping")).small().color(WARNING()));
                }
                GamePhase::Finished(code) => {
                    ui.label(
                        RichText::new(format!("{} {code}", tr.t("phase_finished")))
                            .small()
                            .color(WARNING()),
                    );
                }
                GamePhase::Failed(err) => {
                    ui.label(
                        RichText::new(format!("{} : {err}", tr.t("phase_failed")))
                            .small()
                            .color(ERROR()),
                    );
                }
            }
            if let Some((done, total)) = snapshot.progress {
                let frac = if total > 0 { done as f32 / total as f32 } else { 0.0 };
                ui.add(egui::ProgressBar::new(frac.clamp(0.0, 1.0)).desired_width(120.0));
                ui.label(
                    RichText::new(tr.t("status_progress").replace("{done}", &done.to_string()).replace("{total}", &total.to_string()))
                        .small()
                        .color(MUTED()),
                );
            }
            let _ = ACCENT();

            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let mut total: u64 = self.state.instances.iter().map(|i| i.play_seconds).sum();
                if let Some(session) = &self.play_session {
                    // Le snapshot des instances peut être déjà mis à jour par
                    // le flush périodique ; on ajoute le delta en cours.
                    let live = session.live_total(std::time::Instant::now());
                    if let Some(stored) = self.state.play_seconds(&session.instance_id) {
                        total = total.saturating_sub(stored) + live;
                    } else {
                        total += session.elapsed_seconds(std::time::Instant::now());
                    }
                }
                if self.settings.show_game_time {
                    ui.label(
                        RichText::new(
                            tr.t("prism_total_playtime")
                                .replace("{duration}", &format_play_time(total)),
                        )
                        .small()
                        .color(MUTED()),
                    );
                }
            });
        });
    }

    /// Barre d'actualités inférieure (`newsToolBar`) : titre + Plus d'actualités.
    pub fn news_bar(&mut self, ui: &mut egui::Ui) {
        let tr = self.tr;
        let mut open_news = false;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 5.0;
            let (r, _) = ui.allocate_exact_size(egui::vec2(15.0, 15.0), egui::Sense::hover());
            prism_icons::paint(ui.painter(), r, Icon::Notes, MUTED());
            ui.label(RichText::new(tr.t("prism_no_news")).small().color(MUTED()));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .add(egui::Button::new(RichText::new(tr.t("prism_more_news")).small()))
                    .clicked()
                {
                    open_news = true;
                }
            });
        });
        if open_news {
            ui.ctx()
                .open_url(egui::OpenUrl::new_tab("https://prismlauncher.org/news/"));
        }
    }
}
