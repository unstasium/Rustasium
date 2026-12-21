//! Grille principale des instances (vue par défaut) : cartes regroupées par
//! catégorie, sélection au clic, lancement au double-clic et menu contextuel.

use egui::{Align2, Color32, FontId, RichText, Stroke};

use crate::app::LauncherApp;
use crate::state::{
    context_menu_actions, format_play_time, grid_columns, ImportKind, InstanceAction,
    InstanceSummary,
};
use crate::ui::{
    paint_instance_icon, ACCENT, ACCENT_HOVER, ACCENT_SOFT, BORDER, MUTED, SURFACE,
    SURFACE_HOVER, TEXT,
};

/// Largeur minimale confortable d'une carte d'instance.
const CARD_MIN_WIDTH: f32 = 176.0;
/// Espacement horizontal/vertical entre cartes.
const GRID_GAP: f32 = 12.0;
/// Hauteur fixe d'une carte.
const CARD_HEIGHT: f32 = 156.0;

/// Événement différé produit par la grille (évite les doubles emprunts).
enum GridEvent {
    Select(String),
    Action(InstanceAction, String),
}

impl LauncherApp {
    /// Page principale : en-tête (recherche + filtres + actions) puis grille
    /// des instances groupées par catégorie.
    pub fn instances_page(&mut self, ui: &mut egui::Ui) {
        let tr = self.tr;
        let total = self.state.instances.len();
        let groups_available = self.state.groups();
        let total_label = tr
            .t("status_instances")
            .replace("{count}", &total.to_string());
        let mut request_add = false;
        let mut request_import: Option<ImportKind> = None;

        ui.horizontal(|ui| {
            ui.label(RichText::new(tr.t("page_instances")).size(22.0).strong().color(TEXT));
            ui.label(RichText::new(total_label).small().color(MUTED));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .add(
                        egui::Button::new(
                            RichText::new(tr.t("toolbar_add_instance"))
                                .strong()
                                .color(Color32::from_rgb(0x14, 0x10, 0x0c)),
                        )
                        .fill(ACCENT),
                    )
                    .on_hover_text(tr.t("add_instance_hint"))
                    .clicked()
                {
                    request_add = true;
                }
                ui.menu_button(tr.t("toolbar_import"), |ui| {
                    for kind in ImportKind::ALL {
                        if ui.button(kind.label()).clicked() {
                            request_import = Some(kind);
                            ui.close();
                        }
                    }
                })
                .response
                .on_hover_text(tr.t("import_hint"));
            });
        });

        ui.add_space(6.0);
        ui.horizontal(|ui| {
            ui.add(
                egui::TextEdit::singleline(&mut self.state.instance_search)
                    .hint_text(tr.t("sidebar_search_hint"))
                    .desired_width(260.0),
            );
            if !self.state.instance_search.is_empty() && ui.small_button("✕").clicked() {
                self.state.instance_search.clear();
            }
            if !groups_available.is_empty() {
                egui::ComboBox::from_id_salt("grid-group-filter")
                    .width(170.0)
                    .selected_text(
                        self.state
                            .group_filter
                            .as_deref()
                            .unwrap_or(tr.t("sidebar_all_groups")),
                    )
                    .show_ui(ui, |ui| {
                        ui.selectable_value(
                            &mut self.state.group_filter,
                            None,
                            tr.t("sidebar_all_groups"),
                        );
                        for group in &groups_available {
                            ui.selectable_value(
                                &mut self.state.group_filter,
                                Some(group.clone()),
                                group,
                            );
                        }
                    });
            }
            ui.label(
                RichText::new(tr.t("instances_hint"))
                    .small()
                    .color(MUTED),
            );
        });
        ui.add_space(8.0);

        let groups: Vec<(Option<String>, Vec<InstanceSummary>)> = self
            .state
            .grouped_visible_instances()
            .into_iter()
            .map(|(group, list)| (group, list.into_iter().cloned().collect()))
            .collect();
        let selected = self.state.selected_instance.clone();
        let active = self.state.phase.is_active();
        let instances_empty = self.state.instances.is_empty();
        let ctx = ui.ctx().clone();
        let mut pending: Vec<GridEvent> = Vec::new();

        egui::ScrollArea::vertical()
            .id_salt("instances-grid")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                if groups.is_empty() {
                    ui.add_space(32.0);
                    ui.vertical_centered(|ui| {
                        let key = if instances_empty {
                            "sidebar_empty"
                        } else {
                            "sidebar_no_results"
                        };
                        ui.label(RichText::new(tr.t(key)).color(MUTED));
                        if instances_empty {
                            ui.add_space(8.0);
                            if ui.button(tr.t("toolbar_add_instance")).clicked() {
                                request_add = true;
                            }
                        }
                    });
                    return;
                }

                let available = ui.available_width();
                let columns = grid_columns(available, CARD_MIN_WIDTH, GRID_GAP);
                let card_width = ((available
                    - GRID_GAP * (columns.saturating_sub(1)) as f32)
                    / columns as f32)
                    .max(150.0);

                for (group, instances) in &groups {
                    let header = match group {
                        Some(name) => name.clone(),
                        None => tr.t("instances_ungrouped").to_string(),
                    };
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(header)
                                .size(15.0)
                                .strong()
                                .color(ACCENT_HOVER),
                        );
                        ui.label(
                            RichText::new(format!("({})", instances.len()))
                                .small()
                                .color(MUTED),
                        );
                    });
                    ui.add_space(4.0);
                    for row in instances.chunks(columns) {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = GRID_GAP;
                            for summary in row {
                                let is_selected =
                                    selected.as_deref() == Some(summary.id.as_str());
                                let icon = summary
                                    .icon_path
                                    .as_deref()
                                    .and_then(|path| self.icon_texture(&ctx, path));
                                let response =
                                    instance_card(ui, summary, is_selected, icon.as_ref(), card_width);
                                if response.double_clicked() {
                                    pending.push(GridEvent::Action(
                                        InstanceAction::Launch,
                                        summary.id.clone(),
                                    ));
                                } else if response.clicked() {
                                    pending.push(GridEvent::Select(summary.id.clone()));
                                } else if response.secondary_clicked() && !is_selected {
                                    pending.push(GridEvent::Select(summary.id.clone()));
                                }
                                response.context_menu(|ui| {
                                    ui.label(RichText::new(&summary.name).strong());
                                    ui.label(
                                        RichText::new(summary.subtitle()).small().color(MUTED),
                                    );
                                    ui.separator();
                                    for action in context_menu_actions(active) {
                                        let text = format!(
                                            "{}  {}",
                                            action.icon(),
                                            tr.t(action.label_key())
                                        );
                                        if ui.button(text).clicked() {
                                            pending.push(GridEvent::Action(
                                                action,
                                                summary.id.clone(),
                                            ));
                                            ui.close();
                                        }
                                    }
                                });
                            }
                        });
                        ui.add_space(4.0);
                    }
                    ui.add_space(6.0);
                }
            });

        if request_add {
            self.request_add_instance();
        }
        if let Some(kind) = request_import {
            self.request_import_instance(kind);
        }
        for event in pending {
            match event {
                GridEvent::Select(id) => {
                    self.select_instance(&id);
                }
                GridEvent::Action(action, id) => {
                    self.perform_instance_action(action, &id);
                }
            }
        }
    }
}

/// Carte d'instance peinte à la main (icône, nom, version/loader, temps de jeu).
fn instance_card(
    ui: &mut egui::Ui,
    summary: &InstanceSummary,
    selected: bool,
    icon: Option<&egui::TextureHandle>,
    width: f32,
) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(
        egui::vec2(width, CARD_HEIGHT),
        egui::Sense::click(),
    );
    let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
    let hovered = response.hovered();

    let painter = ui.painter();
    let card_rect = rect.shrink(1.0);
    let fill = if selected {
        ACCENT_SOFT
    } else if hovered {
        SURFACE_HOVER
    } else {
        SURFACE
    };
    let stroke = if selected {
        Stroke::new(2.0, ACCENT)
    } else if hovered {
        Stroke::new(1.0, ACCENT.gamma_multiply(0.65))
    } else {
        Stroke::new(1.0, BORDER)
    };
    painter.rect_filled(card_rect, egui::CornerRadius::same(12), fill);
    painter.rect_stroke(
        card_rect,
        egui::CornerRadius::same(12),
        stroke,
        egui::StrokeKind::Inside,
    );

    let icon_rect = egui::Rect::from_center_size(
        egui::pos2(card_rect.center().x, card_rect.top() + 43.0),
        egui::vec2(58.0, 58.0),
    );
    paint_instance_icon(painter, icon_rect, &summary.name, icon, selected);

    let name = fit_text(&summary.name, card_rect.width() - 16.0, 7.2, 6);
    painter.text(
        egui::pos2(card_rect.center().x, card_rect.top() + 88.0),
        Align2::CENTER_CENTER,
        name,
        FontId::proportional(14.0),
        if selected { Color32::WHITE } else { TEXT },
    );

    let subtitle = fit_text(&summary.subtitle(), card_rect.width() - 14.0, 5.6, 6);
    painter.text(
        egui::pos2(card_rect.center().x, card_rect.top() + 110.0),
        Align2::CENTER_CENTER,
        subtitle,
        FontId::proportional(11.0),
        MUTED,
    );

    let play = format!("⏱ {}", format_play_time(summary.play_seconds));
    painter.text(
        egui::pos2(card_rect.center().x, card_rect.top() + 132.0),
        Align2::CENTER_CENTER,
        play,
        FontId::proportional(10.5),
        if selected { ACCENT_HOVER } else { MUTED },
    );

    response
}

/// Tronque un texte pour tenir dans une largeur approximative.
fn fit_text(text: &str, max_width: f32, char_width: f32, min_chars: usize) -> String {
    let max_chars = ((max_width / char_width).floor() as usize).max(min_chars);
    let count = text.chars().count();
    if count <= max_chars {
        return text.to_string();
    }
    let mut out: String = text.chars().take(max_chars.saturating_sub(1)).collect();
    out.push('…');
    out
}
