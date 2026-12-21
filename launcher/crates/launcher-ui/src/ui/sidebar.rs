//! Liste latérale des instances : recherche, sélection et navigation globale.

use egui::{Align2, Color32, FontId, RichText};

use crate::app::LauncherApp;
use crate::state::{ImportKind, InstanceSummary, Page};
use crate::ui::{theme, MUTED, TEXT};

/// Action demandée depuis le menu contextuel d'une instance.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum InstanceAction {
    Rename,
    Duplicate,
    Export,
    Delete,
}

impl LauncherApp {
    /// Panneau gauche : recherche + instances + accès global.
    pub fn sidebar(&mut self, ui: &mut egui::Ui) {
        let tr = self.tr;
        let mut pending: Option<(InstanceAction, String)> = None;
        // Marque Rustasium : logo du projet (icône embarquée) + nom.
        ui.add_space(10.0);
        ui.horizontal(|ui| {
            if let Some(logo) = &self.logo {
                logo_image(ui, logo, 26.0);
                ui.add_space(4.0);
            }
            ui.label(RichText::new("Rustasium").size(17.0).strong().color(TEXT));
        });
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            ui.label(RichText::new(tr.t("sidebar_instances")).size(15.0).strong());
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .small_button("+")
                    .on_hover_text(tr.t("toolbar_add_instance"))
                    .clicked()
                {
                    self.request_add_instance();
                }
                ui.menu_button(tr.t("toolbar_import"), |ui| {
                    for kind in ImportKind::ALL {
                        if ui.button(kind.label()).clicked() {
                            self.request_import_instance(kind);
                            ui.close();
                        }
                    }
                })
                .response
                .on_hover_text(tr.t("import_hint"));
            });
        });
        ui.add_space(4.0);
        ui.add(
            egui::TextEdit::singleline(&mut self.state.instance_search)
                .hint_text(tr.t("sidebar_search_hint"))
                .desired_width(f32::INFINITY),
        );
        let groups = self.state.groups();
        if !groups.is_empty() {
            egui::ComboBox::from_id_salt("sidebar-group-filter")
                .width(ui.available_width())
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
                    for group in &groups {
                        ui.selectable_value(
                            &mut self.state.group_filter,
                            Some(group.clone()),
                            group,
                        );
                    }
                });
        }
        ui.add_space(6.0);

        let visible: Vec<InstanceSummary> = self
            .state
            .visible_instances()
            .into_iter()
            .cloned()
            .collect();
        let selected = self.state.selected_instance.clone();

        egui::ScrollArea::vertical()
            .id_salt("instance-list")
            .auto_shrink([false, false])
            .max_height((ui.available_height() - 230.0).max(120.0))
            .show(ui, |ui| {
                if visible.is_empty() {
                    ui.add_space(8.0);
                    let key = if self.state.instances.is_empty() {
                        "sidebar_empty"
                    } else {
                        "sidebar_no_results"
                    };
                    ui.label(RichText::new(tr.t(key)).small().weak());
                }
                let ctx = ui.ctx().clone();
                for instance in &visible {
                    let is_selected = selected.as_deref() == Some(instance.id.as_str());
                    let icon = instance
                        .icon_path
                        .as_deref()
                        .and_then(|path| self.icon_texture(&ctx, path));
                    let response = instance_row(ui, instance, is_selected, icon.as_ref());
                    if response.clicked() {
                        self.select_instance(&instance.id);
                    }
                    response.context_menu(|ui| {
                        if ui.button(tr.t("instance_rename")).clicked() {
                            pending = Some((InstanceAction::Rename, instance.id.clone()));
                            ui.close();
                        }
                        if ui.button(tr.t("instance_duplicate")).clicked() {
                            pending = Some((InstanceAction::Duplicate, instance.id.clone()));
                            ui.close();
                        }
                        if ui.button(tr.t("instance_export")).clicked() {
                            pending = Some((InstanceAction::Export, instance.id.clone()));
                            ui.close();
                        }
                        ui.separator();
                        if ui.button(tr.t("instance_delete")).clicked() {
                            pending = Some((InstanceAction::Delete, instance.id.clone()));
                            ui.close();
                        }
                    });
                }
            });

        ui.with_layout(egui::Layout::bottom_up(egui::Align::LEFT), |ui| {
            // Ce layout empile du bas vers le haut : on ajoute les entrées en
            // ordre inverse pour afficher « Launcher », Comptes, Réglages,
            // Java, À propos de haut en bas.
            ui.add_space(8.0);
            let entries = [
                (Page::About, "ℹ", tr.t("page_about")),
                (Page::Java, "☕", tr.t("page_java")),
                (Page::Settings, "⚙", tr.t("page_settings")),
                (Page::Accounts, "👤", tr.t("page_accounts")),
            ];
            for (page, icon, label) in entries {
                let text = format!("{icon}  {label}");
                if ui
                    .add_sized(
                        [ui.available_width(), 26.0],
                        egui::Button::selectable(self.state.page == page, text),
                    )
                    .clicked()
                {
                    self.state.open_page(page);
                }
            }
            ui.label(RichText::new(tr.t("sidebar_global")).small().color(MUTED));
            ui.add_space(4.0);
            ui.separator();
        });

        if let Some((action, id)) = pending {
            match action {
                InstanceAction::Rename => self.request_rename_instance(id),
                InstanceAction::Duplicate => self.duplicate_instance(id),
                InstanceAction::Export => {
                    self.select_instance(&id);
                    self.export_instance();
                }
                InstanceAction::Delete => self.request_delete_instance(id),
            }
        }
    }
}

/// Ligne d'instance peinte à la main (icône, nom, version/loader, groupe).
/// Dessine le logo Rustasium (texture embarquée) à la taille demandée.
fn logo_image(ui: &mut egui::Ui, texture: &egui::TextureHandle, size: f32) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(size, size), egui::Sense::hover());
    ui.painter().image(
        texture.id(),
        rect,
        egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
        Color32::WHITE,
    );
}

fn instance_row(
    ui: &mut egui::Ui,
    instance: &InstanceSummary,
    selected: bool,
    icon_texture: Option<&egui::TextureHandle>,
) -> egui::Response {
    let width = ui.available_width();
    let (rect, response) = ui.allocate_exact_size(egui::vec2(width, 58.0), egui::Sense::click());
    let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
    let painter = ui.painter();
    let inner = rect.shrink2(egui::vec2(3.0, 2.0));
    let fill = if selected {
        theme::ACCENT.gamma_multiply(0.22)
    } else if response.hovered() {
        theme::SURFACE_HOVER
    } else {
        Color32::TRANSPARENT
    };
    painter.rect_filled(inner, egui::CornerRadius::same(8), fill);
    if selected {
        painter.rect_filled(
            egui::Rect::from_min_size(
                egui::pos2(inner.left(), inner.top() + 8.0),
                egui::vec2(3.0, inner.height() - 16.0),
            ),
            egui::CornerRadius::same(2),
            theme::ACCENT,
        );
    }

    // Icône carrée : image réelle (Prism/PNG/WebP) ou initiales en repli.
    let icon = egui::Rect::from_center_size(
        egui::pos2(inner.left() + 26.0, inner.center().y),
        egui::vec2(36.0, 36.0),
    );
    let icon_fill = if selected {
        theme::ACCENT
    } else {
        theme::SURFACE_HOVER
    };
    painter.rect_filled(icon, egui::CornerRadius::same(8), icon_fill);
    if let Some(texture) = icon_texture {
        painter.image(
            texture.id(),
            icon.shrink(2.0),
            egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
            Color32::WHITE,
        );
    } else {
        let initials: String = instance
            .name
            .split_whitespace()
            .filter_map(|word| word.chars().next())
            .take(2)
            .collect::<String>()
            .to_uppercase();
        painter.text(
            icon.center(),
            Align2::CENTER_CENTER,
            if initials.is_empty() { "?" } else { &initials },
            FontId::proportional(15.0),
            Color32::WHITE,
        );
    }

    let text_left = inner.left() + 52.0;
    painter.text(
        egui::pos2(text_left, inner.center().y - 12.0),
        Align2::LEFT_CENTER,
        &instance.name,
        FontId::proportional(14.0),
        TEXT,
    );
    painter.text(
        egui::pos2(text_left, inner.center().y + 9.0),
        Align2::LEFT_CENTER,
        instance.subtitle(),
        FontId::proportional(11.0),
        MUTED,
    );
    if !instance.group.trim().is_empty() {
        painter.text(
            egui::pos2(inner.right() - 10.0, inner.center().y),
            Align2::RIGHT_CENTER,
            &instance.group,
            FontId::proportional(11.0),
            theme::ACCENT,
        );
    }
    response
}
