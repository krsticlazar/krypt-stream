//! Coordinates the camera's TCP start, UDP port exchange, and stop handshake.

use std::collections::HashSet;
use std::io;
use std::net::{SocketAddr, TcpStream, UdpSocket};
use std::sync::mpsc::Receiver;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use super::{camera::Camera, framing::write_frame, receive_stats::ReceiveStats};
use crate::protocol::control::{Direction, Message, Stats};
use crate::video::RgbaFrame;

const EXCHANGE_TIMEOUT: Duration = Duration::from_secs(5);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CameraStatus {
    #[default]
    Idle,
    Starting,
    Receiving,
    Stopping,
}

#[derive(Clone, Copy, Default)]
pub struct CameraSnapshot {
    pub status: CameraStatus,
    pub received: Option<Stats>,
    pub sent: Option<Stats>,
    pub has_picture: bool,
}

#[derive(Default)]
pub(super) struct CameraView {
    pub(super) snapshot: CameraSnapshot,
    toggle_requested: bool,
    display: Option<(Receiver<RgbaFrame>, Arc<ReceiveStats>)>,
}

impl CameraView {
    pub(super) fn toggle(&mut self) {
        if matches!(
            self.snapshot.status,
            CameraStatus::Idle | CameraStatus::Receiving
        ) {
            self.toggle_requested = true;
        }
    }

    pub(super) fn display(&mut self, show: impl FnOnce(RgbaFrame)) -> bool {
        let Some((frames, stats)) = &self.display else {
            return false;
        };
        let Ok(frame) = frames.try_recv() else {
            return false;
        };
        show(frame);
        stats.displayed();
        self.snapshot.has_picture = true;
        true
    }

    fn transition(&mut self, status: CameraStatus) {
        *self = Self::default();
        self.snapshot.status = status;
    }
}

enum State {
    Idle,
    Starting {
        socket: UdpSocket,
        deadline: Instant,
    },
    Receiving(Camera),
    Stopping {
        deadline: Instant,
    },
}

pub(super) struct StreamControl {
    state: State,
    used_ports: HashSet<u16>,
    view: Arc<Mutex<CameraView>>,
}

impl StreamControl {
    pub(super) fn new(view: Arc<Mutex<CameraView>>) -> Self {
        Self {
            state: State::Idle,
            used_ports: HashSet::new(),
            view,
        }
    }

    pub(super) fn start(&mut self, tcp: &mut TcpStream) -> io::Result<()> {
        self.view.lock().unwrap().transition(CameraStatus::Starting);
        let deadline = Instant::now() + EXCHANGE_TIMEOUT;
        write_frame(tcp, Message::StartStream(Direction::AndroidCamera))?;
        let ip = tcp.local_addr()?.ip();
        while Instant::now() < deadline {
            let socket = UdpSocket::bind((ip, 0))?;
            let port = socket.local_addr()?.port();
            if self.used_ports.insert(port) {
                write_frame(tcp, Message::UdpPort(port))?;
                self.state = State::Starting { socket, deadline };
                return Ok(());
            }
        }
        Err(exchange_timeout())
    }

    pub(super) fn tick(&mut self, tcp: &mut TcpStream) -> io::Result<()> {
        self.check_deadline()?;
        match &self.state {
            State::Receiving(camera) => {
                if camera.failed() {
                    return Err(io::Error::new(
                        io::ErrorKind::ConnectionAborted,
                        "camera receive pipeline stopped",
                    ));
                }
                if camera.request_due() {
                    write_frame(tcp, Message::KeyframeRequest)?;
                    camera.request_sent();
                }
                while let Some(stats) = camera.stats.next_complete() {
                    write_frame(tcp, Message::Stats(stats))?;
                    self.view.lock().unwrap().snapshot.received = Some(stats);
                }
            }
            _ => {}
        }

        let toggle = std::mem::take(&mut self.view.lock().unwrap().toggle_requested);
        if toggle {
            match self.state {
                State::Idle => self.start(tcp)?,
                State::Receiving(_) => {
                    self.view.lock().unwrap().transition(CameraStatus::Stopping);
                    self.state = State::Idle; // Joins the workers and closes UDP before STOP.
                    write_frame(tcp, Message::StopStream)?;
                    self.state = State::Stopping {
                        deadline: Instant::now() + EXCHANGE_TIMEOUT,
                    };
                }
                _ => {}
            }
        }
        Ok(())
    }

    pub(super) fn check_deadline(&self) -> io::Result<()> {
        match self.state {
            State::Starting { deadline, .. } | State::Stopping { deadline }
                if Instant::now() >= deadline =>
            {
                Err(exchange_timeout())
            }
            _ => Ok(()),
        }
    }

    pub(super) fn handle(&mut self, tcp: &mut TcpStream, message: Message) -> io::Result<()> {
        match (&self.state, message) {
            (_, Message::StartStream(Direction::WindowsScreen)) => Ok(()), // Phase 4
            (State::Idle, Message::StartStream(Direction::AndroidCamera)) => self.start(tcp),
            (_, Message::StartStream(Direction::AndroidCamera)) => Ok(()),
            (State::Starting { .. }, Message::UdpPort(port)) => self.connect_udp(tcp, port),
            (State::Stopping { .. }, Message::StopStream) => {
                self.state = State::Idle;
                self.view.lock().unwrap().transition(CameraStatus::Idle);
                Ok(())
            }
            (State::Receiving(_), Message::Stats(stats)) => {
                self.view.lock().unwrap().snapshot.sent = Some(stats);
                Ok(())
            }
            (State::Stopping { .. }, Message::Stats(_) | Message::KeyframeRequest) => Ok(()),
            _ => Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "unexpected control message",
            )),
        }
    }

    fn connect_udp(&mut self, tcp: &TcpStream, port: u16) -> io::Result<()> {
        let State::Starting { socket, .. } = std::mem::replace(&mut self.state, State::Idle) else {
            unreachable!("UDP exchange must be active");
        };
        let peer = SocketAddr::new(tcp.peer_addr()?.ip(), port);
        let (camera, frames) = Camera::start(socket, peer)?;
        let mut view = self.view.lock().unwrap();
        view.transition(CameraStatus::Receiving);
        view.display = Some((frames, Arc::clone(&camera.stats)));
        self.state = State::Receiving(camera);
        Ok(())
    }
}

impl Drop for StreamControl {
    fn drop(&mut self) {
        self.view.lock().unwrap().transition(CameraStatus::Idle);
    }
}

fn exchange_timeout() -> io::Error {
    io::Error::new(io::ErrorKind::TimedOut, "stream control exchange timed out")
}
