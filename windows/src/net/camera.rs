//! Runs the camera receive, reassembly and decode workers with bounded queues.
//! The UI takes decoded frames without blocking the codec.

use std::io;
use std::net::{SocketAddr, UdpSocket};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, SyncSender, TrySendError};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use super::reassembly::{Event, Reassembler};
use super::receive_stats::ReceiveStats;
use super::receive_udp::{self, Input, POLL};
use crate::video::{RgbaFrame, VideoDecoder};

const REQUEST_INTERVAL: Duration = Duration::from_millis(250);

pub(super) struct Camera {
    stopped: Arc<AtomicBool>,
    workers: Vec<JoinHandle<()>>,
    recovery: Arc<Mutex<Recovery>>,
    pub(super) stats: Arc<ReceiveStats>,
}

struct Recovery {
    waiting: bool,
    next_request: Instant,
    last_request: Option<Instant>,
}

impl Camera {
    pub(super) fn start(
        socket: UdpSocket,
        peer: SocketAddr,
    ) -> io::Result<(Self, Receiver<RgbaFrame>)> {
        let started = Instant::now();
        let mut camera = Self {
            stopped: Arc::new(AtomicBool::new(false)),
            workers: Vec::new(),
            recovery: Arc::new(Mutex::new(Recovery {
                waiting: true,
                next_request: started + REQUEST_INTERVAL,
                last_request: None,
            })),
            stats: Arc::new(ReceiveStats::new(started)),
        };

        // Start consumers first so a producer always has someone to wake on teardown.
        let (frames, encoded) = mpsc::sync_channel(3);
        let (display, decoded) = mpsc::sync_channel(2);
        let stopped = Arc::clone(&camera.stopped);
        let stats = Arc::clone(&camera.stats);
        let recovery = Arc::clone(&camera.recovery);
        camera.spawn("camera-decode", move || {
            decode(encoded, display, &stats, &recovery, &stopped);
        })?;

        let (packets, incoming) = mpsc::sync_channel(128);
        let stopped = Arc::clone(&camera.stopped);
        let stats = Arc::clone(&camera.stats);
        camera.spawn("camera-reassembly", move || {
            reassemble(incoming, frames, &stats, &stopped);
        })?;

        let stopped = Arc::clone(&camera.stopped);
        let stats = Arc::clone(&camera.stats);
        camera.spawn("camera-udp", move || {
            if receive_udp::receive(socket, peer, started, packets, &stats, &stopped).is_err() {
                stopped.store(true, Ordering::Relaxed);
            }
        })?;
        Ok((camera, decoded))
    }

    pub(super) fn failed(&self) -> bool {
        self.stopped.load(Ordering::Relaxed) || self.workers.iter().any(JoinHandle::is_finished)
    }

    pub(super) fn request_due(&self) -> bool {
        let recovery = self.recovery.lock().unwrap();
        let now = Instant::now();
        recovery.waiting
            && now >= recovery.next_request
            && recovery
                .last_request
                .is_none_or(|last| now >= last + REQUEST_INTERVAL)
    }

    pub(super) fn request_sent(&self) {
        self.recovery.lock().unwrap().last_request = Some(Instant::now());
    }

    fn spawn(&mut self, name: &str, run: impl FnOnce() + Send + 'static) -> io::Result<()> {
        self.workers
            .push(thread::Builder::new().name(name.into()).spawn(run)?);
        Ok(())
    }
}

impl Drop for Camera {
    fn drop(&mut self) {
        self.stopped.store(true, Ordering::Relaxed);
        for worker in self.workers.drain(..) {
            let _ = worker.join();
        }
    }
}

fn reassemble(
    packets: Receiver<Input>,
    frames: SyncSender<Event>,
    stats: &ReceiveStats,
    stopped: &AtomicBool,
) {
    let mut reassembler = Reassembler::default();
    while !stopped.load(Ordering::Relaxed) {
        let events = match packets.recv() {
            Ok(Input::Datagram(bytes, received_at)) => reassembler.receive(&bytes, received_at),
            Ok(Input::Tick(now)) => reassembler.expire(now).into_iter().collect(),
            Err(_) => break,
        };
        for event in events {
            match event {
                Event::Dropped { .. } => stats.dropped(1),
                Event::Gap { count, .. } => stats.dropped(count),
                Event::Completed(_) => {}
            }
            if frames.send(event).is_err() {
                return;
            }
        }
    }
}

fn decode(
    frames: Receiver<Event>,
    display: SyncSender<RgbaFrame>,
    stats: &ReceiveStats,
    recovery: &Mutex<Recovery>,
    stopped: &AtomicBool,
) {
    let mut decoder = VideoDecoder::default();
    while !stopped.load(Ordering::Relaxed) {
        let frame = match frames.recv_timeout(POLL) {
            Ok(Event::Completed(frame)) => frame,
            Ok(Event::Dropped { .. } | Event::Gap { .. }) => {
                decoder.reset();
                recovery.lock().unwrap().lost();
                continue;
            }
            Err(mpsc::RecvTimeoutError::Timeout) => continue,
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        };
        match decoder.decode(&frame) {
            Ok(Some(frame)) => {
                recovery.lock().unwrap().waiting = false;
                stats.decoded(&frame);
                match display.try_send(frame) {
                    Ok(()) => {}
                    Err(TrySendError::Full(_)) => stats.dropped(1),
                    Err(TrySendError::Disconnected(_)) => break,
                }
            }
            Ok(None) => stats.dropped(1),
            Err(_) => {
                stats.dropped(1);
                recovery.lock().unwrap().lost();
            }
        }
    }
}

impl Recovery {
    fn lost(&mut self) {
        self.waiting = true;
        self.next_request = Instant::now();
    }
}
