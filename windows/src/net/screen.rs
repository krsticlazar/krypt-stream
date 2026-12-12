//! Runs capture, conversion, encoding and UDP on separate workers with bounded queues.
//! The encoder retains one I420 picture so an unchanged desktop still sends IDRs.

use std::io;
use std::net::{SocketAddr, UdpSocket};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, SyncSender, TrySendError};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use super::capture::{Capture, CaptureOutput, CaptureSource, FRAME_INTERVAL};
use super::fragmentation::fragment_frame;
use super::media_stats::MediaStats;
use super::receive_udp::POLL;
use super::screen_codec::{HEIGHT, I420Frame, Picture, ScreenEncoder, WIDTH};
use crate::protocol::media::PATH_OPEN;

const PATH_TIMEOUT: Duration = Duration::from_secs(5);
const CAPTURE_FALLBACK_DELAY: Duration = Duration::from_secs(2);
const IDR_INTERVAL: Duration = Duration::from_secs(1);
const REQUEST_INTERVAL: Duration = Duration::from_millis(250);

pub(super) struct Screen {
    shared: Arc<Shared>,
    workers: Vec<JoinHandle<io::Result<()>>>,
}

struct Shared {
    stopped: Arc<AtomicBool>,
    keyframes: Mutex<Keyframes>,
    stats: Arc<MediaStats>,
}

#[derive(Default)]
struct Keyframes {
    pending: bool,
    recovering: bool,
    last_request: Option<Instant>,
}

impl Screen {
    pub(super) fn start(
        socket: UdpSocket,
        peer: SocketAddr,
        origin: Instant,
        counter: Arc<AtomicU64>,
        source: CaptureSource,
    ) -> io::Result<Self> {
        socket.set_read_timeout(Some(POLL))?;
        socket.set_write_timeout(Some(POLL))?;
        let started = Instant::now();
        let mut screen = Self {
            shared: Arc::new(Shared {
                stopped: Arc::new(AtomicBool::new(false)),
                keyframes: Mutex::new(Keyframes::default()),
                stats: Arc::new(MediaStats::new(started)),
            }),
            workers: Vec::new(),
        };
        let (capture, bgra) = mpsc::sync_channel(1);
        let (converted, i420) = mpsc::sync_channel(1);
        let (encoded, pictures) = mpsc::sync_channel(1);
        let output = CaptureOutput {
            frames: capture,
            stats: Arc::clone(screen.stats()),
            origin,
        };

        screen.spawn("screen-udp", move |shared| {
            if wait_for_opening(&socket, peer, started, &shared)? {
                send_video(socket, peer, &counter, pictures, source, output, &shared)?;
            }
            Ok(())
        })?;
        screen.spawn("screen-encode", move |shared| {
            encode(i420, encoded, &shared)
        })?;
        screen.spawn("screen-convert", move |shared| {
            while !shared.stopped() {
                let frame = match bgra.recv_timeout(POLL) {
                    Ok(frame) => frame,
                    Err(mpsc::RecvTimeoutError::Timeout) => continue,
                    Err(mpsc::RecvTimeoutError::Disconnected) => break,
                };
                match converted.try_send(I420Frame::from_bgra(&frame)) {
                    Ok(()) => {}
                    Err(TrySendError::Full(_)) => shared.stats.dropped(1),
                    Err(TrySendError::Disconnected(_)) => break,
                }
            }
            Ok(())
        })?;
        Ok(screen)
    }

    pub(super) fn stats(&self) -> &Arc<MediaStats> {
        &self.shared.stats
    }

    pub(super) fn request_idr(&self) {
        self.shared.keyframes.lock().unwrap().pending = true;
    }

    pub(super) fn check_workers(&mut self) -> io::Result<()> {
        if let Some(index) = self.workers.iter().position(JoinHandle::is_finished) {
            join(self.workers.swap_remove(index))?;
            return Err(io::Error::other("screen pipeline stopped"));
        }
        Ok(())
    }

    fn spawn(
        &mut self,
        name: &str,
        run: impl FnOnce(Arc<Shared>) -> io::Result<()> + Send + 'static,
    ) -> io::Result<()> {
        let shared = Arc::clone(&self.shared);
        self.workers.push(
            thread::Builder::new()
                .name(name.into())
                .spawn(move || run(shared))?,
        );
        Ok(())
    }
}

impl Drop for Screen {
    fn drop(&mut self) {
        self.shared.stopped.store(true, Ordering::Relaxed);
        for worker in self.workers.drain(..) {
            let _ = join(worker);
        }
    }
}

fn join(worker: JoinHandle<io::Result<()>>) -> io::Result<()> {
    worker
        .join()
        .map_err(|_| io::Error::other("screen worker panicked"))?
}

impl Shared {
    fn stopped(&self) -> bool {
        self.stopped.load(Ordering::Relaxed)
    }
}

impl Keyframes {
    fn force(&mut self, now: Instant, periodic: bool) -> bool {
        if periodic || self.recovering {
            return true;
        }
        if self.pending
            && self
                .last_request
                .is_none_or(|last| now - last >= REQUEST_INTERVAL)
        {
            self.last_request = Some(now);
            return true;
        }
        false
    }
}

fn encode(
    frames: Receiver<I420Frame>,
    pictures: SyncSender<Picture>,
    shared: &Shared,
) -> io::Result<()> {
    let mut encoder = ScreenEncoder::new()?;
    let origin = Instant::now();
    let mut next_frame = origin;
    let mut next_idr = origin;
    let mut latest = None;
    while !shared.stopped() {
        let now = Instant::now();
        if now < next_frame {
            thread::sleep(next_frame - now);
            continue;
        }
        let changed = if let Ok(frame) = frames.try_recv() {
            latest = Some(frame);
            shared.stats.dimensions(WIDTH as u16, HEIGHT as u16);
            true
        } else {
            false
        };
        let Some(frame) = &latest else {
            next_frame = now + POLL;
            continue;
        };
        next_frame = (next_frame + FRAME_INTERVAL).max(now + FRAME_INTERVAL / 2);
        let force_idr = shared.keyframes.lock().unwrap().force(now, now >= next_idr);
        if !changed && !force_idr {
            continue;
        }

        if let Some(picture) =
            encoder.encode(frame, force_idr, (now - origin).as_millis() as u64)?
        {
            if picture.is_idr {
                next_idr = now + IDR_INTERVAL;
            }
            if pictures.send(picture).is_err() {
                break;
            }
        } else {
            shared.stats.dropped(1);
        }
    }
    Ok(())
}

fn wait_for_opening(
    socket: &UdpSocket,
    peer: SocketAddr,
    started: Instant,
    shared: &Shared,
) -> io::Result<bool> {
    let mut buffer = vec![0; 65_536];
    while !shared.stopped() {
        let packet = socket.recv_from(&mut buffer);
        if started.elapsed() >= PATH_TIMEOUT {
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "no UDP path opener",
            ));
        }
        match packet {
            Ok((1, from)) if from == peer && buffer[..1] == PATH_OPEN => return Ok(true),
            Ok(_) => {}
            Err(error)
                if matches!(
                    error.kind(),
                    io::ErrorKind::WouldBlock
                        | io::ErrorKind::TimedOut
                        | io::ErrorKind::Interrupted
                ) => {}
            Err(error) => return Err(error),
        }
    }
    Ok(false)
}

fn send_video(
    socket: UdpSocket,
    peer: SocketAddr,
    counter: &AtomicU64,
    pictures: Receiver<Picture>,
    source: CaptureSource,
    output: CaptureOutput,
    shared: &Shared,
) -> io::Result<()> {
    let started = Instant::now();
    let mut capture = Some(source(output.clone(), Arc::clone(&shared.stopped))?);
    let result = (|| {
        let mut waiting_for_idr = true;
        let mut sent_first = false;
        while !shared.stopped() {
            let active = capture.as_ref().unwrap();
            if matches!(active, Capture::Graphics(_))
                && (active.is_finished()
                    || (!sent_first && started.elapsed() >= CAPTURE_FALLBACK_DELAY))
            {
                let _ = capture.take().unwrap().stop();
                capture = Some(Capture::duplication(
                    output.clone(),
                    Arc::clone(&shared.stopped),
                )?);
            }
            if capture.as_ref().unwrap().is_finished()
                || (!sent_first && started.elapsed() >= PATH_TIMEOUT)
            {
                return Err(io::Error::other(
                    "primary monitor capture stopped or produced no video",
                ));
            }
            let picture = match pictures.recv_timeout(POLL) {
                Ok(picture) => picture,
                Err(mpsc::RecvTimeoutError::Timeout) => continue,
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
            };
            if waiting_for_idr && !picture.is_idr {
                shared.stats.dropped(1);
                continue;
            }
            let number = counter
                .try_update(Ordering::Relaxed, Ordering::Relaxed, |next| {
                    next.checked_add(1)
                })
                .map_err(|_| io::Error::other("media frame counter exhausted"))?;
            if send_picture(&socket, peer, number, &picture, shared) {
                shared.stats.completed_frame();
                sent_first = true;
                waiting_for_idr = false;
                if picture.is_idr {
                    let mut requests = shared.keyframes.lock().unwrap();
                    requests.pending = false;
                    requests.recovering = false;
                }
            } else {
                shared.stats.dropped(1);
                waiting_for_idr = true;
                shared.keyframes.lock().unwrap().recovering = true;
            }
        }
        Ok(())
    })();
    shared.stopped.store(true, Ordering::Relaxed);
    result.and(capture.map_or(Ok(()), Capture::stop))
}

fn send_picture(
    socket: &UdpSocket,
    peer: SocketAddr,
    number: u64,
    picture: &Picture,
    shared: &Shared,
) -> bool {
    let Ok(datagrams) =
        fragment_frame(&picture.bytes, number, picture.timestamp_us, picture.is_idr)
    else {
        return false;
    };
    for datagram in datagrams {
        if shared.stopped()
            || !matches!(socket.send_to(&datagram, peer), Ok(len) if len == datagram.len())
        {
            return false;
        }
        shared.stats.datagram(datagram.len());
    }
    true
}
