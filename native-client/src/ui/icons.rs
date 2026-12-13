//! Crisp procedural vector icons rendered via `egui::Painter`.
//! Eliminates missing Unicode glyph boxes (`□`) across Linux, Windows, and macOS.

use egui::{Color32, CornerRadius, Painter, Pos2, Rect, Stroke, Vec2};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VectorIcon {
    OrbitMark,
    Sun,
    Moon,
    Discover,
    DirectConnect,
    Favorites,
    LocalWorlds,
    Settings,
    Search,
    SidebarCollapse,
    SidebarExpand,
    Play,
    User,
    Shield,
    Globe,
    Refresh,
    Plus,
    Trash,
    Close,
    Sparkles,
    ExternalLink,
    Logout,
    Check,
}

/// Paint a crisp anti-aliased vector icon centered in `rect`.
pub fn paint_icon(painter: &Painter, rect: Rect, icon: VectorIcon, color: Color32) {
    let c = rect.center();
    let s = rect.width().min(rect.height()) * 0.5;
    let sw = (s * 0.22).clamp(1.3, 2.2);
    let stroke = Stroke::new(sw, color);

    match icon {
        VectorIcon::OrbitMark => {
            // Two offset orbital trails around a compact central body.
            let rotate = egui::emath::Rot2::from_angle(-0.53);
            painter.circle_filled(c, s * 0.4, color);
            let points = (0..=64)
                .map(|i| {
                    let a = i as f32 * std::f32::consts::TAU / 64.;
                    c + rotate * Vec2::new(a.cos(), a.sin() * 0.36) * s
                })
                .collect();
            painter.add(egui::Shape::line(points, stroke));
            painter.circle_filled(c + rotate * Vec2::new(0.68, -0.55) * s, s * 0.105, color);
        }
        VectorIcon::Sun => {
            painter.circle_stroke(c, s * 0.44, stroke);
            for i in 0..8 {
                let v = Vec2::angled(std::f32::consts::TAU * i as f32 / 8.0) * s;
                painter.line_segment([c + v * 0.7, c + v], stroke);
            }
        }
        VectorIcon::Moon => {
            let points = [
                (0.1, -0.9),
                (-0.45, -0.75),
                (-0.85, -0.18),
                (-0.78, 0.45),
                (-0.30, 0.84),
                (0.33, 0.84),
                (0.85, 0.4),
                (0.28, 0.32),
                (-0.1, -0.08),
                (-0.15, -0.52),
            ]
            .map(|(x, y)| c + Vec2::new(x, y) * s);
            painter.add(egui::Shape::closed_line(points.to_vec(), stroke));
        }
        VectorIcon::Discover => {
            // Compass circle + tilted diamond needle
            painter.circle_stroke(c, s * 0.84, stroke);
            let pts = vec![
                Pos2::new(c.x + s * 0.42, c.y - s * 0.42),
                Pos2::new(c.x + s * 0.12, c.y + s * 0.12),
                Pos2::new(c.x - s * 0.42, c.y + s * 0.42),
                Pos2::new(c.x - s * 0.12, c.y - s * 0.12),
            ];
            painter.add(egui::Shape::convex_polygon(pts, color, Stroke::NONE));
        }
        VectorIcon::DirectConnect => {
            // Sharp lightning bolt
            let p1 = Pos2::new(c.x + s * 0.12, c.y - s * 0.85);
            let p2 = Pos2::new(c.x - s * 0.52, c.y + s * 0.08);
            let p3 = Pos2::new(c.x + s * 0.02, c.y + s * 0.08);
            let p4 = Pos2::new(c.x - s * 0.14, c.y + s * 0.85);
            let p5 = Pos2::new(c.x + s * 0.52, c.y - s * 0.10);
            let p6 = Pos2::new(c.x - s * 0.02, c.y - s * 0.10);
            painter.line_segment([p1, p2], stroke);
            painter.line_segment([p2, p3], stroke);
            painter.line_segment([p3, p4], stroke);
            painter.line_segment([p4, p5], stroke);
            painter.line_segment([p5, p6], stroke);
            painter.line_segment([p6, p1], stroke);
        }
        VectorIcon::Favorites => {
            // 5-point star outline/fill
            let mut pts = Vec::with_capacity(10);
            for i in 0..10 {
                let angle = -std::f32::consts::FRAC_PI_2 + (i as f32) * std::f32::consts::PI / 5.0;
                let r = if i % 2 == 0 { s * 0.88 } else { s * 0.38 };
                pts.push(Pos2::new(c.x + angle.cos() * r, c.y + angle.sin() * r));
            }
            for i in 0..10 {
                painter.line_segment([pts[i], pts[(i + 1) % 10]], stroke);
            }
        }
        VectorIcon::LocalWorlds => {
            // Isometric server cube / hexagon with inner Y ribs
            let mut hex = Vec::with_capacity(6);
            for i in 0..6 {
                let angle = -std::f32::consts::FRAC_PI_2 + (i as f32) * std::f32::consts::FRAC_PI_3;
                hex.push(Pos2::new(
                    c.x + angle.cos() * s * 0.85,
                    c.y + angle.sin() * s * 0.85,
                ));
            }
            for i in 0..6 {
                painter.line_segment([hex[i], hex[(i + 1) % 6]], stroke);
            }
            painter.line_segment([c, hex[1]], stroke);
            painter.line_segment([c, hex[3]], stroke);
            painter.line_segment([c, hex[5]], stroke);
        }
        VectorIcon::Settings => {
            // Precision gear: inner ring + 6 radial teeth
            painter.circle_stroke(c, s * 0.42, stroke);
            for i in 0..6 {
                let a = (i as f32) * std::f32::consts::FRAC_PI_3;
                let p0 = Pos2::new(c.x + a.cos() * s * 0.56, c.y + a.sin() * s * 0.56);
                let p1 = Pos2::new(c.x + a.cos() * s * 0.88, c.y + a.sin() * s * 0.88);
                painter.line_segment([p0, p1], Stroke::new(sw * 1.2, color));
            }
        }
        VectorIcon::Search => {
            let lens_c = Pos2::new(c.x - s * 0.14, c.y - s * 0.14);
            let r = s * 0.54;
            painter.circle_stroke(lens_c, r, stroke);
            let h0 = Pos2::new(lens_c.x + r * 0.72, lens_c.y + r * 0.72);
            let h1 = Pos2::new(c.x + s * 0.82, c.y + s * 0.82);
            painter.line_segment([h0, h1], Stroke::new(sw * 1.15, color));
        }
        VectorIcon::SidebarCollapse => {
            let box_r = Rect::from_center_size(c, Vec2::splat(s * 1.65));
            painter.rect_stroke(
                box_r,
                CornerRadius::same(3),
                stroke,
                egui::StrokeKind::Inside,
            );
            let split_x = box_r.left() + box_r.width() * 0.36;
            painter.line_segment(
                [
                    Pos2::new(split_x, box_r.top() + 1.0),
                    Pos2::new(split_x, box_r.bottom() - 1.0),
                ],
                stroke,
            );
            // Left chevron
            let cx = box_r.right() - box_r.width() * 0.30;
            painter.line_segment(
                [
                    Pos2::new(cx + s * 0.16, c.y - s * 0.24),
                    Pos2::new(cx - s * 0.14, c.y),
                ],
                stroke,
            );
            painter.line_segment(
                [
                    Pos2::new(cx - s * 0.14, c.y),
                    Pos2::new(cx + s * 0.16, c.y + s * 0.24),
                ],
                stroke,
            );
        }
        VectorIcon::SidebarExpand => {
            let box_r = Rect::from_center_size(c, Vec2::splat(s * 1.65));
            painter.rect_stroke(
                box_r,
                CornerRadius::same(3),
                stroke,
                egui::StrokeKind::Inside,
            );
            let split_x = box_r.left() + box_r.width() * 0.36;
            painter.line_segment(
                [
                    Pos2::new(split_x, box_r.top() + 1.0),
                    Pos2::new(split_x, box_r.bottom() - 1.0),
                ],
                stroke,
            );
            // Right chevron
            let cx = box_r.right() - box_r.width() * 0.30;
            painter.line_segment(
                [
                    Pos2::new(cx - s * 0.14, c.y - s * 0.24),
                    Pos2::new(cx + s * 0.16, c.y),
                ],
                stroke,
            );
            painter.line_segment(
                [
                    Pos2::new(cx + s * 0.16, c.y),
                    Pos2::new(cx - s * 0.14, c.y + s * 0.24),
                ],
                stroke,
            );
        }
        VectorIcon::Play => {
            let pts = vec![
                Pos2::new(c.x - s * 0.42, c.y - s * 0.64),
                Pos2::new(c.x + s * 0.68, c.y),
                Pos2::new(c.x - s * 0.42, c.y + s * 0.64),
            ];
            painter.add(egui::Shape::convex_polygon(pts, color, Stroke::NONE));
        }
        VectorIcon::User => {
            painter.circle_stroke(Pos2::new(c.x, c.y - s * 0.32), s * 0.34, stroke);
            let sh_y = c.y + s * 0.72;
            painter.line_segment(
                [
                    Pos2::new(c.x - s * 0.68, sh_y),
                    Pos2::new(c.x - s * 0.42, c.y + s * 0.22),
                ],
                stroke,
            );
            painter.line_segment(
                [
                    Pos2::new(c.x - s * 0.42, c.y + s * 0.22),
                    Pos2::new(c.x + s * 0.42, c.y + s * 0.22),
                ],
                stroke,
            );
            painter.line_segment(
                [
                    Pos2::new(c.x + s * 0.42, c.y + s * 0.22),
                    Pos2::new(c.x + s * 0.68, sh_y),
                ],
                stroke,
            );
        }
        VectorIcon::Shield => {
            let pts = [
                Pos2::new(c.x, c.y - s * 0.85),
                Pos2::new(c.x + s * 0.70, c.y - s * 0.48),
                Pos2::new(c.x + s * 0.56, c.y + s * 0.28),
                Pos2::new(c.x, c.y + s * 0.85),
                Pos2::new(c.x - s * 0.56, c.y + s * 0.28),
                Pos2::new(c.x - s * 0.70, c.y - s * 0.48),
            ];
            for i in 0..pts.len() {
                painter.line_segment([pts[i], pts[(i + 1) % pts.len()]], stroke);
            }
        }
        VectorIcon::Globe => {
            painter.circle_stroke(c, s * 0.80, stroke);
            painter.line_segment(
                [
                    Pos2::new(c.x - s * 0.78, c.y),
                    Pos2::new(c.x + s * 0.78, c.y),
                ],
                stroke,
            );
            painter.line_segment(
                [
                    Pos2::new(c.x, c.y - s * 0.78),
                    Pos2::new(c.x, c.y + s * 0.78),
                ],
                stroke,
            );
        }
        VectorIcon::Refresh => {
            let steps = 12;
            let r = s * 0.72;
            for i in 0..steps - 2 {
                let a0 = -0.3 + (i as f32) * (std::f32::consts::TAU / steps as f32);
                let a1 = -0.3 + ((i + 1) as f32) * (std::f32::consts::TAU / steps as f32);
                painter.line_segment(
                    [
                        Pos2::new(c.x + a0.cos() * r, c.y + a0.sin() * r),
                        Pos2::new(c.x + a1.cos() * r, c.y + a1.sin() * r),
                    ],
                    stroke,
                );
            }
            let tip = Pos2::new(c.x + r * 0.95, c.y - r * 0.25);
            painter.line_segment([tip, Pos2::new(tip.x - s * 0.36, tip.y - s * 0.14)], stroke);
            painter.line_segment([tip, Pos2::new(tip.x - s * 0.08, tip.y - s * 0.40)], stroke);
        }
        VectorIcon::Plus => {
            painter.line_segment(
                [
                    Pos2::new(c.x - s * 0.65, c.y),
                    Pos2::new(c.x + s * 0.65, c.y),
                ],
                stroke,
            );
            painter.line_segment(
                [
                    Pos2::new(c.x, c.y - s * 0.65),
                    Pos2::new(c.x, c.y + s * 0.65),
                ],
                stroke,
            );
        }
        VectorIcon::Trash => {
            painter.line_segment(
                [
                    Pos2::new(c.x - s * 0.72, c.y - s * 0.42),
                    Pos2::new(c.x + s * 0.72, c.y - s * 0.42),
                ],
                stroke,
            );
            painter.line_segment(
                [
                    Pos2::new(c.x - s * 0.26, c.y - s * 0.72),
                    Pos2::new(c.x + s * 0.26, c.y - s * 0.72),
                ],
                stroke,
            );
            let body = Rect::from_min_max(
                Pos2::new(c.x - s * 0.52, c.y - s * 0.42),
                Pos2::new(c.x + s * 0.52, c.y + s * 0.76),
            );
            painter.rect_stroke(
                body,
                CornerRadius::same(2),
                stroke,
                egui::StrokeKind::Inside,
            );
        }
        VectorIcon::Close => {
            painter.line_segment(
                [
                    Pos2::new(c.x - s * 0.55, c.y - s * 0.55),
                    Pos2::new(c.x + s * 0.55, c.y + s * 0.55),
                ],
                stroke,
            );
            painter.line_segment(
                [
                    Pos2::new(c.x + s * 0.55, c.y - s * 0.55),
                    Pos2::new(c.x - s * 0.55, c.y + s * 0.55),
                ],
                stroke,
            );
        }
        VectorIcon::Sparkles => {
            // 4-point star sparkle
            let pts = [
                Pos2::new(c.x, c.y - s * 0.85),
                Pos2::new(c.x + s * 0.24, c.y - s * 0.24),
                Pos2::new(c.x + s * 0.85, c.y),
                Pos2::new(c.x + s * 0.24, c.y + s * 0.24),
                Pos2::new(c.x, c.y + s * 0.85),
                Pos2::new(c.x - s * 0.24, c.y + s * 0.24),
                Pos2::new(c.x - s * 0.85, c.y),
                Pos2::new(c.x - s * 0.24, c.y - s * 0.24),
            ];
            for i in 0..pts.len() {
                painter.line_segment([pts[i], pts[(i + 1) % pts.len()]], stroke);
            }
        }
        VectorIcon::ExternalLink => {
            let b = Rect::from_min_max(
                Pos2::new(c.x - s * 0.72, c.y - s * 0.42),
                Pos2::new(c.x + s * 0.42, c.y + s * 0.72),
            );
            painter.line_segment([b.left_top(), b.left_bottom()], stroke);
            painter.line_segment([b.left_bottom(), b.right_bottom()], stroke);
            painter.line_segment([b.left_top(), Pos2::new(c.x, b.top())], stroke);
            painter.line_segment([b.right_bottom(), Pos2::new(b.right(), c.y)], stroke);
            let tr = Pos2::new(c.x + s * 0.75, c.y - s * 0.75);
            painter.line_segment([Pos2::new(c.x - s * 0.12, c.y + s * 0.12), tr], stroke);
            painter.line_segment([tr, Pos2::new(tr.x - s * 0.50, tr.y)], stroke);
            painter.line_segment([tr, Pos2::new(tr.x, tr.y + s * 0.50)], stroke);
        }
        VectorIcon::Logout => {
            let left = c.x - s * 0.70;
            painter.line_segment(
                [
                    Pos2::new(left, c.y - s * 0.70),
                    Pos2::new(left, c.y + s * 0.70),
                ],
                stroke,
            );
            painter.line_segment(
                [
                    Pos2::new(left, c.y - s * 0.70),
                    Pos2::new(c.x, c.y - s * 0.70),
                ],
                stroke,
            );
            painter.line_segment(
                [
                    Pos2::new(left, c.y + s * 0.70),
                    Pos2::new(c.x, c.y + s * 0.70),
                ],
                stroke,
            );
            let tip = Pos2::new(c.x + s * 0.76, c.y);
            painter.line_segment([Pos2::new(c.x - s * 0.18, c.y), tip], stroke);
            painter.line_segment([tip, Pos2::new(tip.x - s * 0.36, tip.y - s * 0.36)], stroke);
            painter.line_segment([tip, Pos2::new(tip.x - s * 0.36, tip.y + s * 0.36)], stroke);
        }
        VectorIcon::Check => {
            painter.line_segment(
                [
                    Pos2::new(c.x - s * 0.62, c.y + s * 0.04),
                    Pos2::new(c.x - s * 0.14, c.y + s * 0.54),
                ],
                stroke,
            );
            painter.line_segment(
                [
                    Pos2::new(c.x - s * 0.14, c.y + s * 0.54),
                    Pos2::new(c.x + s * 0.68, c.y - s * 0.48),
                ],
                stroke,
            );
        }
    }
}

/// Allocate a square icon slot in `ui` and paint the vector icon inside it.
pub fn draw_icon(ui: &mut egui::Ui, size: f32, icon: VectorIcon, color: Color32) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(size), egui::Sense::hover());
    paint_icon(ui.painter(), rect, icon, color);
    resp
}
