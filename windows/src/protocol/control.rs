//! Encodes and validates the type and body inside a TCP control frame.

use super::VERSION;

pub const MAX_MESSAGE_LEN: usize = 17;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    Windows = 1,
    Android = 2,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    AndroidCamera = 1,
    WindowsScreen = 2,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Stats {
    pub frames: u32,
    pub udp_bytes: u32,
    pub dropped_frames: u32,
    pub width: u16,
    pub height: u16,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Message {
    Hello(Role),
    StartStream(Direction),
    StopStream,
    KeyframeRequest,
    Ping(u64),
    Pong(u64),
    Stats(Stats),
    Bye,
    UdpPort(u16),
}

impl Message {
    pub fn decode(bytes: &[u8]) -> Result<Self, &'static str> {
        let message = match bytes {
            [1, version, role] => {
                if *version != VERSION {
                    return Err("unsupported HELLO version");
                }
                Self::Hello(match role {
                    1 => Role::Windows,
                    2 => Role::Android,
                    _ => return Err("invalid device role"),
                })
            }
            [2, direction] => Self::StartStream(match direction {
                1 => Direction::AndroidCamera,
                2 => Direction::WindowsScreen,
                _ => return Err("invalid stream direction"),
            }),
            [3] => Self::StopStream,
            [4] => Self::KeyframeRequest,
            [5, body @ ..] if body.len() == 8 => {
                Self::Ping(u64::from_be_bytes(body.try_into().unwrap()))
            }
            [6, body @ ..] if body.len() == 8 => {
                Self::Pong(u64::from_be_bytes(body.try_into().unwrap()))
            }
            [7, body @ ..] if body.len() == 16 => Self::Stats(Stats {
                frames: u32::from_be_bytes(body[0..4].try_into().unwrap()),
                udp_bytes: u32::from_be_bytes(body[4..8].try_into().unwrap()),
                dropped_frames: u32::from_be_bytes(body[8..12].try_into().unwrap()),
                width: u16::from_be_bytes(body[12..14].try_into().unwrap()),
                height: u16::from_be_bytes(body[14..16].try_into().unwrap()),
            }),
            [8] => Self::Bye,
            [9, high, low] => Self::UdpPort(u16::from_be_bytes([*high, *low])),
            [1..=9, ..] => return Err("wrong control message length"),
            _ => return Err("unknown or missing control message type"),
        };
        message.validate()?;
        Ok(message)
    }

    pub fn encode(self) -> Result<Vec<u8>, &'static str> {
        self.validate()?;
        let mut bytes = Vec::with_capacity(MAX_MESSAGE_LEN);
        match self {
            Self::Hello(role) => bytes.extend_from_slice(&[1, VERSION, role as u8]),
            Self::StartStream(direction) => bytes.extend_from_slice(&[2, direction as u8]),
            Self::StopStream => bytes.push(3),
            Self::KeyframeRequest => bytes.push(4),
            Self::Ping(t) => {
                bytes.push(5);
                bytes.extend_from_slice(&t.to_be_bytes());
            }
            Self::Pong(t) => {
                bytes.push(6);
                bytes.extend_from_slice(&t.to_be_bytes());
            }
            Self::Stats(stats) => {
                bytes.push(7);
                bytes.extend_from_slice(&stats.frames.to_be_bytes());
                bytes.extend_from_slice(&stats.udp_bytes.to_be_bytes());
                bytes.extend_from_slice(&stats.dropped_frames.to_be_bytes());
                bytes.extend_from_slice(&stats.width.to_be_bytes());
                bytes.extend_from_slice(&stats.height.to_be_bytes());
            }
            Self::Bye => bytes.push(8),
            Self::UdpPort(port) => {
                bytes.push(9);
                bytes.extend_from_slice(&port.to_be_bytes());
            }
        }
        Ok(bytes)
    }

    fn validate(self) -> Result<(), &'static str> {
        match self {
            Self::Stats(stats) if (stats.width == 0) != (stats.height == 0) => {
                Err("STATS dimensions must both be zero or both positive")
            }
            Self::UdpPort(0) => Err("UDP port must be positive"),
            _ => Ok(()),
        }
    }
}
