// Opens the KryptStream window and retries with OpenGL if wgpu fails to start.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod camera_view;
mod pairing_view;

use std::cell::Cell;
use std::rc::Rc;

use eframe::{NativeOptions, Renderer, egui};
use pairing_view::PairingView;

const TITLE: &str = "KryptStream";

fn main() -> eframe::Result {
    let initialized = Rc::new(Cell::new(false));
    let app_initialized = Rc::clone(&initialized);
    let mut pairing = None;
    let result = eframe::run_ui_native(TITLE, options(Renderer::Wgpu), move |ui, _| {
        app_initialized.set(true);
        pairing.get_or_insert_with(PairingView::new).show(ui);
    });

    if result.is_err() && !initialized.get() {
        let mut pairing = None;
        return eframe::run_ui_native(TITLE, options(Renderer::Glow), move |ui, _| {
            pairing.get_or_insert_with(PairingView::new).show(ui);
        });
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
