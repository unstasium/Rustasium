//! Page « Java » : chemin forcé, JRE détecté et avertissements.

use egui::RichText;

use crate::app::LauncherApp;
use crate::ui::settings::path_field;
use crate::ui::{card, page_header, section, MUTED, WARNING};

impl LauncherApp {
    /// Contenu de la page Java.
    pub fn java_page(&mut self, ui: &mut egui::Ui) {
        let tr = self.tr;
        let mut save = false;
        let mut open_dir = false;

        egui::ScrollArea::vertical()
            .id_salt("java-scroll")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                page_header(ui, tr.t("java_title"), None);

                card(ui, |ui| {
                    let heading = if self.state.java.is_some() {
                        tr.t("java_detected")
                    } else {
                        tr.t("java_status")
                    };
                    section(ui, heading);
                    match &self.state.java {
                        Some(java) => {
                            ui.label(RichText::new(&java.path).monospace());
                            ui.label(
                                RichText::new(format!(
                                    "{} {} ({})",
                                    tr.t("java_source"),
                                    java.major
                                        .map(|major| major.to_string())
                                        .unwrap_or_else(|| "?".into()),
                                    java.source
                                ))
                                .small()
                                .color(MUTED()),
                            );
                        }
                        None => {
                            ui.label(tr.t("java_not_detected"));
                        }
                    }
                    for warning in self
                        .state
                        .java
                        .as_ref()
                        .map(|java| java.warnings.clone())
                        .unwrap_or_default()
                    {
                        ui.colored_label(WARNING(), warning);
                    }

                    section(ui, tr.t("settings_java_path"));
                    path_field(ui, &mut self.settings_draft.java_path, "/usr/bin/java");
                    ui.label(
                        RichText::new(tr.t("settings_java_hint"))
                            .small()
                            .color(MUTED()),
                    );
                });

                ui.add_space(12.0);
                ui.horizontal(|ui| {
                    if ui
                        .button(RichText::new(tr.t("btn_save")).strong())
                        .clicked()
                    {
                        save = true;
                    }
                    if ui.button(tr.t("java_open_dir")).clicked() {
                        open_dir = true;
                    }
                });
            });

        if save {
            self.save_all();
        }
        if open_dir {
            self.open_folder(self.paths.java_dir());
        }
    }
}
