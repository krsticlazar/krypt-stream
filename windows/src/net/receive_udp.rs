//! Opens the UDP return path, filters by peer, and timestamps incoming media packets.

use std::io;
use std::net::{SocketAddr, UdpSocket};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::SyncSender;
use std::time::{Duration, Instant};

use super::receive_stats::ReceiveStats;
use crate::protocol::media::{PATH_OPEN, decode_datagram};

const HELLO_INTERVAL: Duration = Duration::from_millis(250);
const PATH_TIMEOUT: Duration = Duration::from_secs(5);

pub(super) const POLL: Duration = Duration::from_millis(20);

pub(super) enum Input {
    Datagram(Vec<u8>, Duration),
    Tick(Duration),
}

pub(super) fn receive(
    socket: UdpSocket,
    peer: SocketAddr,
    started: Instant,
    packets: SyncSender<Input>,
    stats: &ReceiveStats,
    stopped: &AtomicBool,
) -> io::Result<()> {
    socket.set_read_timeout(Some(POLL))?;
    socket.set_write_timeout(Some(POLL))?;
    // Read even oversized UDP payloads in full, so Windows does not report
    // WSAEMSGSIZE and the wire byte count includes malformed media.
    let mut buffer = vec![0; 65_536];
    let mut next_hello = Some(started);
    let mut next_tick = started + POLL;
    while !stopped.load(Ordering::Relaxed) {
        let now = Instant::now();
        // Send clock updates in the same order as packets, even during idle
        // reads or a flood of rejected datagrams.
        if now >= next_tick {
            if packets.send(Input::Tick(now - started)).is_err() {
                break;
            }
            next_tick = now + POLL;
        }
        if let Some(next) = next_hello {
            if now >= started + PATH_TIMEOUT {
                return Err(io::Error::new(
                    io::ErrorKind::TimedOut,
                    "no valid UDP media after port exchange",
                ));
            }
            if now >= next {
                socket.send_to(&PATH_OPEN, peer)?;
                next_hello = Some(now + HELLO_INTERVAL);
            }
        }
        let (len, address) = match socket.recv_from(&mut buffer) {
            Ok(result) => result,
            Err(error)
                if matches!(
                    error.kind(),
                    io::ErrorKind::TimedOut
                        | io::ErrorKind::WouldBlock
                        | io::ErrorKind::Interrupted
                ) =>
            {
                continue;
            }
            Err(error) => return Err(error),
        };
        let received_at = started.elapsed();
        let bytes = &buffer[..len];
        if address != peer || bytes == PATH_OPEN {
            continue;
        }
        stats.received(len);
        if decode_datagram(bytes).is_err() {
            continue;
        }
        if next_hello.is_some() && received_at >= PATH_TIMEOUT {
            continue;
        }
        next_hello = None;
        if packets
            .send(Input::Datagram(bytes.to_vec(), received_at))
            .is_err()
        {
            break;
        }
    }
    Ok(())
}
