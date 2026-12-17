//! Custom-painted widgets: grid tabs and group headers.

use eframe::egui::{self, Color32, FontId, Pos2, Rect, Sense, Ui, pos2, vec2};

pub const ACCENT_BLUE: Color32 = Color32::from_rgb(52, 132, 255);

/// "1 photo", "3 photos".
pub fn count_noun(count: usize, singular: &str, plural: &str) -> String {
    format!("{count} {}", if count == 1 { singular } else { plural })
}

/// A tab: label plus a count, underlined in blue when selected.
pub fn tab_button(ui: &mut Ui, label: &str, count: usize, selected: bool) -> egui::Response {
    let visuals = ui.visuals();
    let text_color = if selected {
        visuals.strong_text_color()
    } else {
        visuals.weak_text_color()
    };
    let painter = ui.painter();
    let label_galley =
        painter.layout_no_wrap(label.to_string(), FontId::proportional(15.0), text_color);
    let count_galley = painter.layout_no_wrap(
        count.to_string(),
        FontId::proportional(11.0),
        visuals.weak_text_color(),
    );
    let pad = vec2(14.0, 9.0);
    let pill_size = vec2(count_galley.size().x + 10.0, 16.0);
    let size = vec2(
        label_galley.size().x + 6.0 + pill_size.x + 2.0 * pad.x,
        label_galley.size().y + 2.0 * pad.y,
    );
    let hover_fill = visuals.widgets.hovered.weak_bg_fill;

    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    let painter = ui.painter();
    if response.hovered() && !selected {
        painter.rect_filled(rect.shrink(2.0), 6.0, hover_fill);
    }
    let text_pos = pos2(
        rect.left() + pad.x,
        rect.center().y - label_galley.size().y / 2.0,
    );
    let pill = Rect::from_min_size(
        pos2(
            text_pos.x + label_galley.size().x + 6.0,
            rect.center().y - pill_size.y / 2.0,
        ),
        pill_size,
    );
    painter.galley(text_pos, label_galley, text_color);
    painter.rect_filled(
        pill,
        pill_size.y / 2.0,
        Color32::from_gray(if selected { 70 } else { 50 }),
    );
    painter.galley(
        pill.center() - count_galley.size() / 2.0,
        count_galley,
        Color32::WHITE,
    );
    if selected {
        let line = Rect::from_min_max(
            pos2(rect.left() + 6.0, rect.bottom() - 3.0),
            pos2(rect.right() - 6.0, rect.bottom()),
        );
        painter.rect_filled(line, 1.5, ACCENT_BLUE);
    }
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// "Burst 3   5 photos" above a group's grid, vertically centred in `height`.
pub fn section_header(ui: &Ui, left_top: Pos2, height: f32, title: &str, count: usize) {
    let painter = ui.painter();
    let title_galley = painter.layout_no_wrap(
        title.to_string(),
        FontId::proportional(17.0),
        ui.visuals().strong_text_color(),
    );
    let count_galley = painter.layout_no_wrap(
        count_noun(count, "photo", "photos"),
        FontId::proportional(13.0),
        ui.visuals().weak_text_color(),
    );
    let y = left_top.y + (height - 6.0 - title_galley.size().y) / 2.0;
    let count_x = left_top.x + title_galley.size().x + 10.0;
    painter.galley(pos2(left_top.x, y), title_galley, Color32::WHITE);
    painter.galley(pos2(count_x, y + 3.0), count_galley, Color32::WHITE);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts() {
        assert_eq!(count_noun(1, "photo", "photos"), "1 photo");
        assert_eq!(count_noun(0, "burst", "bursts"), "0 bursts");
    }
}
