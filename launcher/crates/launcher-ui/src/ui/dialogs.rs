//! Dialogues modaux : création, import, renommage et suppression d'instance.

use egui::RichText;

use crate::app::LauncherApp;
use crate::state::{ImportKind, LoaderChoice};
use crate::ui::{ERROR, MUTED, WARNING};

impl LauncherApp {
    /// Affiche les dialogues ouverts au-dessus de la fenêtre principale.
    pub fn dialogs(&mut self, ctx: &egui::Context) {
        self.add_instance_dialog(ctx);
        self.import_instance_dialog(ctx);
        self.rename_instance_dialog(ctx);
        self.delete_instance_dialog(ctx);
        self.delete_world_dialog(ctx);
        self.delete_backup_dialog(ctx);
    }

    fn add_instance_dialog(&mut self, ctx: &egui::Context) {
        let Some(mut form) = self.state.add_form.clone() else {
            return;
        };
        let tr = self.tr;
        let mut create = false;
        let mut cancel = false;
        let name_hint = form.suggested_name();
        let mut name_response = None;
        egui::Window::new(tr.t("add_instance_title"))
            .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
            .collapsible(false)
            .resizable(false)
            .show(ctx, |ui| {
                ui.set_min_width(430.0);
                egui::Grid::new("add-instance")
                    .num_columns(2)
                    .spacing([16.0, 10.0])
                    .show(ui, |ui| {
                        ui.label(tr.t("instance_name"));
                        let response = ui.add(
                            egui::TextEdit::singleline(&mut form.name)
                                .desired_width(280.0)
                                .hint_text(name_hint.clone()),
                        );
                        if !form.focus_requested {
                            response.request_focus();
                            form.focus_requested = true;
                        }
                        name_response = Some(response);
                        ui.end_row();

                        ui.label(tr.t("overview_version"));
                        ui.add(
                            egui::TextEdit::singleline(&mut form.mc_version)
                                .desired_width(140.0)
                                .hint_text("1.20.1"),
                        );
                        ui.end_row();

                        ui.label(tr.t("overview_loader"));
                        egui::ComboBox::from_id_salt("add-loader")
                            .selected_text(form.loader.label())
                            .show_ui(ui, |ui| {
                                for choice in LoaderChoice::ALL {
                                    ui.selectable_value(&mut form.loader, choice, choice.label());
                                }
                            });
                        ui.end_row();

                        if form.loader != LoaderChoice::Vanilla {
                            ui.label(tr.t("loader_version"));
                            ui.add(
                                egui::TextEdit::singleline(&mut form.loader_version)
                                    .desired_width(180.0)
                                    .hint_text(tr.t("loader_version_hint")),
                            );
                            ui.end_row();
                        }

                        ui.label(tr.t("memory"));
                        ui.add(
                            egui::Slider::new(&mut form.memory_mb, 512..=16384)
                                .custom_formatter(|v, _| crate::ui::human_memory(v as u32)),
                        );
                        ui.end_row();
                    });

                ui.add_space(4.0);
                ui.label(
                    RichText::new(tr.t("add_instance_hint"))
                        .small()
                        .color(MUTED),
                );

                if form.busy {
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label(tr.t("install_in_progress"));
                    });
                    let progress = &self.state.progress;
                    ui.add(
                        egui::ProgressBar::new(progress.fraction())
                            .show_percentage()
                            .animate(true),
                    );
                    if !progress.message.is_empty() {
                        ui.label(RichText::new(&progress.message).small().color(MUTED));
                    } else if !self.state.status.is_empty() {
                        ui.label(RichText::new(&self.state.status).small().color(MUTED));
                    }
                }
                if let Some(error) = &form.error {
                    ui.colored_label(ERROR, error);
                }

                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if ui
                        .add_enabled(
                            !form.busy,
                            egui::Button::new(RichText::new(tr.t("btn_create")).strong()),
                        )
                        .clicked()
                    {
                        create = true;
                    }
                    if ui
                        .add_enabled(!form.busy, egui::Button::new(tr.t("btn_cancel")))
                        .clicked()
                    {
                        cancel = true;
                    }
                });
            });
        let enter = name_response.is_some_and(|response| response.lost_focus())
            && ctx.input(|input| input.key_pressed(egui::Key::Enter));
        if !form.busy && enter {
            create = true;
        }
        if cancel {
            self.state.add_form = None;
            return;
        }
        self.state.add_form = Some(form);
        if create {
            self.submit_add_instance();
        }
    }

    fn import_instance_dialog(&mut self, ctx: &egui::Context) {
        let Some(mut form) = self.state.import_form.clone() else {
            return;
        };
        let tr = self.tr;
        let mut import = false;
        let mut cancel = false;
        egui::Window::new(tr.t("import_instance_title"))
            .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
            .collapsible(false)
            .resizable(false)
            .show(ctx, |ui| {
                ui.set_min_width(470.0);
                ui.horizontal(|ui| {
                    for kind in ImportKind::ALL {
                        ui.selectable_value(&mut form.kind, kind, kind.label());
                    }
                });
                egui::Grid::new("import-instance")
                    .num_columns(2)
                    .spacing([16.0, 10.0])
                    .show(ui, |ui| {
                        ui.label(tr.t("import_source"));
                        ui.add(
                            egui::TextEdit::singleline(&mut form.path)
                                .desired_width(330.0)
                                .hint_text(tr.t("import_source_hint")),
                        );
                        ui.end_row();

                        ui.label(tr.t("instance_name"));
                        ui.add(
                            egui::TextEdit::singleline(&mut form.name)
                                .desired_width(280.0)
                                .hint_text(tr.t("import_name_hint")),
                        );
                        ui.end_row();

                        if form.kind == ImportKind::Vanilla {
                            ui.label(tr.t("overview_version"));
                            ui.add(
                                egui::TextEdit::singleline(&mut form.mc_version)
                                    .desired_width(140.0),
                            );
                            ui.end_row();
                        }
                    });
                let hint_key = match form.kind {
                    ImportKind::Prism => "import_hint_prism",
                    _ => "import_hint",
                };
                ui.label(RichText::new(tr.t(hint_key)).small().color(MUTED));

                if form.busy {
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label(tr.t("import_in_progress"));
                    });
                }
                if let Some(error) = &form.error {
                    ui.colored_label(ERROR, error);
                }
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if ui
                        .add_enabled(
                            !form.busy,
                            egui::Button::new(RichText::new(tr.t("btn_import")).strong()),
                        )
                        .clicked()
                    {
                        import = true;
                    }
                    if ui
                        .add_enabled(!form.busy, egui::Button::new(tr.t("btn_cancel")))
                        .clicked()
                    {
                        cancel = true;
                    }
                });
            });
        if cancel {
            self.state.import_form = None;
            return;
        }
        self.state.import_form = Some(form);
        if import {
            self.submit_import_instance();
        }
    }

    fn rename_instance_dialog(&mut self, ctx: &egui::Context) {
        let Some(mut form) = self.state.rename_form.clone() else {
            return;
        };
        let tr = self.tr;
        let mut save = false;
        let mut cancel = false;
        egui::Window::new(tr.t("instance_rename"))
            .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
            .collapsible(false)
            .resizable(false)
            .show(ctx, |ui| {
                ui.set_min_width(360.0);
                ui.horizontal(|ui| {
                    ui.label(tr.t("instance_name"));
                    ui.add(egui::TextEdit::singleline(&mut form.name).desired_width(250.0));
                });
                if let Some(error) = &form.error {
                    ui.colored_label(ERROR, error);
                }
                ui.horizontal(|ui| {
                    if ui
                        .button(RichText::new(tr.t("btn_save")).strong())
                        .clicked()
                    {
                        save = true;
                    }
                    if ui.button(tr.t("btn_cancel")).clicked() {
                        cancel = true;
                    }
                });
            });
        if cancel {
            self.state.rename_form = None;
            return;
        }
        self.state.rename_form = Some(form);
        if save {
            self.submit_rename_instance();
        }
    }

    fn delete_instance_dialog(&mut self, ctx: &egui::Context) {
        let Some(form) = self.state.delete_form.clone() else {
            return;
        };
        let tr = self.tr;
        let mut confirm = false;
        let mut cancel = false;
        egui::Window::new(tr.t("instance_delete"))
            .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
            .collapsible(false)
            .resizable(false)
            .show(ctx, |ui| {
                ui.set_min_width(380.0);
                ui.colored_label(
                    WARNING,
                    tr.t("instance_delete_confirm")
                        .replace("{name}", &form.name),
                );
                if let Some(error) = &form.error {
                    ui.colored_label(ERROR, error);
                }
                ui.horizontal(|ui| {
                    if ui
                        .button(RichText::new(tr.t("instance_delete")).strong().color(ERROR))
                        .clicked()
                    {
                        confirm = true;
                    }
                    if ui.button(tr.t("btn_cancel")).clicked() {
                        cancel = true;
                    }
                });
            });
        if cancel {
            self.state.delete_form = None;
            return;
        }
        if confirm {
            self.confirm_delete_instance();
        }
    }

    fn delete_world_dialog(&mut self, ctx: &egui::Context) {
        let Some(name) = self.state.content.delete_world_confirm.clone() else {
            return;
        };
        let tr = self.tr;
        let mut confirm = false;
        let mut cancel = false;
        egui::Window::new(tr.t("worlds_delete_title"))
            .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
            .collapsible(false)
            .resizable(false)
            .show(ctx, |ui| {
                ui.set_min_width(400.0);
                ui.colored_label(
                    WARNING,
                    tr.t("worlds_delete_confirm").replace("{name}", &name),
                );
                ui.horizontal(|ui| {
                    if ui
                        .button(RichText::new(tr.t("worlds_delete")).strong().color(ERROR))
                        .clicked()
                    {
                        confirm = true;
                    }
                    if ui.button(tr.t("btn_cancel")).clicked() {
                        cancel = true;
                    }
                });
            });
        if cancel {
            self.state.content.delete_world_confirm = None;
            return;
        }
        if confirm {
            if let Some(name) = self.state.content.take_delete_world() {
                self.delete_world(name);
            }
        }
    }

    fn delete_backup_dialog(&mut self, ctx: &egui::Context) {
        let Some(pending) = self.state.content.delete_backup_confirm.clone() else {
            return;
        };
        let tr = self.tr;
        let mut confirm = false;
        let mut cancel = false;
        egui::Window::new(tr.t("backups_delete_title"))
            .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
            .collapsible(false)
            .resizable(false)
            .show(ctx, |ui| {
                ui.set_min_width(400.0);
                ui.colored_label(
                    WARNING,
                    tr.t("backups_delete_confirm")
                        .replace("{name}", &pending.file_name),
                );
                ui.label(
                    RichText::new(format!("{} · {}", pending.world, pending.path.display()))
                        .small()
                        .color(MUTED),
                );
                ui.horizontal(|ui| {
                    if ui
                        .button(RichText::new(tr.t("worlds_delete")).strong().color(ERROR))
                        .clicked()
                    {
                        confirm = true;
                    }
                    if ui.button(tr.t("btn_cancel")).clicked() {
                        cancel = true;
                    }
                });
            });
        if cancel {
            self.state.content.delete_backup_confirm = None;
            return;
        }
        if confirm {
            if let Some(pending) = self.state.content.take_delete_backup() {
                self.delete_world_backup(pending.path);
            }
        }
    }
}
