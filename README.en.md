# AwaCast

<img src="assets/icon/awacast-icon.svg" align="right" width="96" height="96" alt="AwaCast Logo" />

**Low-Latency Android Camera & Screen Casting Tool for Windows**

[简体中文](README.md) · **English**

Turn your Android device into a high-frame-rate Windows virtual camera, screen mirror, and low-latency audio input source over USB (ADB) or Wi-Fi. Supports active pull modes (RTSP / MJPEG) and built-in MediaMTX ingest (SRT / RTMP / WebRTC WHIP) with native hardware-accelerated preview and remote camera controls.

![Android](https://img.shields.io/badge/Android-nl.awa.cast-8F4A4C?logo=android&logoColor=white)
![Windows](https://img.shields.io/badge/Windows%2010%20%7C%2011-x64-0078D4?logo=windows&logoColor=white)
![License](https://img.shields.io/badge/License-GPLv3-blue)

<br clear="right" />

---

## Core Features

- **Local Peer-to-Peer Transport**: Open-source under GPL-3.0. All media streams and control commands stay strictly within your local network or USB connection, with zero cloud relays or telemetry.
- **Native 120fps+ Zero-Copy Preview & Dual Virtual Camera**: Powered by FFmpeg hardware decoding (D3D11VA / CUDA) and triple-buffered Win32 Named Shared Memory rendered directly via Flutter's native `Texture` at 120fps+. Virtual camera outputs **native zero-copy NV12** using Windows 11 `MFCreateVirtualCamera` (Media Foundation) by default with automatic DirectShow fallback on Windows 10 (and manual switching in Settings).
- **Low-Latency WASAPI Audio & A/V Sync**: Dedicated Windows WASAPI output routing (compatible with virtual audio cables such as VB-Cable) featuring a 20 ms buffer preset, hardware output latency calibration, and dynamic A/V lip-sync compensation.
- **High-Refresh Screen Capture & Remote Camera Control**: Supports up to 1440p 120fps `MediaProjection` screen capture. Camera mode provides desktop remote controls (lens switch, flash, exposure compensation, tap-to-focus/metering) alongside a non-linear optical-detent zoom dial and multi-aspect framing (`1:1`, `4:3`, `16:9`, Full).
- **Multi-Protocol Transport & Auto-Discovery**: Supports `_awacast._tcp` mDNS LAN discovery and one-click `adb forward` / `adb reverse` port forwarding. Bundles MediaMTX to support both pull modes (RTSP / MJPEG) and push ingest (SRT / RTMP / WHIP).
- **Dual UI Engines & Dynamic Themes**: Live switching between Material 3 Expressive and Miuix UI styles across both Android and Windows, with dynamic color presets and dark / pure-black themes.

---

## Quickstart

1. **Download**: Grab the Windows installer (`AwaCast-v*-windows-x86_64-setup.exe` or `AwaCast-v*-windows-x86_64-portable.zip`) and Android APK (`AwaCast-v*-android-arm64-v8a.apk` for 64-bit, `armeabi-v7a` for 32-bit, or `universal`) from [Releases](../../releases).
2. **Install & Prepare**: Install and launch AwaCast on both devices:
   - **Wi-Fi**: Connect your phone and PC to the same local network.
   - **USB**: Enable **USB Debugging** in Android Developer Options and connect via USB cable.
3. **Connect**: Select your device in the desktop discovery list (or USB list). Once connected, pick the **AwaCast** virtual camera and audio device in OBS, Zoom, Discord, or other desktop apps.

---

<details>
<summary><strong>Protocol & Codec Matrix (Click to Expand)</strong></summary>

| Mode | Protocol | Video Codecs | Audio Codecs | Transport | Typical Use Case |
| :--- | :--- | :--- | :--- | :--- | :--- |
| **Pull (Phone → PC)** | **RTSP** | H.264 / H.265 (HEVC) / AV1 | Opus / AAC / PCM (companion) | USB (`adb forward`) / Wi-Fi | Default high-FPS webcam & screen mirror with remote camera control |
| **Pull (Phone → PC)** | **MJPEG HTTP** | Hardware JPEG | Companion RTSP PCM | USB / Wi-Fi | Basic compatibility fallback |
| **Push (MediaMTX)** | **SRT (Caller → Listener)** | H.264 / H.265 | Opus / AAC | Wi-Fi / USB Tethering (UDP) | Packet-loss-resilient low-latency wireless streaming |
| **Push (MediaMTX)** | **RTMP / Enhanced RTMP** | H.264 / H.265 / AV1 | AAC | USB (`adb reverse`) / Wi-Fi | High-bitrate wired/wireless push |
| **Push (MediaMTX)** | **RTSP Push** | H.264 / H.265 | Opus / AAC | USB (`adb reverse`) / Wi-Fi | Low-overhead push with optional authentication |
| **Push (MediaMTX)** | **WebRTC (WHIP)** | H.264 / VP8 / VP9 / AV1 | Opus | Wi-Fi / USB Tethering (UDP) | Low-latency interactive browser/desktop ingest |

</details>

<details>
<summary><strong>Architecture Overview (Click to Expand)</strong></summary>

- **Preview**: Triple-buffered Win32 Named Shared Memory (`Local\AwaCast_Preview_<pid>`) + Flutter native `Texture` renderer
- **Discovery & Transport**: `_awacast._tcp` mDNS auto-discovery, one-click `adb forward` / `adb reverse`, bundled MediaMTX sidecar
- **Audio & Sync**: Dedicated WASAPI output routing + hardware latency calibration and dynamic A/V sync

```text
┌─────────────────────────────────────┐         USB (ADB) / Wi-Fi (_awacast._tcp)         ┌───────────────────────────────────────────┐
│  Android App (android/ · nl.awa.cast)│ ────────────────────────────────────────────────► │  Rust Core (core/ · awacast-core)         │
│  • Kotlin + Compose (Miuix / M3E)   │   RTSP / MJPEG / SRT / RTMP / WHIP + HTTP /ctl    │  • FFmpeg 9.1 HW Decode (D3D11VA/CUDA)    │
│  • CameraX + RootEncoder + WebRTC   │ ◄──────────────────────────────────────────────── │  • WASAPI Audio + A/V Sync + ADB Manager  │
│  • MediaProjection Screen Capture   │                                                   │  • MediaMTX Sidecar + NV12 MF/DShow VCam│
└─────────────────────────────────────┘                                                   └─────────────────────┬─────────────────────┘
                                                                                                                │ Win32 Named SHM (RGBA32)
                                                                                                                │ + Localhost JSON API
                                                                                                                ▼
                                                                                          ┌───────────────────────────────────────────┐
                                                                                          │  Flutter Desktop (desktop/)               │
                                                                                          │  • awacast-desktop.exe (Win32 + Texture)  │
                                                                                          │  • flutter_miuix + Material 3 Expressive  │
                                                                                          └───────────────────────────────────────────┘
```

</details>

---

## Build from Source

### Clone Repository
```powershell
git clone https://github.com/ShintoKosei/AwaCast.git
```

### Prerequisites
- **Android**: JDK 21, Android SDK (API 37.1)
- **Windows Desktop**: Visual Studio 2022 (MSVC x64 C++), Rust toolchain (Edition 2024), FFmpeg 9.1 shared dev libs (`FFMPEG_DIR`), `libclang` (`LIBCLANG_PATH`), Flutter SDK (Windows desktop enabled), optional NSIS (`makensis`)

### Preparing Third-Party Dependencies (Fresh Clone)
Large third-party runtime binaries are excluded from Git. Before building the Windows desktop bundle on a fresh clone:
1. **FFmpeg 9.1 & libclang**: Set `FFMPEG_DIR` (pointing to the FFmpeg 9.1 shared dev root containing `bin/`, `include/`, `lib/`) and `LIBCLANG_PATH` (for `bindgen`).
2. **MediaMTX**: Run `.\scripts\fetch-mediamtx.ps1` to download `third_party/mediamtx/mediamtx.exe` and its license file.
3. **ADB Platform-Tools**: Copy `adb.exe`, `AdbWinApi.dll`, and `AdbWinUsbApi.dll` from Android SDK `platform-tools` into `third_party/adb/`.
> Both native virtual camera DLLs (`native/dshow-vcam` and `native/mf-vcam`) are built automatically via CMake during the Windows desktop build.

### 1. Build Android APK (`nl.awa.cast`)
```powershell
cd android
.\gradlew.bat testDebugUnitTest assembleDebug assembleRelease --no-daemon --console=plain
```
- Debug APK (`nl.awa.cast.dev`): `android/app/build/outputs/apk/debug/app-debug.apk`
- Release APK (`nl.awa.cast`): `android/app/build/outputs/apk/release/app-release.apk`

### 2. Build & Test Rust Core (`awacast-core.exe`)
```powershell
cd core
cargo test
cargo build --release
```

### 3. Build & Test Flutter Desktop (`awacast-desktop.exe`)
```powershell
cd desktop
flutter pub get
flutter analyze --no-fatal-infos --no-fatal-warnings lib/
flutter test
flutter build windows --release
```

### 4. Package Windows Installer & Portable ZIP
```powershell
.\scripts\build-desktop-release.ps1
```
Outputs in `dist/`:
- `AwaCast-v<version>-windows-x86_64-setup.exe` (NSIS installer, registers DirectShow & Win11 MF virtual camera + optional local firewall rule)
- `AwaCast-v<version>-windows-x86_64-portable.zip` (self-contained portable bundle with vcam register/unregister scripts)
- Android Release builds stage `AwaCast-v<version>-android-{arm64-v8a,armeabi-v7a,universal}.apk` in `dist/`.

---

## Privacy & Security

- **Local Peer-to-Peer Only**: AwaCast streams video and audio directly between your Android device and Windows PC over local Wi-Fi or USB (ADB). It does not connect to external cloud servers, collect analytics, or upload any personal data.
- **Defense-in-Depth Hardening**: The localhost `awacast-core` control API binds strictly to `127.0.0.1` with per-session token authentication and cross-origin browser blocking; MediaMTX push ingest defaults to random publish credentials and supports **loopback-only (`127.0.0.1`)** binding plus **SRT passphrase encryption**; configuring credentials on Android simultaneously protects RTSP, MJPEG, and HTTP control endpoints, with AndroidKeyStore AES-GCM encryption at rest and cloud/ADB backups disabled. See [Security & Hardening Guide (docs/SECURITY.md)](docs/SECURITY.md).
- **Clean Installation & Removal**: The Windows installer bundles only the core application, FFmpeg runtime, MediaMTX ingest gateway, ADB platform-tools, and the open-source DirectShow / Windows 11 Media Foundation virtual camera components. Running the uninstaller cleanly unregisters both COM components, removes the optional local firewall rule, and deletes all installed application files.

---

## Acknowledgments & License

This project builds upon and incorporates the following open-source projects:

- [soubhagyajit/Android-Webcam-Project](https://github.com/soubhagyajit/Android-Webcam-Project) — Upstream base project reference
- [obsproject/obs-studio](https://github.com/obsproject/obs-studio) — NV12 shared-memory ring queue & scaler reference (GPL-2.0-or-later)
- [bluenviron/mediamtx](https://github.com/bluenviron/mediamtx) — Multi-protocol media ingest server (MIT)
- [FFmpeg](https://ffmpeg.org/) — Media demuxing and hardware-accelerated decoding (LGPL / GPL)
- [pedroSG94/RootEncoder](https://github.com/pedroSG94/RootEncoder) — Android media encoding and streaming engine (Apache-2.0)
- [compose-miuix-ui/miuix](https://github.com/compose-miuix-ui/miuix) / [sky24n/flutter_miuix](https://github.com/sky24n/flutter_miuix) — Cross-platform Miuix UI components (Apache-2.0)

This project is licensed under the **GNU General Public License v3.0 (GPL-3.0)** — see [LICENSE](LICENSE) for full terms and [THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md) for third-party copyright notices.