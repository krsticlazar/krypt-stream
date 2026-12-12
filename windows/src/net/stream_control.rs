//! Coordinates both media directions and serializes switches through the TCP stop handshake.

use std::collections::HashSet;
use std::io;
use std::net::{SocketAddr, TcpStream, UdpSocket};
use std::sync::atomic::AtomicU64;
use std::sync::mpsc::Receiver;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use super::{
    camera::Camera, capture::CaptureSource, framing::write_frame, media_stats::MediaStats,
    screen::Screen,
};
use crate::protocol::control::{Direction, Message, Stats};
use crate::video::RgbaFrame;

const EXCHANGE_TIMEOUT: Duration = Duration::from_secs(5);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CameraStatus {
    #[default]
    Idle,
    Starting,
    Receiving,
    Sharing,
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
    change: Option<LocalChange>,
    display: Option<(Receiver<RgbaFrame>, Arc<MediaStats>)>,
}

impl CameraView {
    pub(super) fn toggle(&mut self) {
        match self.snapshot.status {
            CameraStatus::Idle => self.request(Some(Direction::AndroidCamera)),
            CameraStatus::Receiving | CameraStatus::Sharing => self.request(None),
            CameraStatus::Starting | CameraStatus::Stopping => {}
        }
    }

    pub(super) fn request(&mut self, direction: Option<Direction>) {
        if matches!(
            self.snapshot.status,
            CameraStatus::Idle | CameraStatus::Receiving | CameraStatus::Sharing
        ) {
            self.change = Some(LocalChange { direction });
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
        stats.completed_frame();
        self.snapshot.has_picture = true;
        true
    }

    fn transition(&mut self, status: CameraStatus) {
        *self = Self::default();
        self.snapshot.status = status;
    }
}

struct LocalChange {
    direction: Option<Direction>,
}

enum State {
    Idle,
    Starting {
        direction: Direction,
        socket: UdpSocket,
        deadline: Instant,
    },
    Receiving(Camera),
    Sharing(Screen),
    Stopping {
        next: Option<Direction>,
        deadline: Instant,
    },
}

pub(super) struct StreamControl {
    state: State,
    used_ports: HashSet<u16>,
    view: Arc<Mutex<CameraView>>,
    capture: CaptureSource,
    origin: Instant,
    counter: Arc<AtomicU64>,
}

impl StreamControl {
    pub(super) fn new(
        view: Arc<Mutex<CameraView>>,
        capture: CaptureSource,
        origin: Instant,
    ) -> Self {
        Self {
            state: State::Idle,
            used_ports: HashSet::new(),
            view,
            capture,
            origin,
            counter: Arc::new(AtomicU64::new(0)),
        }
    }

    pub(super) fn start(&mut self, tcp: &mut TcpStream, direction: Direction) -> io::Result<()> {
        self.view.lock().unwrap().transition(CameraStatus::Starting);
        let deadline = Instant::now() + EXCHANGE_TIMEOUT;
        write_frame(tcp, Message::StartStream(direction))?;
        let ip = tcp.local_addr()?.ip();
        while Instant::now() < deadline {
            let socket = UdpSocket::bind((ip, 0))?;
            let port = socket.local_addr()?.port();
            if self.used_ports.insert(port) {
                write_frame(tcp, Message::UdpPort(port))?;
                self.state = State::Starting {
                    direction,
                    socket,
                    deadline,
                };
                return Ok(());
            }
        }
        Err(exchange_timeout())
    }

    pub(super) fn tick(&mut self, tcp: &mut TcpStream) -> io::Result<()> {
        self.check_deadline()?;
        if let State::Receiving(camera) = &self.state {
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
        }
        if let State::Sharing(screen) = &mut self.state {
            screen.check_workers()?;
        }
        self.send_stats(tcp)?;
        let change = self.view.lock().unwrap().change.take();
        if let Some(change) = change {
            self.change_direction(tcp, change.direction)?;
        }
        Ok(())
    }

    pub(super) fn check_deadline(&self) -> io::Result<()> {
        match self.state {
            State::Starting { deadline, .. } | State::Stopping { deadline, .. }
                if Instant::now() >= deadline =>
            {
                Err(exchange_timeout())
            }
            _ => Ok(()),
        }
    }

    pub(super) fn handle(&mut self, tcp: &mut TcpStream, message: Message) -> io::Result<()> {
        match (&self.state, message) {
            (_, Message::StartStream(direction)) => self.change_direction(tcp, Some(direction)),
            (State::Starting { .. }, Message::UdpPort(port)) => self.connect_udp(tcp, port),
            (State::Stopping { next, .. }, Message::StopStream) => {
                let next = *next;
                self.state = State::Idle;
                if let Some(direction) = next {
                    self.start(tcp, direction)
                } else {
                    self.view.lock().unwrap().transition(CameraStatus::Idle);
                    Ok(())
                }
            }
            (State::Receiving(_), Message::Stats(stats)) => {
                self.view.lock().unwrap().snapshot.sent = Some(stats);
                Ok(())
            }
            (State::Sharing(_), Message::Stats(stats)) => {
                self.view.lock().unwrap().snapshot.received = Some(stats);
                Ok(())
            }
            (State::Sharing(screen), Message::KeyframeRequest) => {
                screen.request_idr();
                Ok(())
            }
            (State::Stopping { .. }, Message::Stats(_) | Message::KeyframeRequest) => Ok(()),
            _ => Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "unexpected control message",
            )),
        }
    }

    fn change_direction(&mut self, tcp: &mut TcpStream, next: Option<Direction>) -> io::Result<()> {
        match self.state {
            State::Idle => {
                if let Some(direction) = next {
                    self.start(tcp, direction)?;
                }
                return Ok(());
            }
            State::Receiving(_) if next != Some(Direction::AndroidCamera) => {}
            State::Sharing(_) if next != Some(Direction::WindowsScreen) => {}
            _ => return Ok(()),
        }
        self.send_stats(tcp)?;
        self.view.lock().unwrap().transition(CameraStatus::Stopping);
        self.state = State::Idle; // Joins the workers and closes UDP before STOP.
        write_frame(tcp, Message::StopStream)?;
        self.state = State::Stopping {
            next,
            deadline: Instant::now() + EXCHANGE_TIMEOUT,
        };
        Ok(())
    }

    fn send_stats(&self, tcp: &mut TcpStream) -> io::Result<()> {
        let (stats, sending) = match &self.state {
            State::Receiving(camera) => (&camera.stats, false),
            State::Sharing(screen) => (screen.stats(), true),
            _ => return Ok(()),
        };
        while let Some(stats) = stats.next_complete() {
            write_frame(tcp, Message::Stats(stats))?;
            let mut view = self.view.lock().unwrap();
            if sending {
                view.snapshot.sent = Some(stats);
            } else {
                view.snapshot.received = Some(stats);
            }
        }
        Ok(())
    }

    fn connect_udp(&mut self, tcp: &TcpStream, port: u16) -> io::Result<()> {
        let State::Starting {
            direction,
            socket,
            deadline,
        } = std::mem::replace(&mut self.state, State::Idle)
        else {
            unreachable!("UDP exchange must be active");
        };
        let peer = SocketAddr::new(tcp.peer_addr()?.ip(), port);
        discard_queued_udp(&socket, deadline)?;
        match direction {
            Direction::AndroidCamera => {
                let (camera, frames) = Camera::start(socket, peer)?;
                let mut view = self.view.lock().unwrap();
                view.transition(CameraStatus::Receiving);
                view.display = Some((frames, Arc::clone(&camera.stats)));
                self.state = State::Receiving(camera);
            }
            Direction::WindowsScreen => {
                let screen = Screen::start(
                    socket,
                    peer,
                    self.origin,
                    Arc::clone(&self.counter),
                    self.capture,
                )?;
                self.view.lock().unwrap().transition(CameraStatus::Sharing);
                self.state = State::Sharing(screen);
            }
        }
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

fn discard_queued_udp(socket: &UdpSocket, deadline: Instant) -> io::Result<()> {
    // Anything already queued may predate the exchange. Receivers retry the opener.
    let mut bytes = vec![0; 65_536];
    socket.set_nonblocking(true)?;
    while Instant::now() < deadline {
        match socket.recv_from(&mut bytes) {
            Ok(_) => {}
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
                return socket.set_nonblocking(false);
            }
            Err(error) => return Err(error),
        }
    }
    Err(exchange_timeout())
}
