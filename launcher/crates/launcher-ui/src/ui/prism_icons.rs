//! Petites icônes vectorielles façon thème `pe_colored` de Prism Launcher.
//!
//! Dessinées à la main avec le `Painter` egui (16–20 px) pour retrouver les
//! glyphes monochromes/colorés de Prism sans embarquer d'assets GPL.

use egui::{Color32, CornerRadius, Painter, Pos2, Rect, Stroke, StrokeKind, Vec2};

use super::theme::{ACCENT, ACCENT_HOVER, WARNING};

/// Icônes de la coque Prism.
#[allow(missing_docs)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Icon {
    New,
    Folder,
    Settings,
    Help,
    Update,
    Cat,
    Accounts,
    Launch,
    Kill,
    Edit,
    Rename,
    Group,
    Export,
    Copy,
    Delete,
    Shortcut,
    IconPicker,
    Logs,
    Version,
    ManagedPack,
    Mods,
    ResourcePacks,
    ShaderPacks,
    Notes,
    Worlds,
    Servers,
    Screenshots,
    GameOptions,
    OtherLogs,
    ChevronRight,
    ChevronDown,
    Check,
    Close,
    Refresh,
    Info,
    Warning,
    Download,
    Upload,
    Plus,
    Minus,
}

/// Peint `icon` centrée dans `rect` avec la couleur `color`.
pub fn paint(painter: &Painter, rect: Rect, icon: Icon, color: Color32) {
    let c = rect.center();
    let s = rect.width().min(rect.height());
    let r = s * 0.5;
    let stroke = Stroke::new((s * 0.085).clamp(1.1, 2.0), color);
    let thin = Stroke::new((s * 0.065).clamp(0.9, 1.6), color);
    let l = c.x - r * 0.72;
    let rt = c.x + r * 0.72;
    let t = c.y - r * 0.72;
    let b = c.y + r * 0.72;
    let p = |x: f32, y: f32| Pos2::new(x, y);
    let stroke_rect = |rect: Rect, radius: f32, st: Stroke| {
        painter.rect_stroke(rect, CornerRadius::same(radius as u8), st, StrokeKind::Inside);
    };
    match icon {
        Icon::New => {
            let fill = ACCENT();
            let st = Stroke::new(stroke.width, ACCENT_HOVER());
            let rr = Rect::from_center_size(c, Vec2::splat(s * 0.78));
            painter.rect_filled(rr, CornerRadius::same(3), fill.gamma_multiply(0.25));
            stroke_rect(rr, 3.0, st);
            let ar = s * 0.26;
            let st2 = Stroke::new(stroke.width * 1.15, color);
            painter.line_segment([p(c.x - ar, c.y), p(c.x + ar, c.y)], st2);
            painter.line_segment([p(c.x, c.y - ar), p(c.x, c.y + ar)], st2);
        }
        Icon::Folder => {
            let rr = Rect::from_min_max(p(l, t + s * 0.12), p(rt, b));
            stroke_rect(rr, 2.0, stroke);
            painter.line_segment([p(l, t + s * 0.12), p(l + s * 0.28, t)], stroke);
            painter.line_segment([p(l + s * 0.28, t), p(l + s * 0.42, t + s * 0.12)], stroke);
        }
        Icon::Settings => {
            painter.circle_stroke(c, r * 0.38, stroke);
            painter.circle_stroke(c, r * 0.08, stroke);
            for i in 0..8 {
                let a = i as f32 * std::f32::consts::TAU / 8.0;
                let d = Vec2::new(a.cos(), a.sin());
                painter.line_segment([c + d * r * 0.58, c + d * r * 0.82], stroke);
            }
        }
        Icon::Help => {
            painter.circle_stroke(c, r * 0.82, stroke);
            painter.text(
                c + Vec2::new(0.0, -s * 0.02),
                egui::Align2::CENTER_CENTER,
                "?",
                egui::FontId::proportional(s * 0.72),
                color,
            );
        }
        Icon::Update => {
            // Flèche circulaire (arc approché par segments).
            let mut prev = None;
            for i in 0..=18 {
                let a = -2.3 + i as f32 * 4.1 / 18.0;
                let pt = c + Vec2::new(a.cos(), a.sin()) * r * 0.68;
                if let Some(pp) = prev {
                    painter.line_segment([pp, pt], stroke);
                }
                prev = Some(pt);
            }
            let a: f32 = 1.8;
            let tip = c + Vec2::new(a.cos(), a.sin()) * r * 0.68;
            let d = Vec2::new(a.sin(), -a.cos());
            let side = Vec2::new(-d.y, d.x);
            painter.add(egui::Shape::convex_polygon(
                vec![tip + d * r * 0.35, tip - side * r * 0.28, tip + side * r * 0.28],
                color,
                Stroke::NONE,
            ));
        }
        Icon::Cat => {
            // Tête de chat : contour + oreilles + yeux.
            let head = [
                p(c.x - r * 0.58, c.y - r * 0.05),
                p(c.x - r * 0.68, c.y - r * 0.72),
                p(c.x - r * 0.18, c.y - r * 0.38),
                p(c.x + r * 0.18, c.y - r * 0.38),
                p(c.x + r * 0.68, c.y - r * 0.72),
                p(c.x + r * 0.58, c.y - r * 0.05),
            ];
            painter.add(egui::Shape::line(head.to_vec(), stroke));
            painter.circle_stroke(c + Vec2::new(0.0, r * 0.15), r * 0.52, stroke);
            painter.circle_filled(c + Vec2::new(-r * 0.2, c.y - c.y + r * 0.12), r * 0.08, color);
            painter.circle_filled(c + Vec2::new(r * 0.2, r * 0.12), r * 0.08, color);
            painter.line_segment([c + Vec2::new(-r * 0.12, r * 0.34), c + Vec2::new(r * 0.12, r * 0.34)], thin);
        }
        Icon::Accounts => {
            painter.circle_stroke(p(c.x, c.y - r * 0.34), r * 0.28, stroke);
            let rr = Rect::from_min_max(p(c.x - r * 0.58, c.y + r * 0.05), p(c.x + r * 0.58, c.y + r * 0.78));
            painter.rect_stroke(rr, CornerRadius::same(6), stroke, StrokeKind::Inside);
            painter.rect_filled(rr, CornerRadius::same(6), Color32::TRANSPARENT);
        }
        Icon::Launch => {
            let pts = vec![
                p(c.x - r * 0.48, c.y - r * 0.66),
                p(c.x + r * 0.68, c.y),
                p(c.x - r * 0.48, c.y + r * 0.66),
            ];
            painter.add(egui::Shape::convex_polygon(
                pts,
                Color32::from_rgb(0x3f, 0x8f, 0x3f),
                Stroke::new(1.0, color),
            ));
        }
        Icon::Kill => {
            let rr = Rect::from_center_size(c, Vec2::splat(s * 0.62));
            stroke_rect(rr, 3.0, stroke);
            painter.line_segment([p(c.x - r * 0.28, c.y - r * 0.28), p(c.x + r * 0.28, c.y + r * 0.28)], stroke);
            painter.line_segment([p(c.x + r * 0.28, c.y - r * 0.28), p(c.x - r * 0.28, c.y + r * 0.28)], stroke);
        }
        Icon::Edit | Icon::Rename => {
            painter.line_segment([p(l + s * 0.12, b - s * 0.12), p(rt - s * 0.1, t + s * 0.1)], stroke);
            painter.add(egui::Shape::convex_polygon(
                vec![
                    p(rt - s * 0.24, t + s * 0.04),
                    p(rt - s * 0.02, t + s * 0.04),
                    p(rt - s * 0.02, t + s * 0.26),
                ],
                color,
                Stroke::NONE,
            ));
            painter.line_segment([p(l + s * 0.1, b - s * 0.1), p(l + s * 0.28, b - s * 0.1)], stroke);
        }
        Icon::Group => {
            let pts = vec![
                p(l + s * 0.08, c.y),
                p(c.x, t + s * 0.08),
                p(rt - s * 0.04, t + s * 0.08),
                p(rt - s * 0.04, c.y + s * 0.26),
                p(c.x, b - s * 0.06),
            ];
            painter.add(egui::Shape::closed_line(pts, stroke));
            painter.circle_filled(p(l + s * 0.26, c.y - s * 0.02), s * 0.07, color);
        }
        Icon::Export => {
            let rr = Rect::from_min_max(p(l, c.y), p(rt, b));
            stroke_rect(rr, 2.0, stroke);
            painter.line_segment([p(c.x, b - s * 0.15), p(c.x, t + s * 0.08)], stroke);
            painter.line_segment([p(c.x - s * 0.22, t + s * 0.3), p(c.x, t + s * 0.08)], stroke);
            painter.line_segment([p(c.x + s * 0.22, t + s * 0.3), p(c.x, t + s * 0.08)], stroke);
        }
        Icon::Copy => {
            let r1 = Rect::from_min_max(p(l, t), p(rt - s * 0.22, b - s * 0.22));
            let r2 = Rect::from_min_max(p(l + s * 0.22, t + s * 0.22), p(rt, b));
            stroke_rect(r1, 2.0, thin);
            painter.rect_filled(r2, CornerRadius::same(2), PANEL_BG);
            stroke_rect(r2, 2.0, stroke);
        }
        Icon::Delete => {
            painter.line_segment([p(l + s * 0.08, t + s * 0.24), p(rt - s * 0.08, t + s * 0.24)], stroke);
            painter.line_segment([p(c.x - s * 0.2, t + s * 0.1), p(c.x + s * 0.2, t + s * 0.1)], stroke);
            let rr = Rect::from_min_max(p(l + s * 0.22, t + s * 0.32), p(rt - s * 0.22, b - s * 0.04));
            stroke_rect(rr, 2.0, stroke);
            for dx in [-0.14, 0.0, 0.14] {
                painter.line_segment(
                    [p(c.x + s * dx, t + s * 0.45), p(c.x + s * dx, b - s * 0.16)],
                    thin,
                );
            }
        }
        Icon::Shortcut => {
            let rr = Rect::from_min_max(p(l, t + s * 0.2), p(rt - s * 0.25, b));
            stroke_rect(rr, 2.0, stroke);
            painter.line_segment([p(l + s * 0.35, c.y + s * 0.18), p(rt, c.y + s * 0.18)], stroke);
            painter.line_segment([p(rt - s * 0.22, c.y - s * 0.04), p(rt, c.y + s * 0.18)], stroke);
            painter.line_segment([p(rt - s * 0.22, c.y + s * 0.4), p(rt, c.y + s * 0.18)], stroke);
        }
        Icon::IconPicker | Icon::ResourcePacks => {
            let rr = Rect::from_min_max(p(l, t + s * 0.08), p(rt, b - s * 0.08));
            stroke_rect(rr, 2.0, stroke);
            painter.circle_filled(p(l + s * 0.28, t + s * 0.32), s * 0.09, color);
            painter.add(egui::Shape::convex_polygon(
                vec![
                    p(l + s * 0.08, b - s * 0.12),
                    p(c.x - s * 0.05, c.y - s * 0.02),
                    p(c.x + s * 0.2, c.y + s * 0.2),
                    p(rt - s * 0.18, t + s * 0.42),
                    p(rt - s * 0.04, b - s * 0.12),
                ],
                color.gamma_multiply(0.7),
                Stroke::NONE,
            ));
        }
        Icon::Logs => {
            let rr = Rect::from_min_max(p(l + s * 0.16, t), p(rt - s * 0.16, b));
            stroke_rect(rr, 2.0, stroke);
            for dy in [0.28, 0.48, 0.68] {
                painter.line_segment(
                    [p(l + s * 0.34, t + s * dy), p(rt - s * 0.34, t + s * dy)],
                    thin,
                );
            }
        }
        Icon::Version | Icon::ManagedPack => {
            let top = p(c.x, t);
            let right = p(rt - s * 0.04, t + s * 0.26);
            let bottom = p(c.x, t + s * 0.52);
            let left = p(l + s * 0.04, t + s * 0.26);
            painter.add(egui::Shape::closed_line(vec![top, right, bottom, left], stroke));
            painter.line_segment([left, p(left.x, b) ], stroke);
            painter.line_segment([right, p(right.x, b)], stroke);
            painter.line_segment([bottom, p(bottom.x, b)], stroke);
            painter.line_segment([p(c.x, b), p(c.x, bottom.y)], stroke);
        }
        Icon::Mods => {
            // Pièce de puzzle simplifiée.
            let rr = Rect::from_min_max(p(l + s * 0.18, t + s * 0.18), p(rt - s * 0.18, b - s * 0.18));
            stroke_rect(rr, 2.0, stroke);
            painter.circle_stroke(p(c.x, t + s * 0.18), s * 0.12, stroke);
            painter.circle_stroke(p(rt - s * 0.18, c.y), s * 0.12, stroke);
        }
        Icon::ShaderPacks => {
            // Étoile à quatre branches.
            let pts = vec![
                p(c.x, t),
                p(c.x + s * 0.14, c.y - s * 0.14),
                p(rt, c.y),
                p(c.x + s * 0.14, c.y + s * 0.14),
                p(c.x, b),
                p(c.x - s * 0.14, c.y + s * 0.14),
                p(l, c.y),
                p(c.x - s * 0.14, c.y - s * 0.14),
            ];
            painter.add(egui::Shape::closed_line(pts, stroke));
        }
        Icon::Notes => {
            let rr = Rect::from_min_max(p(l + s * 0.12, t), p(rt - s * 0.08, b));
            stroke_rect(rr, 2.0, stroke);
            for dy in [0.28, 0.48, 0.68] {
                painter.line_segment(
                    [p(l + s * 0.3, t + s * dy), p(rt - s * 0.34, t + s * dy)],
                    thin,
                );
            }
            painter.line_segment([p(rt - s * 0.34, t), p(rt - s * 0.34, t + s * 0.2)], thin);
        }
        Icon::Worlds => {
            painter.circle_stroke(c, r * 0.78, stroke);
            painter.line_segment([p(l + s * 0.08, c.y), p(rt - s * 0.08, c.y)], thin);
            painter.line_segment([p(c.x, t + s * 0.08), p(c.x, b - s * 0.08)], thin);
            let rr = Rect::from_min_max(p(l + s * 0.24, t + s * 0.1), p(rt - s * 0.24, b - s * 0.1));
            painter.rect_stroke(rr, CornerRadius::same(12), thin, StrokeKind::Inside);
        }
        Icon::Servers => {
            for dy in [-0.32, 0.12] {
                let rr = Rect::from_min_max(
                    p(l + s * 0.06, c.y + s * dy),
                    p(rt - s * 0.06, c.y + s * (dy + 0.28)),
                );
                stroke_rect(rr, 2.0, stroke);
                painter.circle_filled(p(l + s * 0.24, rr.center().y), s * 0.045, color);
                painter.line_segment([p(l + s * 0.38, rr.center().y), p(rt - s * 0.16, rr.center().y)], thin);
            }
        }
        Icon::Screenshots => {
            let rr = Rect::from_min_max(p(l + s * 0.04, t + s * 0.22), p(rt - s * 0.04, b - s * 0.04));
            stroke_rect(rr, 2.0, stroke);
            painter.rect_filled(
                Rect::from_min_max(p(c.x - s * 0.2, t + s * 0.08), p(c.x + s * 0.2, t + s * 0.28)),
                CornerRadius::same(2),
                PANEL_BG,
            );
            painter.rect_stroke(
                Rect::from_min_max(p(c.x - s * 0.2, t + s * 0.08), p(c.x + s * 0.2, t + s * 0.28)),
                CornerRadius::same(2),
                stroke,
                StrokeKind::Inside,
            );
            painter.circle_stroke(rr.center(), s * 0.2, stroke);
        }
        Icon::GameOptions => {
            let rr = Rect::from_min_max(p(l + s * 0.02, c.y - s * 0.3), p(rt - s * 0.02, c.y + s * 0.28));
            stroke_rect(rr, 5.0, stroke);
            painter.line_segment([p(l + s * 0.26, c.y - s * 0.08), p(l + s * 0.5, c.y - s * 0.08)], thin);
            painter.line_segment([p(l + s * 0.38, c.y - s * 0.2), p(l + s * 0.38, c.y + s * 0.04)], thin);
            painter.circle_filled(p(rt - s * 0.36, c.y - s * 0.12), s * 0.055, color);
            painter.circle_filled(p(rt - s * 0.24, c.y + s * 0.04), s * 0.055, color);
        }
        Icon::OtherLogs => {
            let rr = Rect::from_min_max(p(l + s * 0.1, t + s * 0.08), p(rt - s * 0.1, b - s * 0.08));
            stroke_rect(rr, 2.0, stroke);
            painter.line_segment([p(l + s * 0.28, t + s * 0.34), p(rt - s * 0.3, t + s * 0.34)], thin);
            painter.line_segment([p(l + s * 0.28, t + s * 0.56), p(rt - s * 0.3, t + s * 0.56)], thin);
            painter.line_segment([p(l + s * 0.28, t + s * 0.78), p(c.x + s * 0.05, t + s * 0.78)], thin);
        }
        Icon::ChevronRight => {
            painter.line_segment([p(c.x - s * 0.12, c.y - s * 0.28), p(c.x + s * 0.16, c.y)], stroke);
            painter.line_segment([p(c.x + s * 0.16, c.y), p(c.x - s * 0.12, c.y + s * 0.28)], stroke);
        }
        Icon::ChevronDown => {
            painter.line_segment([p(c.x - s * 0.28, c.y - s * 0.12), p(c.x, c.y + s * 0.16)], stroke);
            painter.line_segment([p(c.x, c.y + s * 0.16), p(c.x + s * 0.28, c.y - s * 0.12)], stroke);
        }
        Icon::Check => {
            painter.line_segment([p(c.x - s * 0.28, c.y), p(c.x - s * 0.04, c.y + s * 0.24)], stroke);
            painter.line_segment([p(c.x - s * 0.04, c.y + s * 0.24), p(c.x + s * 0.32, c.y - s * 0.24)], stroke);
        }
        Icon::Close => {
            painter.line_segment([p(c.x - s * 0.28, c.y - s * 0.28), p(c.x + s * 0.28, c.y + s * 0.28)], stroke);
            painter.line_segment([p(c.x + s * 0.28, c.y - s * 0.28), p(c.x - s * 0.28, c.y + s * 0.28)], stroke);
        }
        Icon::Refresh => {
            let mut prev = None;
            for i in 0..=16 {
                let a = -0.8 + i as f32 * 4.4 / 16.0;
                let pt = c + Vec2::new(a.cos(), a.sin()) * r * 0.62;
                if let Some(pp) = prev {
                    painter.line_segment([pp, pt], stroke);
                }
                prev = Some(pt);
            }
            let pt = c + Vec2::new((-0.8f32).cos(), (-0.8f32).sin()) * r * 0.62;
            let d = Vec2::new((0.8f32).sin(), (-0.8f32).cos());
            let side = Vec2::new(-d.y, d.x);
            painter.add(egui::Shape::convex_polygon(
                vec![pt + d * r * 0.3, pt - side * r * 0.24, pt + side * r * 0.24],
                color,
                Stroke::NONE,
            ));
        }
        Icon::Info => {
            painter.circle_stroke(c, r * 0.78, stroke);
            painter.line_segment([p(c.x, c.y - s * 0.1), p(c.x, c.y + s * 0.28)], stroke);
            painter.circle_filled(p(c.x, c.y - s * 0.3), s * 0.06, color);
        }
        Icon::Warning => {
            painter.add(egui::Shape::closed_line(
                vec![p(c.x, t + s * 0.1), p(rt - s * 0.04, b - s * 0.12), p(l + s * 0.04, b - s * 0.12)],
                Stroke::new(stroke.width, WARNING()),
            ));
            painter.line_segment([p(c.x, c.y - s * 0.1), p(c.x, c.y + s * 0.16)], stroke);
            painter.circle_filled(p(c.x, c.y + s * 0.3), s * 0.05, color);
        }
        Icon::Download => {
            painter.line_segment([p(c.x, t + s * 0.08), p(c.x, c.y + s * 0.2)], stroke);
            painter.line_segment([p(c.x - s * 0.24, c.y), p(c.x, c.y + s * 0.24)], stroke);
            painter.line_segment([p(c.x + s * 0.24, c.y), p(c.x, c.y + s * 0.24)], stroke);
            painter.line_segment([p(l + s * 0.12, b - s * 0.06), p(rt - s * 0.12, b - s * 0.06)], stroke);
        }
        Icon::Upload => {
            painter.line_segment([p(c.x, c.y + s * 0.2), p(c.x, t + s * 0.08)], stroke);
            painter.line_segment([p(c.x - s * 0.24, t + s * 0.32), p(c.x, t + s * 0.08)], stroke);
            painter.line_segment([p(c.x + s * 0.24, t + s * 0.32), p(c.x, t + s * 0.08)], stroke);
            painter.line_segment([p(l + s * 0.12, b - s * 0.06), p(rt - s * 0.12, b - s * 0.06)], stroke);
        }
        Icon::Plus => {
            painter.line_segment([p(c.x - s * 0.28, c.y), p(c.x + s * 0.28, c.y)], stroke);
            painter.line_segment([p(c.x, c.y - s * 0.28), p(c.x, c.y + s * 0.28)], stroke);
        }
        Icon::Minus => {
            painter.line_segment([p(c.x - s * 0.28, c.y), p(c.x + s * 0.28, c.y)], stroke);
        }
    }
    let _ = (thin, rt);
}

/// Fond opaque utilisé pour masquer les traits derrière certains glyphes.
const PANEL_BG: Color32 = Color32::from_rgb(0x31, 0x31, 0x31);

/// Bouton de barre d'outils façon Prism (icône 16 px + libellé + flèche menu).
pub fn tool_button(
    ui: &mut egui::Ui,
    icon: Icon,
    label: &str,
    enabled: bool,
    checked: bool,
    arrow: bool,
) -> egui::Response {
    let font = egui::FontId::proportional(12.5);
    let text_w = ui
        .painter()
        .layout_no_wrap(label.to_string(), font.clone(), super::theme::TEXT())
        .size()
        .x
        .ceil();
    let width = 7.0 + 16.0 + 5.0 + text_w + if arrow { 11.0 } else { 0.0 } + 7.0;
    let (rect, response) = ui.allocate_exact_size(egui::vec2(width, 26.0), egui::Sense::click());
    let response = if enabled {
        response.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        response
    };
    let hovered = enabled && response.hovered();
    let painter = ui.painter();
    if hovered || checked {
        let fill = if hovered {
            super::theme::SURFACE_HOVER()
        } else {
            super::theme::SURFACE()
        };
        painter.rect_filled(rect, CornerRadius::same(2), fill);
        if hovered {
            painter.rect_stroke(
                rect,
                CornerRadius::same(2),
                Stroke::new(1.0, super::theme::BORDER_LIGHT()),
                StrokeKind::Inside,
            );
        }
    }
    let fg = if enabled {
        super::theme::TEXT()
    } else {
        super::theme::DISABLED()
    };
    let icon_rect = Rect::from_center_size(
        egui::pos2(rect.left() + 7.0 + 8.0, rect.center().y),
        Vec2::splat(16.0),
    );
    paint(painter, icon_rect, icon, fg);
    painter.text(
        egui::pos2(rect.left() + 7.0 + 16.0 + 5.0, rect.center().y),
        egui::Align2::LEFT_CENTER,
        label,
        font,
        fg,
    );
    if arrow {
        let ar = Rect::from_center_size(
            egui::pos2(rect.right() - 10.0, rect.center().y + 1.0),
            Vec2::splat(9.0),
        );
        paint(painter, ar, Icon::ChevronDown, fg);
    }
    response
}

/// Ligne d'action verticale de la barre d'outils d'instance (Prism WideBar).
pub fn side_button(
    ui: &mut egui::Ui,
    icon: Option<Icon>,
    label: &str,
    enabled: bool,
    color: Color32,
) -> egui::Response {
    let width = ui.available_width();
    let (rect, response) = ui.allocate_exact_size(egui::vec2(width, 24.0), egui::Sense::click());
    let response = if enabled {
        response.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        response
    };
    let hovered = enabled && response.hovered();
    let painter = ui.painter();
    if hovered {
        painter.rect_filled(rect, CornerRadius::same(2), super::theme::SURFACE_HOVER());
    }
    let fg = if !enabled {
        super::theme::DISABLED()
    } else if hovered {
        super::theme::ACCENT_HOVER()
    } else {
        color
    };
    let left = rect.left() + 5.0;
    let mut text_x = left;
    if let Some(icon) = icon {
        let icon_rect = Rect::from_center_size(
            egui::pos2(left + 8.0, rect.center().y),
            Vec2::splat(15.0),
        );
        paint(painter, icon_rect, icon, fg);
        text_x += 20.0;
    }
    painter.text(
        egui::pos2(text_x, rect.center().y),
        egui::Align2::LEFT_CENTER,
        label,
        egui::FontId::proportional(12.0),
        fg,
    );
    response
}
