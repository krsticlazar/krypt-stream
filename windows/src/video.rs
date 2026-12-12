//! Validates complete access units and decodes them into owned RGBA frames.

use openh264::{decoder::Decoder, formats::YUVSource};

use crate::{net::reassembly::Frame, protocol::access_unit};

pub struct RgbaFrame {
    pub width: u16,
    pub height: u16,
    pub pixels: Vec<u8>,
}

#[derive(Default)]
pub struct VideoDecoder {
    decoder: Option<Decoder>,
}

impl VideoDecoder {
    pub fn waiting_for_idr(&self) -> bool {
        self.decoder.is_none()
    }

    pub fn reset(&mut self) {
        self.decoder = None;
    }

    pub fn decode(&mut self, frame: &Frame) -> Result<Option<RgbaFrame>, &'static str> {
        if let Err(error) = access_unit::validate(&frame.bytes, frame.is_idr) {
            self.reset();
            return Err(error);
        }
        if self.waiting_for_idr() && !frame.is_idr {
            return Ok(None);
        }
        let result = self.decode_picture(frame);
        if result.is_err() {
            self.reset();
        }
        result.map(Some)
    }

    fn decode_picture(&mut self, frame: &Frame) -> Result<RgbaFrame, &'static str> {
        if self.decoder.is_none() {
            self.decoder = Some(Decoder::new().map_err(|_| "could not initialize OpenH264")?);
        }
        let picture = self
            .decoder
            .as_mut()
            .unwrap()
            .decode(&frame.bytes)
            .map_err(|_| "OpenH264 rejected the picture")?
            .ok_or("OpenH264 did not return a picture")?;
        let (width, height) = picture.dimensions();
        let mut pixels = vec![0; width * height * 4];
        picture.write_rgba8(&mut pixels);
        Ok(RgbaFrame {
            width: width as u16,
            height: height as u16,
            pixels,
        })
    }
}
