//! Splits one frame into v1 UDP datagrams in fragment-index order.

use crate::protocol::VERSION;
use crate::protocol::media::{Header, MAX_FRAGMENTS, MAX_PAYLOAD_LEN, encode_datagram};

pub const MAX_FRAME_LEN: usize = MAX_FRAGMENTS * MAX_PAYLOAD_LEN;

pub fn fragment_frame(
    frame: &[u8],
    frame_counter: u64,
    timestamp_us: u64,
    is_idr: bool,
) -> Result<Vec<Vec<u8>>, &'static str> {
    if !(1..=MAX_FRAME_LEN).contains(&frame.len()) {
        return Err("invalid frame length");
    }
    let chunks = frame.chunks(MAX_PAYLOAD_LEN);
    let frag_count = chunks.len() as u16;
    let mut datagrams = Vec::with_capacity(chunks.len());
    for (index, payload) in chunks.enumerate() {
        let header = Header {
            version: VERSION,
            mode: 0,
            epoch: 0,
            frame_counter,
            frag_index: index as u16,
            frag_count,
            timestamp_us,
            flags: u8::from(is_idr),
            payload_len: payload.len() as u16,
        };
        datagrams.push(encode_datagram(header, payload)?);
    }
    Ok(datagrams)
}
