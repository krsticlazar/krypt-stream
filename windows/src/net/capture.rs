//! Samples the primary monitor using WGC, with DXGI Desktop Duplication as fallback.
//! Only owned, row-pitched BGRA pixels cross the capture thread boundary.

use std::io;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{SyncSender, TrySendError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use windows_capture::capture::{CaptureControl, Context, GraphicsCaptureApiHandler};
use windows_capture::dxgi_duplication_api::{DxgiDuplicationApi, DxgiDuplicationFormat, Error};
use windows_capture::frame::Frame;
use windows_capture::graphics_capture_api::InternalCaptureControl;
use windows_capture::monitor::Monitor;
use windows_capture::settings::{
    ColorFormat, CursorCaptureSettings, DirtyRegionSettings, DrawBorderSettings,
    MinimumUpdateIntervalSettings, SecondaryWindowSettings, Settings,
};

use super::media_stats::MediaStats;

pub(super) const FRAME_INTERVAL: Duration = Duration::from_nanos(1_000_000_000 / 30);
const DXGI_ERROR_UNSUPPORTED: i32 = 0x887A_0004_u32 as i32;

pub(super) struct BgraFrame {
    pub(super) pixels: Vec<u8>,
    pub(super) width: usize,
    pub(super) height: usize,
    pub(super) pitch: usize,
    pub(super) timestamp_us: u64,
}

#[derive(Clone)]
pub(super) struct CaptureOutput {
    pub(super) frames: SyncSender<BgraFrame>,
    pub(super) stats: Arc<MediaStats>,
    pub(super) origin: Instant,
}

pub(super) type CaptureSource = fn(CaptureOutput, Arc<AtomicBool>) -> io::Result<Capture>;

pub(super) enum Capture {
    Graphics(CaptureControl<GraphicsHandler, io::Error>),
    Duplication(JoinHandle<io::Result<()>>),
    #[cfg(test)]
    Static,
}

impl Capture {
    pub(super) fn start(output: CaptureOutput, stopped: Arc<AtomicBool>) -> io::Result<Self> {
        match Self::graphics(output.clone()) {
            Ok(capture) => Ok(capture),
            Err(_) => Self::duplication(output, stopped),
        }
    }

    pub(super) fn graphics(output: CaptureOutput) -> io::Result<Self> {
        let settings = Settings::new(
            Monitor::primary().map_err(io::Error::other)?,
            CursorCaptureSettings::Default,
            DrawBorderSettings::Default,
            SecondaryWindowSettings::Default,
            MinimumUpdateIntervalSettings::Default,
            DirtyRegionSettings::Default,
            ColorFormat::Bgra8,
            output,
        );
        GraphicsHandler::start_free_threaded(settings)
            .map(Self::Graphics)
            .map_err(io::Error::other)
    }

    pub(super) fn duplication(output: CaptureOutput, stopped: Arc<AtomicBool>) -> io::Result<Self> {
        thread::Builder::new()
            .name("screen-duplication".into())
            .spawn(move || duplicate(output, &stopped))
            .map(Self::Duplication)
    }

    pub(super) fn is_finished(&self) -> bool {
        match self {
            Self::Graphics(worker) => worker.is_finished(),
            Self::Duplication(worker) => worker.is_finished(),
            #[cfg(test)]
            Self::Static => false,
        }
    }

    pub(super) fn stop(self) -> io::Result<()> {
        match self {
            Self::Graphics(worker) => worker.stop().map_err(io::Error::other),
            Self::Duplication(worker) => worker
                .join()
                .map_err(|_| io::Error::other("DXGI worker panicked"))?,
            #[cfg(test)]
            Self::Static => Ok(()),
        }
    }
}

pub(super) struct GraphicsHandler {
    output: CaptureOutput,
    next_sample: Instant,
}

impl GraphicsCaptureApiHandler for GraphicsHandler {
    type Flags = CaptureOutput;
    type Error = io::Error;

    fn new(context: Context<CaptureOutput>) -> io::Result<Self> {
        Ok(Self {
            output: context.flags,
            next_sample: Instant::now(),
        })
    }

    fn on_frame_arrived(&mut self, frame: &mut Frame, _: InternalCaptureControl) -> io::Result<()> {
        let captured = Instant::now();
        if !sample(captured, &mut self.next_sample) {
            return Ok(());
        }
        let mut buffer = frame.buffer().map_err(io::Error::other)?;
        let (width, height, pitch) = (buffer.width(), buffer.height(), buffer.row_pitch());
        self.output
            .publish(captured, width, height, pitch, buffer.as_raw_buffer());
        Ok(())
    }
}

fn duplicate(output: CaptureOutput, stopped: &AtomicBool) -> io::Result<()> {
    let monitor = Monitor::primary().map_err(io::Error::other)?;
    let mut capture = DxgiDuplicationApi::new_options(monitor, &[DxgiDuplicationFormat::Bgra8])
        .map_err(duplication_error)?;
    let mut next_sample = Instant::now();
    while !stopped.load(Ordering::Relaxed) {
        let mut frame = match capture.acquire_next_frame(20) {
            Ok(frame) => frame,
            Err(Error::Timeout) => continue,
            Err(Error::AccessLost) => {
                capture = capture
                    .recreate_options(&[DxgiDuplicationFormat::Bgra8])
                    .map_err(duplication_error)?;
                continue;
            }
            Err(error) => return Err(io::Error::other(error)),
        };
        let captured = Instant::now();
        if sample(captured, &mut next_sample) {
            let mut buffer = frame.buffer().map_err(io::Error::other)?;
            let (width, height, pitch) = (buffer.width(), buffer.height(), buffer.row_pitch());
            output.publish(captured, width, height, pitch, buffer.as_raw_buffer());
        }
    }
    Ok(())
}

fn duplication_error(error: Error) -> io::Error {
    if matches!(&error, Error::WindowsError(error) if error.code().0 == DXGI_ERROR_UNSUPPORTED) {
        io::Error::new(io::ErrorKind::Unsupported, error)
    } else {
        io::Error::other(error)
    }
}

fn sample(now: Instant, next: &mut Instant) -> bool {
    if now < *next {
        return false;
    }
    *next = (*next + FRAME_INTERVAL).max(now + FRAME_INTERVAL / 2);
    true
}

impl CaptureOutput {
    fn publish(&self, captured: Instant, width: u32, height: u32, pitch: u32, pixels: &[u8]) {
        let frame = BgraFrame {
            width: width as usize,
            height: height as usize,
            pitch: pitch as usize,
            pixels: pixels.to_vec(),
            timestamp_us: captured.duration_since(self.origin).as_micros() as u64,
        };
        if let Err(TrySendError::Full(_)) = self.frames.try_send(frame) {
            self.stats.dropped(1);
        }
    }
}
