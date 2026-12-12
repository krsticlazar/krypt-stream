// Counts primary-monitor Windows Graphics Capture frames without copying pixels.
use std::convert::Infallible;
use std::error::Error;
use std::thread;
use std::time::Duration;

use windows_capture::capture::{Context, GraphicsCaptureApiHandler};
use windows_capture::frame::Frame;
use windows_capture::graphics_capture_api::InternalCaptureControl;
use windows_capture::monitor::Monitor;
use windows_capture::settings::{
    ColorFormat, CursorCaptureSettings, DirtyRegionSettings, DrawBorderSettings,
    MinimumUpdateIntervalSettings, SecondaryWindowSettings, Settings,
};

#[derive(Default)]
struct Probe {
    frames: u64,
    resolution: Option<(u32, u32)>,
}

impl GraphicsCaptureApiHandler for Probe {
    type Flags = ();
    type Error = Infallible;

    fn new(_: Context<()>) -> Result<Self, Self::Error> {
        Ok(Self::default())
    }

    fn on_frame_arrived(
        &mut self,
        frame: &mut Frame,
        _: InternalCaptureControl,
    ) -> Result<(), Self::Error> {
        self.frames += 1;
        self.resolution = Some((frame.width(), frame.height()));
        Ok(())
    }
}

fn main() -> Result<(), Box<dyn Error>> {
    let settings = Settings::new(
        Monitor::primary()?,
        CursorCaptureSettings::Default,
        DrawBorderSettings::Default,
        SecondaryWindowSettings::Default,
        MinimumUpdateIntervalSettings::Default,
        DirtyRegionSettings::Default,
        ColorFormat::Bgra8,
        (),
    );
    let capture = Probe::start_free_threaded(settings)?;
    let callback = capture.callback();
    thread::sleep(Duration::from_secs(5));
    capture.stop()?;

    let probe = callback.lock();
    println!("Frames received in 5 s: {}", probe.frames);
    let (width, height) = probe.resolution.ok_or("no capture frames received")?;
    println!("Resolution: {width}x{height}");
    Ok(())
}
