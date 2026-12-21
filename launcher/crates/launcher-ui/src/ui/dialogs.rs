//! Dialogues modaux façon Prism : Nouvelle instance (`NewInstanceDialog`),
//! renommage, groupe, icône, suppression, à propos et confirmations.

use std::path::PathBuf;

use egui::RichText;

use crate::app::LauncherApp;
use crate::state::{AddInstanceTab, ImportKind, LoaderChoice};
use crate::ui::prism_icons::{self, Icon};
use crate::ui::{ACCENT, BASE, ERROR, MUTED, PANEL, SUCCESS, WARNING};

impl LauncherApp {
    /// Affiche les dialogues ouverts au-dessus de la fenêtre principale.
    pub fn dialogs(&mut self, ctx: &egui::Context) {
        self.new_instance_dialog(ctx);
        self.rename_instance_dialog(ctx);
        self.group_dialog(ctx);
        self.icon_dialog(ctx);
        self.delete_instance_dialog(ctx);
        self.delete_world_dialog(ctx);
        self.delete_backup_dialog(ctx);
        self.about_dialog(ctx);
    }

    // ── Nouvelle instance (`NewInstanceDialog`) ───────────────────────────
    fn new_instance_dialog(&mut self, ctx: &egui::Context) {
        let Some(mut form) = self.state.add_form.clone() else {
            return;
        };
        let tr = self.tr;
        let mut import_form = self.state.import_form.clone();
        let mut create = false;
        let mut import = false;
        let mut cancel = false;
        let mut open_help = false;
        let tab = self.new_instance_tab;
        let mut new_tab = tab;
        let name_hint = form.suggested_name();
        let mut name_response = None;
        let logo_tex = self.logo.clone();

        egui::Window::new(tr.t("prism_new_instance"))
            .id(egui::Id::new("prism-new-instance"))
            .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
            .collapsible(false)
            .resizable(false)
            .default_width(720.0)
            .frame(
                egui::Frame::new()
                    .fill(BASE())
                    .inner_margin(egui::Margin::same(10)),
            )
            .show(ctx, |ui| {
                ui.set_min_width(700.0);
                // En-tête : icône 80×80 + Nom / Groupe / Emplacement.
                ui.horizontal(|ui| {
                    let (icon_rect, _) = ui.allocate_exact_size(
                        egui::vec2(84.0, 84.0),
                        egui::Sense::hover(),
                    );
                    if let Some(logo) = &logo_tex {
                        ui.painter().image(
                            logo.id(),
                            icon_rect.shrink(4.0),
                            egui::Rect::from_min_max(
                                egui::pos2(0.0, 0.0),
                                egui::pos2(1.0, 1.0),
                            ),
                            egui::Color32::WHITE,
                        );
                    } else {
                        paint_default_instance_icon(ui.painter(), icon_rect.shrink(4.0));
                    }
                    ui.add_space(8.0);
                    egui::Grid::new("new-instance-header")
                        .num_columns(2)
                        .spacing([10.0, 7.0])
                        .show(ui, |ui| {
                            ui.label(tr.t("prism_name_label"));
                            let response = ui.add(
                                egui::TextEdit::singleline(&mut form.name)
                                    .desired_width(510.0)
                                    .hint_text(name_hint.clone()),
                            );
                            if !form.focus_requested {
                                response.request_focus();
                                form.focus_requested = true;
                            }
                            name_response = Some(response);
                            ui.end_row();
                            ui.label(tr.t("prism_group_label"));
                            ui.add(
                                egui::TextEdit::singleline(&mut form.group)
                                    .desired_width(510.0)
                                    .hint_text(tr.t("prism_no_group")),
                            );
                            ui.end_row();
                            ui.label(tr.t("prism_location_label"));
                            ui.label(
                                RichText::new(self.paths.instances_dir().display().to_string())
                                    .small()
                                    .color(MUTED()),
                            );
                            ui.end_row();
                        });
                });
                ui.add_space(4.0);
                ui.separator();
                ui.add_space(4.0);

                // PageContainer : navigateur vertical à gauche + page à droite.
                let body_h = 300.0;
                ui.allocate_ui_with_layout(
                    egui::vec2(ui.available_width(), body_h),
                    egui::Layout::left_to_right(egui::Align::Min),
                    |ui| {
                    ui.spacing_mut().item_spacing.x = 0.0;
                    egui::Frame::new()
                        .fill(PANEL())
                        .inner_margin(egui::Margin::symmetric(4, 4))
                        .show(ui, |ui| {
                            ui.with_layout(egui::Layout::top_down(egui::Align::Min), |ui| {
                            ui.set_width(160.0);
                            ui.set_min_height(body_h);
                            ui.set_max_height(body_h);
                            for (value, icon, key) in [
                                (AddInstanceTab::Custom, Icon::New, "prism_custom"),
                                (AddInstanceTab::Import, Icon::Folder, "prism_import"),
                            ] {
                                let active = new_tab == value;
                                let (rect, resp) = ui.allocate_exact_size(
                                    egui::vec2(ui.available_width(), 30.0),
                                    egui::Sense::click(),
                                );
                                let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
                                let painter = ui.painter();
                                if active {
                                    painter.rect_filled(
                                        rect,
                                        egui::CornerRadius::same(2),
                                        ACCENT().gamma_multiply(0.28),
                                    );
                                } else if resp.hovered() {
                                    painter.rect_filled(
                                        rect,
                                        egui::CornerRadius::same(2),
                                        crate::ui::SURFACE_HOVER(),
                                    );
                                }
                                let ir = egui::Rect::from_center_size(
                                    egui::pos2(rect.left() + 16.0, rect.center().y),
                                    egui::vec2(16.0, 16.0),
                                );
                                prism_icons::paint(
                                    painter,
                                    ir,
                                    icon,
                                    if active { ACCENT() } else { crate::ui::TEXT() },
                                );
                                painter.text(
                                    egui::pos2(rect.left() + 32.0, rect.center().y),
                                    egui::Align2::LEFT_CENTER,
                                    tr.t(key),
                                    egui::FontId::proportional(12.5),
                                    crate::ui::TEXT(),
                                );
                                if resp.clicked() && !active {
                                    new_tab = value;
                                }
                            }
                            });
                        });
                    egui::Frame::new()
                        .fill(BASE())
                        .inner_margin(egui::Margin::symmetric(12, 8))
                        .show(ui, |ui| {
                            ui.with_layout(egui::Layout::top_down(egui::Align::Min), |ui| {
                            ui.set_min_width(ui.available_width().max(480.0));
                            ui.set_min_height(body_h);
                            ui.set_max_height(body_h);
                            match new_tab {
                                AddInstanceTab::Custom => {
                                    egui::Grid::new("new-instance-custom")
                                        .num_columns(2)
                                        .spacing([14.0, 9.0])
                                        .show(ui, |ui| {
                                            ui.label(tr.t("overview_version"));
                                            ui.add(
                                                egui::TextEdit::singleline(&mut form.mc_version)
                                                    .desired_width(170.0)
                                                    .hint_text("1.20.1"),
                                            );
                                            ui.end_row();
                                            ui.label(tr.t("overview_loader"));
                                            egui::ComboBox::from_id_salt("prism-add-loader")
                                                .selected_text(form.loader.label())
                                                .width(170.0)
                                                .show_ui(ui, |ui| {
                                                    for choice in LoaderChoice::ALL {
                                                        ui.selectable_value(
                                                            &mut form.loader,
                                                            choice,
                                                            choice.label(),
                                                        );
                                                    }
                                                });
                                            ui.end_row();
                                            if form.loader != LoaderChoice::Vanilla {
                                                ui.label(tr.t("loader_version"));
                                                ui.add(
                                                    egui::TextEdit::singleline(
                                                        &mut form.loader_version,
                                                    )
                                                    .desired_width(170.0)
                                                    .hint_text(tr.t("loader_version_hint")),
                                                );
                                                ui.end_row();
                                            }
                                            ui.label(tr.t("memory"));
                                            ui.add(
                                                egui::Slider::new(
                                                    &mut form.memory_mb,
                                                    512..=16384,
                                                )
                                                .custom_formatter(|v, _| {
                                                    crate::ui::human_memory(v as u32)
                                                }),
                                            );
                                            ui.end_row();
                                        });
                                    ui.add_space(6.0);
                                    ui.label(
                                        RichText::new(tr.t("add_instance_hint"))
                                            .small()
                                            .color(MUTED()),
                                    );
                                }
                                AddInstanceTab::Import => {
                                    if import_form.is_none() {
                                        import_form = Some(crate::state::ImportInstanceForm::default());
                                    }
                                    if let Some(imp) = import_form.as_mut() {
                                        ui.horizontal(|ui| {
                                            for kind in ImportKind::ALL {
                                                ui.selectable_value(
                                                    &mut imp.kind,
                                                    kind,
                                                    kind.label(),
                                                );
                                            }
                                        });
                                        ui.add_space(6.0);
                                        egui::Grid::new("prism-add-import")
                                            .num_columns(2)
                                            .spacing([12.0, 8.0])
                                            .show(ui, |ui| {
                                                ui.label(tr.t("import_source"));
                                                ui.add(
                                                    egui::TextEdit::singleline(&mut imp.path)
                                                        .desired_width(350.0)
                                                        .hint_text(tr.t("import_source_hint")),
                                                );
                                                ui.end_row();
                                                ui.label(tr.t("instance_name"));
                                                ui.add(
                                                    egui::TextEdit::singleline(&mut imp.name)
                                                        .desired_width(350.0)
                                                        .hint_text(tr.t("import_name_hint")),
                                                );
                                                ui.end_row();
                                                if imp.kind == ImportKind::Vanilla {
                                                    ui.label(tr.t("overview_version"));
                                                    ui.add(
                                                        egui::TextEdit::singleline(
                                                            &mut imp.mc_version,
                                                        )
                                                        .desired_width(120.0),
                                                    );
                                                    ui.end_row();
                                                }
                                            });
                                        let hint = match imp.kind {
                                            ImportKind::Prism => "import_hint_prism",
                                            _ => "import_hint",
                                        };
                                        ui.label(RichText::new(tr.t(hint)).small().color(MUTED()));
                                    }
                                }
                            }
                            });
                        });
                    },
                );

                if form.busy || import_form.as_ref().is_some_and(|f| f.busy) {
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label(tr.t("install_in_progress"));
                    });
                    let progress = &self.state.progress;
                    ui.add(egui::ProgressBar::new(progress.fraction()).show_percentage());
                    if !progress.message.is_empty() {
                        ui.label(RichText::new(&progress.message).small().color(MUTED()));
                    }
                }
                if let Some(error) = &form.error {
                    ui.colored_label(ERROR(), error);
                }
                if let Some(error) = import_form.as_ref().and_then(|f| f.error.as_ref()) {
                    ui.colored_label(ERROR(), error);
                }

                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    let mut template = false;
                    ui.add_enabled(
                        false,
                        egui::Checkbox::new(&mut template, tr.t("prism_use_template")),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui
                            .add(
                                egui::Button::new(RichText::new(tr.t("prism_ok")).strong()),
                            )
                            .clicked()
                        {
                            if new_tab == AddInstanceTab::Custom {
                                create = true;
                            } else {
                                import = true;
                            }
                        }
                        if ui.button(tr.t("prism_cancel")).clicked() {
                            cancel = true;
                        }
                        if ui.button(tr.t("prism_help")).clicked() {
                            open_help = true;
                        }
                    });
                });
            });

        let busy = form.busy || import_form.as_ref().is_some_and(|f| f.busy);
        let enter = name_response.is_some_and(|r| r.lost_focus())
            && ctx.input(|i| i.key_pressed(egui::Key::Enter));
        if !busy && enter && new_tab == AddInstanceTab::Custom {
            create = true;
        }
        self.new_instance_tab = new_tab;
        if cancel {
            self.state.add_form = None;
            self.state.import_form = None;
            return;
        }
        self.state.add_form = Some(form);
        self.state.import_form = import_form;
        if open_help {
            ctx.open_url(egui::OpenUrl::new_tab(
                "https://prismlauncher.org/wiki/getting-started/installing-minecraft/",
            ));
        }
        if create {
            self.submit_add_instance();
        } else if import {
            self.submit_import_instance();
        }
    }

    // ── Renommage ─────────────────────────────────────────────────────────
    fn rename_instance_dialog(&mut self, ctx: &egui::Context) {
        let Some(mut form) = self.state.rename_form.clone() else {
            return;
        };
        let tr = self.tr;
        let mut save = false;
        let mut cancel = false;
        egui::Window::new(tr.t("instance_rename"))
            .id(egui::Id::new("prism-rename"))
            .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
            .collapsible(false)
            .resizable(false)
            .show(ctx, |ui| {
                ui.set_min_width(380.0);
                ui.label(tr.t("prism_rename"));
                ui.add(
                    egui::TextEdit::singleline(&mut form.name)
                        .desired_width(360.0)
                        .hint_text("Nom de l'instance"),
                );
                if let Some(error) = &form.error {
                    ui.colored_label(ERROR(), error);
                }
                ui.add_space(6.0);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button(RichText::new(tr.t("prism_ok")).strong()).clicked() {
                        save = true;
                    }
                    if ui.button(tr.t("prism_cancel")).clicked() {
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

    // ── Changer le groupe ─────────────────────────────────────────────────
    fn group_dialog(&mut self, ctx: &egui::Context) {
        let Some(mut form) = self.state.group_form.clone() else {
            return;
        };
        let tr = self.tr;
        let mut ok = false;
        let mut cancel = false;
        egui::Window::new(tr.t("prism_change_group"))
            .id(egui::Id::new("prism-group-dialog"))
            .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
            .collapsible(false)
            .resizable(false)
            .show(ctx, |ui| {
                ui.set_min_width(380.0);
                ui.label(format!("Instance : {}", form.instance_name));
                ui.label("Nom du groupe");
                ui.add(
                    egui::TextEdit::singleline(&mut form.group)
                        .desired_width(360.0)
                        .hint_text(tr.t("prism_no_group")),
                );
                if let Some(error) = &form.error {
                    ui.colored_label(ERROR(), error);
                }
                ui.add_space(6.0);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button(RichText::new(tr.t("prism_ok")).strong()).clicked() {
                        ok = true;
                    }
                    if ui.button(tr.t("prism_cancel")).clicked() {
                        cancel = true;
                    }
                });
            });
        if cancel {
            self.state.group_form = None;
            return;
        }
        self.state.group_form = Some(form);
        if ok {
            self.submit_change_group();
        }
    }

    // ── Changer l'icône ───────────────────────────────────────────────────
    fn icon_dialog(&mut self, ctx: &egui::Context) {
        let Some(mut form) = self.state.icon_form.clone() else {
            return;
        };
        let tr = self.tr;
        let mut ok = false;
        let mut cancel = false;
        // Icônes disponibles : dossier racine `icons/` et dossier d'instance.
        let mut candidates: Vec<PathBuf> = Vec::new();
        for dir in [
            self.paths.root().join("icons"),
            self.paths.instance_dir_for(&form.id),
        ] {
            if let Ok(rd) = std::fs::read_dir(&dir) {
                for entry in rd.flatten() {
                    let p = entry.path();
                    if p.is_file()
                        && p.extension()
                            .and_then(|e| e.to_str())
                            .is_some_and(|e| {
                                matches!(e.to_ascii_lowercase().as_str(), "png" | "webp" | "jpg" | "jpeg")
                            })
                    {
                        candidates.push(p);
                    }
                }
            }
        }
        candidates.sort();
        egui::Window::new(tr.t("prism_change_icon"))
            .id(egui::Id::new("prism-icon-dialog"))
            .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
            .collapsible(false)
            .resizable(false)
            .show(ctx, |ui| {
                ui.set_min_width(480.0);
                ui.label("Chemin de l'icône (PNG/WebP/JPEG, vide = icône par défaut)");
                ui.add(
                    egui::TextEdit::singleline(&mut form.path)
                        .desired_width(460.0)
                        .hint_text("icons/modrinth_*.webp ou icon.png"),
                );
                if !candidates.is_empty() {
                    ui.add_space(4.0);
                    ui.label(RichText::new("Icônes disponibles :").small().color(MUTED()));
                    egui::ScrollArea::vertical()
                        .id_salt("prism-icon-list")
                        .max_height(160.0)
                        .show(ui, |ui| {
                            for path in &candidates {
                                let name = path
                                    .file_name()
                                    .map(|n| n.to_string_lossy().to_string())
                                    .unwrap_or_default();
                                if ui
                                    .selectable_label(form.path == path.display().to_string(), name)
                                    .clicked()
                                {
                                    form.path = path.display().to_string();
                                }
                            }
                        });
                }
                ui.add_space(6.0);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button(RichText::new(tr.t("prism_ok")).strong()).clicked() {
                        ok = true;
                    }
                    if ui.button(tr.t("prism_cancel")).clicked() {
                        cancel = true;
                    }
                });
            });
        if cancel {
            self.state.icon_form = None;
            return;
        }
        if ok {
            let path = form.path.trim().to_string();
            let inst_dir = self.paths.instance_dir_for(&form.id);
            let icon_value = if path.is_empty() {
                None
            } else {
                let src = PathBuf::from(&path);
                if src.is_absolute() && src.starts_with(&inst_dir) {
                    src.file_name().map(|n| n.to_string_lossy().to_string())
                } else if src.is_absolute() && src.is_file() {
                    let ext = src
                        .extension()
                        .and_then(|e| e.to_str())
                        .unwrap_or("png")
                        .to_ascii_lowercase();
                    let file_name = format!("icon.{ext}");
                    let dest = inst_dir.join(&file_name);
                    if std::fs::create_dir_all(&inst_dir).is_ok()
                        && std::fs::copy(&src, &dest).is_ok()
                    {
                        Some(file_name)
                    } else {
                        Some(path.clone())
                    }
                } else {
                    Some(path.clone())
                }
            };
            self.instance_draft.icon = icon_value;
            self.state.icon_form = None;
            self.save_instance();
        } else {
            self.state.icon_form = Some(form);
        }
    }

    // ── Suppressions ──────────────────────────────────────────────────────
    fn delete_instance_dialog(&mut self, ctx: &egui::Context) {
        let Some(form) = self.state.delete_form.clone() else {
            return;
        };
        let tr = self.tr;
        let mut confirm = false;
        let mut cancel = false;
        egui::Window::new("Confirmer la suppression")
            .id(egui::Id::new("prism-delete-instance"))
            .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
            .collapsible(false)
            .resizable(false)
            .show(ctx, |ui| {
                ui.set_min_width(420.0);
                ui.colored_label(
                    WARNING(),
                    format!(
                        "Vous êtes sur le point de supprimer « {} ».\nCette action est irréversible et va supprimer complètement l'instance.\n\nVoulez-vous continuer ?",
                        form.name
                    ),
                );
                if let Some(error) = &form.error {
                    ui.colored_label(ERROR(), error);
                }
                ui.add_space(6.0);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui
                        .button(RichText::new(tr.t("prism_delete")).strong().color(ERROR()))
                        .clicked()
                    {
                        confirm = true;
                    }
                    if ui.button(tr.t("prism_cancel")).clicked() {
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
        egui::Window::new("Confirmer la suppression")
            .id(egui::Id::new("prism-delete-world"))
            .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
            .collapsible(false)
            .resizable(false)
            .show(ctx, |ui| {
                ui.set_min_width(400.0);
                ui.colored_label(
                    WARNING(),
                    format!("Vous êtes sur le point d'effacer « {name} ».\nCe monde pourrait disparaître pour toujours."),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui
                        .button(RichText::new(tr.t("worlds_delete")).strong().color(ERROR()))
                        .clicked()
                    {
                        confirm = true;
                    }
                    if ui.button(tr.t("prism_cancel")).clicked() {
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
            .id(egui::Id::new("prism-delete-backup"))
            .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
            .collapsible(false)
            .resizable(false)
            .show(ctx, |ui| {
                ui.set_min_width(400.0);
                ui.colored_label(
                    WARNING(),
                    tr.t("backups_delete_confirm")
                        .replace("{name}", &pending.file_name),
                );
                ui.label(
                    RichText::new(format!("{} · {}", pending.world, pending.path.display()))
                        .small()
                        .color(MUTED()),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui
                        .button(RichText::new(tr.t("worlds_delete")).strong().color(ERROR()))
                        .clicked()
                    {
                        confirm = true;
                    }
                    if ui.button(tr.t("prism_cancel")).clicked() {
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

    // ── À propos (`AboutDialog`) ──────────────────────────────────────────
    fn about_dialog(&mut self, ctx: &egui::Context) {
        if !self.about_open {
            return;
        }
        let tr = self.tr;
        let mut open = true;
        let mut open_website = false;
        egui::Window::new(tr.t("prism_about_title"))
            .id(egui::Id::new("prism-about"))
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .default_width(520.0)
            .show(ctx, |ui| {
                ui.vertical_centered(|ui| {
                    ui.add_space(6.0);
                    if let Some(logo) = &self.logo {
                        let (rect, _) = ui.allocate_exact_size(
                            egui::vec2(104.0, 104.0),
                            egui::Sense::hover(),
                        );
                        ui.painter().image(
                            logo.id(),
                            rect,
                            egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                            egui::Color32::WHITE,
                        );
                    }
                    ui.add_space(4.0);
                    ui.label(RichText::new("Rustasium Launcher").size(26.0).strong().color(ACCENT()));
                    ui.label(
                        RichText::new(format!(
                            "Version {} · coque Prism Launcher 1:1",
                            env!("CARGO_PKG_VERSION")
                        ))
                        .small()
                        .color(MUTED()),
                    );
                });
                ui.add_space(10.0);
                ui.separator();
                ui.add_space(8.0);
                ui.label(tr.t("prism_about_body"));
                ui.add_space(8.0);
                ui.label(
                    RichText::new("Interface inspirée de Prism Launcher (fork de MultiMC).")
                        .small()
                        .color(MUTED()),
                );
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    if ui.button(tr.t("prism_help_website")).clicked() {
                        open_website = true;
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.button(tr.t("prism_close")).clicked() {
                            self.about_open = false;
                        }
                    });
                });
            });
        if open_website {
            ctx.open_url(egui::OpenUrl::new_tab("https://prismlauncher.org/"));
        }
        if !open {
            self.about_open = false;
        }
    }
}

/// Dessine l'icône d'instance par défaut (cube isométrique) dans `rect`.
fn paint_default_instance_icon(painter: &egui::Painter, rect: egui::Rect) {
    let c = rect.center();
    let r = rect.width().min(rect.height()) * 0.36;
    let top = egui::pos2(c.x, c.y - r);
    let right = egui::pos2(c.x + r * 0.92, c.y - r * 0.5);
    let left = egui::pos2(c.x - r * 0.92, c.y - r * 0.5);
    let bottom = egui::pos2(c.x, c.y + r);
    painter.add(egui::Shape::convex_polygon(
        vec![top, right, bottom, left],
        egui::Color32::from_rgb(0x5f, 0x9c, 0x4a),
        egui::Stroke::new(1.0, egui::Color32::from_rgb(0x2a, 0x4a, 0x22)),
    ));
    painter.add(egui::Shape::convex_polygon(
        vec![top, right, egui::pos2(c.x, c.y)],
        egui::Color32::from_rgb(0x9a, 0xd8, 0x6b),
        egui::Stroke::NONE,
    ));
    painter.add(egui::Shape::convex_polygon(
        vec![egui::pos2(c.x, c.y), right, bottom],
        egui::Color32::from_rgb(0x79, 0xbd, 0x59),
        egui::Stroke::NONE,
    ));
    let _ = (SUCCESS(), Icon::New);
}
