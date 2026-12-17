//! Short-lived notifications in the bottom-right corner.

use std::time::{Duration, Instant};

use eframe::egui::{self, Align2, Color32, Id, RichText, vec2};

struct Toast {
    text: String,
    error: bool,
    until: Instant,
}

#[derive(Default)]
pub struct Toasts {
    items: Vec<Toast>,
}

impl Toasts {
    pub fn info(&mut self, text: impl Into<String>) {
        self.push(text.into(), false, Duration::from_secs(5));
    }

    pub fn error(&mut self, text: impl Into<String>) {
        self.push(text.into(), true, Duration::from_secs(10));
    }

    fn push(&mut self, text: String, error: bool, duration: Duration) {
        self.items.push(Toast {
            text,
            error,
            until: Instant::now() + duration,
        });
    }

    pub fn show(&mut self, ctx: &egui::Context) {
        let now = Instant::now();
        self.items.retain(|t| t.until > now);
        let Some(next) = self.items.iter().map(|t| t.until).min() else {
            return;
        };
        ctx.request_repaint_after(next - now);
        egui::Area::new(Id::unique("toasts"))
            .anchor(Align2::RIGHT_BOTTOM, vec2(-16.0, -16.0))
            .order(egui::Order::Foreground)
            .interactable(false)
            .show(ctx, |ui| {
                ui.set_max_width(440.0);
                for t in &self.items {
                    let fill = if t.error {
                        Color32::from_rgb(90, 30, 30)
                    } else {
                        Color32::from_rgb(36, 46, 64)
                    };
                    egui::Frame::popup(ui.style()).fill(fill).show(ui, |ui| {
                        ui.label(RichText::new(&t.text).color(Color32::from_gray(235)));
                    });
                    ui.add_space(6.0);
                }
            });
    }
}
