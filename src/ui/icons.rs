//! Icons painted with egui shapes, so they look the same everywhere without an icon font.

use std::f32::consts::{PI, TAU};

use eframe::egui::{
    self, Color32, Painter, Pos2, Rect, Response, Sense, Shape, Stroke, Ui, Vec2, pos2, vec2,
};

use super::widgets::ACCENT_BLUE;

pub const CULL_RED: Color32 = Color32::from_rgb(220, 53, 53);
pub const UNDO_BG: Color32 = Color32::from_rgb(70, 76, 88);

/// A square, frameless button that paints its icon with `paint(painter, rect, color)`.
pub fn icon_button(
    ui: &mut Ui,
    size: f32,
    tooltip: &str,
    paint: impl FnOnce(&Painter, Rect, Color32),
) -> Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(size), Sense::click());
    if ui.is_rect_visible(rect) {
        let visuals = ui.style().interact(&response);
        if response.hovered() || response.is_pointer_button_down_on() {
            ui.painter().rect_filled(rect, 6.0, visuals.weak_bg_fill);
        }
        paint(
            ui.painter(),
            rect.shrink(size * 0.2),
            visuals.fg_stroke.color,
        );
    }
    response.on_hover_text(tooltip)
}

/// An eye; `slashed` adds a diagonal stroke to show something is hidden.
pub fn eye(painter: &Painter, rect: Rect, color: Color32, slashed: bool) {
    let c = rect.center();
    let (hw, hh) = (rect.width() / 2.0, rect.height() * 0.34);
    let stroke = Stroke::new(1.6, color);
    let n = 24;
    let mut pts = Vec::with_capacity(2 * n);
    for i in 0..=n {
        let t = -1.0 + 2.0 * i as f32 / n as f32;
        pts.push(pos2(c.x + t * hw, c.y - hh * (1.0 - t * t)));
    }
    for i in 1..n {
        let t = 1.0 - 2.0 * i as f32 / n as f32;
        pts.push(pos2(c.x + t * hw, c.y + hh * (1.0 - t * t)));
    }
    painter.add(Shape::closed_line(pts, stroke));
    painter.circle_filled(c, rect.height() * 0.17, color);
    if slashed {
        let a = rect.left_top() + vec2(rect.width() * 0.1, rect.height() * 0.05);
        let b = rect.right_bottom() - vec2(rect.width() * 0.1, rect.height() * 0.05);
        // A gap in the background colour first makes the slash read cleanly over the eye.
        painter.line_segment(
            [a, b],
            Stroke::new(4.0, painter.ctx().global_style().visuals.panel_fill),
        );
        painter.line_segment([a, b], Stroke::new(1.8, color));
    }
}

/// Three dots in a row.
pub fn more(painter: &Painter, rect: Rect, color: Color32) {
    let c = rect.center();
    let step = rect.width() * 0.32;
    for dx in [-step, 0.0, step] {
        painter.circle_filled(c + vec2(dx, 0.0), rect.width() * 0.085, color);
    }
}

pub fn hamburger(painter: &Painter, rect: Rect, color: Color32) {
    let stroke = Stroke::new(2.0, color);
    for f in [0.2, 0.5, 0.8] {
        let y = rect.top() + rect.height() * f;
        painter.line_segment([pos2(rect.left(), y), pos2(rect.right(), y)], stroke);
    }
}

/// The red "cull" badge: a white × on a red disc.
pub fn cull_badge(painter: &Painter, center: Pos2, radius: f32, hovered: bool) {
    let fill = if hovered {
        CULL_RED.gamma_multiply(1.15)
    } else {
        CULL_RED
    };
    painter.circle(
        center,
        radius,
        fill,
        Stroke::new(1.0, Color32::from_black_alpha(90)),
    );
    let r = radius * 0.42;
    let stroke = Stroke::new(2.0, Color32::WHITE);
    painter.line_segment([center + vec2(-r, -r), center + vec2(r, r)], stroke);
    painter.line_segment([center + vec2(-r, r), center + vec2(r, -r)], stroke);
}

/// The "selected" badge: a white tick on a blue disc.
pub fn selected_badge(painter: &Painter, center: Pos2, radius: f32) {
    let edge = Stroke::new(1.5, Color32::WHITE);
    painter.circle(center, radius, ACCENT_BLUE, edge);
    let tick = [vec2(-0.42, 0.02), vec2(-0.1, 0.34), vec2(0.44, -0.3)];
    let points = tick.map(|v| center + v * radius).to_vec();
    painter.add(Shape::line(points, Stroke::new(2.0, Color32::WHITE)));
}

/// The "restore" badge: a white counter-clockwise arrow on a grey disc.
pub fn undo_badge(painter: &Painter, center: Pos2, radius: f32, hovered: bool) {
    let fill = if hovered {
        Color32::from_rgb(95, 102, 118)
    } else {
        UNDO_BG
    };
    painter.circle(
        center,
        radius,
        fill,
        Stroke::new(1.0, Color32::from_black_alpha(90)),
    );
    let r = radius * 0.48;
    let (start, end) = (PI * 1.15, PI * 1.15 + TAU * 0.75);
    let n = 20;
    let pts: Vec<Pos2> = (0..=n)
        .map(|i| {
            let a = start + (end - start) * i as f32 / n as f32;
            center + vec2(a.cos(), a.sin()) * r
        })
        .collect();
    painter.add(Shape::line(pts, Stroke::new(2.0, Color32::WHITE)));
    // Arrow head at the start of the arc, pointing back along it (counter-clockwise).
    let tip_base = center + vec2(start.cos(), start.sin()) * r;
    let dir = vec2(start.sin(), -start.cos()); // tangent, counter-clockwise
    let normal = vec2(-dir.y, dir.x);
    let head = radius * 0.32;
    painter.add(Shape::convex_polygon(
        vec![
            tip_base + dir * head,
            tip_base - dir * head * 0.2 + normal * head * 0.75,
            tip_base - dir * head * 0.2 - normal * head * 0.75,
        ],
        Color32::WHITE,
        Stroke::NONE,
    ));
}

/// Window icon: a blue rounded square with three photos, the first white and two gray.
pub fn window_icon() -> egui::IconData {
    const S: u32 = 64;
    let mut rgba = vec![0u8; (S * S * 4) as usize];
    let blue = [52u8, 132, 255, 255];
    for y in 0..S {
        for x in 0..S {
            let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5);
            // Rounded square mask.
            let r = 12.0;
            let dx = (fx - fx.clamp(r, S as f32 - r)).abs();
            let dy = (fy - fy.clamp(r, S as f32 - r)).abs();
            if dx * dx + dy * dy > r * r {
                continue;
            }
            let mut px = blue;
            let in_frame =
                |x0: f32, y0: f32, x1: f32, y1: f32| fx >= x0 && fx <= x1 && fy >= y0 && fy <= y1;
            // Three "photos": the first white, the other two gray.
            let white = [255, 255, 255, 255];
            let gray = [184, 190, 200, 255];
            for (x0, y0, color) in [(12.0, 16.0, white), (26.0, 22.0, gray), (40.0, 28.0, gray)] {
                if in_frame(x0, y0, x0 + 13.0, y0 + 20.0) {
                    px = color;
                }
            }
            let i = ((y * S + x) * 4) as usize;
            rgba[i..i + 4].copy_from_slice(&px);
        }
    }
    egui::IconData {
        rgba,
        width: S,
        height: S,
    }
}
