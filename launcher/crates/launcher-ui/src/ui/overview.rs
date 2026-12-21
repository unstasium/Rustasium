//! Page « Vue d'ensemble » de l'instance : résumé, notes et lancement.

use egui::RichText;

use crate::app::LauncherApp;
use crate::ui::{badge, card, page_header, section, INFO, MUTED, WARNING};

impl LauncherApp {
    /// Contenu de la vue d'ensemble de l'instance sélectionnée.
    pub fn overview_page(&mut self, ui: &mut egui::Ui) {
        let tr = self.tr;
        let mut launch = false;
        let mut stop = false;
        let mut open_folder = false;
        let mut save_notes = false;
        let selected = self.state.selected_instance().cloned();
        let version = selected
            .as_ref()
            .map(|instance| instance.version.clone())
            .unwrap_or_else(|| launcher_core::SUPPORTED_VERSION.to_string());
        let loader = selected
            .as_ref()
            .map(|instance| instance.loader.clone())
            .unwrap_or_else(|| "Vanilla".to_string());
        let name = selected
            .as_ref()
            .map(|instance| instance.name.clone())
            .unwrap_or_else(|| format!("Minecraft {version}"));
        let subtitle = selected
            .as_ref()
            .map(|instance| instance.subtitle())
            .unwrap_or_else(|| version.clone());

        egui::ScrollArea::vertical()
            .id_salt("overview-scroll")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                page_header(ui, &name, Some(&subtitle));

                card(ui, |ui| {
                    egui::Grid::new("overview-meta")
                        .num_columns(2)
                        .spacing([18.0, 8.0])
                        .show(ui, |ui| {
                            ui.label(RichText::new(tr.t("overview_version")).color(MUTED()));
                            ui.horizontal(|ui| {
                                badge(ui, &version, INFO());
                            });
                            ui.end_row();

                            ui.label(RichText::new(tr.t("overview_loader")).color(MUTED()));
                            ui.label(&loader);
                            ui.end_row();

                            ui.label(RichText::new(tr.t("overview_group")).color(MUTED()));
                            ui.label(
                                selected
                                    .as_ref()
                                    .map(|instance| instance.group.clone())
                                    .unwrap_or_default(),
                            );
                            ui.end_row();

                            if let Some(pack) = &self.instance.managed_pack {
                                ui.label(
                                    RichText::new(tr.t("overview_managed_pack")).color(MUTED()),
                                );
                                let name = pack
                                    .name
                                    .clone()
                                    .or_else(|| pack.id.clone())
                                    .unwrap_or_else(|| "modpack".to_string());
                                let version = pack
                                    .version_name
                                    .clone()
                                    .or_else(|| pack.version_id.clone())
                                    .unwrap_or_default();
                                let kind = pack.kind.clone().unwrap_or_default();
                                let mut text = name;
                                if !version.is_empty() {
                                    text.push_str(&format!(" · {version}"));
                                }
                                if !kind.is_empty() {
                                    text.push_str(&format!(" ({kind})"));
                                }
                                ui.label(text);
                                ui.end_row();
                            }

                            if let Some(java_path) = &self.instance.java_path {
                                ui.label(RichText::new(tr.t("java")).color(MUTED()));
                                ui.label(
                                    RichText::new(java_path.display().to_string())
                                        .monospace()
                                        .small(),
                                );
                                ui.end_row();
                            }

                            ui.label(RichText::new(tr.t("overview_folder")).color(MUTED()));
                            ui.horizontal(|ui| {
                                ui.label(
                                    RichText::new(
                                        self.instance.game_dir(&self.paths).display().to_string(),
                                    )
                                    .monospace()
                                    .small(),
                                );
                                if ui.small_button(tr.t("btn_open_folder")).clicked() {
                                    open_folder = true;
                                }
                            });
                            ui.end_row();
                        });
                });

                section(ui, tr.t("overview_notes"));
                card(ui, |ui| {
                    ui.add(
                        egui::TextEdit::multiline(&mut self.state.instance_notes)
                            .desired_rows(3)
                            .desired_width(f32::INFINITY)
                            .hint_text(tr.t("overview_notes_hint")),
                    );
                    ui.horizontal(|ui| {
                        if ui.button(tr.t("btn_save")).clicked() {
                            save_notes = true;
                        }
                        ui.label(
                            RichText::new(tr.t("overview_notes_saved"))
                                .small()
                                .color(MUTED()),
                        );
                    });
                });

                section(ui, tr.t("overview_account"));
                card(ui, |ui| {
                    ui.radio_value(
                        &mut self.state.use_microsoft,
                        false,
                        format!(
                            "{} ({})",
                            tr.t("account_offline"),
                            self.instance.offline_username
                        ),
                    );
                    let label = match &self.state.account {
                        Some(account) => {
                            format!("{} ({})", tr.t("account_microsoft"), account.name)
                        }
                        None => tr.t("accounts_not_signed_in").to_string(),
                    };
                    let enabled = self.settings.microsoft_enabled() && self.state.account.is_some();
                    ui.add_enabled_ui(enabled, |ui| {
                        ui.radio_value(&mut self.state.use_microsoft, true, label);
                    });
                });

                section(ui, tr.t("java"));
                ui.horizontal(|ui| match &self.state.java {
                    Some(java) => {
                        ui.label(RichText::new(&java.path).monospace().small());
                        ui.label(
                            RichText::new(format!(
                                "{} {} ({})",
                                tr.t("java_source"),
                                java.major
                                    .map(|m| m.to_string())
                                    .unwrap_or_else(|| "?".into()),
                                java.source
                            ))
                            .small()
                            .color(MUTED()),
                        );
                    }
                    None => {
                        ui.label(tr.t("java_auto"));
                    }
                });
                for warning in self
                    .state
                    .java
                    .as_ref()
                    .map(|j| j.warnings.clone())
                    .unwrap_or_default()
                {
                    ui.colored_label(WARNING(), warning);
                }

                ui.add_space(14.0);
                ui.horizontal(|ui| {
                    let active = self.state.phase.is_active();
                    if ui
                        .add_enabled(
                            !active,
                            egui::Button::new(RichText::new(tr.t("btn_launch")).strong())
                                .min_size(egui::vec2(160.0, 38.0)),
                        )
                        .clicked()
                    {
                        launch = true;
                    }
                    if ui
                        .add_enabled(active, egui::Button::new(tr.t("btn_stop")))
                        .clicked()
                    {
                        stop = true;
                    }
                });

                if self.state.phase.is_active() || self.state.progress.files_total > 0 {
                    ui.add_space(10.0);
                    let progress = &self.state.progress;
                    ui.add(
                        egui::ProgressBar::new(progress.fraction())
                            .show_percentage()
                            .animate(self.state.phase.is_active()),
                    );
                    ui.label(
                        RichText::new(format!(
                            "{} / {} {} — {} ({})",
                            progress.files_done,
                            progress.files_total,
                            tr.t("files"),
                            progress.current,
                            crate::state::InstallProgress::human_bytes(progress.bytes_downloaded)
                        ))
                        .small()
                        .color(MUTED()),
                    );
                    if !progress.message.is_empty() {
                        ui.label(RichText::new(&progress.message).small());
                    }
                }
            });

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
        if save_notes {
            self.instance_draft.notes = self.state.instance_notes.clone();
            self.save_instance();
        }
    }
}
