//! Onglet « Comptes » : pseudo hors ligne et connexion Microsoft.

use egui::RichText;

use crate::app::LauncherApp;
use crate::state::ToastKind;
use crate::ui::{card, page_header, section, ERROR, INFO, SUCCESS, WARNING};

impl LauncherApp {
    /// Contenu de la page Comptes.
    pub fn accounts_page(&mut self, ui: &mut egui::Ui) {
        let tr = self.tr;
        let mut sign_in = false;
        let mut cancel = false;
        let mut sign_out = false;
        let mut copy_code = false;
        let mut save_pseudo = false;
        let mut open_link = None;

        egui::ScrollArea::vertical()
            .id_salt("accounts-scroll")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                page_header(ui, tr.t("page_accounts"), None);

                card(ui, |ui| {
                    section(ui, tr.t("accounts_offline_title"));
                    ui.horizontal(|ui| {
                        ui.label(format!("{} :", tr.t("username")));
                        ui.add(
                            egui::TextEdit::singleline(&mut self.instance_draft.offline_username)
                                .desired_width(160.0),
                        );
                        if ui.button(tr.t("btn_save")).clicked() {
                            save_pseudo = true;
                        }
                    });
                    ui.label(RichText::new(tr.t("accounts_offline_hint")).small().weak());
                });

                section(ui, tr.t("accounts_ms_title"));
                card(ui, |ui| {
                    if !self.settings.microsoft_enabled() {
                        ui.colored_label(INFO, tr.t("accounts_ms_disabled"));
                    } else if let Some(account) = &self.state.account {
                        ui.colored_label(SUCCESS, tr.t("accounts_signed_in"));
                        egui::Grid::new("account-grid")
                            .num_columns(2)
                            .spacing([12.0, 6.0])
                            .show(ui, |ui| {
                                ui.label(tr.t("username"));
                                ui.label(RichText::new(&account.name).strong());
                                ui.end_row();
                                ui.label(tr.t("accounts_uuid"));
                                ui.label(RichText::new(&account.uuid).monospace().small());
                                ui.end_row();
                                if let Some(xuid) = &account.xuid {
                                    ui.label("XUID");
                                    ui.label(RichText::new(xuid).monospace().small());
                                    ui.end_row();
                                }
                            });
                        if let Some(storage) = &self.state.account_storage {
                            ui.label(RichText::new(storage).small().weak());
                        }
                        if let Some(warning) = &self.state.account_warning {
                            ui.colored_label(WARNING, warning);
                        }
                        ui.add_space(6.0);
                        if ui.button(tr.t("btn_sign_out")).clicked() {
                            sign_out = true;
                        }
                    } else if let Some(device) = &self.state.ms_device {
                        ui.label(tr.t("accounts_device_hint"));
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new(&device.user_code)
                                    .heading()
                                    .monospace()
                                    .color(INFO),
                            );
                            if ui.button(tr.t("btn_copy")).clicked() {
                                copy_code = true;
                            }
                        });
                        let link = device
                            .verification_uri_complete
                            .clone()
                            .unwrap_or_else(|| device.verification_uri.clone());
                        if ui
                            .hyperlink_to(tr.t("btn_open_link"), link.clone())
                            .clicked()
                        {
                            open_link = Some(link.clone());
                        }
                        ui.label(RichText::new(&link).small().weak());
                        if let Some(message) = &device.message {
                            ui.label(RichText::new(message).small().weak());
                        }
                        ui.horizontal(|ui| {
                            ui.spinner();
                            ui.label(tr.t("accounts_waiting"));
                        });
                        if ui.button(tr.t("btn_cancel")).clicked() {
                            cancel = true;
                        }
                    } else if self.state.ms_busy {
                        ui.horizontal(|ui| {
                            ui.spinner();
                            ui.label(tr.t("accounts_waiting"));
                        });
                        if ui.button(tr.t("btn_cancel")).clicked() {
                            cancel = true;
                        }
                    } else {
                        ui.label(tr.t("accounts_not_signed_in"));
                        ui.add_space(4.0);
                        if ui.button(tr.t("btn_sign_in")).clicked() {
                            sign_in = true;
                        }
                    }
                    if let Some(error) = &self.state.ms_error {
                        ui.add_space(4.0);
                        ui.colored_label(ERROR, error);
                    }
                });
            });

        if copy_code {
            if let Some(device) = &self.state.ms_device {
                ui.ctx().copy_text(device.user_code.clone());
                self.toast(ToastKind::Info, self.tr.t("code_copied"));
            }
        }
        if let Some(link) = open_link {
            ui.ctx().open_url(egui::OpenUrl::new_tab(link));
        }
        if save_pseudo {
            self.save_instance();
        }
        if cancel {
            self.backend.ms_cancel();
            self.state.ms_device = None;
            self.state.ms_busy = false;
        }
        if sign_out {
            self.backend.logout_account(self.paths.root().to_path_buf());
            self.ms_account = None;
            self.state.account = None;
            self.state.account_storage = None;
            self.state.account_warning = None;
            self.state.use_microsoft = false;
        }
        if sign_in {
            let client_id = self.settings.microsoft_client_id.trim().to_string();
            self.state.ms_busy = true;
            self.state.ms_error = None;
            self.backend
                .ms_start(client_id, self.paths.root().to_path_buf());
        }
    }
}
