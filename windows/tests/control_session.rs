//! Exercises the Windows control listener with an Android-role Rust client.

use std::io::{self, Write};
use std::net::{Ipv4Addr, SocketAddrV4, TcpStream, UdpSocket};
use std::sync::mpsc::RecvTimeoutError;
use std::time::Duration;

use kryptstream::net::framing::{read_frame, write_frame};
use kryptstream::net::session::{SessionEvent, SessionServer};
use kryptstream::protocol::control::{Direction, Message, Role};

const WAIT: Duration = Duration::from_secs(3);

fn connect(server: &SessionServer) -> (TcpStream, u16) {
    let address = SocketAddrV4::new(Ipv4Addr::LOCALHOST, server.port()).into();
    let mut client = TcpStream::connect_timeout(&address, WAIT).unwrap();
    client.set_read_timeout(Some(WAIT)).unwrap();
    client.set_write_timeout(Some(WAIT)).unwrap();
    client.set_nodelay(true).unwrap();
    assert_eq!(
        read_frame(&mut client).unwrap(),
        Some(Message::Hello(Role::Windows))
    );
    write_frame(&mut client, Message::Hello(Role::Android)).unwrap();
    assert_eq!(
        read_frame(&mut client).unwrap(),
        Some(Message::StartStream(Direction::AndroidCamera))
    );
    let Some(Message::UdpPort(port)) = read_frame(&mut client).unwrap() else {
        panic!("expected Windows UDP port");
    };
    assert_eq!(
        server.events().recv_timeout(WAIT).unwrap(),
        SessionEvent::Paired(client.local_addr().unwrap())
    );
    (client, port)
}

#[test]
fn loopback_pairs_measures_rtt_and_accepts_again_after_bye_and_eof() {
    let server = SessionServer::listen_on(Ipv4Addr::LOCALHOST).unwrap();
    let (mut client, _) = connect(&server);

    let mut ping = Vec::new();
    write_frame(&mut ping, Message::Ping(42)).unwrap();
    client.write_all(&ping[..2]).unwrap();
    // Let a blocking socket read time out in the middle of this frame.
    std::thread::sleep(Duration::from_millis(200));
    client.write_all(&ping[2..]).unwrap();
    let mut echoed = false;
    let mut timestamp = None;
    while !echoed || timestamp.is_none() {
        match read_frame(&mut client).unwrap() {
            Some(Message::Pong(42)) => echoed = true,
            Some(Message::Ping(t)) => timestamp = Some(t),
            other => panic!("expected PONG or PING, got {other:?}"),
        }
    }
    let timestamp = timestamp.unwrap();
    write_frame(&mut client, Message::Pong(timestamp.wrapping_add(1))).unwrap();
    assert_eq!(
        server.events().recv_timeout(Duration::from_millis(150)),
        Err(RecvTimeoutError::Timeout)
    );
    write_frame(&mut client, Message::Pong(timestamp)).unwrap();
    assert!(matches!(
        server.events().recv_timeout(WAIT).unwrap(),
        SessionEvent::RoundTrip(_)
    ));

    write_frame(&mut client, Message::Bye).unwrap();
    assert_eq!(
        server.events().recv_timeout(WAIT).unwrap(),
        SessionEvent::Waiting
    );
    assert_eq!(read_frame(&mut client).unwrap(), None);
    drop(connect(&server));
    assert_eq!(
        server.events().recv_timeout(WAIT).unwrap(),
        SessionEvent::Waiting
    );

    let (mut client, _) = connect(&server);
    drop(server);
    assert_eq!(read_frame(&mut client).unwrap(), Some(Message::Bye));
    assert_eq!(read_frame(&mut client).unwrap(), None);
}

#[test]
fn valid_prefix_does_not_extend_the_frame_deadline() {
    let server = SessionServer::listen_on(Ipv4Addr::LOCALHOST).unwrap();
    let (mut client, port) = connect(&server);
    // Finish the media exchanges before measuring the independent TCP frame deadline.
    let udp = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    udp.set_read_timeout(Some(WAIT)).unwrap();
    write_frame(
        &mut client,
        Message::UdpPort(udp.local_addr().unwrap().port()),
    )
    .unwrap();
    let mut hello = [0; 2];
    let (len, from) = udp.recv_from(&mut hello).unwrap();
    assert_eq!(from.port(), port);
    assert_eq!(&hello[..len], &[1]);
    server.toggle_camera();
    loop {
        match read_frame(&mut client).unwrap() {
            Some(Message::StopStream) => break,
            Some(Message::Ping(t)) => write_frame(&mut client, Message::Pong(t)).unwrap(),
            Some(Message::KeyframeRequest) => continue,
            message => panic!("expected STOP_STREAM, got {message:?}"),
        }
    }
    write_frame(&mut client, Message::StopStream).unwrap();
    client.write_all(&[0, 0, 0, 9, 5]).unwrap();
    std::thread::sleep(Duration::from_secs(3));
    client.write_all(&[0]).unwrap();
    assert_eq!(
        server.events().recv_timeout(WAIT).unwrap(),
        SessionEvent::Waiting
    );
    // Drain any heartbeat frames written while the incomplete PING was pending.
    loop {
        match read_frame(&mut client) {
            Ok(Some(Message::Ping(_))) => continue,
            Ok(None) => break,
            Err(error) if error.kind() == io::ErrorKind::ConnectionReset => break,
            other => panic!("expected PING or a closed session, got {other:?}"),
        }
    }
}
