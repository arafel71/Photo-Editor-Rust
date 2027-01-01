// Pas de console derrière la fenêtre en version release.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod explorer;
mod grid;
mod preview;
mod task;
mod thumbnails;

use eframe::egui;

fn main() -> eframe::Result {
    // Usage facultatif : editeur-photo.exe <dossier>
    let initial_folder = std::env::args_os().nth(1).map(Into::into);
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1280.0, 800.0])
            .with_min_inner_size([800.0, 500.0]),
        ..Default::default()
    };
    eframe::run_native(
        "Éditeur photo",
        options,
        Box::new(|cc| Ok(Box::new(app::PhotoApp::new(cc, initial_folder)?))),
    )
}
