//! Provides TCP sessions, control framing, and media fragmentation and reassembly.

#[cfg(windows)]
pub mod adapters;
mod camera;
pub mod fragmentation;
pub mod framing;
pub mod reassembly;
mod receive_stats;
mod receive_udp;
pub mod session;
mod stream_control;
