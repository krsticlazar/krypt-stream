//! Decodes the shared recorded IDR directly and through a fake phone's UDP stream.

use std::net::{Ipv4Addr, SocketAddr, TcpStream, UdpSocket};
use std::thread;
use std::time::{Duration, Instant};

use kryptstream::net::fragmentation::fragment_frame;
use kryptstream::net::framing::{read_frame, write_frame};
use kryptstream::net::reassembly::Frame;
use kryptstream::net::session::{CameraStatus, SessionServer};
use kryptstream::protocol::control::{Direction, Message, Role, Stats};
use kryptstream::protocol::media::PATH_OPEN;
use kryptstream::video::{RgbaFrame, VideoDecoder};

const WAIT: Duration = Duration::from_secs(3);
const VECTORS: &str = include_str!("../../testdata/protocol_v1/vectors.tsv");

fn recorded_idr() -> Vec<u8> {
    let hex = VECTORS
        .lines()
        .find_map(|row| row.strip_prefix("access_unit\tidr_frame\t"))
        .unwrap()
        .split('\t')
        .next()
        .unwrap();
    (0..hex.len())
        .step_by(2)
        .map(|index| u8::from_str_radix(&hex[index..index + 2], 16).unwrap())
        .collect()
}

fn check_rgba(frame: &RgbaFrame) {
    assert!(frame.width > 0 && frame.height > 0);
    assert_eq!(
        frame.pixels.len(),
        usize::from(frame.width) * usize::from(frame.height) * 4
    );
    let (pixels, _) = frame.pixels.as_chunks::<4>();
    assert!(pixels.iter().all(|pixel| pixel[3] == 255));
    assert!(
        pixels.iter().any(|pixel| pixel[..3] != [0; 3]),
        "the recorded picture should contain visible color"
    );
}

#[test]
fn recorded_annex_b_decodes_to_rgba() {
    let mut decoder = VideoDecoder::default();
    let mut frame = Frame {
        counter: 0,
        timestamp_us: 0,
        is_idr: true,
        bytes: recorded_idr(),
    };
    let decoded = decoder.decode(&frame).unwrap().unwrap();
    check_rgba(&decoded);
    assert!(!decoder.waiting_for_idr());

    frame.bytes = vec![0, 0, 0, 1, 0x65, 1];
    assert!(decoder.decode(&frame).is_err());
    assert!(decoder.waiting_for_idr());
    frame.is_idr = false;
    frame.bytes = vec![0, 0, 0, 1, 0x41, 1];
    assert!(decoder.decode(&frame).unwrap().is_none());
}

#[test]
fn fake_phone_opens_udp_displays_an_idr_and_restarts_in_the_same_session() {
    let server = SessionServer::listen_on(Ipv4Addr::LOCALHOST).unwrap();
    let mut phone = TcpStream::connect((Ipv4Addr::LOCALHOST, server.port())).unwrap();
    phone.set_read_timeout(Some(WAIT)).unwrap();
    phone.set_write_timeout(Some(WAIT)).unwrap();
    assert_eq!(next_message(&mut phone), Message::Hello(Role::Windows));
    write_frame(&mut phone, Message::Hello(Role::Android)).unwrap();

    let (udp, windows) = open_camera(&mut phone);
    // Wrong-endpoint packets and malformed packets cannot complete the path opening.
    let datagrams = fragment_frame(&recorded_idr(), 0, 0, true).unwrap();
    let other = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    for packet in &datagrams {
        other.send_to(packet, windows).unwrap();
    }
    let oversized = [0; 1300];
    udp.send_to(&oversized, windows).unwrap();
    expect_hello(&udp, windows);
    assert!(!server.display_camera_frame(|_| panic!("frame from unagreed endpoint")));
    assert_eq!(next_message(&mut phone), Message::KeyframeRequest);

    // A legacy phone can request screen sharing while the camera is active.
    write_frame(&mut phone, Message::StartStream(Direction::WindowsScreen)).unwrap();
    write_frame(&mut phone, Message::Ping(42)).unwrap();
    assert_eq!(next_message(&mut phone), Message::Pong(42));
    assert_eq!(server.camera_snapshot().status, CameraStatus::Receiving);

    for packet in datagrams.iter().rev() {
        udp.send_to(packet, windows).unwrap();
    }
    let (width, height) = wait_for_picture(&server);
    let sent = Stats {
        frames: 1,
        udp_bytes: datagrams.iter().map(|packet| packet.len() as u32).sum(),
        dropped_frames: 0,
        width,
        height,
    };
    write_frame(&mut phone, Message::Stats(sent)).unwrap();

    // One missing fragment must time out without another datagram arriving.
    let incomplete = fragment_frame(&recorded_idr(), 1, 1, true).unwrap();
    udp.send_to(&incomplete[0], windows).unwrap();
    assert_eq!(next_message(&mut phone), Message::KeyframeRequest);
    for packet in fragment_frame(&recorded_idr(), 2, 2, true).unwrap() {
        udp.send_to(&packet, windows).unwrap();
    }
    wait_for_picture(&server);

    let Message::Stats(received) = next_message(&mut phone) else {
        panic!("expected the first complete receiver statistics bucket");
    };
    assert_eq!(received.frames, 2);
    assert_eq!(received.dropped_frames, 1);
    assert_eq!((received.width, received.height), (width, height));
    assert_eq!(
        received.udp_bytes,
        2 * sent.udp_bytes + incomplete[0].len() as u32 + oversized.len() as u32
    );
    assert_eq!(server.camera_snapshot().sent, Some(sent));

    server.toggle_camera();
    assert_eq!(next_message(&mut phone), Message::StopStream);
    assert_eq!(server.camera_snapshot().status, CameraStatus::Stopping);
    assert!(!server.display_camera_frame(|_| panic!("stale frame after stop")));
    write_frame(&mut phone, Message::Stats(sent)).unwrap();
    write_frame(&mut phone, Message::StopStream).unwrap();
    wait_for(|| server.camera_snapshot().status == CameraStatus::Idle);

    server.toggle_camera();
    let (udp, restarted) = open_camera(&mut phone);
    assert_ne!(windows.port(), restarted.port());
    for packet in fragment_frame(&recorded_idr(), 3, 3, true).unwrap() {
        udp.send_to(&packet, restarted).unwrap();
    }
    wait_for_picture(&server);
    write_frame(&mut phone, Message::Bye).unwrap();
    wait_for(|| server.camera_snapshot().status == CameraStatus::Idle);
}

fn next_message(phone: &mut TcpStream) -> Message {
    loop {
        match read_frame(phone).unwrap().unwrap() {
            Message::Ping(t) => write_frame(phone, Message::Pong(t)).unwrap(),
            message => return message,
        }
    }
}

fn open_camera(phone: &mut TcpStream) -> (UdpSocket, SocketAddr) {
    assert_eq!(
        next_message(phone),
        Message::StartStream(Direction::AndroidCamera)
    );
    let Message::UdpPort(port) = next_message(phone) else {
        panic!("expected the Windows UDP port");
    };
    let windows = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
    let udp = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    udp.set_read_timeout(Some(WAIT)).unwrap();
    write_frame(phone, Message::UdpPort(udp.local_addr().unwrap().port())).unwrap();
    expect_hello(&udp, windows);
    (udp, windows)
}

fn expect_hello(udp: &UdpSocket, windows: SocketAddr) {
    let mut hello = [0; 2];
    let (len, from) = udp.recv_from(&mut hello).unwrap();
    assert_eq!(from, windows);
    assert_eq!(&hello[..len], &PATH_OPEN);
}

fn wait_for_picture(server: &SessionServer) -> (u16, u16) {
    let mut dimensions = None;
    wait_for(|| {
        server.display_camera_frame(|frame| {
            check_rgba(&frame);
            dimensions = Some((frame.width, frame.height));
        })
    });
    dimensions.unwrap()
}

fn wait_for(mut done: impl FnMut() -> bool) {
    let deadline = Instant::now() + WAIT;
    while !done() {
        assert!(Instant::now() < deadline, "timed out waiting for camera");
        thread::sleep(Duration::from_millis(5));
    }
}
