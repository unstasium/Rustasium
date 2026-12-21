//! Vue principale des instances : grille `InstanceView` 1:1 Prism Launcher
//! (tuiles icône 48 px + nom centré, groupes repliables, badges d'état,
//! double-clic = lancer, menu contextuel complet).

use std::path::PathBuf;

use egui::{Align2, Color32, FontId, RichText, Sense, Stroke};

use crate::app::LauncherApp;
use crate::state::{InstanceSummary, Page};
use crate::ui::prism_icons::{self, Icon};
use crate::ui::{
    paint_instance_icon, ACCENT, ACCENT_HOVER, BORDER_LIGHT, DISABLED, MUTED, ON_ACCENT,
    SURFACE_HOVER, TEXT,
};

/// Largeur fixe d'une tuile (`InstanceView::m_itemWidth`).
const TILE_W: f32 = 100.0;
/// Hauteur d'une tuile (icône 48 + nom sur deux lignes).
const TILE_H: f32 = 86.0;
/// Espacement entre tuiles.
const TILE_GAP: f32 = 2.0;
/// Taille de l'icône d'instance (`ListViewDelegate` : 48 px).
const ICON: f32 = 48.0;

enum GridEvent {
    Select(String),
    Launch(String),
    OpenEdit(String),
    Action(crate::state::InstanceAction, String),
    ChangeGroup(String),
    ChangeIcon(String),
    Shortcut(String),
    OpenPath(PathBuf),
}

impl LauncherApp {
    /// Page principale Prism : uniquement la grille des instances groupées.
    pub fn instances_page(&mut self, ui: &mut egui::Ui) {
        let tr = self.tr;
        let groups: Vec<(Option<String>, Vec<InstanceSummary>)> = self
            .state
            .grouped_visible_instances()
            .into_iter()
            .map(|(group, list)| (group, list.into_iter().cloned().collect()))
            .collect();
        let selected = self.state.selected_instance.clone();
        let active = self.state.phase.is_active();
        let edit_on_double_click = self.settings.edit_instance_on_double_click;
        let ctx = ui.ctx().clone();
        let mut pending: Vec<GridEvent> = Vec::new();

        egui::ScrollArea::vertical()
            .id_salt("prism-instance-view")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                if groups.is_empty() {
                    if self.state.instances.is_empty() {
                        ui.add_space((ui.available_height() * 0.35).max(24.0));
                        ui.vertical_centered(|ui| {
                            ui.label(RichText::new(tr.t("sidebar_empty")).color(MUTED()));
                        });
                    } else {
                        ui.add_space(24.0);
                        ui.vertical_centered(|ui| {
                            ui.label(RichText::new(tr.t("sidebar_no_results")).color(MUTED()));
                        });
                    }
                    return;
                }

                let columns = ((ui.available_width() + TILE_GAP)
                    / (TILE_W + TILE_GAP))
                    .floor()
                    .max(1.0) as usize;

                for (group, instances) in &groups {
                    let collapsed = self.state.is_group_collapsed(group.as_deref());
                    let group_label = match group {
                        Some(name) => name.clone(),
                        None => tr.t("prism_ungrouped").to_string(),
                    };
                    ui.add_space(5.0);
                    let (head_rect, head_resp) = ui.allocate_exact_size(
                        egui::vec2(ui.available_width(), 22.0),
                        Sense::click(),
                    );
                    let head_resp = head_resp.on_hover_cursor(egui::CursorIcon::PointingHand);
                    let painter = ui.painter();
                    let arrow_rect = egui::Rect::from_center_size(
                        egui::pos2(head_rect.left() + 9.0, head_rect.center().y),
                        egui::vec2(12.0, 12.0),
                    );
                    prism_icons::paint(
                        painter,
                        arrow_rect,
                        if collapsed {
                            Icon::ChevronRight
                        } else {
                            Icon::ChevronDown
                        },
                        if head_resp.hovered() { ACCENT() } else { MUTED() },
                    );
                    painter.text(
                        egui::pos2(head_rect.left() + 22.0, head_rect.center().y),
                        Align2::LEFT_CENTER,
                        &group_label,
                        FontId::proportional(12.0),
                        if head_resp.hovered() { TEXT() } else { MUTED() },
                    );
                    painter.text(
                        egui::pos2(head_rect.left() + 30.0 + group_label.chars().count() as f32 * 6.6, head_rect.center().y),
                        Align2::LEFT_CENTER,
                        format!("({})", instances.len()),
                        FontId::proportional(11.0),
                        DISABLED(),
                    );
                    if head_resp.clicked() {
                        self.state.toggle_group_collapsed(group.as_deref());
                    }
                    if collapsed {
                        continue;
                    }

                    ui.add_space(2.0);
                    for row in instances.chunks(columns) {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = TILE_GAP;
                            for summary in row {
                                let is_selected =
                                    selected.as_deref() == Some(summary.id.as_str());
                                let custom_icon = summary
                                    .icon_path
                                    .as_deref()
                                    .and_then(|path| self.icon_texture(&ctx, path));
                                let logo_tex = if custom_icon.is_none() {
                                    self.logo.clone()
                                } else {
                                    None
                                };
                                let icon = custom_icon.as_ref().or(logo_tex.as_ref());
                                let running = active
                                    && (self.pending_launch_id.as_deref()
                                        == Some(summary.id.as_str())
                                        || self.instance.effective_id() == summary.id);
                                let response = instance_tile(
                                    ui,
                                    summary,
                                    is_selected,
                                    icon,
                                    running,
                                );
                                let response = response.on_hover_text(tile_tooltip(summary, &tr));
                                if response.double_clicked() {
                                    if edit_on_double_click {
                                        pending.push(GridEvent::OpenEdit(summary.id.clone()));
                                    } else {
                                        pending.push(GridEvent::Launch(summary.id.clone()));
                                    }
                                } else if response.clicked() {
                                    pending.push(GridEvent::Select(summary.id.clone()));
                                } else if response.secondary_clicked() {
                                    if !is_selected {
                                        pending.push(GridEvent::Select(summary.id.clone()));
                                    }
                                }
                                let id = summary.id.clone();
                                let game_dir = self.instance_dir_for_summary(summary);
                                response.context_menu(|ui| {
                                    ui.set_min_width(220.0);
                                    ui.horizontal(|ui| {
                                        let r = egui::Rect::from_min_size(
                                            ui.cursor().min,
                                            egui::vec2(28.0, 28.0),
                                        );
                                        ui.allocate_space(egui::vec2(28.0, 28.0));
                                        paint_instance_icon(ui.painter(), r, &summary.name, icon, false);
                                        ui.vertical(|ui| {
                                            ui.label(RichText::new(&summary.name).strong().size(12.5));
                                            ui.label(RichText::new(summary.subtitle()).small().color(MUTED()));
                                        });
                                    });
                                    ui.separator();
                                    if ui.button(format!("▶  {}", tr.t("prism_launch"))).clicked() {
                                        pending.push(GridEvent::Action(crate::state::InstanceAction::Launch, id.clone()));
                                        ui.close();
                                    }
                                    if active && ui.button(format!("■  {}", tr.t("prism_kill"))).clicked() {
                                        pending.push(GridEvent::Action(crate::state::InstanceAction::Stop, id.clone()));
                                        ui.close();
                                    }
                                    ui.separator();
                                    if ui.button(format!("✎  {}", tr.t("prism_edit"))).clicked() {
                                        pending.push(GridEvent::OpenEdit(id.clone()));
                                        ui.close();
                                    }
                                    if ui.button(tr.t("prism_change_group")).clicked() {
                                        pending.push(GridEvent::ChangeGroup(id.clone()));
                                        ui.close();
                                    }
                                    if ui.button(tr.t("prism_change_icon")).clicked() {
                                        pending.push(GridEvent::ChangeIcon(id.clone()));
                                        ui.close();
                                    }
                                    ui.menu_button(tr.t("prism_folder"), |ui| {
                                        if ui.button(tr.t("prism_menu_instance_folder")).clicked() {
                                            pending.push(GridEvent::OpenPath(
                                                game_dir.parent().unwrap_or(&game_dir).to_path_buf(),
                                            ));
                                            ui.close();
                                        }
                                        if ui.button(tr.t("prism_menu_minecraft_folder")).clicked() {
                                            pending.push(GridEvent::OpenPath(game_dir.clone()));
                                            ui.close();
                                        }
                                        if ui.button(tr.t("prism_menu_mods_folder")).clicked() {
                                            pending.push(GridEvent::OpenPath(game_dir.join("mods")));
                                            ui.close();
                                        }
                                        if ui.button(tr.t("prism_menu_config_folder")).clicked() {
                                            pending.push(GridEvent::OpenPath(game_dir.join("config")));
                                            ui.close();
                                        }
                                        if ui.button(tr.t("prism_menu_screenshots_folder")).clicked() {
                                            pending.push(GridEvent::OpenPath(game_dir.join("screenshots")));
                                            ui.close();
                                        }
                                    });
                                    ui.menu_button(tr.t("prism_export"), |ui| {
                                        if ui.button(tr.t("prism_export_zip")).clicked() {
                                            pending.push(GridEvent::Action(crate::state::InstanceAction::Export, id.clone()));
                                            ui.close();
                                        }
                                        ui.add_enabled(false, egui::Button::new(tr.t("prism_export_mrpack")));
                                        ui.add_enabled(false, egui::Button::new(tr.t("prism_export_flame")));
                                    });
                                    if ui.button(tr.t("prism_copy")).clicked() {
                                        pending.push(GridEvent::Action(crate::state::InstanceAction::Duplicate, id.clone()));
                                        ui.close();
                                    }
                                    if ui.button(tr.t("prism_delete")).clicked() {
                                        pending.push(GridEvent::Action(crate::state::InstanceAction::Delete, id.clone()));
                                        ui.close();
                                    }
                                    ui.separator();
                                    if ui.button(tr.t("prism_create_shortcut")).clicked() {
                                        pending.push(GridEvent::Shortcut(id.clone()));
                                        ui.close();
                                    }
                                    if ui.button(tr.t("prism_rename")).clicked() {
                                        pending.push(GridEvent::Action(crate::state::InstanceAction::Rename, id.clone()));
                                        ui.close();
                                    }
                                });
                            }
                        });
                        ui.add_space(TILE_GAP);
                    }
                    ui.add_space(4.0);
                }
            });

        for event in pending {
            match event {
                GridEvent::Select(id) => {
                    if self.state.selected_instance.as_deref() != Some(id.as_str()) {
                        self.select_instance(&id);
                    }
                }
                GridEvent::Launch(id) => {
                    if self.state.selected_instance.as_deref() != Some(id.as_str()) {
                        self.select_instance(&id);
                    }
                    self.launch();
                }
                GridEvent::OpenEdit(id) => self.open_instance_window(&id),
                GridEvent::Action(action, id) => self.perform_instance_action(action, &id),
                GridEvent::ChangeGroup(id) => self.request_change_group(id),
                GridEvent::ChangeIcon(id) => {
                    self.select_instance(&id);
                    self.request_rename_instance(id);
                }
                GridEvent::Shortcut(id) => self.create_instance_shortcut(&id),
                GridEvent::OpenPath(path) => {
                    let _ = std::fs::create_dir_all(&path);
                    self.open_folder(path);
                }
            }
        }
    }

    fn instance_dir_for_summary(&self, summary: &InstanceSummary) -> PathBuf {
        // Dossier `game/` de l'instance, dérivé du dossier d'instance.
        self.paths.instance_dir_for(&summary.id).join("game")
    }
}

fn tile_tooltip(summary: &InstanceSummary, tr: &crate::i18n::Tr) -> String {
    let mut lines = vec![summary.name.clone(), summary.subtitle()];
    if !summary.group.trim().is_empty() {
        lines.push(format!("Groupe : {}", summary.group));
    }
    lines.push(format!(
        "{} : {}",
        tr.t("playtime"),
        crate::state::format_play_time(summary.play_seconds)
    ));
    lines.join("\n")
}

fn wrap_two_lines(text: &str, max_chars: usize) -> (String, String) {
    let chars: Vec<char> = text.chars().collect();
    if chars.len() <= max_chars {
        return (text.to_string(), String::new());
    }
    let first: String = chars.iter().take(max_chars).collect::<String>().trim_end().to_string();
    let mut rest: String = chars[max_chars..].iter().collect::<String>().trim_start().to_string();
    if rest.chars().count() > max_chars {
        rest = rest.chars().take(max_chars.saturating_sub(1)).collect::<String>() + "…";
    }
    (first, rest)
}

/// Tuile d'instance peinte à la main comme `ListViewDelegate::paint`.
fn instance_tile(
    ui: &mut egui::Ui,
    summary: &InstanceSummary,
    selected: bool,
    icon: Option<&egui::TextureHandle>,
    running: bool,
) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(egui::vec2(TILE_W, TILE_H), Sense::click());
    let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
    let painter = ui.painter();

    // Icône 48 px centrée en haut.
    let icon_rect = egui::Rect::from_center_size(
        egui::pos2(rect.center().x, rect.top() + 4.0 + ICON * 0.5),
        egui::vec2(ICON, ICON),
    );
    if let Some(texture) = icon {
        painter.image(
            texture.id(),
            icon_rect,
            egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
            Color32::WHITE,
        );
    } else {
        // Icône par défaut : cube isométrique discret façon MultiMC/Prism.
        let c = icon_rect.center();
        let r = ICON * 0.32;
        let top = egui::pos2(c.x, c.y - r);
        let right = egui::pos2(c.x + r * 0.92, c.y - r * 0.5);
        let left = egui::pos2(c.x - r * 0.92, c.y - r * 0.5);
        let bottom = egui::pos2(c.x, c.y + r);
        let fill_top = Color32::from_rgb(0x9a, 0xd8, 0x6b);
        let fill_left = Color32::from_rgb(0x5f, 0x9c, 0x4a);
        let fill_right = Color32::from_rgb(0x79, 0xbd, 0x59);
        painter.add(egui::Shape::convex_polygon(
            vec![top, right, bottom, left],
            fill_left,
            Stroke::new(1.0, Color32::from_rgb(0x2a, 0x4a, 0x22)),
        ));
        painter.add(egui::Shape::convex_polygon(
            vec![top, right, egui::pos2(c.x, c.y)],
            fill_top,
            Stroke::NONE,
        ));
        painter.add(egui::Shape::convex_polygon(
            vec![egui::pos2(c.x, c.y), right, bottom],
            fill_right,
            Stroke::NONE,
        ));
        if response.hovered() {
            painter.rect_stroke(
                icon_rect,
                egui::CornerRadius::same(2),
                Stroke::new(1.0, BORDER_LIGHT()),
                egui::StrokeKind::Inside,
            );
        }
    }

    // Badge d'état en haut à droite de la tuile.
    if running {
        let badge = egui::Rect::from_center_size(
            egui::pos2(icon_rect.right() - 2.0, icon_rect.top() + 4.0),
            egui::vec2(12.0, 12.0),
        );
        prism_icons::paint(painter, badge, Icon::Launch, ACCENT());
    }

    // Texte centré, surligné en vert Prism uniquement autour du texte.
    let text_top = icon_rect.bottom() + 5.0;
    let text_rect = egui::Rect::from_min_max(
        egui::pos2(rect.left() + 2.0, text_top),
        egui::pos2(rect.right() - 2.0, rect.bottom() - 1.0),
    );
    if selected {
        painter.rect_filled(text_rect, egui::CornerRadius::same(1), ACCENT());
    } else if response.hovered() {
        painter.rect_filled(
            text_rect,
            egui::CornerRadius::same(1),
            SURFACE_HOVER().gamma_multiply(0.6),
        );
    }
    let (line1, line2) = wrap_two_lines(&summary.name, 17);
    let fg = if selected {
        ON_ACCENT()
    } else if response.hovered() {
        ACCENT_HOVER()
    } else {
        TEXT()
    };
    let font = FontId::proportional(11.5);
    if line2.is_empty() {
        painter.text(
            egui::pos2(rect.center().x, text_top + 12.0),
            Align2::CENTER_CENTER,
            line1,
            font.clone(),
            fg,
        );
    } else {
        painter.text(
            egui::pos2(rect.center().x, text_top + 8.0),
            Align2::CENTER_CENTER,
            line1,
            font.clone(),
            fg,
        );
        painter.text(
            egui::pos2(rect.center().x, text_top + 21.0),
            Align2::CENTER_CENTER,
            line2,
            font,
            fg,
        );
    }
    response
}

/// Ouvre la grille principale (utilisé quand on ferme une fenêtre d'édition).
pub fn home_page() -> Page {
    Page::Instances
}
