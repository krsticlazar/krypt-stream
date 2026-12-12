//! Provides TCP sessions, control framing, and media fragmentation and reassembly.

#[cfg(windows)]
pub mod adapters;
mod camera;
#[cfg(windows)]
mod capture;
pub mod fragmentation;
pub mod framing;
mod media_stats;
pub mod reassembly;
mod receive_udp;
#[cfg(windows)]
mod screen;
#[cfg(windows)]
mod screen_codec;
pub mod session;
mod stream_control;

#[cfg(all(test, windows))]
mod screen_tests;
