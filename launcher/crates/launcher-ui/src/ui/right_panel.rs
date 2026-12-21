//! Barre d'outils d'instance verticale façon Prism (`instanceToolBar`) :
//! grande icône, nom modifiable, puis actions textuelles avec icônes.

use std::path::PathBuf;

use egui::{Align2, Color32, FontId, RichText, Sense};

use crate::app::LauncherApp;
use crate::state::{format_play_time, InstanceAction};
use crate::ui::prism_icons::{self, Icon};
use crate::ui::{ERROR, MUTED, SURFACE_HOVER, TEXT};

impl LauncherApp {
    /// Panneau latéral droit Prism.
    pub fn right_panel(&mut self, ui: &mut egui::Ui) {
        let tr = self.tr;
        let summary = self.state.selected_instance().cloned();
        let ctx = ui.ctx().clone();
        let active = self.state.phase.is_active();
        let mut clicked: Option<InstanceAction> = None;
        let mut change_group = false;
        let mut shortcut = false;
        let mut change_icon = false;
        let mut open_path: Option<PathBuf> = None;

        ui.add_space(4.0);
        // Grande icône cliquable (80 px) + nom centré modifiable.
        let custom_icon = summary
            .as_ref()
            .and_then(|s| s.icon_path.as_deref())
            .and_then(|path| self.icon_texture(&ctx, path));
        let logo_tex = if custom_icon.is_none() {
            self.logo.clone()
        } else {
            None
        };
        let icon = custom_icon.as_ref().or(logo_tex.as_ref());
        let icon_name = summary.as_ref().map(|s| s.name.as_str()).unwrap_or("?");
        let (icon_rect, icon_resp) = ui.allocate_exact_size(
            egui::vec2(ui.available_width().max(80.0), 84.0),
            Sense::click(),
        );
        let center = egui::pos2(icon_rect.center().x, icon_rect.top() + 40.0);
        let rect = egui::Rect::from_center_size(center, egui::vec2(80.0, 80.0));
        ui.painter().rect_filled(
            egui::Rect::from_center_size(center, egui::vec2(84.0, 84.0)),
            egui::CornerRadius::same(2),
            if icon_resp.hovered() && summary.is_some() {
                SURFACE_HOVER()
            } else {
                Color32::TRANSPARENT
            },
        );
        paint_icon(ui, rect, icon_name, icon);
        let icon_resp = icon_resp
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .on_hover_text(tr.t("prism_change_icon"));
        if icon_resp.clicked() && summary.is_some() {
            change_icon = true;
        }

        ui.add_space(2.0);
        let display_name = match &summary {
            Some(s) => s.name.clone(),
            None => tr.t("prism_no_instance_selected_title").to_string(),
        };
        let name_resp = ui
            .add(
                egui::Label::new(RichText::new(&display_name).size(12.5).strong().color(TEXT()))
                    .sense(Sense::click())
                    .wrap(),
            )
            .on_hover_cursor(if summary.is_some() {
                egui::CursorIcon::Text
            } else {
                egui::CursorIcon::Default
            })
            .on_hover_text(tr.t("prism_rename"));
        if name_resp.clicked() {
            if let (Some(s), Some(id)) = (&summary, summary.as_ref().map(|s| s.id.clone())) {
                let _ = s;
                self.request_rename_instance(id);
            }
        }
        if let Some(s) = &summary {
            ui.vertical_centered(|ui| {
                ui.label(
                    RichText::new(format!(
                        "{} · {}",
                        s.version,
                        truncate(&s.loader, 18)
                    ))
                    .small()
                    .color(MUTED()),
                );
                if s.play_seconds > 0 {
                    ui.label(
                        RichText::new(format!("⏱ {}", format_play_time(s.play_seconds)))
                            .small()
                            .color(MUTED()),
                    );
                }
            });
        }

        ui.add_space(6.0);
        ui.separator();

        let has_selection = summary.is_some();
        ui.spacing_mut().item_spacing.y = 0.0;

        // Renommer / Changer l'icône (insérés avant le séparateur dans Prism).
        if prism_icons::side_button(
            ui,
            Some(Icon::Rename),
            tr.t("prism_rename"),
            has_selection,
            TEXT(),
        )
        .clicked()
        {
            if let Some(s) = &summary {
                self.request_rename_instance(s.id.clone());
            }
        }
        if prism_icons::side_button(
            ui,
            Some(Icon::IconPicker),
            tr.t("prism_change_icon"),
            has_selection,
            TEXT(),
        )
        .clicked()
        {
            change_icon = true;
        }

        ui.add_space(2.0);
        ui.separator();
        ui.add_space(2.0);

        let can_launch = has_selection && !active;
        if prism_icons::side_button(
            ui,
            Some(Icon::Launch),
            tr.t("prism_launch"),
            can_launch,
            accent_color(),
        )
        .on_hover_text(tr.t("prism_launch"))
        .clicked()
        {
            clicked = Some(InstanceAction::Launch);
        }
        if prism_icons::side_button(
            ui,
            Some(Icon::Kill),
            tr.t("prism_kill"),
            has_selection && active,
            TEXT(),
        )
        .on_hover_text(tr.t("prism_kill"))
        .clicked()
        {
            clicked = Some(InstanceAction::Stop);
        }

        ui.add_space(2.0);
        ui.separator();
        ui.add_space(2.0);

        if prism_icons::side_button(
            ui,
            Some(Icon::Edit),
            tr.t("prism_edit"),
            has_selection,
            TEXT(),
        )
        .on_hover_text(tr.t("instance_edit_hint"))
        .clicked()
        {
            clicked = Some(InstanceAction::Edit);
        }
        if prism_icons::side_button(
            ui,
            Some(Icon::Group),
            tr.t("prism_change_group"),
            has_selection,
            TEXT(),
        )
        .clicked()
        {
            change_group = true;
        }

        let folder_resp = prism_icons::side_button(
            ui,
            Some(Icon::Folder),
            tr.t("prism_folder"),
            has_selection,
            TEXT(),
        );
        if has_selection {
            egui::Popup::menu(&folder_resp).show(|ui| {
                ui.set_min_width(200.0);
                if let Some(s) = &summary {
                    let game = self.paths.instance_dir_for(&s.id).join("game");
                    let root = self.paths.instance_dir_for(&s.id);
                    if ui.button(tr.t("prism_menu_instance_folder")).clicked() {
                        open_path = Some(root);
                        ui.close();
                    }
                    if ui.button(tr.t("prism_menu_minecraft_folder")).clicked() {
                        open_path = Some(game.clone());
                        ui.close();
                    }
                    if ui.button(tr.t("prism_menu_config_folder")).clicked() {
                        open_path = Some(game.join("config"));
                        ui.close();
                    }
                    if ui.button(tr.t("prism_menu_mods_folder")).clicked() {
                        open_path = Some(game.join("mods"));
                        ui.close();
                    }
                    if ui.button(tr.t("prism_menu_screenshots_folder")).clicked() {
                        open_path = Some(game.join("screenshots"));
                        ui.close();
                    }
                }
            });
        }

        let export_resp = prism_icons::side_button(
            ui,
            Some(Icon::Export),
            tr.t("prism_export"),
            has_selection,
            TEXT(),
        );
        if has_selection {
            egui::Popup::menu(&export_resp).show(|ui| {
                ui.set_min_width(200.0);
                if ui.button(tr.t("prism_export_zip")).clicked() {
                    clicked = Some(InstanceAction::Export);
                    ui.close();
                }
                ui.add_enabled(false, egui::Button::new(tr.t("prism_export_mrpack")));
                ui.add_enabled(false, egui::Button::new(tr.t("prism_export_flame")));
            });
        }

        if prism_icons::side_button(
            ui,
            Some(Icon::Copy),
            tr.t("prism_copy"),
            has_selection,
            TEXT(),
        )
        .clicked()
        {
            clicked = Some(InstanceAction::Duplicate);
        }
        if prism_icons::side_button(
            ui,
            Some(Icon::Delete),
            tr.t("prism_delete"),
            has_selection,
            ERROR(),
        )
        .on_hover_text("Retour en arrière")
        .clicked()
        {
            clicked = Some(InstanceAction::Delete);
        }
        if prism_icons::side_button(
            ui,
            Some(Icon::Shortcut),
            tr.t("prism_create_shortcut"),
            has_selection,
            TEXT(),
        )
        .clicked()
        {
            shortcut = true;
        }

        if change_icon && summary.is_some() {
            if let Some(id) = summary.as_ref().map(|s| s.id.clone()) {
                self.request_change_icon(id);
            }
        }
        if change_group {
            if let Some(s) = &summary {
                self.request_change_group(s.id.clone());
            }
        }
        if shortcut {
            if let Some(s) = &summary {
                self.create_instance_shortcut(&s.id);
            }
        }
        if let Some(path) = open_path {
            let _ = std::fs::create_dir_all(&path);
            self.open_folder(path);
        }
        if let (Some(action), Some(s)) = (clicked, &summary) {
            self.perform_instance_action(action, &s.id);
        }
    }

    /// Affiche le dialogue « Changer l'icône » (implémenté dans dialogs.rs).
    pub fn request_change_icon(&mut self, id: String) {
        let icon = self
            .state
            .instances
            .iter()
            .find(|s| s.id == id)
            .and_then(|s| s.icon_path.as_ref().map(|p| p.display().to_string()))
            .unwrap_or_default();
        self.state.icon_form = Some(crate::state::IconForm {
            id,
            path: icon,
            error: None,
        });
    }
}

fn accent_color() -> Color32 { crate::ui::ACCENT() }

fn truncate(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        text.to_string()
    } else {
        text.chars().take(max.saturating_sub(1)).collect::<String>() + "…"
    }
}

fn paint_icon(
    ui: &mut egui::Ui,
    rect: egui::Rect,
    name: &str,
    icon: Option<&egui::TextureHandle>,
) {
    let painter = ui.painter();
    if let Some(texture) = icon {
        painter.image(
            texture.id(),
            rect,
            egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
            Color32::WHITE,
        );
    } else {
        // Même cube par défaut que la grille.
        let c = rect.center();
        let r = rect.width() * 0.34;
        let top = egui::pos2(c.x, c.y - r);
        let right = egui::pos2(c.x + r * 0.92, c.y - r * 0.5);
        let left = egui::pos2(c.x - r * 0.92, c.y - r * 0.5);
        let bottom = egui::pos2(c.x, c.y + r);
        painter.add(egui::Shape::convex_polygon(
            vec![top, right, bottom, left],
            Color32::from_rgb(0x5f, 0x9c, 0x4a),
            egui::Stroke::new(1.0, Color32::from_rgb(0x2a, 0x4a, 0x22)),
        ));
        painter.add(egui::Shape::convex_polygon(
            vec![top, right, egui::pos2(c.x, c.y)],
            Color32::from_rgb(0x9a, 0xd8, 0x6b),
            egui::Stroke::NONE,
        ));
        painter.add(egui::Shape::convex_polygon(
            vec![egui::pos2(c.x, c.y), right, bottom],
            Color32::from_rgb(0x79, 0xbd, 0x59),
            egui::Stroke::NONE,
        ));
    }
    let _ = (Align2::CENTER_CENTER, FontId::proportional(12.0), name);
}
