//! The loupe: one photo filling the window, with zooming and panning.
//!
//! The zoom and the point it's centred on stay the same from photo to photo, so the same spot
//! can be compared across a burst.

use eframe::egui::{
    self, Align, Button, Color32, CursorIcon, Frame, Id, Layout, Rect, RichText, Sense, Stroke, Ui,
    Vec2, pos2, vec2,
};

use super::cursor::{after, before, find};
use super::full_images::{Full, FullImages};
use super::grid::Section;
use super::icons::CULL_RED;
use super::keys::{Command, Move};
use super::textures::{Textures, Thumb};
use super::tile::{chips, draw_chips};
use crate::library::{Library, Photo};

const BACKGROUND: Color32 = Color32::from_gray(18);
/// Screen pixels per image pixel when zoomed in as far as possible.
const MAX_SCALE: f32 = 8.0;
/// Scroll distance that zooms by a factor of e.
const SCROLL_PER_E: f32 = 250.0;

#[derive(Default)]
pub struct Loupe {
    zoom: Zoom,
    images: FullImages,
    /// Size of the last full-size image shown. Usually the next one's too, which lets its
    /// thumbnail stand in at the same zoom until it has loaded.
    last_size: Option<Vec2>,
}

struct Zoom {
    /// Screen pixels per image pixel, or `None` to fit the photo in the window.
    scale: Option<f32>,
    /// The point of the photo in the middle of the window when zoomed, from 0 to 1.
    center: Vec2,
    /// Switch between fitting the photo and 100% at the next frame.
    toggle: bool,
}

impl Default for Zoom {
    fn default() -> Self {
        Self {
            scale: None,
            center: Vec2::splat(0.5),
            toggle: false,
        }
    }
}

impl Loupe {
    /// Switches between fitting the photo and 100% the next time it's drawn.
    pub fn toggle_zoom(&mut self) {
        self.zoom.toggle = true;
    }

    /// Draws the photo at index `current`. Returns the commands whose buttons were clicked.
    pub fn ui(
        &mut self,
        ui: &mut Ui,
        lib: &Library,
        textures: &mut Textures,
        sections: &[Section],
        current: usize,
        hide_issues: bool,
    ) -> Vec<Command> {
        let ctx = ui.ctx().clone();
        let photo = &lib.photos[current];
        let place = find(sections, current);
        let near = [
            place.and_then(|at| after(sections, at)),
            place.and_then(|at| before(sections, at)),
        ];
        let near: Vec<_> = near
            .iter()
            .flatten()
            .map(|&i| lib.photos[i].path.as_path())
            .collect();
        self.images.update(&ctx, &photo.path, &near);
        textures.load(&ctx, lib, &[current]);

        let mut commands = Vec::new();
        egui::Panel::top("loupe_bar").show(ui, |ui| {
            ui.add_space(4.0);
            // `horizontal` keeps the bar one line high.
            ui.horizontal(|ui| {
                self.bar_ui(ui, photo, &position(sections, current), &mut commands);
            });
            ui.add_space(4.0);
        });
        egui::Panel::bottom("loupe_info").show(ui, |ui| {
            info_ui(ui, photo, hide_issues);
        });
        egui::CentralPanel::default()
            .frame(Frame::new().fill(BACKGROUND))
            .show(ui, |ui| self.image_ui(ui, photo, textures.get(&photo.name)));
        commands
    }

    fn bar_ui(&self, ui: &mut Ui, photo: &Photo, position: &str, commands: &mut Vec<Command>) {
        let mut button = |ui: &mut Ui, button: Button<'_>, hint: &str, command| {
            if ui.add(button).on_hover_text(hint).clicked() {
                commands.push(command);
            }
        };
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if photo.culled {
                button(ui, Button::new("Restore"), "Un-cull (U)", Command::Restore);
            } else {
                let hint = "Cull and go to the next photo (X)";
                button(ui, Button::new("Cull"), hint, Command::Cull);
            }
            let (label, hint) = match self.zoom.scale {
                None => ("100%", "Zoom in (Z, or click the photo)"),
                Some(_) => ("Fit", "Show the whole photo (Z, or click it)"),
            };
            button(ui, Button::new(label), hint, Command::ToggleZoom);
            let next = Command::Move(Move::Next);
            button(ui, Button::new("Next"), "Next photo (right arrow)", next);
            let previous = Command::Move(Move::Previous);
            button(
                ui,
                Button::new("Previous"),
                "Previous photo (left arrow)",
                previous,
            );
            if photo.culled {
                ui.label(RichText::new("Culled").color(CULL_RED).strong());
            }
            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                let hint = "Back to the grid (Esc)";
                button(ui, Button::new("Back"), hint, Command::CloseLoupe);
                ui.label(RichText::new(&photo.name).strong());
                ui.add(egui::Label::new(RichText::new(position).weak()).truncate());
            });
        });
    }

    fn image_ui(&mut self, ui: &mut Ui, photo: &Photo, thumb: Thumb<'_>) {
        let area = ui.max_rect();
        let response = ui.interact(area, Id::unique("loupe_image"), Sense::CLICK | Sense::DRAG);
        let painter = ui.painter().with_clip_rect(area);
        let message = |text: &str| {
            let font = egui::FontId::proportional(14.0);
            let color = Color32::from_gray(190);
            let galley = painter.layout(text.to_string(), font, color, area.width() - 32.0);
            let offset = vec2(galley.size().x / 2.0, galley.size().y + 12.0);
            painter.galley(area.center_bottom() - offset, galley, color);
        };

        let full = self.images.get(&photo.path);
        let thumb = match thumb {
            Thumb::Ready(texture) => Some(texture),
            Thumb::Broken | Thumb::Pending => None,
        };
        // The texture to draw, the image size it stands for, and whether that size is known.
        let (texture, size, known) = match (&full, thumb) {
            (Full::Ready(full), _) => {
                self.last_size = Some(full.size);
                (&full.texture, full.size, true)
            }
            (_, Some(thumb)) => {
                let own = thumb.resolution_vec2();
                match self.last_size.filter(|&last| same_shape(last, own)) {
                    Some(last) if matches!(full, Full::Loading) => (thumb, last, true),
                    _ => (thumb, own, false),
                }
            }
            (Full::Failed(e), None) => {
                message(&format!("Couldn't show this photo: {e}"));
                self.zoom.toggle = false;
                return;
            }
            (Full::Loading, None) => {
                message("Loading…");
                return;
            }
        };
        let view = View {
            area,
            size,
            pixels_per_point: ui.ctx().pixels_per_point(),
        };

        if known {
            self.zoom.interact(ui, &response, &view);
        } else if std::mem::take(&mut self.zoom.toggle) {
            // Applies once the full-size image has loaded.
            self.zoom.scale = self.zoom.scale.is_none().then_some(1.0);
        }
        // A bare thumbnail has no meaningful 100%, so it's always shown whole.
        let zoom = self.zoom.scale.filter(|_| known);
        let rect = view.image_rect(view.scale(zoom), self.zoom.center);
        let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
        painter.image(texture.id(), rect, uv, Color32::WHITE);
        if photo.culled {
            let stroke = Stroke::new(3.0, CULL_RED);
            painter.rect_stroke(area, 0.0, stroke, egui::StrokeKind::Inside);
        }
        match full {
            Full::Ready(_) => {
                let percent = view.scale(zoom) * 100.0;
                let text = format!("{percent:.0}% of {} × {}", size.x, size.y);
                response.on_hover_cursor(match self.zoom.scale {
                    None => CursorIcon::ZoomIn,
                    Some(_) => CursorIcon::Grab,
                });
                corner_label(&painter, area, &text);
            }
            Full::Loading => corner_label(&painter, area, "Loading full size…"),
            Full::Failed(e) => message(&format!("Only the thumbnail is available: {e}")),
        }
    }
}

impl Zoom {
    /// Clicking zooms in or out, dragging pans, and scrolling or pinching zooms.
    fn interact(&mut self, ui: &Ui, response: &egui::Response, view: &View) {
        let scale = view.scale(self.scale);
        let clicked = response.clicked().then(|| response.interact_pointer_pos());
        if std::mem::take(&mut self.toggle) || clicked.is_some() {
            if self.scale.is_some() {
                self.scale = None;
                return;
            }
            let detail = view.detail_scale();
            // Z returns to the spot that was last looked at; a click goes to where it was.
            if let Some(pos) = clicked.flatten() {
                self.center = view.zoom_about(pos, scale, detail, self.center);
            }
            self.scale = Some(detail);
            return;
        }
        if self.scale.is_some() && response.dragged() {
            let shown = view.shown_size(scale);
            self.center = view.clamp_center(scale, self.center - response.drag_delta() / shown);
        }
        if response.contains_pointer()
            && let Some(pos) = ui.input(|i| i.pointer.hover_pos())
        {
            let factor =
                ui.input(|i| i.zoom_delta() * (i.smooth_scroll_delta().y / SCROLL_PER_E).exp());
            if factor != 1.0 {
                let new = (scale * factor).min(view.max_scale());
                if new <= view.fit_scale() {
                    self.scale = None;
                } else {
                    self.center = view.zoom_about(pos, scale, new, self.center);
                    self.scale = Some(new);
                }
            }
        }
    }
}

/// How a photo of `size` pixels maps to the screen. Scales are in screen pixels per image
/// pixel, so 1.0 is 100% on any display.
struct View {
    area: Rect,
    size: Vec2,
    pixels_per_point: f32,
}

impl View {
    fn fit_scale(&self) -> f32 {
        let fit = self.area.size() * self.pixels_per_point / self.size;
        fit.x.min(fit.y)
    }

    fn max_scale(&self) -> f32 {
        MAX_SCALE.max(self.fit_scale() * 2.0)
    }

    /// 100%, or twice the fitted size for a photo too small for 100% to show more.
    fn detail_scale(&self) -> f32 {
        if self.fit_scale() < 0.95 {
            1.0
        } else {
            self.fit_scale() * 2.0
        }
    }

    fn scale(&self, zoom: Option<f32>) -> f32 {
        let fit = self.fit_scale();
        zoom.map_or(fit, |z| z.clamp(fit, self.max_scale()))
    }

    /// The whole photo's size on screen, in points.
    fn shown_size(&self, scale: f32) -> Vec2 {
        self.size * scale / self.pixels_per_point
    }

    /// Keeps the photo's edges from coming inside the window where it's larger than that, and
    /// centres it where it's smaller.
    fn clamp_center(&self, scale: f32, center: Vec2) -> Vec2 {
        let half = self.area.size() / self.shown_size(scale) / 2.0;
        let axis = |c: f32, half: f32| {
            if half >= 0.5 {
                0.5
            } else {
                c.clamp(half, 1.0 - half)
            }
        };
        vec2(axis(center.x, half.x), axis(center.y, half.y))
    }

    fn image_rect(&self, scale: f32, center: Vec2) -> Rect {
        let shown = self.shown_size(scale);
        let min = self.area.center() - self.clamp_center(scale, center) * shown;
        Rect::from_min_size(min, shown)
    }

    /// The centre that keeps what's under `pos` in place when going from scale `old` to `new`.
    fn zoom_about(&self, pos: egui::Pos2, old: f32, new: f32, center: Vec2) -> Vec2 {
        let rect = self.image_rect(old, center);
        let point = (pos - rect.min) / rect.size();
        let center = point - (pos - self.area.center()) / self.shown_size(new);
        self.clamp_center(new, center)
    }
}

/// Whether two sizes have the same proportions, give or take rounding.
fn same_shape(a: Vec2, b: Vec2) -> bool {
    let ratio = (a.x / a.y) / (b.x / b.y);
    (0.98..1.02).contains(&ratio)
}

/// "12 of 340", or "Burst 3 · 2 of 5" in a grouped tab.
fn position(sections: &[Section], current: usize) -> String {
    let Some(at) = find(sections, current) else {
        return String::new();
    };
    let section = &sections[at.section];
    let place = format!("{} of {}", at.item + 1, section.items.len());
    match &section.title {
        Some(title) => format!("{title} · {place}"),
        None => place,
    }
}

/// Issue labels and measurements along the bottom.
fn info_ui(ui: &mut Ui, photo: &Photo, hide_issues: bool) {
    ui.horizontal(|ui| {
        ui.set_min_height(22.0);
        if let Some(score) = photo.quality.and_then(|q| q.score) {
            ui.label(RichText::new(format!("Quality score {score:.0} / 100")).weak());
        }
        if !hide_issues {
            let rect = ui.available_rect_before_wrap();
            let origin = pos2(rect.left() + 4.0, rect.top() + 2.0);
            draw_chips(ui.painter(), &chips(photo), origin, rect.width(), &|c| c);
        }
    });
}

fn corner_label(painter: &egui::Painter, area: Rect, text: &str) {
    let font = egui::FontId::proportional(12.0);
    let galley = painter.layout_no_wrap(text.to_string(), font, Color32::from_gray(220));
    let min = area.right_bottom() - galley.size() - vec2(16.0, 12.0);
    let rect = Rect::from_min_size(min, galley.size()).expand2(vec2(6.0, 3.0));
    painter.rect_filled(rect, 4.0, Color32::from_black_alpha(150));
    painter.galley(min, galley, Color32::WHITE);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn view(pixels_per_point: f32) -> View {
        View {
            area: Rect::from_min_size(pos2(0.0, 100.0), vec2(1000.0, 500.0)),
            size: vec2(6000.0, 4000.0),
            pixels_per_point,
        }
    }

    #[test]
    fn fits_and_shows_100_percent_in_screen_pixels() {
        let v = view(2.0);
        assert_eq!(v.scale(None), 0.25);
        let fit = v.image_rect(0.25, vec2(0.1, 0.9));
        assert_eq!(fit.size(), vec2(750.0, 500.0));
        assert_eq!(fit.center(), v.area.center(), "a fitted photo is centred");
        assert_eq!(v.shown_size(1.0), vec2(3000.0, 2000.0));
    }

    #[test]
    fn panning_stops_at_the_edges() {
        let v = view(1.0);
        let r = v.image_rect(1.0, vec2(0.0, 1.0));
        assert_eq!(r.left(), v.area.left());
        assert_eq!(r.bottom(), v.area.bottom());
    }

    #[test]
    fn zooming_keeps_the_point_under_the_pointer() {
        let v = view(1.0);
        let pos = pos2(600.0, 300.0);
        let point = |r: Rect| (pos - r.min) / r.size();
        let before = point(v.image_rect(v.fit_scale(), Vec2::splat(0.5)));
        let center = v.zoom_about(pos, v.fit_scale(), 1.0, Vec2::splat(0.5));
        let after = point(v.image_rect(1.0, center));
        assert!((before - after).length() < 1e-4, "{before} {after}");
    }

    #[test]
    fn small_photos_zoom_past_100_percent() {
        let v = View {
            size: vec2(500.0, 250.0),
            ..view(1.0)
        };
        assert_eq!(v.fit_scale(), 2.0);
        assert_eq!(v.detail_scale(), 4.0);
        assert_eq!(view(1.0).detail_scale(), 1.0);
    }

    #[test]
    fn shapes() {
        assert!(same_shape(vec2(6000.0, 4000.0), vec2(360.0, 240.0)));
        assert!(!same_shape(vec2(6000.0, 4000.0), vec2(240.0, 360.0)));
    }
}
