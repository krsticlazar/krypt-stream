# KryptStream

KryptStream is an educational and experimental prototype for direct video streaming between a Windows computer and an Android phone.

## Status

Phases 0–4 are implemented, with intentionally unencrypted video streaming in both directions (phone camera to PC and PC screen to phone) for academic comparison. Testing has been limited to the PC. Verification on a physical phone and on Windows 10 is still pending. Encryption work has yet to begin.

## Requirements

- Windows with Rust's MSVC toolchain, Visual Studio Build Tools with the C++ build tools, and NASM installed and available on `PATH`.
- Android Studio with Android SDK Platform 37 (extension level 2). This project was built and verified only with the JDK bundled with Android Studio (JBR 25). Set `JAVA_HOME` to Android Studio's `jbr` folder and `ANDROID_HOME` to the Android SDK folder. The Gradle wrapper downloads the project's pinned Gradle distribution.
- An Android 13 or newer phone for the app (`minSdk` 33), and a shared local Wi-Fi network or hotspot.

OpenH264 is built from source. Cisco's patent coverage applies only to OpenH264 binaries distributed by Cisco.

## Build

From the repository root, build the Windows app:

```powershell
cargo build --manifest-path windows/Cargo.toml --release
```

Build the Android debug APK:

```powershell
cd android
./gradlew.bat assembleDebug
```

## Run and pair

1. Put the computer and phone on the same Wi-Fi network. If the Wi-Fi blocks devices from talking to each other, connect both to the phone's hotspot, or enable Windows Mobile Hotspot and connect the phone to it.
2. Start KryptStream on Windows. On first listen, Windows Firewall may ask whether to allow the app through the firewall. Allow it on the trusted private network so the phone can connect.
3. Open KryptStream on Android. Scan the QR code shown on Windows, or enter one of the displayed `IPv4:port` addresses manually and tap **Connect**. Android asks for camera permission when connecting; allow it when prompted.
4. After pairing, the phone camera streams to Windows. Select **Switch to PC screen** on Windows to send the computer screen to Android. Switch back with **Switch to phone camera** on Windows or **Share phone camera** on Android. When the stream is stopped, Windows offers **Start camera** and **Share screen**.

## License

MIT
