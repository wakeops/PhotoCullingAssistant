//! The comparison view: the selected photos side by side, zooming and panning together.

use eframe::egui::{
    self, Align, Button, Color32, Frame, Layout, Rect, RichText, Stroke, StrokeKind, Ui, UiBuilder,
    Vec2, pos2, vec2,
};

use super::cursor::Cursor;
use super::icons::CULL_RED;
use super::keys::Command;
use super::photo_view::{BACKGROUND, Pane, PhotoView};
use super::textures::Textures;
use super::tile::{chips, draw_chips};
use super::widgets::{ACCENT_BLUE, count_noun};
use crate::library::{Library, Photo};

/// More than this are too small to judge, and their full-size images take too much memory.
pub const MAX_PHOTOS: usize = 8;
/// Bytes shared by the full-size images on screen.
const MEMORY_BUDGET: usize = 1 << 30;
const CAPTION_HEIGHT: f32 = 30.0;
const GAP: f32 = 6.0;

pub struct Compare {
    view: PhotoView,
}

/// What the user did in the comparison view.
pub enum CompareEvent {
    Command(Command),
    /// Clicked: make it the current photo.
    Select(usize),
    ToggleCull(usize),
}

impl Compare {
    /// `count` is how many photos there are to share the memory.
    pub fn new(count: usize) -> Self {
        let mut view = PhotoView::default();
        view.images.set_max_bytes(MEMORY_BUDGET / count.max(1));
        Self { view }
    }

    pub fn toggle_zoom(&mut self) {
        self.view.toggle_zoom();
    }

    /// Frees the full-size images; they load again when next drawn.
    pub fn release_images(&mut self) {
        self.view.images.clear();
    }

    /// Draws `photos`, outlining the current one, and tells the cursor how many
    /// columns they're in.
    pub fn ui(
        &mut self,
        ui: &mut Ui,
        lib: &Library,
        textures: &mut Textures,
        photos: &[usize],
        cursor: &mut Cursor,
        hide_issues: bool,
    ) -> Vec<CompareEvent> {
        let ctx = ui.ctx().clone();
        let paths: Vec<_> = photos
            .iter()
            .map(|&p| lib.photos[p].path.as_path())
            .collect();
        self.view.images.keep(&ctx, &paths);
        textures.load(&ctx, lib, photos);

        let mut events = Vec::new();
        egui::Panel::top("compare_bar").show(ui, |ui| {
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                let back = ui.button("Back").on_hover_text("Back to the grid (Esc)");
                if back.clicked() {
                    events.push(CompareEvent::Command(Command::Close));
                }
                let count = count_noun(photos.len(), "photo", "photos");
                ui.label(RichText::new(format!("Comparing {count}")).strong());
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let (label, hint) = self.view.zoom_button();
                    if ui.button(label).on_hover_text(hint).clicked() {
                        events.push(CompareEvent::Command(Command::ToggleZoom));
                    }
                });
            });
            ui.add_space(4.0);
        });
        let frame = Frame::new().fill(BACKGROUND);
        egui::CentralPanel::default().frame(frame).show(ui, |ui| {
            let area = ui.max_rect().shrink(GAP);
            let shapes: Vec<f32> = photos.iter().map(|&p| shape(&lib.photos[p])).collect();
            cursor.cols = best_columns(area.size(), &shapes);
            let cells = cells(area, photos.len(), cursor.cols);

            let mut panes = Vec::with_capacity(photos.len());
            for (&index, cell) in photos.iter().zip(&cells) {
                let photo = &lib.photos[index];
                let (caption, image) = cell.split_top_bottom_at_y(cell.top() + CAPTION_HEIGHT);
                if caption_ui(ui, caption, index, photo) {
                    events.push(CompareEvent::ToggleCull(index));
                }
                panes.push(Pane {
                    area: image,
                    photo,
                    thumb: textures.get(&photo.name).texture(),
                });
            }
            if let Some(n) = self.view.ui(ui, &panes) {
                events.push(CompareEvent::Select(photos[n]));
            }
            for ((&index, cell), pane) in photos.iter().zip(&cells).zip(&panes) {
                if !hide_issues {
                    let painter = ui.painter().with_clip_rect(pane.area);
                    let at = pane.area.min + vec2(8.0, 8.0);
                    let width = pane.area.width() - 16.0;
                    draw_chips(&painter, &chips(pane.photo), at, width, &|c| c);
                }
                if cursor.photo == Some(index) {
                    let stroke = Stroke::new(2.0, ACCENT_BLUE);
                    let rect = cell.expand(1.0);
                    ui.painter()
                        .rect_stroke(rect, 2.0, stroke, StrokeKind::Outside);
                }
            }
        });
        events
    }
}

/// Name, score and cull button above a photo. Returns whether the button was clicked.
fn caption_ui(ui: &mut Ui, rect: Rect, index: usize, photo: &Photo) -> bool {
    ui.painter().rect_filled(rect, 0.0, Color32::from_gray(38));
    let builder = UiBuilder::new()
        .id_salt(("compare_caption", index))
        .max_rect(rect.shrink2(vec2(8.0, 3.0)))
        .layout(Layout::right_to_left(Align::Center));
    ui.scope_builder(builder, |ui| {
        let (label, hint) = if photo.culled {
            ("Restore", "Un-cull")
        } else {
            ("Cull", "Mark for culling")
        };
        let clicked = ui.add(Button::new(label)).on_hover_text(hint).clicked();
        if photo.culled {
            ui.label(RichText::new("Culled").color(CULL_RED).strong());
        }
        if let Some(score) = photo.quality.and_then(|q| q.score) {
            ui.label(RichText::new(format!("{score:.0}")).weak())
                .on_hover_text("Quality score out of 100");
        }
        ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
            ui.add(egui::Label::new(RichText::new(&photo.name).strong()).truncate());
        });
        clicked
    })
    .inner
}

/// Width over height.
fn shape(photo: &Photo) -> f32 {
    if photo.width > 0 && photo.height > 0 {
        photo.width as f32 / photo.height as f32
    } else {
        1.5
    }
}

fn cell_size(area: Vec2, count: usize, cols: usize) -> Vec2 {
    let rows = count.div_ceil(cols);
    let gaps = vec2((cols - 1) as f32, rows.saturating_sub(1) as f32) * GAP;
    (area - gaps) / vec2(cols as f32, rows.max(1) as f32)
}

/// The number of columns that shows photos of these shapes largest.
fn best_columns(area: Vec2, shapes: &[f32]) -> usize {
    let shown = |cols: usize| -> f32 {
        let cell = cell_size(area, shapes.len(), cols);
        let height = (cell.y - CAPTION_HEIGHT).max(1.0);
        shapes
            .iter()
            .map(|shape| {
                let width = cell.x.min(height * shape);
                width * width / shape
            })
            .sum()
    };
    (1..=shapes.len())
        .max_by(|&a, &b| shown(a).total_cmp(&shown(b)))
        .unwrap_or(1)
}

/// Where each photo goes, left to right and then down.
fn cells(area: Rect, count: usize, cols: usize) -> Vec<Rect> {
    let size = cell_size(area.size(), count, cols);
    (0..count)
        .map(|n| {
            let at = vec2((n % cols) as f32, (n / cols) as f32) * (size + Vec2::splat(GAP));
            Rect::from_min_size(pos2(area.left(), area.top()) + at, size)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn columns_suit_the_window_and_the_photos() {
        let wide = vec2(1600.0, 900.0);
        assert_eq!(best_columns(wide, &[1.5; 1]), 1);
        assert_eq!(best_columns(wide, &[1.5; 2]), 2);
        assert_eq!(best_columns(wide, &[1.5; 4]), 2);
        assert_eq!(
            best_columns(wide, &[0.67; 4]),
            4,
            "portraits go side by side"
        );
        assert_eq!(best_columns(vec2(600.0, 1200.0), &[1.5; 2]), 1);
        assert_eq!(best_columns(wide, &[]), 1);
    }

    #[test]
    fn cells_fill_the_area() {
        let area = Rect::from_min_size(pos2(10.0, 20.0), vec2(1006.0, 506.0));
        let cells = cells(area, 3, 2);
        assert_eq!(cells[0], Rect::from_min_size(area.min, vec2(500.0, 250.0)));
        assert_eq!(cells[1].right_top(), area.right_top());
        assert_eq!(cells[2].left_bottom(), area.left_bottom());
    }
}
