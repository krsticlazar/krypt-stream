//! Exercises the Windows control listener with an Android-role Rust client.

use std::io::{self, Write};
use std::net::{Ipv4Addr, SocketAddrV4, TcpStream};
use std::sync::mpsc::RecvTimeoutError;
use std::time::Duration;

use kryptstream::net::framing::{read_frame, write_frame};
use kryptstream::net::session::{SessionEvent, SessionServer};
use kryptstream::protocol::control::{Message, Role};

const WAIT: Duration = Duration::from_secs(3);

fn connect(server: &SessionServer) -> TcpStream {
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
        server.events().recv_timeout(WAIT).unwrap(),
        SessionEvent::Paired(client.local_addr().unwrap())
    );
    client
}

#[test]
fn loopback_pairs_measures_rtt_and_accepts_again_after_bye_and_eof() {
    let server = SessionServer::start().unwrap();
    let mut client = connect(&server);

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

    let mut client = connect(&server);
    drop(server);
    assert_eq!(read_frame(&mut client).unwrap(), Some(Message::Bye));
    assert_eq!(read_frame(&mut client).unwrap(), None);
}

#[test]
fn valid_prefix_does_not_extend_the_frame_deadline() {
    let server = SessionServer::start().unwrap();
    let mut client = connect(&server);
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
