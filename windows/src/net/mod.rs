//! Provides TCP sessions, control framing, and media fragmentation and reassembly.

#[cfg(windows)]
pub mod adapters;
pub mod fragmentation;
pub mod framing;
pub mod reassembly;
pub mod session;
