//! Accepts one control session at a time and serializes all TCP control messages.

use std::io::{self, Read};
use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4, TcpListener, TcpStream};
use std::sync::mpsc::{self, Receiver, SyncSender, TryRecvError};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use super::capture::{Capture, CaptureSource};
use super::framing::{read_frame, write_frame};
use super::receive_udp::POLL;
use super::stream_control::{CameraView, StreamControl};
use crate::protocol::control::{Direction, Message, Role};
use crate::video::RgbaFrame;

pub use super::stream_control::{CameraSnapshot, CameraStatus};

const FRAME_TIMEOUT: Duration = Duration::from_secs(5);
const PING_INTERVAL: Duration = Duration::from_secs(1);
const SOCKET_TIMEOUT: Duration = Duration::from_millis(100);

#[derive(Debug, PartialEq, Eq)]
pub enum SessionEvent {
    Paired(SocketAddr),
    RoundTrip(Duration),
    Waiting,
    ListenerError(String),
}

pub struct SessionServer {
    address: SocketAddrV4,
    events: Option<Receiver<SessionEvent>>,
    stop: Option<SyncSender<()>>,
    camera: Arc<Mutex<CameraView>>,
    worker: Option<JoinHandle<()>>,
}

impl SessionServer {
    pub fn start() -> io::Result<Self> {
        Self::listen_on(Ipv4Addr::UNSPECIFIED)
    }

    /// Listen on an OS-assigned port on the chosen interface.
    pub fn listen_on(ip: Ipv4Addr) -> io::Result<Self> {
        Self::start_with_capture(ip, Capture::start)
    }

    pub(super) fn start_with_capture(ip: Ipv4Addr, capture: CaptureSource) -> io::Result<Self> {
        let listener = TcpListener::bind((ip, 0))?;
        let address = SocketAddrV4::new(ip, listener.local_addr()?.port());
        let (send_event, events) = mpsc::sync_channel(32);
        let (stop, stop_requested) = mpsc::sync_channel(0);
        let camera = Arc::new(Mutex::new(CameraView::default()));
        let view = Arc::clone(&camera);
        let worker = thread::Builder::new()
            .name("control-session".into())
            .spawn(move || listen(listener, send_event, stop_requested, view, capture))?;
        Ok(Self {
            address,
            events: Some(events),
            stop: Some(stop),
            camera,
            worker: Some(worker),
        })
    }

    pub fn port(&self) -> u16 {
        self.address.port()
    }

    pub fn events(&self) -> &Receiver<SessionEvent> {
        self.events.as_ref().unwrap()
    }

    pub fn camera_snapshot(&self) -> CameraSnapshot {
        self.camera.lock().unwrap().snapshot
    }

    pub fn toggle_camera(&self) {
        self.camera.lock().unwrap().toggle();
    }

    pub fn request_direction(&self, direction: Direction) {
        self.camera.lock().unwrap().request(Some(direction));
    }

    pub fn stop_stream(&self) {
        self.camera.lock().unwrap().request(None);
    }

    /// Calls the display callback for one frame and counts it as displayed.
    pub fn display_camera_frame(&self, show: impl FnOnce(RgbaFrame)) -> bool {
        self.camera.lock().unwrap().display(show)
    }
}

impl Drop for SessionServer {
    fn drop(&mut self) {
        drop(self.stop.take());
        drop(self.events.take());
        let worker = self.worker.take().unwrap();
        // Wake a blocking accept if there is no active session.
        let mut wake = self.address;
        if wake.ip().is_unspecified() {
            wake.set_ip(Ipv4Addr::LOCALHOST);
        }
        let wake = wake.into();
        if worker.is_finished() || TcpStream::connect_timeout(&wake, SOCKET_TIMEOUT).is_ok() {
            let _ = worker.join();
        }
    }
}

fn listen(
    listener: TcpListener,
    events: SyncSender<SessionEvent>,
    stop: Receiver<()>,
    camera: Arc<Mutex<CameraView>>,
    capture: CaptureSource,
) {
    while stop.try_recv() == Err(TryRecvError::Empty) {
        match listener.accept() {
            Ok((stream, peer)) => {
                if stop.try_recv() != Err(TryRecvError::Empty) {
                    break;
                }
                let _ =
                    Session::new(stream, &stop, Arc::clone(&camera), capture).run(peer, &events);
                let _ = events.send(SessionEvent::Waiting);
            }
            Err(error)
                if matches!(
                    error.kind(),
                    io::ErrorKind::Interrupted
                        | io::ErrorKind::ConnectionReset
                        | io::ErrorKind::ConnectionAborted
                ) => {}
            Err(error) => {
                let _ = events.send(SessionEvent::ListenerError(error.to_string()));
                break;
            }
        }
    }
}

struct Session<'a> {
    stream: TcpStream,
    stop: &'a Receiver<()>,
    origin: Instant,
    deadline: Instant,
    next_ping: Option<Instant>,
    outstanding_ping: Option<u64>,
    media: StreamControl,
}

impl<'a> Session<'a> {
    fn new(
        stream: TcpStream,
        stop: &'a Receiver<()>,
        camera: Arc<Mutex<CameraView>>,
        capture: CaptureSource,
    ) -> Self {
        let now = Instant::now();
        Self {
            stream,
            stop,
            origin: now,
            deadline: now + FRAME_TIMEOUT,
            next_ping: None,
            outstanding_ping: None,
            media: StreamControl::new(camera, capture, now),
        }
    }

    fn run(mut self, peer: SocketAddr, events: &SyncSender<SessionEvent>) -> io::Result<()> {
        self.stream.set_read_timeout(Some(POLL))?;
        self.stream.set_write_timeout(Some(SOCKET_TIMEOUT))?;
        self.stream.set_nodelay(true)?;
        write_frame(&mut self.stream, Message::Hello(Role::Windows))?;
        if read_frame(&mut self)? != Some(Message::Hello(Role::Android)) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "expected Android HELLO",
            ));
        }
        let now = Instant::now();
        self.deadline = now + FRAME_TIMEOUT;
        self.next_ping = Some(now + PING_INTERVAL);
        self.media
            .start(&mut self.stream, Direction::AndroidCamera)?;
        let _ = events.send(SessionEvent::Paired(peer));

        while let Some(message) = read_frame(&mut self)? {
            let received_at = Instant::now();
            match message {
                Message::Ping(t) => write_frame(&mut self.stream, Message::Pong(t))?,
                Message::Pong(t) => {
                    if self.outstanding_ping == Some(t) {
                        self.outstanding_ping = None;
                        let rtt = Duration::from_micros(self.timestamp_us() - t);
                        let _ = events.try_send(SessionEvent::RoundTrip(rtt));
                    }
                }
                Message::Bye => return Ok(()),
                message => self.media.handle(&mut self.stream, message)?,
            }
            self.deadline = received_at + FRAME_TIMEOUT;
        }
        Ok(())
    }

    fn timestamp_us(&self) -> u64 {
        self.origin.elapsed().as_micros() as u64
    }

    fn check_deadline(&self) -> io::Result<()> {
        if Instant::now() >= self.deadline {
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "control frame deadline expired",
            ));
        }
        Ok(())
    }
}

impl Read for Session<'_> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        // Retain progress inside read_frame across socket timeouts. The deadline
        // from the last valid frame also expires within 5 s of any partial frame.
        loop {
            if self.stop.try_recv() != Err(TryRecvError::Empty) {
                if self.next_ping.is_some() {
                    write_frame(&mut self.stream, Message::Bye)?;
                }
                return Err(io::Error::new(
                    io::ErrorKind::ConnectionAborted,
                    "listener stopped",
                ));
            }
            self.check_deadline()?;
            if self.next_ping.is_some() {
                self.media.tick(&mut self.stream)?;
            }
            if let Some(next) = self.next_ping
                && Instant::now() >= next
            {
                let t = self.timestamp_us();
                write_frame(&mut self.stream, Message::Ping(t))?;
                self.outstanding_ping = Some(t);
                self.next_ping = Some(next + PING_INTERVAL);
            }
            match self.stream.read(buffer) {
                Err(error)
                    if matches!(
                        error.kind(),
                        io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock
                    ) => {}
                result => {
                    self.check_deadline()?;
                    if self.next_ping.is_some() {
                        self.media.check_deadline()?;
                    }
                    return result;
                }
            }
        }
    }
}
