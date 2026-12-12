//! Shows the pairing QR, manual addresses and control session status in egui.

use std::io;
use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4};
use std::time::{Duration, Instant};

use eframe::egui;
use kryptstream::net::session::{SessionEvent, SessionServer};
use kryptstream::protocol::pairing::QrPayload;
use qrcode::{Color, EcLevel, QrCode};

use crate::camera_view::CameraView;

pub struct PairingView {
    server: Result<SessionServer, io::Error>,
    listener_error: Option<String>,
    peer: Option<SocketAddr>,
    rtt: Option<Duration>,
    addresses: Vec<Ipv4Addr>,
    address_error: Option<String>,
    next_refresh: Instant,
    qr: Option<egui::TextureHandle>,
    camera: CameraView,
}

impl PairingView {
    pub fn new() -> Self {
        Self {
            server: SessionServer::start(),
            listener_error: None,
            peer: None,
            rtt: None,
            addresses: Vec::new(),
            address_error: None,
            next_refresh: Instant::now(),
            qr: None,
            camera: CameraView::default(),
        }
    }

    pub fn show(&mut self, ui: &mut egui::Ui) {
        egui::CentralPanel::default().show(ui, |ui| {
            ui.heading("KryptStream");
            let server = match &self.server {
                Ok(server) => server,
                Err(error) => {
                    ui.label(format!("Could not start TCP listener: {error}"));
                    return;
                }
            };
            let port = server.port();
            for event in server.events().try_iter() {
                match event {
                    SessionEvent::Paired(peer) => self.peer = Some(peer),
                    SessionEvent::RoundTrip(rtt) => self.rtt = Some(rtt),
                    SessionEvent::Waiting => {
                        self.peer = None;
                        self.rtt = None;
                        self.camera = CameraView::default();
                        self.next_refresh = Instant::now();
                    }
                    SessionEvent::ListenerError(error) => self.listener_error = Some(error),
                }
            }
            if let Some(error) = &self.listener_error {
                ui.label(format!("TCP listener stopped: {error}"));
                return;
            }
            ui.ctx().request_repaint_after(Duration::from_millis(100));
            ui.label("Unencrypted");
            if let Some(peer) = self.peer {
                ui.label(format!("Connected to {peer}"));
                if let Some(rtt) = self.rtt {
                    ui.label(format!("Network RTT: {:.2} ms", rtt.as_secs_f64() * 1000.0));
                } else {
                    ui.label("Network RTT: waiting for first reply");
                }
                self.camera.show(ui, server);
                return;
            }

            ui.label("Waiting for Android");
            if Instant::now() >= self.next_refresh {
                self.refresh_addresses(ui.ctx(), port);
                self.next_refresh = Instant::now() + Duration::from_secs(2);
            }
            egui::ScrollArea::vertical().show(ui, |ui| {
                if let Some(qr) = &self.qr {
                    ui.label("Scan to pair");
                    let modules = qr.resolution()[0] as f32;
                    let pixels_per_point = ui.ctx().pixels_per_point();
                    let scale = (ui.available_width().min(280.0) * pixels_per_point / modules)
                        .floor()
                        .max(1.0);
                    let side = modules * scale / pixels_per_point;
                    ui.image((qr.id(), egui::vec2(side, side)));
                } else if let Some(error) = &self.address_error {
                    ui.label(format!("Could not read LAN addresses: {error}"));
                } else if self.addresses.is_empty() {
                    ui.label("No eligible LAN IPv4 address found");
                } else {
                    ui.label("QR unavailable. Enter an address manually.");
                }
                if !self.addresses.is_empty() {
                    ui.label("Manual IP:port");
                    for &address in &self.addresses {
                        ui.add(
                            egui::Label::new(SocketAddrV4::new(address, port).to_string())
                                .selectable(true),
                        );
                    }
                }
            });
        });
    }

    fn refresh_addresses(&mut self, context: &egui::Context, port: u16) {
        let addresses = match pairing_addresses() {
            Ok(addresses) => {
                self.address_error = None;
                addresses
            }
            Err(error) => {
                self.address_error = Some(error.to_string());
                Vec::new()
            }
        };
        if self.addresses != addresses {
            self.qr = qr_texture(context, port, &addresses);
            self.addresses = addresses;
        }
    }
}

#[cfg(windows)]
use kryptstream::net::adapters::pairing_addresses;

#[cfg(not(windows))]
fn pairing_addresses() -> io::Result<Vec<Ipv4Addr>> {
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        "Windows is required",
    ))
}

fn qr_texture(
    context: &egui::Context,
    port: u16,
    addresses: &[Ipv4Addr],
) -> Option<egui::TextureHandle> {
    let text = QrPayload {
        port,
        addresses: addresses.to_vec(),
    }
    .encode()
    .ok()?;
    let code = QrCode::with_error_correction_level(text.as_bytes(), EcLevel::M).ok()?;
    // A four-module white margin keeps the symbol scannable on a dark UI.
    const MARGIN: usize = 4;
    let side = code.width() + 2 * MARGIN;
    let mut image = egui::ColorImage::filled([side, side], egui::Color32::WHITE);
    for y in 0..code.width() {
        for x in 0..code.width() {
            if code[(x, y)] == Color::Dark {
                image[(x + MARGIN, y + MARGIN)] = egui::Color32::BLACK;
            }
        }
    }
    Some(context.load_texture("pairing QR", image, egui::TextureOptions::NEAREST))
}
