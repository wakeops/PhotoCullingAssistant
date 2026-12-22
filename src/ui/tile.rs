//! One photo in the grid: thumbnail, name, issue chips and the cull/restore button.

use eframe::egui::{
    self, Align2, Color32, FontId, Id, Painter, Pos2, Rect, RichText, Sense, Stroke, StrokeKind,
    Ui, Vec2, pos2, vec2,
};

use super::ViewOptions;
use super::icons;
use super::textures::Thumb;
use super::widgets::ACCENT_BLUE;
use crate::decode::format_capture_time;
use crate::library::Photo;

const PAD: f32 = 8.0;
/// Height of the image area relative to its width.
const IMAGE_ASPECT: f32 = 0.75;
const NAME_HEIGHT: f32 = 18.0;
const CHIP_HEIGHT: f32 = 17.0;
const CHIP_ROW_STEP: f32 = CHIP_HEIGHT + 3.0;
const CHIP_ROWS: usize = 2;
const CULLED_OPACITY: f32 = 0.3;
const CULL_BUTTON_RADIUS: f32 = 11.0;

/// The size of a tile `width` wide with the given parts shown.
pub fn cell_size(width: f32, view: &ViewOptions) -> Vec2 {
    let mut height = PAD + (width - 2.0 * PAD) * IMAGE_ASPECT + PAD;
    if !view.hide_names {
        height += NAME_HEIGHT;
    }
    if !view.hide_issues {
        height += CHIP_ROWS as f32 * CHIP_ROW_STEP + 2.0;
    }
    vec2(width, height)
}

/// What the user did to a tile.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TileEvent {
    ToggleCull,
    /// Clicked: make it the current photo.
    Select,
    /// Ctrl+clicked (Cmd on macOS): select or deselect it.
    ToggleSelected,
    /// Shift+clicked: select from the current photo to this one.
    SelectRange,
    /// Double-clicked: show it large.
    Open,
}

/// How a tile stands out from the others.
#[derive(Clone, Copy, Debug)]
pub struct Marks {
    /// The current photo, which gets an outline.
    pub current: bool,
    /// Selected, which tints the tile and gives it a tick.
    pub selected: bool,
}

/// Draws one tile. `id_salt` keeps ids unique when the
/// same photo appears in several views.
pub fn tile_ui(
    ui: &mut Ui,
    rect: Rect,
    photo: &Photo,
    thumb: Thumb<'_>,
    view: &ViewOptions,
    marks: Marks,
    id_salt: impl std::hash::Hash + std::fmt::Debug + Copy,
) -> Option<TileEvent> {
    let id = |part: &str| Id::unique((part, id_salt, &photo.name));
    let painter = ui.painter().clone();
    // `contains_pointer` rather than `hovered`: the image and button on top of the tile
    // shouldn't make it count as not hovered.
    // Not `Sense::click()`, which would also put every tile in the Tab key's focus order.
    let tile = ui.interact(rect, id("tile"), Sense::CLICK);
    let hovered = tile.contains_pointer();
    let fill = match (marks.selected, hovered) {
        (true, true) => Color32::from_rgb(44, 66, 104),
        (true, false) => Color32::from_rgb(34, 54, 90),
        (false, true) => Color32::from_gray(50),
        (false, false) => Color32::from_gray(38),
    };
    painter.rect_filled(rect, 8.0, fill);
    if marks.current {
        let stroke = Stroke::new(2.5, ACCENT_BLUE);
        painter.rect_stroke(rect, 8.0, stroke, StrokeKind::Outside);
    }

    let fade = |c: Color32| {
        if photo.culled {
            c.gamma_multiply(CULLED_OPACITY)
        } else {
            c
        }
    };
    let inner_width = rect.width() - 2.0 * PAD;
    let img_box = Rect::from_min_size(
        rect.min + vec2(PAD, PAD),
        vec2(inner_width, inner_width * IMAGE_ASPECT),
    );
    let img_rect = match thumb {
        Thumb::Ready(tex) => {
            let size = tex.resolution_vec2();
            let scale = (img_box.width() / size.x).min(img_box.height() / size.y);
            let r = Rect::from_center_size(img_box.center(), size * scale);
            let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
            painter.image(tex.id(), r, uv, fade(Color32::WHITE));
            r
        }
        Thumb::Broken => placeholder(&painter, img_box, "Thumbnail unavailable", &fade),
        Thumb::Pending if photo.error.is_some() => {
            placeholder(&painter, img_box, "No preview", &fade)
        }
        Thumb::Pending => placeholder(&painter, img_box, "Loading…", &fade),
    };
    ui.interact(img_box, id("img"), Sense::hover())
        .on_hover_ui(|ui| photo_tooltip(ui, photo));

    let mut y = img_box.bottom() + 4.0;
    if !view.hide_names {
        let mut job = egui::text::LayoutJob::simple_singleline(
            photo.name.clone(),
            FontId::proportional(13.0),
            fade(Color32::from_gray(210)),
        );
        job.wrap = egui::text::TextWrapping::truncate_at_width(img_box.width());
        painter.galley(
            pos2(img_box.left(), y),
            painter.layout_job(job),
            Color32::WHITE,
        );
        y += NAME_HEIGHT;
    }
    if !view.hide_issues {
        draw_chips(
            &painter,
            &chips(photo),
            pos2(img_box.left(), y + 2.0),
            img_box.width(),
            &fade,
        );
    }

    // Cull / restore button in the image's top-right corner, at full opacity, shown only while
    // the pointer is over the tile.
    if marks.selected {
        let radius = CULL_BUTTON_RADIUS;
        let center = img_rect.min + Vec2::splat(radius + 5.0);
        icons::selected_badge(&painter, center, radius);
    }
    let modifiers = ui.input(|i| i.modifiers);
    let event = tile.clicked().then(|| {
        if modifiers.command {
            TileEvent::ToggleSelected
        } else if modifiers.shift {
            TileEvent::SelectRange
        } else if tile.double_clicked() {
            TileEvent::Open
        } else {
            TileEvent::Select
        }
    });
    if !hovered {
        return event;
    }
    let radius = CULL_BUTTON_RADIUS;
    let center = pos2(
        img_rect.right() - radius - 5.0,
        img_rect.top() + radius + 5.0,
    );
    let button = ui.interact(
        Rect::from_center_size(center, Vec2::splat(2.0 * radius + 4.0)),
        id("cull"),
        Sense::click(),
    );
    let (badge, hint): (fn(&Painter, Pos2, f32, bool), _) = if photo.culled {
        (icons::undo_badge, "Restore (un-cull)")
    } else {
        (icons::cull_badge, "Mark for culling")
    };
    badge(&painter, center, radius, button.hovered());
    if button.on_hover_text(hint).clicked() {
        Some(TileEvent::ToggleCull)
    } else {
        event
    }
}

fn placeholder(
    painter: &Painter,
    rect: Rect,
    text: &str,
    fade: &dyn Fn(Color32) -> Color32,
) -> Rect {
    painter.rect_filled(rect, 4.0, Color32::from_gray(28));
    painter.text(
        rect.center(),
        Align2::CENTER_CENTER,
        text,
        FontId::proportional(12.0),
        fade(Color32::from_gray(140)),
    );
    rect
}

/// Labels and colours of the chips under a photo.
pub fn chips(photo: &Photo) -> Vec<(&'static str, Color32)> {
    let unreadable = photo
        .error
        .is_some()
        .then_some(("Unreadable", Color32::from_gray(95)));
    let issues = photo.issues.iter().map(|i| {
        let [r, g, b] = i.color();
        (i.label(), Color32::from_rgb(r, g, b))
    });
    unreadable.into_iter().chain(issues).collect()
}

/// Lays chips out left to right over at most `CHIP_ROWS` rows, ending with "+N" when they
/// don't all fit.
pub fn draw_chips(
    painter: &Painter,
    chips: &[(&str, Color32)],
    origin: Pos2,
    width: f32,
    fade: &dyn Fn(Color32) -> Color32,
) {
    let font = FontId::proportional(11.0);
    let right = origin.x + width;
    let (mut x, mut row) = (origin.x, 0usize);
    for (n, (label, color)) in chips.iter().enumerate() {
        let galley = painter.layout_no_wrap(label.to_string(), font.clone(), fade(Color32::WHITE));
        let w = galley.size().x + 10.0;
        if x + w > right && x > origin.x {
            row += 1;
            x = origin.x;
        }
        if row >= CHIP_ROWS {
            break;
        }
        let y = origin.y + row as f32 * CHIP_ROW_STEP;
        // Not enough room on the last row for this chip and a "+N" after it.
        let remaining = chips.len() - n - 1;
        if row == CHIP_ROWS - 1 && remaining > 0 && x + w + 30.0 > right {
            let more = painter.layout_no_wrap(
                format!("+{}", remaining + 1),
                font.clone(),
                fade(Color32::from_gray(200)),
            );
            painter.galley(pos2(x + 2.0, y + 2.0), more, Color32::WHITE);
            break;
        }
        let r = Rect::from_min_size(pos2(x, y), vec2(w, CHIP_HEIGHT));
        painter.rect_filled(r, 4.0, fade(*color));
        painter.galley(
            pos2(r.left() + 5.0, r.center().y - galley.size().y / 2.0),
            galley,
            Color32::WHITE,
        );
        x += w + 4.0;
    }
}

fn photo_tooltip(ui: &mut Ui, photo: &Photo) {
    ui.label(RichText::new(&photo.name).strong());
    if let Some(t) = photo.capture_time {
        ui.label(format!("Taken {}", format_capture_time(t)));
    }
    if photo.width > 0 {
        ui.label(format!("Preview {} × {}", photo.width, photo.height));
    }
    let groups: Vec<String> = [
        photo.burst.map(|b| format!("Burst {b}")),
        photo.similar.map(|s| format!("Similar {s}")),
    ]
    .into_iter()
    .flatten()
    .collect();
    if !groups.is_empty() {
        ui.label(groups.join(" · "));
    }
    if let Some(e) = &photo.error {
        ui.colored_label(ui.visuals().error_fg_color, e);
    }
    if let Some(score) = photo.quality.and_then(|q| q.score) {
        ui.label(format!("Quality score {score:.0} / 100"));
    }
    if let Some(m) = &photo.metrics {
        ui.separator();
        ui.label(RichText::new(m.describe()).small());
    }
}
