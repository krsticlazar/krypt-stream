//! Runs the shared v1 TSV fixtures through the Windows wire and reassembly code.

use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::path::Path;
use std::time::Duration;

use kryptstream::net::fragmentation::fragment_frame;
use kryptstream::net::framing::{read_frame, write_frame};
use kryptstream::net::reassembly::{DropReason, Event, Reassembler};
use kryptstream::protocol::access_unit;
use kryptstream::protocol::control::{Message, Stats};
use kryptstream::protocol::media::{
    Header, PATH_OPEN, decode_datagram, decode_path_open, encode_datagram,
};
use kryptstream::protocol::pairing::QrPayload;

struct Vector {
    kind: String,
    name: String,
    bytes: Vec<u8>,
    expected: String,
}

fn fixture(filename: &str) -> String {
    fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../testdata/protocol_v1")
            .join(filename),
    )
    .unwrap()
}

fn vectors() -> Vec<Vector> {
    fixture("vectors.tsv")
        .lines()
        .skip(1)
        .map(|line| {
            let [kind, name, hex, expected]: [&str; 4] =
                line.split('\t').collect::<Vec<_>>().try_into().unwrap();
            Vector {
                kind: kind.into(),
                name: name.into(),
                bytes: (0..hex.len())
                    .step_by(2)
                    .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
                    .collect(),
                expected: expected.into(),
            }
        })
        .collect()
}

fn control_fields(message: Message) -> String {
    match message {
        Message::Hello(role) => format!("type=HELLO version=1 role={}", role as u8),
        Message::StartStream(direction) => {
            format!("type=START_STREAM direction={}", direction as u8)
        }
        Message::StopStream => "type=STOP_STREAM".into(),
        Message::KeyframeRequest => "type=KEYFRAME_REQUEST".into(),
        Message::Ping(t) => format!("type=PING t={t}"),
        Message::Pong(t) => format!("type=PONG t={t}"),
        Message::Stats(Stats {
            frames,
            udp_bytes,
            dropped_frames,
            width,
            height,
        }) => {
            format!(
                "type=STATS frames={frames} udp_bytes={udp_bytes} dropped_frames={dropped_frames} width={width} height={height}"
            )
        }
        Message::Bye => "type=BYE".into(),
        Message::UdpPort(port) => format!("type=UDP_PORT port={port}"),
    }
}

fn header_fields(header: Header) -> String {
    let Header {
        version,
        mode,
        epoch,
        frame_counter,
        frag_index,
        frag_count,
        timestamp_us,
        flags,
        payload_len,
    } = header;
    format!(
        "version={version} mode={mode} epoch={epoch} frame_counter={frame_counter} frag_index={frag_index} frag_count={frag_count} timestamp_us={timestamp_us} flags={flags} payload_len={payload_len}"
    )
}

fn fields(text: &str) -> BTreeMap<&str, &str> {
    text.split_whitespace()
        .map(|token| token.split_once('=').unwrap())
        .collect()
}

#[test]
fn wire_vectors() {
    for Vector {
        kind,
        name,
        bytes,
        expected,
    } in vectors()
    {
        let result: Result<(String, Vec<u8>), String> = match kind.as_str() {
            "control" => read_frame(&mut bytes.as_slice())
                .map_err(|err| err.to_string())
                .map(|message| {
                    let message = message.expect("a vector contains one frame");
                    let mut encoded = Vec::new();
                    write_frame(&mut encoded, message).unwrap();
                    (control_fields(message), encoded)
                }),
            "header" => Header::decode(&bytes)
                .map(|header| (header_fields(header), header.encode().unwrap().to_vec()))
                .map_err(str::to_owned),
            "media" => decode_datagram(&bytes)
                .map(|(header, payload)| {
                    (
                        header_fields(header),
                        encode_datagram(header, payload).unwrap(),
                    )
                })
                .map_err(str::to_owned),
            "udp_hello" => decode_path_open(&bytes)
                .map(|version| (format!("version={version}"), PATH_OPEN.to_vec()))
                .map_err(str::to_owned),
            "qr" => QrPayload::decode(&bytes)
                .map(|qr| {
                    let ips = qr
                        .addresses
                        .iter()
                        .map(ToString::to_string)
                        .collect::<Vec<_>>()
                        .join(",");
                    (
                        format!("version=1 port={} ips={ips}", qr.port),
                        qr.encode().unwrap().into_bytes(),
                    )
                })
                .map_err(str::to_owned),
            "access_unit" => {
                let expected_fields = fields(&expected);
                let idr = expected_fields
                    .get("nal_types")
                    .is_some_and(|value| value.split(',').any(|kind| kind == "5"));
                let types = access_unit::validate(&bytes, idr).unwrap();
                let types = types
                    .iter()
                    .map(u8::to_string)
                    .collect::<Vec<_>>()
                    .join(",");
                assert_eq!(
                    fields(&format!("bytes={} nal_types={types}", bytes.len())),
                    expected_fields,
                    "{name}"
                );
                continue;
            }
            _ => panic!("unknown kind {kind}"),
        };
        if expected.starts_with("reject=") {
            assert!(result.is_err(), "{name}: expected {expected}");
        } else {
            let (decoded, encoded) = result.unwrap_or_else(|err| panic!("{name}: {err}"));
            assert_eq!(fields(&decoded), fields(&expected), "{name}");
            assert_eq!(encoded, bytes, "{name}");
        }
    }
}

#[test]
fn fragmenter_matches_media_vectors() {
    let rows = vectors_by_name();
    let (header, _) = decode_datagram(&rows["idr_0"].bytes).unwrap();
    let datagrams = fragment_frame(
        &rows["idr_frame"].bytes,
        header.frame_counter,
        header.timestamp_us,
        true,
    )
    .unwrap();
    assert_eq!(
        datagrams,
        [rows["idr_0"].bytes.clone(), rows["idr_1"].bytes.clone()]
    );
}

#[test]
fn reassembly_vectors() {
    let rows = vectors_by_name();
    for line in fixture("reassembly.tsv").lines().skip(1) {
        let [name, packets, advance_to, expected]: [&str; 4] =
            line.split('\t').collect::<Vec<_>>().try_into().unwrap();
        let mut receiver = Reassembler::default();
        let mut events = Vec::new();
        for packet in packets.split(',').filter(|packet| !packet.is_empty()) {
            let (vector, time) = packet.split_once('@').unwrap();
            events.extend(receiver.receive(&rows[vector].bytes, milliseconds(time)));
        }
        events.extend(receiver.expire(milliseconds(advance_to)));
        let expected: Vec<_> = expected.split_whitespace().collect();
        assert_eq!(events.len(), expected.len(), "{name}: {events:?}");
        for (event, expected) in events.into_iter().zip(expected) {
            let (action, counter) = expected.split_once('@').unwrap();
            let counter = counter.parse::<u64>().unwrap();
            match event {
                Event::Completed(frame) => {
                    let vector = action.strip_prefix("frame=").expect(name);
                    assert_eq!(frame.counter, counter, "{name}");
                    assert_eq!(frame.bytes, rows[vector].bytes, "{name}");
                }
                Event::Dropped {
                    counter: dropped,
                    reason,
                } => {
                    let reason = match reason {
                        DropReason::Timeout => "timeout",
                        DropReason::Superseded => "superseded",
                        DropReason::Metadata => "metadata",
                        DropReason::Duplicate => "duplicate",
                    };
                    assert_eq!(action.strip_prefix("drop="), Some(reason), "{name}");
                    assert_eq!(dropped, counter, "{name}");
                }
                Event::Gap { .. } => panic!("{name}: unexpected gap"),
            }
        }
    }
}

fn vectors_by_name() -> HashMap<String, Vector> {
    vectors()
        .into_iter()
        .map(|row| (row.name.clone(), row))
        .collect()
}

fn milliseconds(text: &str) -> Duration {
    Duration::from_millis(text.parse().unwrap())
}
