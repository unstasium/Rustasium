//! Panneau latéral droit : résumé de l'instance sélectionnée (icône, nom,
//! version/loader, groupe, temps de jeu) et actions verticales.

use egui::{RichText, Stroke};

use crate::app::LauncherApp;
use crate::state::{format_play_time, panel_actions, InstanceAction, Page};
use crate::ui::{
    paint_instance_icon, ACCENT, ACCENT_HOVER, BORDER, ERROR, MUTED, SURFACE, TEXT, WARNING,
};

impl LauncherApp {
    /// Contenu du panneau latéral droit.
    pub fn right_panel(&mut self, ui: &mut egui::Ui) {
        let tr = self.tr;
        ui.add_space(6.0);
        ui.label(
            RichText::new(tr.t("right_panel_title"))
                .size(15.0)
                .strong()
                .color(TEXT),
        );
        ui.add_space(4.0);

        let Some(summary) = self.state.selected_instance().cloned() else {
            ui.add_space(18.0);
            ui.label(RichText::new(tr.t("right_panel_no_selection")).color(MUTED));
            return;
        };

        let ctx = ui.ctx().clone();
        let icon = summary
            .icon_path
            .as_deref()
            .and_then(|path| self.icon_texture(&ctx, path));
        let play_label = format_play_time(self.displayed_play_seconds(&summary.id));
        let group_label = if summary.group.trim().is_empty() {
            "—".to_string()
        } else {
            summary.group.clone()
        };
        let active = self.state.phase.is_active();
        let mut clicked_action: Option<InstanceAction> = None;
        let mut open_page: Option<Page> = None;
        let current_page = self.state.page;

        egui::ScrollArea::vertical()
            .id_salt("right-panel-scroll")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                egui::Frame::new()
                    .fill(SURFACE)
                    .stroke(Stroke::new(1.0, BORDER))
                    .corner_radius(egui::CornerRadius::same(12))
                    .inner_margin(egui::Margin::same(12))
                    .show(ui, |ui| {
                        ui.set_min_width(ui.available_width());
                        ui.vertical_centered(|ui| {
                            let (rect, _) = ui.allocate_exact_size(
                                egui::vec2(92.0, 92.0),
                                egui::Sense::hover(),
                            );
                            paint_instance_icon(
                                ui.painter(),
                                rect,
                                &summary.name,
                                icon.as_ref(),
                                true,
                            );
                            ui.add_space(8.0);
                            ui.label(
                                RichText::new(&summary.name)
                                    .size(16.0)
                                    .strong()
                                    .color(TEXT),
                            );
                            ui.label(RichText::new(summary.subtitle()).small().color(MUTED));
                        });
                        ui.add_space(10.0);
                        egui::Grid::new("right-panel-meta")
                            .num_columns(2)
                            .spacing([10.0, 6.0])
                            .show(ui, |ui| {
                                ui.label(
                                    RichText::new(tr.t("overview_group")).small().color(MUTED),
                                );
                                ui.label(
                                    RichText::new(&group_label).small().color(TEXT),
                                );
                                ui.end_row();

                                ui.label(RichText::new(tr.t("playtime")).small().color(MUTED));
                                ui.label(
                                    RichText::new(&play_label)
                                        .small()
                                        .strong()
                                        .color(ACCENT_HOVER),
                                );
                                ui.end_row();
                            });
                    });

                ui.add_space(12.0);
                ui.label(
                    RichText::new(tr.t("right_panel_actions"))
                        .small()
                        .color(MUTED),
                );
                ui.add_space(4.0);

                let full_width = ui.available_width();
                for action in panel_actions(active) {
                    let label = format!("{}  {}", action.icon(), tr.t(action.label_key()));
                    let button = match action {
                        InstanceAction::Launch => egui::Button::new(
                            RichText::new(label)
                                .strong()
                                .color(egui::Color32::from_rgb(0x14, 0x10, 0x0c)),
                        )
                        .fill(ACCENT)
                        .min_size(egui::vec2(full_width, 36.0)),
                        InstanceAction::Stop => egui::Button::new(
                            RichText::new(label)
                                .strong()
                                .color(egui::Color32::from_rgb(0x18, 0x13, 0x08)),
                        )
                        .fill(WARNING)
                        .min_size(egui::vec2(full_width, 36.0)),
                        InstanceAction::Edit | InstanceAction::OpenFolder => {
                            egui::Button::new(RichText::new(label).strong())
                                .min_size(egui::vec2(full_width, 34.0))
                        }
                        InstanceAction::Delete => {
                            egui::Button::new(RichText::new(label).strong().color(ERROR))
                                .min_size(egui::vec2(full_width, 34.0))
                        }
                        _ => egui::Button::new(RichText::new(label))
                            .min_size(egui::vec2(full_width, 34.0)),
                    };
                    if ui.add(button).clicked() {
                        clicked_action = Some(action);
                    }
                    ui.add_space(4.0);
                }

                ui.add_space(2.0);
                ui.horizontal(|ui| {
                    let half = (ui.available_width() - 8.0) / 2.0;
                    if ui
                        .add(
                            egui::Button::new(format!(
                                "{} {}",
                                InstanceAction::Export.icon(),
                                tr.t(InstanceAction::Export.label_key())
                            ))
                            .min_size(egui::vec2(half.max(80.0), 28.0)),
                        )
                        .clicked()
                    {
                        clicked_action = Some(InstanceAction::Export);
                    }
                    if ui
                        .add(
                            egui::Button::new(format!(
                                "{} {}",
                                InstanceAction::Rename.icon(),
                                tr.t(InstanceAction::Rename.label_key())
                            ))
                            .min_size(egui::vec2(half.max(80.0), 28.0)),
                        )
                        .clicked()
                    {
                        clicked_action = Some(InstanceAction::Rename);
                    }
                });

                ui.add_space(12.0);
                ui.separator();
                ui.add_space(6.0);
                ui.label(
                    RichText::new(tr.t("right_panel_pages"))
                        .small()
                        .color(MUTED),
                );
                ui.add_space(4.0);
                egui::Grid::new("right-panel-pages")
                    .num_columns(2)
                    .spacing([6.0, 4.0])
                    .show(ui, |ui| {
                        let pages = [
                            Page::Overview,
                            Page::Mods,
                            Page::Logs,
                            Page::InstanceSettings,
                            Page::Backups,
                            Page::Screenshots,
                            Page::Servers,
                            Page::GameOptions,
                        ];
                        for (index, page) in pages.into_iter().enumerate() {
                            let button = egui::Button::selectable(
                                current_page == page,
                                tr.t(page.label_key()),
                            )
                            .min_size(egui::vec2((ui.available_width() - 6.0) / 2.0, 26.0));
                            if ui.add(button).clicked() {
                                open_page = Some(page);
                            }
                            if index % 2 == 1 {
                                ui.end_row();
                            }
                        }
                    });
            });

        if let Some(action) = clicked_action {
            self.perform_instance_action(action, &summary.id);
        }
        if let Some(page) = open_page {
            self.state.open_page(page);
        }
    }
}
