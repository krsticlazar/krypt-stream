# KryptStream wire protocol v1

One Windows peer and one Android peer share a TCP connection for control and use
UDP for video in one direction at a time. All v1 traffic is intentionally
unencrypted.

## Byte conventions

`u8`, `u16`, `u32` and `u64` are unsigned integers of 1, 2, 4 and 8 bytes.
Write the most significant byte first (big-endian). Fields are packed in the
listed order with no padding. Compare `u64` counters as unsigned values,
including in Kotlin.

## Pairing

Windows listens on an IPv4 TCP socket on an OS-assigned port and accepts one
session at a time. Android connects. The QR code and the manual address display
use the actual listening port. Both endpoints send `HELLO` as their first frame
and require a v1 `HELLO` with the other device role before continuing. Roles name
devices and stay the same when the direction changes. Windows coordinates
stream changes even if a later deployment reverses the TCP listener role.

The QR text is ASCII, at most 1024 bytes, in the exact form
`kryptstream://v1/<port>/<ipv4>[,<ipv4>...]`. Angle brackets mark fields and
square brackets mark repetition. There is at least one address. Each IPv4
address has four decimal octets in 0–255. The first octet is in 1–223 and is
different from 127. Port is a decimal integer in 1–65535. Use no leading
zeros except for the octet `0`. Reject duplicate addresses, whitespace, escapes,
extra characters and any other version. Windows applies the ordering below to
hardware addresses, then appends non-hardware IEEE 802.11 addresses (such as
Wi-Fi Direct) in ascending numeric order and excludes other virtual adapters,
including Hyper-V, WSL and VPN adapters. List the lowest candidate
IPv4 address on an eligible adapter with the lowest effective IPv4 default-route
metric first. If routes tie, use the lowest candidate address among them.
List the remaining candidates in ascending numeric order. If no eligible
adapter has a default route, use ascending numeric order for the entire list.
If the list exceeds the limit, use manual entry. Android tries the addresses
in order until TCP and `HELLO` succeed, moving to the next candidate if either
fails. Manual entry takes one `ipv4:port` in the same address and port syntax.

## TCP control

A frame is `length:u32 | type:u8 | body`. The length counts the type and body
only. Read exactly four bytes for the length, then exactly that many bytes.
TCP may split a frame across reads or put several frames in one read. The
length must be 1–17 and must match the type's length in this table.

| Type (hex) | Message | Length | Body fields in order |
| --- | --- | ---: | --- |
| `01` | `HELLO` | 3 | `version:u8` = 1, `role:u8` = 1 for Windows or 2 for Android |
| `02` | `START_STREAM` | 2 | `direction:u8` = 1 for Android camera to Windows or 2 for Windows screen to Android |
| `03` | `STOP_STREAM` | 1 | Empty |
| `04` | `KEYFRAME_REQUEST` | 1 | Empty |
| `05` | `PING` | 9 | `t:u64`, the sender's monotonic clock in whole microseconds from a local origin |
| `06` | `PONG` | 9 | `t:u64`, copied verbatim from the corresponding `PING` |
| `07` | `STATS` | 17 | `frames:u32`, `udp_bytes:u32`, `dropped_frames:u32`, `width:u16`, `height:u16` |
| `08` | `BYE` | 1 | Empty |
| `09` | `UDP_PORT` | 3 | `port:u16` in 1–65535 |

After the `HELLO` exchange, either peer may send `BYE` and close. Receipt of
`BYE`, EOF, a socket error or a control protocol error ends the session and
releases its media resources. Reject an out-of-range length before allocating
a body. Unknown types, wrong body lengths, invalid field values, repeated
`HELLO`, out-of-sequence commands and EOF partway through a frame are protocol
errors. Use a 5 s timeout for TCP connection and a separate 5 s timeout for
the `HELLO` exchange. After pairing, end the session after 5 s without a
complete valid control frame, or if a partial frame takes 5 s from its first
byte to finish.

Both peers send a `PING` every second after pairing, including while idle, and
reply to every `PING` with `PONG`. Keep only the latest outstanding ping locally.
Ignore a reply without a matching outstanding `t`. For a match, subtract `t`
from the local monotonic clock and clear the outstanding ping. This measures
network round-trip time.

During streaming, each peer sends `STATS` once per complete local 1 s bucket.
`frames` counts frames sent in full at the sender or displayed at the receiver.
`udp_bytes` counts media datagram bytes sent or received from the agreed
endpoint, including the media header and excluding path-opening packets and
the IP and UDP headers. Multiply by eight for bits per second.
`dropped_frames` counts local frame drops, with each frame counted once in the
bucket where the drop is detected. The dimensions are in pixels. Send both as
zero until known, otherwise both must be positive. Saturate counts at the
largest `u32` value. Discard partial buckets on stop.

## Starting, stopping and switching

1. After pairing, Windows sends `START_STREAM(1)`. A Windows
   `START_STREAM` is a command and starts the specified direction. An Android
   `START_STREAM` requests a direction without changing Android's local
   stream state. Windows silently ignores Android's `START_STREAM(2)` in
   every stream state. Screen sharing starts only from the Windows button
   until phone-initiated start returns in Phase 5 with authenticated pairing
   (BRIEF §17). Windows accepts Android's `START_STREAM(1)` while idle or
   sharing its screen. Windows processes local and remote requests serially
   and ignores changes during a stop or port exchange.
2. On each start, both peers bind a fresh UDP socket on their local TCP
   connection's IPv4 address. Neither peer reuses a local UDP port within the
   same TCP session. If `bind(0)` returns a port already used in this TCP
   session, close that socket and bind again within the exchange timeout.
   Each sends exactly one `UDP_PORT` on TCP after binding.
   The exchange is complete locally once the peer's port is known and the local
   port has been sent. A duplicate or unexpected `UDP_PORT` is a protocol
   error. End the session if binding fails or the exchange takes 5 s.
3. Once its port exchange is complete, the video receiver sends the first UDP
   packet from its media socket to the TCP peer's IPv4 address and advertised
   UDP port. This path-opening packet is exactly one byte, the version `01`. Sending it
   first allows return traffic through a stateful firewall. Repeat every 250 ms
   until a valid media fragment arrives. The video sender waits for this
   packet from the agreed IPv4 address and UDP port before sending any media.
   Send an IDR first. Ignore additional opening packets after the path is open.
   After the port exchange, end the session if the sender waits 5 s for the
   opening packet or the receiver waits 5 s for its first valid fragment.
4. For a switch, Windows first stops its old media pipeline, closes its UDP
   socket and sends `STOP_STREAM`. Android stops its old pipeline, closes its
   socket and echoes `STOP_STREAM` only after teardown. Both discard queued
   media, reassembly and decoder state. Windows waits for the echo before
   sending the new `START_STREAM`. For a stop without a switch, wait for the
   echo and stay idle. The TCP session stays open.

An Android request to switch back to the camera uses step 1 and the same Windows
stop/start sequence. An Android `STOP_STREAM` is always the echo. A stop is
valid only for a stream started on this TCP connection with the port exchange
complete at the endpoint receiving the stop, or as the expected echo. End the
session if the echo takes 5 s. Keep control writes in order, including teardown
echoes. Discard valid in-flight `STATS` and `KEYFRAME_REQUEST` during teardown.
Otherwise these messages require a completed port exchange, and only the video
receiver sends `KEYFRAME_REQUEST`. Use `BYE` to leave from either device.

## UDP media

One datagram is the 27-byte header below followed by exactly `payload_len`
bytes. The entire UDP payload is at most 1200 bytes. Receive into a buffer of
at least 1201 bytes or use an API that reports truncation, so oversized
datagrams cannot pass as valid 1200-byte packets.

| Offset | Field | Type | Meaning |
| ---: | --- | --- | --- |
| 0 | `version` | `u8` | 1 |
| 1 | `mode` | `u8` | 0 (OFF) |
| 2 | `epoch` | `u16` | 0 |
| 4 | `frame_counter` | `u64` | Sender's frame number, shared by all fragments of that frame |
| 12 | `frag_index` | `u16` | Zero-based fragment position |
| 14 | `frag_count` | `u16` | 1–1024 fragments in the frame |
| 16 | `timestamp_us` | `u64` | Capture time in whole microseconds since a local monotonic origin |
| 24 | `flags` | `u8` | Bit 0 is 1 for IDR and 0 otherwise. Bits 1–7 are zero |
| 25 | `payload_len` | `u16` | Fragment bytes, 1–1173 |

Each sender starts its counter at zero on a new TCP connection. Assign the next
counter to each access unit selected for transmission, even if it is too large
to send or only some fragments reach the socket. Keep the counter and timestamp
origin through stops and direction changes. Close the session before a counter
would wrap. Timestamp and flags must match on all fragments. Timestamps are
relative to the sender and cannot measure one-way latency by themselves.

Split the frame into consecutive 1173-byte chunks, except that the last can
have 1–1173 bytes. Send in increasing index order. An exact multiple of 1173
has a full last fragment. Reject an empty frame or one exceeding 1,201,152
bytes (1024 × 1173) before sending. There is no retransmission.

### Reassembly and recovery

- Accept packets only on the current UDP socket, from the IPv4 address and
  UDP port agreed over TCP, in the appropriate stream role. Ignore packets
  before port exchange completes. A media receiver drops malformed datagrams
  before altering reassembly state. Check header length, datagram length,
  version, mode, epoch, flags, fragment count, index less than count, and
  exact payload length. Every fragment except the last must carry 1173 bytes.
- Keep one frame in progress. The first valid fragment after start can have
  any frame counter and any index. Store fragments by index and concatenate
  in index order once all are present. Ignore identical duplicates. If
  fragments of the current frame disagree on count, timestamp or flags, or a
  duplicate has different bytes, discard that frame as lost.
- Start a 100 ms deadline at the first valid fragment of a frame. Drop an
  incomplete frame at the deadline even if no more packets arrive. Process a
  deadline before packets arriving at or after it. A higher counter also
  drops any incomplete frame immediately and starts the new frame. Ignore
  lower counters and any counter already completed or discarded. After the
  first accepted counter, skipped counters count as loss when a later
  counter arrives. Count a discarded frame only once and compute gap counts
  by subtraction, without iterating over missing counters.
- Begin in a state that waits for an IDR. On a lost frame, counter gap,
  invalid access unit or decoder failure, clear the decoder's reference state
  and wait for an IDR again. While waiting, discard completed non-IDR frames.
  Resume normal decoding once a valid IDR with SPS/PPS decodes successfully.
  Decode completed frames in counter order.
- While waiting for an IDR, send `KEYFRAME_REQUEST` immediately on detected
  loss or decode failure, otherwise first send it after waiting 250 ms from
  the end of port exchange. Retry at 250 ms intervals while waiting.
  Keep at least 250 ms between requests, including across recovery episodes
  in one stream. The sender keeps at most one request pending, forwards it to
  the encoder as soon as possible after the UDP path opens, and waits at least
  250 ms between request-driven encoder calls. A pending request is satisfied
  if an IDR is sent before the next call. The sender also emits a periodic IDR
  every 1–2 s.

### Frame payload

One frame carries exactly one H.264 Constrained Baseline access unit (the
NAL units for one encoded picture). Use Annex-B with a four-byte
`00 00 00 01` start code before every NAL unit. Transmit just the start
codes and NAL bytes, with no length prefixes or Annex-B padding bytes. The
sender normalizes encoder output to this format. NAL units can cross fragment
boundaries. B-frames are disabled.

The sender caches the active SPS and PPS (NAL types 7 and 8). Each IDR access
unit begins with the active SPS then PPS used by its slices, before any IDR
slice (type 5). Set the keyframe bit exactly when the unit contains an IDR.
Non-IDR pictures use type 1 slices. Ancillary NAL units such as SEI may
follow the leading SPS/PPS on IDR frames. Send codec configuration only as part
of a picture. Reject empty or misframed NAL units, a forbidden NAL header bit,
a missing picture slice, mixed IDR and non-IDR slices, a flag that disagrees with
the slices, or an IDR without the required leading parameter sets. Use the
codec to validate the bitstream, including parameter-set references. Drop
rejected access units and recover as above.
