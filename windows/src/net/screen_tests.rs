//! Exercises both capture backends and a complete control session with a one-frame desktop.

use std::collections::HashSet;
use std::io::{self, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpStream, UdpSocket};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use windows_capture::monitor::{Error, Monitor};

use super::capture::{BgraFrame, Capture, CaptureOutput};
use super::framing::{read_frame, write_frame};
use super::media_stats::MediaStats;
use super::reassembly::{Event, Frame, Reassembler};
use super::screen_codec::{I420Frame, ScreenEncoder};
use super::session::{CameraStatus, SessionEvent, SessionServer};
use crate::protocol::control::{Direction, Message, Role};
use crate::protocol::media::PATH_OPEN;
use crate::video::VideoDecoder;

const WAIT: Duration = Duration::from_secs(3);

#[test]
fn captured_frame_round_trip() {
    match Monitor::primary() {
        Err(Error::NotFound) => {
            writeln!(
                io::stderr().lock(),
                "SKIP captured_frame_round_trip: no primary display"
            )
            .unwrap();
            return;
        }
        result => {
            result.unwrap();
        }
    }
    for backend in ["WGC", "DXGI"] {
        let (frames, incoming) = mpsc::sync_channel(1);
        let origin = Instant::now();
        let output = CaptureOutput {
            frames,
            stats: Arc::new(MediaStats::new(origin)),
            origin,
        };
        let stopped = Arc::new(AtomicBool::new(false));
        let capture = if backend == "WGC" {
            Capture::graphics(output)
        } else {
            Capture::duplication(output, Arc::clone(&stopped))
        }
        .unwrap_or_else(|error| panic!("{backend} did not start: {error}"));
        let frame = incoming.recv_timeout(WAIT);
        stopped.store(true, Ordering::Relaxed);
        match capture.stop() {
            Err(error) if backend == "DXGI" && error.kind() == io::ErrorKind::Unsupported => {
                writeln!(io::stderr().lock(), "SKIP DXGI round trip: {error}").unwrap();
                continue;
            }
            result => result.unwrap_or_else(|error| panic!("{backend}: {error}")),
        }
        let mut frame =
            frame.unwrap_or_else(|error| panic!("{backend} returned no frame: {error}"));

        let count = if backend == "WGC" && !cfg!(debug_assertions) {
            120
        } else {
            1
        };
        let mut encoder = ScreenEncoder::new().unwrap();
        let mut convert_time = Duration::ZERO;
        let mut encode_time = Duration::ZERO;
        let mut combined = Vec::new();
        let mut emitted = 0;
        for index in 0..count {
            if index > 0 {
                // Simulate the captured desktop scrolling. Exclude motion generation from timings.
                frame.pixels.rotate_left(7 * frame.pitch);
            }
            let start = Instant::now();
            let converted = I420Frame::from_bgra(&frame);
            let converted_at = Instant::now();
            let picture = encoder
                .encode(&converted, index % 30 == 0, index * 1000 / 30)
                .unwrap();
            let done = Instant::now();
            convert_time += converted_at - start;
            encode_time += done - converted_at;
            combined.push(done - start);
            if let Some(picture) = picture {
                emitted += 1;
                if index == 0 {
                    let first = Frame {
                        counter: 0,
                        timestamp_us: picture.timestamp_us,
                        is_idr: picture.is_idr,
                        bytes: picture.bytes,
                    };
                    decode_idr(&first);
                }
            } else {
                assert_ne!(index, 0, "first picture was skipped");
            }
        }
        combined.sort_unstable();
        let p95 = combined[(combined.len() * 95).div_ceil(100) - 1];
        let ms = |duration: Duration| duration.as_secs_f64() * 1000.0;
        eprintln!(
            "{backend} {}x{} -> 1280x720, {emitted}/{count} pictures: mean conversion {:.2} ms, encode {:.2} ms, combined {:.2} ms, p95 {:.2} ms, max {:.2} ms",
            frame.width,
            frame.height,
            ms(convert_time) / count as f64,
            ms(encode_time) / count as f64,
            ms(convert_time + encode_time) / count as f64,
            ms(p95),
            ms(*combined.last().unwrap())
        );
    }
}

fn decode_idr(frame: &Frame) {
    assert!(frame.is_idr);
    assert_eq!(&frame.bytes[..6], &[0, 0, 0, 1, 0x67, 66]);
    assert_ne!(
        frame.bytes[6] & 0x40,
        0,
        "missing Constrained Baseline flag"
    );
    let picture = VideoDecoder::default().decode(frame).unwrap().unwrap();
    assert_eq!((picture.width, picture.height), (1280, 720));
}

fn static_desktop(output: CaptureOutput, _: Arc<AtomicBool>) -> io::Result<Capture> {
    let frame = BgraFrame {
        pixels: [30, 180, 224, 255].repeat(320 * 180),
        width: 320,
        height: 180,
        pitch: 320 * 4,
        timestamp_us: output.origin.elapsed().as_micros() as u64,
    };
    output.frames.send(frame).unwrap();
    Ok(Capture::Static)
}

#[test]
fn loopback_static_idrs_switch_stop_and_peer_close() {
    let server = SessionServer::start_with_capture(Ipv4Addr::LOCALHOST, static_desktop).unwrap();
    let mut phone = TcpStream::connect((Ipv4Addr::LOCALHOST, server.port())).unwrap();
    phone.set_read_timeout(Some(WAIT)).unwrap();
    phone.set_nodelay(true).unwrap();
    assert_eq!(next(&mut phone), Message::Hello(Role::Windows));
    send(&mut phone, Message::Hello(Role::Android));
    assert!(matches!(
        server.events().recv_timeout(WAIT),
        Ok(SessionEvent::Paired(_))
    ));

    let mut used = HashSet::new();
    let (camera, camera_addr) = start(&mut phone, Direction::AndroidCamera, &mut used);
    let mut hello = [0; 2];
    assert_eq!(camera.recv_from(&mut hello).unwrap(), (1, camera_addr));
    assert_eq!(hello[..1], PATH_OPEN);

    server.request_direction(Direction::WindowsScreen);
    expect_stop(&mut phone);
    drop(UdpSocket::bind(camera_addr).expect("old camera socket still bound"));
    // A request during the stop handshake is ignored, even if it asks for the outgoing direction.
    send(&mut phone, Message::StartStream(Direction::AndroidCamera));
    send(&mut phone, Message::StopStream);
    let (screen, screen_addr) = offer(&mut phone, Direction::WindowsScreen, &mut used);
    screen.send_to(&PATH_OPEN, screen_addr).unwrap();
    advertise(&mut phone, &screen);
    let wrong = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    wrong.send_to(&PATH_OPEN, screen_addr).unwrap();
    screen.send_to(&[1, 0], screen_addr).unwrap();
    screen
        .set_read_timeout(Some(Duration::from_millis(120)))
        .unwrap();
    assert!(matches!(screen.recv_from(&mut hello), Err(error) if
        matches!(error.kind(), io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock)));
    screen.set_read_timeout(Some(WAIT)).unwrap();
    screen.send_to(&PATH_OPEN, screen_addr).unwrap();

    let clock = Instant::now();
    let mut reassembler = Reassembler::default();
    let first = picture(&screen, screen_addr, clock, &mut reassembler);
    assert_eq!(first.counter, 0);
    decode_idr(&first);
    let requested_at = Instant::now();
    send(&mut phone, Message::KeyframeRequest);
    let requested = picture(&screen, screen_addr, clock, &mut reassembler);
    assert!(requested_at.elapsed() < Duration::from_millis(900));
    assert_eq!(requested.counter, 1);
    decode_idr(&requested);
    let periodic = picture(&screen, screen_addr, clock, &mut reassembler);
    assert_eq!(periodic.counter, 2);
    assert_eq!(periodic.timestamp_us, first.timestamp_us);
    decode_idr(&periodic);
    let stats_deadline = Instant::now() + WAIT;
    let mut reported_frames = 0;
    let mut reported_bytes = 0u64;
    while reported_frames < 2 {
        assert!(
            Instant::now() < stats_deadline,
            "fewer than two frames reported"
        );
        let Message::Stats(stats) = next(&mut phone) else {
            panic!("expected screen sender statistics");
        };
        if stats.frames > 0 {
            assert_eq!((stats.width, stats.height), (1280, 720));
        }
        reported_frames += stats.frames;
        reported_bytes += u64::from(stats.udp_bytes);
    }
    assert!(reported_bytes > 0);

    send(&mut phone, Message::StartStream(Direction::AndroidCamera));
    expect_stop(&mut phone);
    drop(UdpSocket::bind(screen_addr).expect("old screen socket still bound"));
    send(&mut phone, Message::KeyframeRequest);
    send(&mut phone, Message::StopStream);
    let (camera, camera_addr) = start(&mut phone, Direction::AndroidCamera, &mut used);
    assert_eq!(camera.recv_from(&mut hello).unwrap(), (1, camera_addr));

    server.request_direction(Direction::WindowsScreen);
    expect_stop(&mut phone);
    send(&mut phone, Message::StopStream);
    let (screen, screen_addr) = start(&mut phone, Direction::WindowsScreen, &mut used);
    screen.send_to(&PATH_OPEN, screen_addr).unwrap();
    let restarted = picture(&screen, screen_addr, clock, &mut Reassembler::default());
    assert!(restarted.counter > periodic.counter);
    assert!(restarted.timestamp_us > periodic.timestamp_us);
    decode_idr(&restarted);
    server.stop_stream();
    expect_stop(&mut phone);
    drop(UdpSocket::bind(screen_addr).expect("stopped screen socket still bound"));
    send(&mut phone, Message::StopStream);
    send(&mut phone, Message::StartStream(Direction::WindowsScreen));
    send(&mut phone, Message::Ping(42));
    assert_eq!(next(&mut phone), Message::Pong(42));
    assert_eq!(server.camera_snapshot().status, CameraStatus::Idle);

    server.request_direction(Direction::WindowsScreen);
    let (_screen, screen_addr) = start(&mut phone, Direction::WindowsScreen, &mut used);
    drop(phone);
    loop {
        if server.events().recv_timeout(WAIT).unwrap() == SessionEvent::Waiting {
            break;
        }
    }
    drop(UdpSocket::bind(screen_addr).expect("screen socket survived peer EOF"));
}

fn next(phone: &mut TcpStream) -> Message {
    loop {
        match read_frame(phone).unwrap().unwrap() {
            Message::Ping(t) => send(phone, Message::Pong(t)),
            message => return message,
        }
    }
}

fn send(phone: &mut TcpStream, message: Message) {
    write_frame(phone, message).unwrap();
}

fn expect_stop(phone: &mut TcpStream) {
    loop {
        match next(phone) {
            Message::StopStream => return,
            Message::Stats(_) | Message::KeyframeRequest => {}
            message => panic!("expected STOP_STREAM, got {message:?}"),
        }
    }
}

fn start(
    phone: &mut TcpStream,
    direction: Direction,
    used: &mut HashSet<u16>,
) -> (UdpSocket, SocketAddr) {
    let (udp, peer) = offer(phone, direction, used);
    advertise(phone, &udp);
    (udp, peer)
}

fn offer(
    phone: &mut TcpStream,
    direction: Direction,
    used: &mut HashSet<u16>,
) -> (UdpSocket, SocketAddr) {
    assert_eq!(next(phone), Message::StartStream(direction));
    let Message::UdpPort(port) = next(phone) else {
        panic!("expected UDP_PORT")
    };
    assert!(used.insert(port));
    let udp = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    udp.set_read_timeout(Some(WAIT)).unwrap();
    (udp, SocketAddr::from((Ipv4Addr::LOCALHOST, port)))
}

fn advertise(phone: &mut TcpStream, udp: &UdpSocket) {
    send(phone, Message::UdpPort(udp.local_addr().unwrap().port()));
}

fn picture(
    udp: &UdpSocket,
    peer: SocketAddr,
    clock: Instant,
    reassembler: &mut Reassembler,
) -> Frame {
    let mut buffer = [0; 1201];
    // Receivers retry the opener until the first valid fragment.
    udp.set_read_timeout(Some(Duration::from_millis(250)))
        .unwrap();
    let deadline = Instant::now() + WAIT;
    loop {
        assert!(Instant::now() < deadline, "no complete picture");
        let (len, from) = match udp.recv_from(&mut buffer) {
            Ok(packet) => packet,
            Err(error)
                if matches!(
                    error.kind(),
                    io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock
                ) =>
            {
                udp.send_to(&PATH_OPEN, peer).unwrap();
                continue;
            }
            Err(error) => panic!("{error}"),
        };
        assert_eq!(from, peer);
        for event in reassembler.receive(&buffer[..len], clock.elapsed()) {
            if let Event::Completed(frame) = event {
                return frame;
            }
        }
    }
}
