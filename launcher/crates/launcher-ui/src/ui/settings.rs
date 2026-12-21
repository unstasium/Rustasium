//! Pages de réglages : instance (mémoire, JVM, résolution) et launcher.

use std::path::PathBuf;

use egui::RichText;

use launcher_core::settings::{Language, LauncherSettings};

use crate::app::LauncherApp;
use crate::ui::{card, page_header, section, MUTED, WARNING};

/// Champ texte lié à un `Option<PathBuf>` (vide = `None`).
pub(crate) fn path_field(ui: &mut egui::Ui, value: &mut Option<PathBuf>, hint: &str) -> bool {
    let mut text = value
        .as_ref()
        .map(|path| path.display().to_string())
        .unwrap_or_default();
    let changed = ui
        .add(
            egui::TextEdit::singleline(&mut text)
                .desired_width(430.0)
                .hint_text(hint.to_string()),
        )
        .changed();
    if changed {
        let trimmed = text.trim();
        *value = if trimmed.is_empty() {
            None
        } else {
            Some(PathBuf::from(trimmed))
        };
    }
    changed
}

impl LauncherApp {
    /// Réglages propres à l'instance sélectionnée.
    pub fn instance_settings_page(&mut self, ui: &mut egui::Ui) {
        let tr = self.tr;
        let mut save = false;
        let mut open_folder = false;
        let mut apply_loader = false;
        let loader_busy = self.loader_busy;
        let mut java_text = self
            .instance_draft
            .java_path
            .as_ref()
            .map(|p| p.display().to_string())
            .unwrap_or_default();

        egui::ScrollArea::vertical()
            .id_salt("instance-settings-scroll")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let subtitle = self
                    .state
                    .selected_instance()
                    .map(|instance| instance.name.clone())
                    .unwrap_or_default();
                page_header(ui, tr.t("settings_instance_title"), Some(&subtitle));

                card(ui, |ui| {
                    egui::Grid::new("instance-settings")
                        .num_columns(2)
                        .spacing([18.0, 10.0])
                        .show(ui, |ui| {
                            ui.label(RichText::new(tr.t("settings_instance_name")).color(MUTED));
                            ui.add(
                                egui::TextEdit::singleline(&mut self.instance_draft.name)
                                    .desired_width(320.0),
                            );
                            ui.end_row();

                            ui.label(RichText::new(tr.t("memory")).color(MUTED));
                            ui.add(
                                egui::Slider::new(&mut self.instance_draft.memory_mb, 256..=16384)
                                    .custom_formatter(|v, _| crate::ui::human_memory(v as u32)),
                            );
                            ui.end_row();

                            ui.label(RichText::new(tr.t("resolution")).color(MUTED));
                            ui.horizontal(|ui| {
                                ui.add(
                                    egui::DragValue::new(&mut self.instance_draft.width)
                                        .range(0..=7680),
                                );
                                ui.label("×");
                                ui.add(
                                    egui::DragValue::new(&mut self.instance_draft.height)
                                        .range(0..=4320),
                                );
                                ui.label("px");
                            });
                            ui.end_row();

                            ui.label(RichText::new(tr.t("settings_instance_java")).color(MUTED));
                            ui.add(
                                egui::TextEdit::singleline(&mut java_text)
                                    .desired_width(360.0)
                                    .hint_text(tr.t("settings_instance_java_hint")),
                            );
                            ui.end_row();

                            ui.label(RichText::new(tr.t("settings_jvm_args")).color(MUTED));
                            ui.add(
                                egui::TextEdit::multiline(&mut self.jvm_args_draft)
                                    .desired_rows(2)
                                    .desired_width(360.0)
                                    .hint_text("-XX:+UseG1GC"),
                            );
                            ui.end_row();

                            ui.label(RichText::new(tr.t("settings_game_args")).color(MUTED));
                            ui.add(
                                egui::TextEdit::multiline(&mut self.game_args_draft)
                                    .desired_rows(2)
                                    .desired_width(360.0),
                            );
                            ui.end_row();

                            ui.label(RichText::new(tr.t("settings_game_dir")).color(MUTED));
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

                section(ui, tr.t("settings_loader_section"));
                card(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(tr.t("overview_loader"));
                        egui::ComboBox::from_id_salt("instance-loader")
                            .selected_text(self.loader_choice.label())
                            .show_ui(ui, |ui| {
                                for choice in crate::state::LoaderChoice::ALL {
                                    ui.selectable_value(
                                        &mut self.loader_choice,
                                        choice,
                                        choice.label(),
                                    );
                                }
                            });
                        if self.loader_choice != crate::state::LoaderChoice::Vanilla {
                            ui.add(
                                egui::TextEdit::singleline(&mut self.loader_version_draft)
                                    .desired_width(170.0)
                                    .hint_text(tr.t("loader_version_hint")),
                            );
                        }
                        if ui
                            .add_enabled(
                                !loader_busy,
                                egui::Button::new(tr.t("settings_loader_apply")),
                            )
                            .clicked()
                        {
                            apply_loader = true;
                        }
                        if loader_busy {
                            ui.spinner();
                        }
                    });
                    ui.label(
                        RichText::new(format!(
                            "{} : {}",
                            tr.t("overview_loader"),
                            self.instance.loader
                        ))
                        .small()
                        .color(MUTED),
                    );
                });

                ui.add_space(12.0);
                if ui
                    .button(RichText::new(tr.t("btn_save")).strong())
                    .clicked()
                {
                    save = true;
                }
            });

        let trimmed = java_text.trim();
        self.instance_draft.java_path = if trimmed.is_empty() {
            None
        } else {
            Some(PathBuf::from(trimmed))
        };
        if save {
            self.save_all();
        }
        if apply_loader {
            self.apply_loader_change();
        }
        if open_folder {
            self.open_instance_folder();
        }
    }

    /// Réglages globaux du launcher.
    pub fn settings_page(&mut self, ui: &mut egui::Ui) {
        let tr = self.tr;
        let mut save = false;
        let mut open_java = false;
        let env_forced = LauncherSettings::data_dir_forced_by_env();

        egui::ScrollArea::vertical()
            .id_salt("settings-scroll")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                page_header(ui, tr.t("page_settings"), None);

                card(ui, |ui| {
                    section(ui, tr.t("settings_data_dir"));
                    ui.horizontal(|ui| {
                        ui.add_enabled_ui(!env_forced, |ui| {
                            path_field(
                                ui,
                                &mut self.settings_draft.data_dir,
                                "/home/moi/.local/share/mcrs-launcher",
                            );
                        });
                        if env_forced {
                            ui.colored_label(WARNING, tr.t("settings_data_dir_env"));
                        }
                    });
                    ui.label(
                        RichText::new(format!(
                            "{} : {}",
                            tr.t("settings_data_dir"),
                            self.paths.root().display()
                        ))
                        .small()
                        .color(MUTED),
                    );

                    section(ui, tr.t("settings_language"));
                    ui.horizontal(|ui| {
                        ui.radio_value(&mut self.settings_draft.language, Language::Fr, "Français");
                        ui.radio_value(&mut self.settings_draft.language, Language::En, "English");
                    });

                    section(ui, tr.t("settings_ms_client_id"));
                    ui.add(
                        egui::TextEdit::singleline(&mut self.settings_draft.microsoft_client_id)
                            .desired_width(430.0)
                            .hint_text("00000000-0000-0000-0000-000000000000"),
                    );
                    ui.label(RichText::new(tr.t("settings_ms_hint")).small().color(MUTED));

                    section(ui, tr.t("settings_curseforge_key"));
                    ui.add(
                        egui::TextEdit::singleline(&mut self.settings_draft.curseforge_api_key)
                            .desired_width(430.0)
                            .password(true)
                            .hint_text("$2a$10$…"),
                    );
                    ui.label(
                        RichText::new(tr.t("settings_curseforge_hint"))
                            .small()
                            .color(MUTED),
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
                    if ui.button(tr.t("settings_java_legacy")).clicked() {
                        open_java = true;
                    }
                });
            });

        if save {
            self.save_all();
        }
        if open_java {
            self.state.open_page(crate::state::Page::Java);
        }
    }
}
