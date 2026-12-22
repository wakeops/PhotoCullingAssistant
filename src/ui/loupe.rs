//! The loupe: one photo filling the window, with zooming and panning.
//!
//! The zoom and the point it's centred on stay the same from photo to photo, so the same spot
//! can be compared across a burst.

use eframe::egui::{self, Align, Button, Frame, Layout, RichText, Ui, pos2};

use super::cursor::{after, before, find};
use super::grid::Section;
use super::icons::CULL_RED;
use super::keys::{Command, Move};
use super::photo_view::{BACKGROUND, Pane, PhotoView};
use super::textures::Textures;
use super::tile::{chips, draw_chips};
use crate::library::{Library, Photo};

#[derive(Default)]
pub struct Loupe {
    view: PhotoView,
}

/// The photo to show, and how.
#[derive(Clone, Copy, Debug)]
pub struct Shown {
    pub photo: usize,
    /// Selected for comparing.
    pub selected: bool,
    pub hide_issues: bool,
}

impl Loupe {
    /// Switches between fitting the photo and 100% the next time it's drawn.
    pub fn toggle_zoom(&mut self) {
        self.view.toggle_zoom();
    }

    /// Draws a photo. Returns the commands whose buttons were clicked.
    pub fn ui(
        &mut self,
        ui: &mut Ui,
        lib: &Library,
        textures: &mut Textures,
        sections: &[Section],
        shown: Shown,
    ) -> Vec<Command> {
        let ctx = ui.ctx().clone();
        let current = shown.photo;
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
        self.view.images.update(&ctx, &photo.path, &near);
        textures.load(&ctx, lib, &[current]);

        let mut commands = Vec::new();
        egui::Panel::top("loupe_bar").show(ui, |ui| {
            ui.add_space(4.0);
            // `horizontal` keeps the bar one line high.
            ui.horizontal(|ui| {
                let mut position = position(sections, current);
                if shown.selected {
                    position.push_str(" · Selected");
                }
                self.bar_ui(ui, photo, &position, &mut commands);
            });
            ui.add_space(4.0);
        });
        egui::Panel::bottom("loupe_info").show(ui, |ui| {
            info_ui(ui, photo, shown.hide_issues);
        });
        egui::CentralPanel::default()
            .frame(Frame::new().fill(BACKGROUND))
            .show(ui, |ui| {
                let pane = Pane {
                    area: ui.max_rect(),
                    photo,
                    thumb: textures.get(&photo.name).texture(),
                };
                self.view.ui(ui, &[pane]);
            });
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
            let (label, hint) = self.view.zoom_button();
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
                button(ui, Button::new("Back"), hint, Command::Close);
                ui.label(RichText::new(&photo.name).strong());
                ui.add(egui::Label::new(RichText::new(position).weak()).truncate());
            });
        });
    }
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
