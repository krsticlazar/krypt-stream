//! Displays the latest uploaded camera picture and the local and remote stream statistics.

use std::time::Duration;

use eframe::egui;
use kryptstream::net::session::{CameraStatus, SessionServer};

#[derive(Default)]
pub struct CameraView {
    texture: Option<egui::TextureHandle>,
}

impl CameraView {
    pub fn show(&mut self, ui: &mut egui::Ui, server: &SessionServer) {
        let status = server.camera_snapshot().status;
        match status {
            CameraStatus::Idle => {
                if ui.button("Start camera").clicked() {
                    server.toggle_camera();
                }
            }
            CameraStatus::Starting => {
                ui.label("Opening camera stream…");
            }
            CameraStatus::Receiving => {
                if ui.button("Stop camera").clicked() {
                    server.toggle_camera();
                }
            }
            CameraStatus::Stopping => {
                ui.label("Stopping camera…");
            }
        }
        if status != CameraStatus::Receiving {
            return;
        }

        ui.ctx().request_repaint_after(Duration::from_millis(16));
        server.display_camera_frame(|frame| {
            let size = [usize::from(frame.width), usize::from(frame.height)];
            let image = egui::ColorImage::from_rgba_unmultiplied(size, &frame.pixels);
            let options = egui::TextureOptions::LINEAR;
            if let Some(texture) = &mut self.texture {
                texture.set(image, options);
            } else {
                self.texture = Some(ui.ctx().load_texture("phone camera", image, options));
            }
        });
        let camera = server.camera_snapshot();
        let received = camera.received.map_or("—".into(), |s| s.frames.to_string());
        let sent = camera.sent.map_or("—".into(), |s| s.frames.to_string());
        let bitrate = camera.received.map_or("—".into(), |s| {
            format!("{:.2} Mbps", f64::from(s.udp_bytes) * 8.0 / 1_000_000.0)
        });
        ui.label(format!(
            "Received FPS: {received}    Sent FPS: {sent}    On-wire bitrate: {bitrate}"
        ));
        if camera.has_picture {
            if let Some(texture) = &self.texture {
                let size = texture.resolution_vec2();
                let available = ui.available_size();
                let scale = (available.x / size.x).min(available.y / size.y);
                if scale > 0.0 {
                    ui.image((texture.id(), size * scale));
                }
            }
        } else {
            ui.label("Waiting for camera video…");
        }
    }
}
