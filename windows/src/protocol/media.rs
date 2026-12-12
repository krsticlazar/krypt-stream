//! Defines the v1 media header and validates UDP datagrams before reassembly.

use super::VERSION;

pub const HEADER_LEN: usize = 27;
pub const MAX_DATAGRAM_LEN: usize = 1200;
pub const MAX_PAYLOAD_LEN: usize = MAX_DATAGRAM_LEN - HEADER_LEN;
pub const MAX_FRAGMENTS: usize = 1024;
pub const PATH_OPEN: [u8; 1] = [VERSION];

pub fn decode_path_open(bytes: &[u8]) -> Result<u8, &'static str> {
    if bytes == PATH_OPEN {
        Ok(VERSION)
    } else {
        Err("invalid UDP path-opening packet")
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Header {
    pub version: u8,
    pub mode: u8,
    pub epoch: u16,
    pub frame_counter: u64,
    pub frag_index: u16,
    pub frag_count: u16,
    pub timestamp_us: u64,
    pub flags: u8,
    pub payload_len: u16,
}

impl Header {
    pub fn decode(bytes: &[u8]) -> Result<Self, &'static str> {
        if bytes.len() != HEADER_LEN {
            return Err("wrong media header length");
        }
        let header = Self {
            version: bytes[0],
            mode: bytes[1],
            epoch: u16::from_be_bytes(bytes[2..4].try_into().unwrap()),
            frame_counter: u64::from_be_bytes(bytes[4..12].try_into().unwrap()),
            frag_index: u16::from_be_bytes(bytes[12..14].try_into().unwrap()),
            frag_count: u16::from_be_bytes(bytes[14..16].try_into().unwrap()),
            timestamp_us: u64::from_be_bytes(bytes[16..24].try_into().unwrap()),
            flags: bytes[24],
            payload_len: u16::from_be_bytes(bytes[25..27].try_into().unwrap()),
        };
        header.validate()?;
        Ok(header)
    }

    pub fn encode(self) -> Result<[u8; HEADER_LEN], &'static str> {
        self.validate()?;
        let mut bytes = [0; HEADER_LEN];
        bytes[0] = self.version;
        bytes[1] = self.mode;
        bytes[2..4].copy_from_slice(&self.epoch.to_be_bytes());
        bytes[4..12].copy_from_slice(&self.frame_counter.to_be_bytes());
        bytes[12..14].copy_from_slice(&self.frag_index.to_be_bytes());
        bytes[14..16].copy_from_slice(&self.frag_count.to_be_bytes());
        bytes[16..24].copy_from_slice(&self.timestamp_us.to_be_bytes());
        bytes[24] = self.flags;
        bytes[25..27].copy_from_slice(&self.payload_len.to_be_bytes());
        Ok(bytes)
    }

    fn validate(self) -> Result<(), &'static str> {
        if self.version != VERSION || self.mode != 0 || self.epoch != 0 {
            return Err("invalid v1 media version, mode or epoch");
        }
        if self.flags > 1 {
            return Err("reserved media flag is set");
        }
        if !(1..=MAX_FRAGMENTS).contains(&usize::from(self.frag_count)) {
            return Err("invalid fragment count");
        }
        if self.frag_index >= self.frag_count {
            return Err("fragment index is out of range");
        }
        let len = usize::from(self.payload_len);
        if !(1..=MAX_PAYLOAD_LEN).contains(&len) {
            return Err("invalid fragment payload length");
        }
        if self.frag_index + 1 < self.frag_count && len != MAX_PAYLOAD_LEN {
            return Err("nonfinal fragment must have a full payload");
        }
        Ok(())
    }
}

pub fn decode_datagram(bytes: &[u8]) -> Result<(Header, &[u8]), &'static str> {
    if !(HEADER_LEN..=MAX_DATAGRAM_LEN).contains(&bytes.len()) {
        return Err("invalid media datagram length");
    }
    let (header, payload) = bytes.split_at(HEADER_LEN);
    let header = Header::decode(header)?;
    if payload.len() != usize::from(header.payload_len) {
        return Err("datagram payload does not match its header length");
    }
    Ok((header, payload))
}

pub fn encode_datagram(header: Header, payload: &[u8]) -> Result<Vec<u8>, &'static str> {
    let encoded_header = header.encode()?;
    if payload.len() != usize::from(header.payload_len) {
        return Err("datagram payload does not match its header length");
    }
    let mut bytes = Vec::with_capacity(HEADER_LEN + payload.len());
    bytes.extend_from_slice(&encoded_header);
    bytes.extend_from_slice(payload);
    Ok(bytes)
}
