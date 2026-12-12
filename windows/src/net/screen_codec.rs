//! Letterboxes row-pitched BGRA to 720p I420 and encodes v1 Annex-B access units.
//! OpenH264 uses one spatial layer, one thread, and a fixed pair of parameter-set IDs.

use std::io;

use openh264::encoder::{
    BitRate, Complexity, Encoder, EncoderConfig, FrameRate, FrameType, Profile, RateControlMode,
    UsageType,
};
use openh264::formats::YUVSlices;
use openh264::{OpenH264API, Timestamp};

use super::capture::BgraFrame;
use crate::protocol::access_unit::START_CODE;

pub(super) const WIDTH: usize = 1280;
pub(super) const HEIGHT: usize = 720;
const LUMA: usize = WIDTH * HEIGHT;

pub(super) struct I420Frame {
    pixels: Vec<u8>,
    pub(super) timestamp_us: u64,
}

pub(super) struct Picture {
    pub(super) bytes: Vec<u8>,
    pub(super) timestamp_us: u64,
    pub(super) is_idr: bool,
}

impl I420Frame {
    pub(super) fn from_bgra(frame: &BgraFrame) -> Self {
        let mut pixels = vec![128; LUMA * 3 / 2];
        let (y, chroma) = pixels.split_at_mut(LUMA);
        let (u, v) = chroma.split_at_mut(LUMA / 4);
        y.fill(16);

        let width = WIDTH.min(frame.width * HEIGHT / frame.height).max(2) & !1;
        let height = HEIGHT.min(frame.height * WIDTH / frame.width).max(2) & !1;
        let left = ((WIDTH - width) / 2) & !1;
        let top = ((HEIGHT - height) / 2) & !1;
        let columns: Vec<_> = (0..width).map(|x| x * frame.width / width * 4).collect();
        let (column_pairs, _) = columns.as_chunks::<2>();

        // Nearest-neighbor scaling for luma. Average each 2x2 block for chroma.
        for row in (0..height).step_by(2) {
            let source_row = |row| {
                let start = row * frame.height / height * frame.pitch;
                &frame.pixels[start..start + frame.width * 4]
            };
            let source_a = source_row(row);
            let source_b = source_row(row + 1);
            let y_start = (top + row) * WIDTH + left;
            let (y_a, y_b) = y[y_start..].split_at_mut(WIDTH);
            let chroma_start = (top + row) / 2 * (WIDTH / 2) + left / 2;
            for (block, pair) in column_pairs.iter().enumerate() {
                let a = rgb(source_a, pair[0]);
                let b = rgb(source_a, pair[1]);
                let c = rgb(source_b, pair[0]);
                let d = rgb(source_b, pair[1]);
                y_a[2 * block] = luma(a);
                y_a[2 * block + 1] = luma(b);
                y_b[2 * block] = luma(c);
                y_b[2 * block + 1] = luma(d);
                let r = a[0] + b[0] + c[0] + d[0];
                let g = a[1] + b[1] + c[1] + d[1];
                let b = a[2] + b[2] + c[2] + d[2];
                u[chroma_start + block] = (((-38 * r - 74 * g + 112 * b + 512) >> 10) + 128) as u8;
                v[chroma_start + block] = (((112 * r - 94 * g - 18 * b + 512) >> 10) + 128) as u8;
            }
        }
        Self {
            pixels,
            timestamp_us: frame.timestamp_us,
        }
    }

    fn source(&self) -> YUVSlices<'_> {
        let (y, chroma) = self.pixels.split_at(LUMA);
        let (u, v) = chroma.split_at(LUMA / 4);
        YUVSlices::new((y, u, v), (WIDTH, HEIGHT), (WIDTH, WIDTH / 2, WIDTH / 2))
    }
}

fn rgb(row: &[u8], offset: usize) -> [i32; 3] {
    let [b, g, r, _] = row[offset..][..4] else {
        unreachable!()
    };
    [i32::from(r), i32::from(g), i32::from(b)]
}

// BT.601 limited-range integer conversion, matching the video decoder.
fn luma([r, g, b]: [i32; 3]) -> u8 {
    (((66 * r + 129 * g + 25 * b + 128) >> 8) + 16) as u8
}

pub(super) struct ScreenEncoder {
    encoder: Encoder,
    sps: Vec<u8>,
    pps: Vec<u8>,
}

impl ScreenEncoder {
    pub(super) fn new() -> io::Result<Self> {
        let config = EncoderConfig::new()
            // The screen-content preset misses the frame budget on scrolling desktops.
            .usage_type(UsageType::CameraVideoRealTime)
            .profile(Profile::Baseline)
            .complexity(Complexity::Low)
            .rate_control_mode(RateControlMode::Bitrate)
            .bitrate(BitRate::from_bps(5_000_000))
            .max_frame_rate(FrameRate::from_hz(30.0))
            .num_threads(1)
            .scene_change_detect(false)
            .adaptive_quantization(false)
            .background_detection(false)
            .skip_frames(true);
        Ok(Self {
            encoder: Encoder::with_api_config(OpenH264API::from_source(), config)
                .map_err(io::Error::other)?,
            sps: Vec::new(),
            pps: Vec::new(),
        })
    }

    pub(super) fn encode(
        &mut self,
        frame: &I420Frame,
        force_idr: bool,
        timestamp_ms: u64,
    ) -> io::Result<Option<Picture>> {
        if force_idr && !self.sps.is_empty() {
            self.encoder.force_intra_frame();
        }
        let encoded = self
            .encoder
            .encode_at(&frame.source(), Timestamp::from_millis(timestamp_ms))
            .map_err(io::Error::other)?;
        if encoded.frame_type() == FrameType::Skip {
            return Ok(None);
        }

        let mut bytes = Vec::new();
        let mut is_idr = false;
        for index in 0..encoded.num_layers() {
            let layer = encoded.layer(index).unwrap();
            for index in 0..layer.nal_count() {
                let nal = normalized_nal(layer.nal_unit(index).unwrap())?;
                match nal[0] & 0x1f {
                    7 => self.sps = nal.to_vec(),
                    8 => self.pps = nal.to_vec(),
                    kind => {
                        is_idr |= kind == 5;
                        append_nal(&mut bytes, nal);
                    }
                }
            }
        }
        if is_idr {
            if self.sps.is_empty() || self.pps.is_empty() {
                return Err(io::Error::other("OpenH264 IDR is missing parameter sets"));
            }
            let mut idr = Vec::with_capacity(self.sps.len() + self.pps.len() + 8 + bytes.len());
            append_nal(&mut idr, &self.sps);
            append_nal(&mut idr, &self.pps);
            idr.extend_from_slice(&bytes);
            bytes = idr;
        }
        Ok(Some(Picture {
            bytes,
            timestamp_us: frame.timestamp_us,
            is_idr,
        }))
    }
}

fn normalized_nal(bytes: &[u8]) -> io::Result<&[u8]> {
    let nal = bytes
        .strip_prefix(&START_CODE)
        .or_else(|| bytes.strip_prefix(&[0, 0, 1]))
        .ok_or_else(|| io::Error::other("OpenH264 NAL is missing its start code"))?;
    let end = nal
        .iter()
        .rposition(|&byte| byte != 0)
        .ok_or_else(|| io::Error::other("OpenH264 returned an empty NAL"))?;
    Ok(&nal[..=end])
}

fn append_nal(bytes: &mut Vec<u8>, nal: &[u8]) {
    bytes.extend_from_slice(&START_CODE);
    bytes.extend_from_slice(nal);
}
