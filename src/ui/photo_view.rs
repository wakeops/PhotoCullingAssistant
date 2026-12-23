//! Photos drawn with zooming and panning, shared by the loupe and the comparison view.
//!
//! Every photo on screen has the same zoom and is centred on the same spot, and both are kept
//! from photo to photo, so the same detail can be compared across a burst.

use eframe::egui::{
    self, Color32, CursorIcon, Id, Rect, Sense, Stroke, TextureHandle, Ui, Vec2, pos2, vec2,
};

use super::full_images::{Full, FullImages};
use super::icons::CULL_RED;
use crate::library::Photo;

pub const BACKGROUND: Color32 = Color32::from_gray(18);
/// Screen pixels per image pixel when zoomed in as far as possible.
const MAX_SCALE: f32 = 8.0;
/// Scroll distance that zooms by a factor of e.
const SCROLL_PER_E: f32 = 250.0;

#[derive(Default)]
pub struct PhotoView {
    zoom: Zoom,
    pub images: FullImages,
    /// Size of the last full-size image shown. Usually the next one's too, which lets its
    /// thumbnail stand in at the same zoom until it has loaded.
    last_size: Option<Vec2>,
}

/// A photo and where on screen to draw it.
pub struct Pane<'a> {
    pub area: Rect,
    pub photo: &'a Photo,
    pub thumb: Option<TextureHandle>,
}

/// What there is to draw for a photo.
struct Picture {
    texture: TextureHandle,
    /// The size of the image the texture stands for.
    size: Vec2,
    /// Whether `size` is the full image's. A bare thumbnail has no meaningful 100%.
    known: bool,
    status: Status,
}

enum Status {
    Full,
    /// Full size, but shrunk to save memory.
    Reduced,
    Loading,
    ThumbnailOnly(String),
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

impl PhotoView {
    /// Switches between fitting the photos and 100% the next time they're drawn.
    pub fn toggle_zoom(&mut self) {
        self.zoom.toggle = true;
    }

    /// Label and tooltip for a button that toggles the zoom.
    pub fn zoom_button(&self) -> (&'static str, &'static str) {
        match self.zoom.scale {
            None => ("100%", "Zoom in (Z, or click the photo)"),
            Some(_) => ("Fit", "Show the whole photo (Z, or click it)"),
        }
    }

    /// Draws the photos. Returns the position in `panes` of the one clicked or dragged.
    pub fn ui(&mut self, ui: &mut Ui, panes: &[Pane<'_>]) -> Option<usize> {
        let pixels_per_point = ui.ctx().pixels_per_point();
        let mut used = None;
        // Handle input for all of them before drawing any, so they never move out of step.
        let mut drawn = Vec::with_capacity(panes.len());
        for (n, pane) in panes.iter().enumerate() {
            let id = Id::unique(("photo_view", n));
            let response = ui.interact(pane.area, id, Sense::CLICK | Sense::DRAG);
            if response.clicked() || response.drag_started() {
                used = Some(n);
            }
            let picture = self.picture(pane);
            if let Ok(p) = &picture
                && p.known
            {
                let view = View {
                    area: pane.area,
                    size: p.size,
                    pixels_per_point,
                };
                self.zoom.interact(ui, &response, &view);
            }
            drawn.push((pane, response, picture));
        }
        // No photo has loaded yet: zoom when one has.
        if std::mem::take(&mut self.zoom.toggle) && drawn.iter().any(|d| d.2.is_ok()) {
            self.zoom.scale = self.zoom.scale.is_none().then_some(1.0);
        }
        for (pane, response, picture) in drawn {
            self.paint(ui, pane, &response, picture);
        }
        used
    }

    /// The best picture of a photo so far, or a message saying why there's none.
    fn picture(&mut self, pane: &Pane<'_>) -> Result<Picture, String> {
        let thumb = pane.thumb.clone();
        let (size, status) = match (self.images.get(&pane.photo.path), &thumb) {
            (Full::Ready(full), _) => {
                self.last_size = Some(full.size);
                let reduced = full.texture.resolution_vec2().x < full.size.x;
                return Ok(Picture {
                    texture: full.texture.clone(),
                    size: full.size,
                    known: true,
                    status: if reduced {
                        Status::Reduced
                    } else {
                        Status::Full
                    },
                });
            }
            (Full::Loading, Some(thumb)) => {
                let own = thumb.resolution_vec2();
                let guess = self.last_size.filter(|&last| same_shape(last, own));
                (guess, Status::Loading)
            }
            (Full::Failed(e), Some(_)) => (None, Status::ThumbnailOnly(e.to_string())),
            (Full::Loading, None) => return Err("Loading…".into()),
            (Full::Failed(e), None) => return Err(format!("Couldn't show this photo: {e}")),
        };
        let texture = thumb.expect("the arms without a thumbnail returned");
        Ok(Picture {
            size: size.unwrap_or_else(|| texture.resolution_vec2()),
            known: size.is_some(),
            texture,
            status,
        })
    }

    fn paint(
        &self,
        ui: &Ui,
        pane: &Pane<'_>,
        response: &egui::Response,
        picture: Result<Picture, String>,
    ) {
        let area = pane.area;
        let painter = ui.painter().with_clip_rect(area);
        match picture {
            Err(text) => message(&painter, area, &text),
            Ok(picture) => {
                let view = View {
                    area,
                    size: picture.size,
                    pixels_per_point: ui.ctx().pixels_per_point(),
                };
                let scale = view.scale(self.zoom.scale.filter(|_| picture.known));
                let rect = view.image_rect(scale, self.zoom.center);
                let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
                painter.image(picture.texture.id(), rect, uv, Color32::WHITE);

                let size = picture.size;
                let zoom = format!("{:.0}% of {} × {}", scale * 100.0, size.x, size.y);
                match picture.status {
                    Status::Full => corner_label(&painter, area, &zoom),
                    Status::Reduced => {
                        corner_label(&painter, area, &format!("{zoom}, reduced detail"));
                    }
                    Status::Loading => corner_label(&painter, area, "Loading full size…"),
                    Status::ThumbnailOnly(e) => {
                        let text = format!("Only the thumbnail is available: {e}");
                        message(&painter, area, &text);
                    }
                }
                if picture.known && response.hovered() {
                    ui.ctx().set_cursor_icon(match self.zoom.scale {
                        None => CursorIcon::ZoomIn,
                        Some(_) => CursorIcon::Grab,
                    });
                }
            }
        }
        if pane.photo.culled {
            let stroke = Stroke::new(3.0, CULL_RED);
            painter.rect_stroke(area, 0.0, stroke, egui::StrokeKind::Inside);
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

/// Text centred near the bottom of `area`.
fn message(painter: &egui::Painter, area: Rect, text: &str) {
    let font = egui::FontId::proportional(14.0);
    let color = Color32::from_gray(190);
    let galley = painter.layout(text.to_string(), font, color, area.width() - 32.0);
    let offset = vec2(galley.size().x / 2.0, galley.size().y + 12.0);
    painter.galley(area.center_bottom() - offset, galley, color);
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
