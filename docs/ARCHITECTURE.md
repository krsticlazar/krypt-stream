# Architecture

TCP carries pairing and stream-control messages. UDP carries video in one direction at a time. Both are unencrypted.

```text
Android camera → CameraEncoderCapture → CameraSender → UDP → Windows camera receive/decode → camera_view
Windows screen → capture → screen conversion/encode → UDP → ScreenReceiver → ScreenPlayback → Android SurfaceView
                    └────────────── TCP control session: pairing, direction changes, and stream setup ──────────────┘
```

## Windows (Rust)

- `windows/src/main.rs` starts the egui window. It falls back from the wgpu renderer to glow if the first renderer fails to start.
- `windows/src/pairing_view.rs` displays the QR code and manual addresses, then shows the connected session.
- `windows/src/camera_view.rs` provides the direction buttons, statistics, and the received phone-camera picture.
- `windows/src/net/session.rs` listens for Android TCP connections and runs the control session.
- `windows/src/net/stream_control.rs` starts, stops, or switches the active media direction. Until authenticated pairing in Phase 5, screen sharing starts only from the Windows UI. Android can request a switch back to the camera.
- For Android camera video, `windows/src/net/receive_udp.rs` receives UDP packets, `reassembly.rs` rebuilds frames, `camera.rs` coordinates receive and decode workers, and `windows/src/video.rs` validates and decodes H.264 into RGBA frames for the UI.
- For Windows screen video, `windows/src/net/capture.rs` captures the screen, `screen.rs` coordinates capture, conversion, encoding and sending, and `screen_codec.rs` converts frames and encodes H.264 with OpenH264.
- `windows/src/net/fragmentation.rs` splits encoded frames into UDP packets. `windows/src/protocol/` defines pairing, control messages, media headers and H.264 access-unit validation shared by the Windows code.

## Android (Kotlin)

- `android/app/src/main/java/io/github/krsticlazar/kryptstream/MainActivity.kt` connects the pairing screen to the session and requests camera permission when needed.
- `PairingScreen.kt` shows QR scanning and manual address entry before pairing, then displays the received screen with a button to switch back to the phone camera.
- `net/AndroidSession.kt` connects to the Windows listener, and `net/SessionControl.kt` runs the TCP control session and heartbeat.
- `net/StreamControl.kt` handles stream setup and teardown, binds media sockets, and relays direction requests.
- For Android camera video, `video/CameraEncoderCapture.kt` supplies camera frames to the encoder, `video/AvcSurfaceEncoder.kt` encodes H.264, and `net/CameraSender.kt` sends the encoded frames over UDP.
- For Windows screen video, `net/ScreenReceiver.kt` receives and reassembles UDP frames, `net/ScreenPlayback.kt` feeds them to `video/AvcSurfaceDecoder.kt`, and `video/ScreenVideo.kt` displays them.
- `net/Fragmentation.kt` and `net/Reassembler.kt` split and rebuild video frames. `protocol/` defines pairing, control messages, media headers and H.264 access-unit handling.
