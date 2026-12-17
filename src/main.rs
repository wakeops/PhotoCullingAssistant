#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::path::PathBuf;

use photo_culling_assistant::ui::{self, icons};

fn main() -> eframe::Result {
    // Optional: a folder to open straight away (`photo-culling-assistant ~/Pictures/shoot`).
    let initial = std::env::args_os()
        .nth(1)
        .map(PathBuf::from)
        .filter(|p| p.is_dir());

    let options = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_title("Photo Culling Assistant")
            .with_app_id("photo-culling-assistant")
            .with_inner_size([1280.0, 820.0])
            .with_min_inner_size([480.0, 360.0])
            .with_drag_and_drop(true)
            .with_icon(icons::window_icon()),
        ..Default::default()
    };
    eframe::run_native(
        "Photo Culling Assistant",
        options,
        Box::new(move |cc| Ok(Box::new(ui::App::new(cc, initial)))),
    )
}
