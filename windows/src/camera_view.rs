//! Shows direction controls, stream statistics and the latest phone camera picture.

use std::time::Duration;

use eframe::egui;
use kryptstream::net::session::{CameraStatus, SessionServer};
use kryptstream::protocol::control::Direction;

#[derive(Default)]
pub struct CameraView {
    texture: Option<egui::TextureHandle>,
}

impl CameraView {
    pub fn show(&mut self, ui: &mut egui::Ui, server: &SessionServer) {
        let status = server.camera_snapshot().status;
        if status != CameraStatus::Receiving {
            self.texture = None;
        }
        match status {
            CameraStatus::Idle => {
                ui.horizontal(|ui| {
                    if ui.button("Start camera").clicked() {
                        server.request_direction(Direction::AndroidCamera);
                    }
                    if ui.button("Share screen").clicked() {
                        server.request_direction(Direction::WindowsScreen);
                    }
                });
            }
            CameraStatus::Starting => {
                ui.label("Opening video stream…");
            }
            CameraStatus::Receiving | CameraStatus::Sharing => {
                let (label, direction) = if status == CameraStatus::Receiving {
                    ("Switch to PC screen", Direction::WindowsScreen)
                } else {
                    ("Switch to phone camera", Direction::AndroidCamera)
                };
                ui.horizontal(|ui| {
                    if ui.button(label).clicked() {
                        server.request_direction(direction);
                    }
                    if ui.button("Stop stream").clicked() {
                        server.stop_stream();
                    }
                });
            }
            CameraStatus::Stopping => {
                ui.label("Stopping video stream…");
            }
        }
        if !matches!(status, CameraStatus::Receiving | CameraStatus::Sharing) {
            return;
        }

        if status == CameraStatus::Receiving {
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
        }
        let camera = server.camera_snapshot();
        let received = camera.received.map_or("—".into(), |s| s.frames.to_string());
        let sent = camera.sent.map_or("—".into(), |s| s.frames.to_string());
        let local = if status == CameraStatus::Receiving {
            camera.received
        } else {
            camera.sent
        };
        let bitrate = local.map_or("—".into(), |s| {
            format!("{:.2} Mbps", f64::from(s.udp_bytes) * 8.0 / 1_000_000.0)
        });
        ui.label(format!(
            "Received FPS: {received}    Sent FPS: {sent}    On-wire bitrate: {bitrate}"
        ));
        if let Some(stats) = local
            && stats.width != 0
        {
            ui.label(format!(
                "{} × {}    Local drops: {}",
                stats.width, stats.height, stats.dropped_frames
            ));
        }
        if status == CameraStatus::Sharing {
            ui.label("Sharing the primary monitor");
            return;
        }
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
