//! Reads and writes the pairing QR text and parses the manual IPv4 address.

use std::net::{Ipv4Addr, SocketAddrV4};

const QR_PREFIX: &str = "kryptstream://v1/";
pub const MAX_QR_LEN: usize = 1024;

#[derive(Debug, PartialEq, Eq)]
pub struct QrPayload {
    pub port: u16,
    pub addresses: Vec<Ipv4Addr>,
}

impl QrPayload {
    pub fn decode(bytes: &[u8]) -> Result<Self, &'static str> {
        if bytes.len() > MAX_QR_LEN || !bytes.is_ascii() {
            return Err("QR payload must be ASCII and at most 1024 bytes");
        }
        let text = std::str::from_utf8(bytes).unwrap();
        let (port, addresses) = text
            .strip_prefix(QR_PREFIX)
            .and_then(|rest| rest.split_once('/'))
            .ok_or("invalid v1 QR format")?;
        let port = parse_port(port)?;
        let mut candidates = Vec::new();
        for text in addresses.split(',') {
            let address = parse_address(text)?;
            if candidates.contains(&address) {
                return Err("duplicate QR address");
            }
            candidates.push(address);
        }
        Ok(Self {
            port,
            addresses: candidates,
        })
    }

    /// Writes addresses in the caller's route preference order.
    pub fn encode(&self) -> Result<String, &'static str> {
        let mut text = format!("{QR_PREFIX}{}/", self.port);
        for (index, address) in self.addresses.iter().enumerate() {
            if index > 0 {
                text.push(',');
            }
            text.push_str(&address.to_string());
            if text.len() > MAX_QR_LEN {
                return Err("QR payload is too long");
            }
        }
        Self::decode(text.as_bytes())?;
        Ok(text)
    }
}

pub fn parse_manual(text: &str) -> Result<SocketAddrV4, &'static str> {
    let (address, port) = text
        .split_once(':')
        .ok_or("expected an IPv4 address and port")?;
    Ok(SocketAddrV4::new(
        parse_address(address)?,
        parse_port(port)?,
    ))
}

fn parse_port(text: &str) -> Result<u16, &'static str> {
    if text.starts_with('0') || !text.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err("invalid port syntax");
    }
    text.parse().map_err(|_| "port must be in 1–65535")
}

fn parse_address(text: &str) -> Result<Ipv4Addr, &'static str> {
    let address: Ipv4Addr = text.parse().map_err(|_| "invalid IPv4 address syntax")?;
    if !is_pairing_address(address) {
        return Err("invalid first IPv4 octet");
    }
    Ok(address)
}

pub(crate) fn is_pairing_address(address: Ipv4Addr) -> bool {
    let first = address.octets()[0];
    (1..=223).contains(&first) && first != 127
}
