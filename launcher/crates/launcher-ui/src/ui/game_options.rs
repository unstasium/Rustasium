//! Page « Options du jeu » : édition de `options.txt` de l'instance.
//!
//! Les valeurs modifiables sont converties en [`GameOptionsForm`] puis
//! envoyées au backend, qui relit toujours le fichier complet avant d'écrire :
//! les options inconnues et les lignes brutes restent ainsi intactes.

use egui::RichText;
use launcher_core::game_options::{
    ChatVisibility, GraphicsMode, MAX_FOV, MAX_GUI_SCALE, MAX_MAX_FPS, MAX_RENDER_DISTANCE,
    MAX_SIMULATION_DISTANCE, MIN_FOV, MIN_MAX_FPS, MIN_RENDER_DISTANCE, MIN_SIMULATION_DISTANCE,
};

use crate::app::LauncherApp;
use crate::i18n::Tr;
use crate::ui::{card, page_header, section, ERROR, MUTED, SUCCESS, WARNING};

/// Libellé traduit d'un mode graphique.
fn graphics_label(tr: Tr, mode: GraphicsMode) -> &'static str {
    match mode {
        GraphicsMode::Fast => tr.t("game_options_graphics_fast"),
        GraphicsMode::Fancy => tr.t("game_options_graphics_fancy"),
        GraphicsMode::Fabulous => tr.t("game_options_graphics_fabulous"),
    }
}

/// Libellé traduit d'une visibilité du chat.
fn chat_label(tr: Tr, visibility: ChatVisibility) -> &'static str {
    match visibility {
        ChatVisibility::Full => tr.t("game_options_chat_full"),
        ChatVisibility::System => tr.t("game_options_chat_system"),
        ChatVisibility::Hidden => tr.t("game_options_chat_hidden"),
    }
}

impl LauncherApp {
    /// Contenu de la page Options du jeu.
    pub fn game_options_page(&mut self, ui: &mut egui::Ui) {
        let tr = self.tr;
        let expected_path = self.game_options_path();
        if self.state.game_options.needs_load(&expected_path) {
            self.load_game_options();
        }

        let mut refresh = false;
        let mut save = false;
        let busy = self.state.game_options.is_busy();
        let loading = self.state.game_options.loading;
        let saving = self.state.game_options.saving;
        let loaded = self.state.game_options.loaded;
        let exists = self.state.game_options.exists;
        let dirty = self.state.game_options.dirty;
        let error = self.state.game_options.error.clone();
        let status = self.state.game_options.status.clone();
        let option_count = self.state.game_options.option_count;
        let raw_lines = self.state.game_options.raw_lines;
        let mut form = self.state.game_options.form.clone();
        let before = form.clone();

        egui::ScrollArea::vertical()
            .id_salt("game-options-scroll")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                page_header(ui, tr.t("page_game_options"), Some(&self.instance.name));

                card(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(tr.t("game_options_file")).color(MUTED));
                        ui.label(
                            RichText::new(expected_path.display().to_string())
                                .monospace()
                                .small(),
                        );
                    });
                    if loaded {
                        if exists {
                            let summary = tr
                                .t("game_options_summary")
                                .replace("{options}", &option_count.to_string())
                                .replace("{raw}", &raw_lines.to_string());
                            ui.label(RichText::new(summary).small().color(MUTED));
                        } else {
                            ui.colored_label(WARNING, tr.t("game_options_missing"));
                        }
                    }
                    ui.label(
                        RichText::new(tr.t("game_options_hint"))
                            .small()
                            .color(MUTED),
                    );
                });

                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    if ui
                        .add_enabled(!busy, egui::Button::new(tr.t("btn_refresh")))
                        .clicked()
                    {
                        refresh = true;
                    }
                    if ui
                        .add_enabled(
                            !busy,
                            egui::Button::new(RichText::new(tr.t("btn_save")).strong()),
                        )
                        .clicked()
                    {
                        save = true;
                    }
                    if loading {
                        ui.spinner();
                        ui.label(tr.t("game_options_loading"));
                    } else if saving {
                        ui.spinner();
                        ui.label(tr.t("game_options_saving"));
                    }
                    if dirty && !saving {
                        ui.colored_label(WARNING, tr.t("game_options_dirty"));
                    }
                });

                if let Some(error) = &error {
                    ui.colored_label(ERROR, format!("{} : {error}", tr.t("err_game_options")));
                }
                if !status.is_empty() {
                    ui.colored_label(SUCCESS, &status);
                }

                section(ui, tr.t("game_options_display"));
                card(ui, |ui| {
                    ui.add_enabled_ui(!busy, |ui| {
                        egui::Grid::new("game-options-display")
                            .num_columns(2)
                            .spacing([18.0, 10.0])
                            .show(ui, |ui| {
                                ui.label(RichText::new(tr.t("game_options_language")).color(MUTED));
                                ui.horizontal(|ui| {
                                    ui.add(
                                        egui::TextEdit::singleline(&mut form.language)
                                            .desired_width(110.0)
                                            .hint_text("fr_fr / en_us"),
                                    );
                                    egui::ComboBox::from_id_salt("game-options-language")
                                        .selected_text(tr.t("game_options_language_common"))
                                        .show_ui(ui, |ui| {
                                            ui.selectable_value(
                                                &mut form.language,
                                                "en_us".to_string(),
                                                "en_us",
                                            );
                                            ui.selectable_value(
                                                &mut form.language,
                                                "fr_fr".to_string(),
                                                "fr_fr",
                                            );
                                        });
                                });
                                ui.end_row();

                                ui.label(
                                    RichText::new(tr.t("game_options_render_distance"))
                                        .color(MUTED),
                                );
                                ui.add(
                                    egui::Slider::new(
                                        &mut form.render_distance,
                                        MIN_RENDER_DISTANCE..=MAX_RENDER_DISTANCE,
                                    )
                                    .suffix(" chunks"),
                                );
                                ui.end_row();

                                ui.label(
                                    RichText::new(tr.t("game_options_simulation_distance"))
                                        .color(MUTED),
                                );
                                ui.add(
                                    egui::Slider::new(
                                        &mut form.simulation_distance,
                                        MIN_SIMULATION_DISTANCE..=MAX_SIMULATION_DISTANCE,
                                    )
                                    .suffix(" chunks"),
                                );
                                ui.end_row();

                                ui.label(
                                    RichText::new(tr.t("game_options_graphics_mode")).color(MUTED),
                                );
                                egui::ComboBox::from_id_salt("game-options-graphics")
                                    .selected_text(graphics_label(tr, form.graphics_mode))
                                    .show_ui(ui, |ui| {
                                        for mode in [
                                            GraphicsMode::Fast,
                                            GraphicsMode::Fancy,
                                            GraphicsMode::Fabulous,
                                        ] {
                                            ui.selectable_value(
                                                &mut form.graphics_mode,
                                                mode,
                                                graphics_label(tr, mode),
                                            );
                                        }
                                    });
                                ui.end_row();

                                ui.label(
                                    RichText::new(tr.t("game_options_fullscreen")).color(MUTED),
                                );
                                ui.checkbox(&mut form.fullscreen, "");
                                ui.end_row();

                                ui.label(RichText::new(tr.t("game_options_max_fps")).color(MUTED));
                                ui.horizontal(|ui| {
                                    ui.add(egui::Slider::new(
                                        &mut form.max_fps,
                                        MIN_MAX_FPS..=MAX_MAX_FPS,
                                    ));
                                    if form.max_fps >= MAX_MAX_FPS {
                                        ui.label(
                                            RichText::new(tr.t("game_options_unlimited"))
                                                .small()
                                                .color(MUTED),
                                        );
                                    } else {
                                        ui.label(RichText::new("FPS").small().color(MUTED));
                                    }
                                });
                                ui.end_row();

                                ui.label(RichText::new(tr.t("game_options_fov")).color(MUTED));
                                ui.add(
                                    egui::Slider::new(&mut form.fov, MIN_FOV..=MAX_FOV).suffix("°"),
                                );
                                ui.end_row();

                                ui.label(
                                    RichText::new(tr.t("game_options_gui_scale")).color(MUTED),
                                );
                                ui.horizontal(|ui| {
                                    ui.add(egui::Slider::new(
                                        &mut form.gui_scale,
                                        0..=MAX_GUI_SCALE,
                                    ));
                                    ui.label(
                                        RichText::new(tr.t("game_options_gui_scale_hint"))
                                            .small()
                                            .color(MUTED),
                                    );
                                });
                                ui.end_row();

                                ui.label(
                                    RichText::new(tr.t("game_options_pause_on_lost_focus"))
                                        .color(MUTED),
                                );
                                ui.checkbox(&mut form.pause_on_lost_focus, "");
                                ui.end_row();

                                ui.label(
                                    RichText::new(tr.t("game_options_auto_jump")).color(MUTED),
                                );
                                ui.checkbox(&mut form.auto_jump, "");
                                ui.end_row();

                                ui.label(
                                    RichText::new(tr.t("game_options_chat_visibility"))
                                        .color(MUTED),
                                );
                                egui::ComboBox::from_id_salt("game-options-chat")
                                    .selected_text(chat_label(tr, form.chat_visibility))
                                    .show_ui(ui, |ui| {
                                        for visibility in [
                                            ChatVisibility::Full,
                                            ChatVisibility::System,
                                            ChatVisibility::Hidden,
                                        ] {
                                            ui.selectable_value(
                                                &mut form.chat_visibility,
                                                visibility,
                                                chat_label(tr, visibility),
                                            );
                                        }
                                    });
                                ui.end_row();
                            });
                    });
                });

                section(ui, tr.t("game_options_packs"));
                card(ui, |ui| {
                    ui.add_enabled_ui(!busy, |ui| {
                        egui::Grid::new("game-options-packs")
                            .num_columns(2)
                            .spacing([18.0, 10.0])
                            .show(ui, |ui| {
                                ui.label(
                                    RichText::new(tr.t("game_options_resource_packs")).color(MUTED),
                                );
                                ui.add(
                                    egui::TextEdit::multiline(&mut form.resource_packs)
                                        .desired_rows(4)
                                        .desired_width(360.0)
                                        .hint_text("vanilla\nfile/Mon Pack.zip"),
                                );
                                ui.end_row();

                                ui.label(
                                    RichText::new(tr.t("game_options_incompatible_packs"))
                                        .color(MUTED),
                                );
                                ui.add(
                                    egui::TextEdit::multiline(
                                        &mut form.incompatible_resource_packs,
                                    )
                                    .desired_rows(3)
                                    .desired_width(360.0),
                                );
                                ui.end_row();
                            });
                    });
                    ui.label(
                        RichText::new(tr.t("game_options_packs_hint"))
                            .small()
                            .color(MUTED),
                    );
                });
            });

        if form != before {
            self.state.game_options.form = form;
            self.state.game_options.mark_dirty();
        }
        if refresh {
            self.refresh_game_options();
        }
        if save {
            self.save_game_options();
        }
    }
}
