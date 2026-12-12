//! Reads and writes one length-prefixed message on a blocking byte stream.

use std::io::{self, Read, Write};

use crate::protocol::control::{MAX_MESSAGE_LEN, Message};

/// Returns `None` at EOF between frames. EOF inside a frame is an error.
pub fn read_frame(reader: &mut impl Read) -> io::Result<Option<Message>> {
    let mut prefix = [0; 4];
    match reader.read_exact(&mut prefix[..1]) {
        Ok(()) => (),
        Err(error) if error.kind() == io::ErrorKind::UnexpectedEof => return Ok(None),
        Err(error) => return Err(error),
    }
    reader.read_exact(&mut prefix[1..])?;
    let length = u32::from_be_bytes(prefix) as usize;
    if !(1..=MAX_MESSAGE_LEN).contains(&length) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "invalid control frame length",
        ));
    }
    let mut bytes = [0; MAX_MESSAGE_LEN];
    reader.read_exact(&mut bytes[..length])?;
    Message::decode(&bytes[..length])
        .map(Some)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))
}

pub fn write_frame(writer: &mut impl Write, message: Message) -> io::Result<()> {
    let bytes = message
        .encode()
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidInput, error))?;
    let mut frame = [0; 4 + MAX_MESSAGE_LEN];
    frame[..4].copy_from_slice(&(bytes.len() as u32).to_be_bytes());
    frame[4..4 + bytes.len()].copy_from_slice(&bytes);
    writer.write_all(&frame[..4 + bytes.len()])
}
