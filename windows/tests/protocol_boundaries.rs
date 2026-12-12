//! Checks v1 boundary conditions that the shared TSV files do not exercise.

use std::io::{self, Read};
use std::time::Duration;

use kryptstream::net::fragmentation::{MAX_FRAME_LEN, fragment_frame};
use kryptstream::net::framing::{read_frame, write_frame};
use kryptstream::net::reassembly::{DropReason, Event, Reassembler};
use kryptstream::protocol::access_unit;
use kryptstream::protocol::control::Message;
use kryptstream::protocol::media::{MAX_DATAGRAM_LEN, MAX_FRAGMENTS, decode_datagram};
use kryptstream::protocol::pairing::{MAX_QR_LEN, QrPayload, parse_manual};

struct OneByteAtATime<'a>(&'a [u8]);

impl Read for OneByteAtATime<'_> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let len = buffer.len().min(1);
        self.0.read(&mut buffer[..len])
    }
}

#[test]
fn framing_handles_split_and_adjacent_messages() {
    let mut bytes = Vec::new();
    write_frame(&mut bytes, Message::Ping(u64::MAX)).unwrap();
    write_frame(&mut bytes, Message::Bye).unwrap();
    let mut reader = OneByteAtATime(&bytes);
    assert_eq!(
        read_frame(&mut reader).unwrap(),
        Some(Message::Ping(u64::MAX))
    );
    assert_eq!(read_frame(&mut reader).unwrap(), Some(Message::Bye));
    assert_eq!(read_frame(&mut reader).unwrap(), None);

    assert_eq!(
        read_frame(&mut &bytes[..2]).unwrap_err().kind(),
        io::ErrorKind::UnexpectedEof
    );
    assert_eq!(
        write_frame(&mut Vec::new(), Message::UdpPort(0))
            .unwrap_err()
            .kind(),
        io::ErrorKind::InvalidInput
    );
}

#[test]
fn maximum_frame_has_a_full_last_fragment() {
    assert!(fragment_frame(&[], 0, 0, false).is_err());
    let bytes = vec![0; MAX_FRAME_LEN + 1];
    assert!(fragment_frame(&bytes, 0, 0, false).is_err());
    let packets = fragment_frame(&bytes[..MAX_FRAME_LEN], 0, 0, false).unwrap();
    assert_eq!(packets.len(), MAX_FRAGMENTS);
    let last = packets.last().unwrap();
    assert_eq!(last.len(), MAX_DATAGRAM_LEN);
    let (header, _) = decode_datagram(last).unwrap();
    assert_eq!(header.frag_index + 1, header.frag_count);
}

#[test]
fn malformed_packet_does_not_advance_counter_or_reset_deadline() {
    let packets = fragment_frame(&[0; MAX_DATAGRAM_LEN], 0, 0, false).unwrap();
    let mut later = fragment_frame(&[1], u64::MAX, 0, true)
        .unwrap()
        .pop()
        .unwrap();
    let mut receiver = Reassembler::default();
    assert!(receiver.receive(&packets[0], Duration::ZERO).is_empty());
    later.push(0);
    assert!(
        receiver
            .receive(&later, Duration::from_millis(99))
            .is_empty()
    );
    assert_eq!(receiver.deadline(), Some(Duration::from_millis(100)));
    later.pop();
    let events = receiver.receive(&later, Duration::from_millis(100));
    assert_eq!(events.len(), 3);
    assert_eq!(
        events[0],
        Event::Dropped {
            counter: 0,
            reason: DropReason::Timeout
        }
    );
    assert_eq!(
        events[1],
        Event::Gap {
            first_missing: 1,
            count: u64::MAX - 1
        }
    );
    assert!(matches!(&events[2], Event::Completed(frame) if frame.counter == u64::MAX));
    assert!(
        receiver
            .receive(&later, Duration::from_millis(100))
            .is_empty()
    );
}

#[test]
fn qr_and_manual_addresses_require_canonical_syntax() {
    assert_eq!(
        parse_manual("223.0.0.255:65535").unwrap().to_string(),
        "223.0.0.255:65535"
    );
    for text in [
        "01.0.0.1:80",
        "1.0.0.1:+80",
        "1.0.0.1:00",
        "224.0.0.1:80",
        "1.0.0.1:80\n",
    ] {
        assert!(parse_manual(text).is_err(), "{text:?}");
    }
    let addresses = (1..=200).map(|last| [192, 168, 0, last].into()).collect();
    assert!(
        QrPayload {
            port: 80,
            addresses
        }
        .encode()
        .is_err()
    );
    assert!(QrPayload::decode(&[b'x'; MAX_QR_LEN + 1]).is_err());
}

#[test]
fn access_unit_rejects_invalid_framing_and_picture_types() {
    assert!(access_unit::validate(&[0, 0, 0, 1, 0x61, 0x80], false).is_ok());
    let invalid = [
        (&[0, 0, 1, 0x61, 0x80][..], false),
        (&[0, 0, 0, 1][..], false),
        (&[0, 0, 0, 1, 0x61, 0x80, 0][..], false),
        (&[0, 0, 0, 1, 0xe1, 0x80][..], false),
        (&[0, 0, 0, 1, 0x67, 0x80][..], false),
        (&[0, 0, 0, 1, 0x61, 0x80][..], true),
        (&[0, 0, 0, 1, 0x65, 0x80][..], true),
        (&[0, 0, 0, 1, 0x61, 0x80, 0, 0, 0, 1, 0x65, 0x80][..], true),
    ];
    for (bytes, is_idr) in invalid {
        assert!(access_unit::validate(bytes, is_idr).is_err(), "{bytes:?}");
    }
}
