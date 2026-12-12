# KryptStream

KryptStream is an educational and experimental prototype for direct video streaming between a Windows computer and an Android phone. It supports intentional unencrypted transmission for academic comparison. **There is no encryption yet.**

This prototype has not been verified on a physical phone. Windows 10 is also unverified.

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
4. After pairing, use the Windows buttons **Start camera** and **Share screen**, or the Android direction button, to choose the stream. Android camera sends phone video to Windows; Windows screen sends the computer screen to Android. Use the direction button again to switch.

## License

MIT
