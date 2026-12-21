//! Page « Serveurs » : lecture et édition de `servers.dat` (liste multijoueur).

use egui::RichText;

use crate::app::LauncherApp;
use crate::ui::{card, page_header, section, ERROR, INFO, MUTED, SUCCESS};

/// Action différée de la page Serveurs.
enum ServersAction {
    Delete(usize),
}

impl LauncherApp {
    /// Contenu de la page Serveurs.
    pub fn servers_page(&mut self, ui: &mut egui::Ui) {
        let tr = self.tr;
        let mut refresh = false;
        let mut submit = false;
        let mut actions: Vec<ServersAction> = Vec::new();

        let servers = self.state.content.snapshot.servers.clone();
        let scan_error = self.state.content.snapshot.servers_error.clone();
        let loading = self.state.content.loading;
        let action_error = self.state.content.action_error.clone();
        let status = self.state.content.status.clone();
        let pending_add = self.state.content.add_server_pending;
        let form_error = self.state.content.add_server_form.error.clone();

        egui::ScrollArea::vertical()
            .id_salt("servers-scroll")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                page_header(ui, tr.t("page_servers"), Some(&self.instance.name));

                ui.horizontal(|ui| {
                    if ui.button(tr.t("btn_refresh")).clicked() {
                        refresh = true;
                    }
                    if loading {
                        ui.spinner();
                    }
                });
                ui.label(
                    RichText::new(tr.t("servers_hint"))
                        .small()
                        .color(MUTED),
                );

                if let Some(error) = &action_error {
                    ui.colored_label(ERROR, format!("{} : {error}", tr.t("content_action_failed")));
                }
                if !status.is_empty() {
                    ui.colored_label(SUCCESS, &status);
                }

                section(ui, tr.t("servers_add_title"));
                card(ui, |ui| {
                    let mut enter = false;
                    ui.horizontal(|ui| {
                        ui.label(tr.t("servers_add_name"));
                        let name_response = ui.add(
                            egui::TextEdit::singleline(
                                &mut self.state.content.add_server_form.name,
                            )
                            .desired_width(170.0)
                            .hint_text(tr.t("servers_name_hint")),
                        );
                        if name_response.lost_focus()
                            && ui.input(|input| input.key_pressed(egui::Key::Enter))
                        {
                            enter = true;
                        }
                        ui.label(tr.t("servers_add_ip"));
                        let ip_response = ui.add(
                            egui::TextEdit::singleline(&mut self.state.content.add_server_form.ip)
                                .desired_width(240.0)
                                .hint_text(tr.t("servers_ip_hint")),
                        );
                        if ip_response.lost_focus()
                            && ui.input(|input| input.key_pressed(egui::Key::Enter))
                        {
                            enter = true;
                        }
                        if ui
                            .add_enabled(!pending_add, egui::Button::new(tr.t("servers_add")))
                            .clicked()
                        {
                            submit = true;
                        }
                    });
                    if enter && !pending_add {
                        submit = true;
                    }
                    if let Some(error) = &form_error {
                        ui.colored_label(ERROR, error);
                    }
                });
                ui.label(
                    RichText::new("servers.dat")
                        .monospace()
                        .small()
                        .color(MUTED),
                );

                section(ui, tr.t("page_servers"));
                if let Some(error) = &scan_error {
                    ui.colored_label(
                        ERROR,
                        format!("{} : {error}", tr.t("servers_scan_failed")),
                    );
                }
                card(ui, |ui| {
                    if servers.is_empty() {
                        if scan_error.is_none() {
                            ui.label(RichText::new(tr.t("servers_empty")).color(MUTED));
                        }
                    }
                    for server in &servers {
                        ui.horizontal(|ui| {
                            ui.label("🌐");
                            let label = if server.name.trim().is_empty() {
                                server.ip.clone()
                            } else {
                                server.name.clone()
                            };
                            ui.label(RichText::new(label).strong().color(INFO));
                            ui.label(RichText::new(&server.ip).small().color(MUTED));
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if ui
                                        .add_enabled(
                                            !loading,
                                            egui::Button::new(
                                                RichText::new(tr.t("servers_delete")).color(ERROR),
                                            )
                                            .small(),
                                        )
                                        .clicked()
                                    {
                                        actions.push(ServersAction::Delete(server.index));
                                    }
                                },
                            );
                        });
                        ui.separator();
                    }
                });
            });

        if refresh {
            self.refresh_content();
        }
        if submit {
            self.submit_add_server();
        }
        for action in actions {
            match action {
                ServersAction::Delete(index) => self.delete_server(index),
            }
        }
    }
}
