//! Page « Mondes » : mondes locaux (`saves/`), sauvegardes ZIP et
//! import/export de l'instance.

use std::path::PathBuf;

use egui::RichText;

use crate::app::LauncherApp;
use crate::state::{
    format_unix_time, human_file_size, ImportKind, PendingBackupDelete,
};
use crate::ui::{card, page_header, section, ERROR, INFO, MUTED, SUCCESS};

/// Action différée de la page Mondes (évite d'emprunter `self.state` deux fois).
enum BackupsAction {
    BackupWorld(String),
    RequestDeleteWorld(String),
    RestoreBackup { world: String, path: PathBuf },
    RequestDeleteBackup(PendingBackupDelete),
}

impl LauncherApp {
    /// Contenu de la page Mondes.
    pub fn backups_page(&mut self, ui: &mut egui::Ui) {
        let tr = self.tr;
        let saves_dir = self.instance.game_dir(&self.paths).join("saves");
        let ctx = ui.ctx().clone();
        let mut open = false;
        let mut import = false;
        let mut export = false;
        let mut refresh = false;
        let mut actions: Vec<BackupsAction> = Vec::new();

        let worlds = self.state.content.snapshot.worlds.clone();
        let worlds_error = self.state.content.snapshot.worlds_error.clone();
        let content_loading = self.state.content.loading;
        let content_action_error = self.state.content.action_error.clone();
        let content_status = self.state.content.status.clone();
        let backups_status = self.state.backups_status.clone();

        egui::ScrollArea::vertical()
            .id_salt("backups-scroll")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                page_header(ui, tr.t("page_backups"), Some(&self.instance.name));

                ui.horizontal(|ui| {
                    if ui.button(tr.t("backups_open")).clicked() {
                        open = true;
                    }
                    if ui.button(tr.t("backups_import")).clicked() {
                        import = true;
                    }
                    if ui
                        .button(RichText::new(tr.t("backups_export")).strong())
                        .clicked()
                    {
                        export = true;
                    }
                    if ui.button(tr.t("btn_refresh")).clicked() {
                        refresh = true;
                    }
                    if content_loading {
                        ui.spinner();
                    }
                });
                ui.label(
                    RichText::new(tr.t("backups_export_hint"))
                        .small()
                        .color(MUTED),
                );

                if let Some(error) = &content_action_error {
                    ui.colored_label(ERROR, format!("{} : {error}", tr.t("content_action_failed")));
                }
                if !content_status.is_empty() {
                    ui.colored_label(SUCCESS, &content_status);
                }
                if !backups_status.is_empty() {
                    ui.colored_label(INFO, &backups_status);
                }

                section(ui, tr.t("backups_worlds"));
                if let Some(error) = &worlds_error {
                    ui.colored_label(ERROR, format!("{} : {error}", tr.t("worlds_scan_failed")));
                }
                card(ui, |ui| {
                    if worlds.is_empty() {
                        if worlds_error.is_none() {
                            ui.label(RichText::new(tr.t("worlds_empty")).color(MUTED));
                        }
                    }
                    for world in &worlds {
                        let icon_tex = world
                            .icon_path
                            .as_deref()
                            .and_then(|path| self.icon_texture(&ctx, path));
                        ui.horizontal(|ui| {
                            world_icon(ui, icon_tex.as_ref());
                            ui.label(RichText::new(&world.name).strong());
                            ui.label(
                                RichText::new(human_file_size(world.size_bytes))
                                    .small()
                                    .color(MUTED),
                            );
                            let modified = tr
                                .t("worlds_modified")
                                .replace("{date}", &format_unix_time(world.modified));
                            ui.label(RichText::new(modified).small().color(MUTED));
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if ui
                                        .small_button(RichText::new(tr.t("worlds_delete")).color(ERROR))
                                        .clicked()
                                    {
                                        actions.push(BackupsAction::RequestDeleteWorld(
                                            world.name.clone(),
                                        ));
                                    }
                                    if ui.button(tr.t("worlds_backup")).clicked() {
                                        actions.push(BackupsAction::BackupWorld(world.name.clone()));
                                    }
                                },
                            );
                        });
                        ui.indent(format!("world-backups-{}", world.name), |ui| {
                            ui.label(
                                RichText::new(tr.t("worlds_backups"))
                                    .small()
                                    .color(MUTED),
                            );
                            if let Some(error) = &world.backups_error {
                                ui.colored_label(
                                    ERROR,
                                    format!("{} : {error}", tr.t("worlds_backups_failed")),
                                );
                            } else if world.backups.is_empty() {
                                ui.label(
                                    RichText::new(tr.t("worlds_backups_empty"))
                                        .small()
                                        .color(MUTED),
                                );
                            }
                            for backup in &world.backups {
                                ui.horizontal(|ui| {
                                    ui.label(RichText::new(&backup.file_name).monospace().small());
                                    ui.label(
                                        RichText::new(human_file_size(backup.size_bytes))
                                            .small()
                                            .color(MUTED),
                                    );
                                    ui.label(
                                        RichText::new(format_unix_time(backup.modified))
                                            .small()
                                            .color(MUTED),
                                    );
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            if ui.small_button(tr.t("worlds_delete")).clicked() {
                                                actions.push(BackupsAction::RequestDeleteBackup(
                                                    PendingBackupDelete {
                                                        world: backup.world.clone(),
                                                        file_name: backup.file_name.clone(),
                                                        path: backup.path.clone(),
                                                    },
                                                ));
                                            }
                                            if ui.small_button(tr.t("worlds_restore")).clicked() {
                                                actions.push(BackupsAction::RestoreBackup {
                                                    world: backup.world.clone(),
                                                    path: backup.path.clone(),
                                                });
                                            }
                                        },
                                    );
                                });
                            }
                        });
                        ui.separator();
                    }
                });
                ui.label(
                    RichText::new(saves_dir.display().to_string())
                        .monospace()
                        .small()
                        .color(MUTED),
                );

                section(ui, tr.t("backups_instance"));
                card(ui, |ui| {
                    ui.label(
                        RichText::new(format!(
                            "{} : {} · {}",
                            self.instance.name,
                            self.instance.effective_version(),
                            self.instance.loader
                        ))
                        .color(INFO),
                    );
                    ui.label(
                        RichText::new(self.instance.effective_id())
                            .monospace()
                            .small()
                            .color(MUTED),
                    );
                });

            });

        if refresh {
            self.refresh_content();
        }
        if open {
            self.open_folder(saves_dir);
        }
        if import {
            self.request_import_instance(ImportKind::Zip);
        }
        if export {
            self.export_instance();
        }
        for action in actions {
            match action {
                BackupsAction::BackupWorld(world) => self.backup_world(world),
                BackupsAction::RequestDeleteWorld(world) => {
                    self.state.content.request_delete_world(world)
                }
                BackupsAction::RestoreBackup { world, path } => {
                    self.restore_world_backup(world, path)
                }
                BackupsAction::RequestDeleteBackup(pending) => {
                    self.state.content.request_delete_backup(pending)
                }
            }
        }
    }
}

/// Icône de monde : texture `icon.png` si disponible, sinon pictogramme.
fn world_icon(ui: &mut egui::Ui, texture: Option<&egui::TextureHandle>) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(22.0, 22.0), egui::Sense::hover());
    if let Some(texture) = texture {
        ui.painter().image(
            texture.id(),
            rect,
            egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
            egui::Color32::WHITE,
        );
    } else {
        ui.painter().text(
            rect.center(),
            egui::Align2::CENTER_CENTER,
            "🗺",
            egui::FontId::proportional(15.0),
            MUTED,
        );
    }
}
