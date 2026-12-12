// Opens the KryptStream window and retries with OpenGL if wgpu fails to start.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::cell::Cell;
use std::rc::Rc;

use eframe::{NativeOptions, Renderer, egui};

const TITLE: &str = "KryptStream";

fn main() -> eframe::Result {
    let initialized = Rc::new(Cell::new(false));
    let app_initialized = Rc::clone(&initialized);
    let result = eframe::run_ui_native(TITLE, options(Renderer::Wgpu), move |ui, _| {
        app_initialized.set(true);
        show_window(ui);
    });

    if result.is_err() && !initialized.get() {
        return eframe::run_ui_native(TITLE, options(Renderer::Glow), |ui, _| show_window(ui));
    }
    result
}

fn options(renderer: Renderer) -> NativeOptions {
    NativeOptions {
        renderer,
        // Keep the event loop available for a second renderer on startup failure.
        run_and_return: true,
        viewport: egui::ViewportBuilder::default().with_inner_size([720.0, 480.0]),
        ..NativeOptions::default()
    }
}

fn show_window(ui: &mut egui::Ui) {
    egui::CentralPanel::default().show(ui, |ui| {
        ui.label("Windows prototype");
    });
}
