// Measures OpenH264 encode and decode times on moving synthetic YUV frames.
use std::error::Error;
use std::time::{Duration, Instant};

use openh264::OpenH264API;
use openh264::decoder::Decoder;
use openh264::encoder::{
    Encoder, EncoderConfig, FrameRate, IntraFramePeriod, Profile, RateControlMode, UsageType,
};
use openh264::formats::{YUVSlices, YUVSource};

fn main() -> Result<(), Box<dyn Error>> {
    let mut args = std::env::args().skip(1);
    let frames = match args.next() {
        Some(value) => value.parse::<u32>()?,
        None => 120,
    };
    if frames == 0 || args.next().is_some() {
        return Err("usage: h264_bench [positive frame count]".into());
    }

    for (width, height) in [(1280, 720), (1920, 1080)] {
        benchmark(width, height, frames)?;
    }
    Ok(())
}

fn benchmark(width: usize, height: usize, frames: u32) -> Result<(), Box<dyn Error>> {
    let config = EncoderConfig::new()
        .usage_type(UsageType::ScreenContentRealTime)
        .profile(Profile::Baseline)
        // Measure every frame. Bitrate control in OpenH264 requires frame skipping.
        .rate_control_mode(RateControlMode::Off)
        .max_frame_rate(FrameRate::from_hz(30.0))
        .intra_frame_period(IntraFramePeriod::from_num_frames(60))
        .adaptive_quantization(false)
        .background_detection(false)
        .skip_frames(false);
    let mut encoder = Encoder::with_api_config(OpenH264API::from_source(), config)?;
    let mut decoder = Decoder::new()?;
    let mut luma = vec![0; width * height];
    let chroma = vec![128; width * height / 4];
    let mut packet = Vec::new();
    let mut encode_time = Duration::ZERO;
    let mut decode_time = Duration::ZERO;

    for index in 0..frames {
        for (row, line) in luma.chunks_exact_mut(width).enumerate() {
            let offset = (index as usize * 7 + row / 2) % width;
            for (column, pixel) in line.iter_mut().enumerate() {
                let band = (column + offset) / 48 + row / 32;
                *pixel = if band.is_multiple_of(2) { 48 } else { 192 };
            }
        }
        let source = YUVSlices::new(
            (&luma, &chroma, &chroma),
            (width, height),
            (width, width / 2, width / 2),
        );

        let start = Instant::now();
        let encoded = encoder.encode(&source)?;
        encode_time += start.elapsed();
        packet.clear();
        encoded.write_vec(&mut packet);

        let start = Instant::now();
        let decoded = decoder.decode(&packet)?;
        decode_time += start.elapsed();
        if decoded.map(|frame| frame.dimensions()) != Some((width, height)) {
            return Err(format!("frame {} did not decode at {width}x{height}", index + 1).into());
        }
    }

    let encode_ms = encode_time.as_secs_f64() * 1_000.0 / f64::from(frames);
    let decode_ms = decode_time.as_secs_f64() * 1_000.0 / f64::from(frames);
    println!(
        "{width}x{height}, {frames} frames: encode {encode_ms:.3} ms/frame, decode {decode_ms:.3} ms/frame"
    );
    Ok(())
}
