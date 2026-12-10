# Security & Hardening Guide / 安全加固指南

AwaCast is designed for **local peer-to-peer** streaming over USB or trusted LANs. This document describes the built-in security controls and recommended deployment practices for shared or less-trusted networks.

---

## 1. Local Control API (`awacast-core`, `127.0.0.1`)

- **Per-session authentication**: When launched by `awacast-desktop.exe`, a 256-bit cryptographically random secret is generated per session and passed via the child process environment variable `AWACAST_CORE_TOKEN` (never via command-line arguments). Every `/api/*` endpoint — including `/api/preview.mjpeg` and `/api/preview/latest.jpg` — requires `X-AwaCast-Token` (or `Authorization: Bearer <token>`) verified in constant time.
- **No wildcard CORS / Browser CSRF protection**: `Access-Control-Allow-Origin` is omitted and requests containing a browser `Origin` or cross-site `Sec-Fetch-Site` header are rejected with `403 Forbidden`.
- **Fail-closed standalone execution**: Running `awacast-core.exe` directly without `AWACAST_CORE_TOKEN` generates an in-memory random token rather than starting unauthenticated. For local debugging scripts:
  - **Recommended**: Set `AWACAST_CORE_TOKEN=<your-secret>` and send `X-AwaCast-Token: <your-secret>`.
  - **Dev-only opt-out**: Set `AWACAST_CORE_ALLOW_INSECURE=1` (explicitly logs a warning; browser `Origin` blocking remains enforced).

---

## 2. Stream Endpoints & Shared LAN Protection

### MediaMTX Push Receiver (Desktop)
- **Random default credentials**: Desktop initializes MediaMTX push ingest with a per-session random publish password embedded into the copyable push URL (`SRT`, `RTMP`, `RTSP`). You can regenerate it or clear both username and password explicitly if you trust your isolated LAN. Half-configured credentials (username without password or vice versa) are rejected (fail-closed).
- **SRT encryption**: On shared Wi-Fi, set a 10–79 character **SRT Passphrase** in both Desktop Receiver and Android SRT settings to enable AES encryption on the media stream.
- **Minimal listener exposure**: When `SRT`, `RTMP`, or `WHIP` is selected, MediaMTX's internal loopback RTSP relay is strictly bound to `127.0.0.1` instead of `0.0.0.0`.
- **Loopback-only (USB `adb reverse`) mode**: Enable **Loopback-only (`127.0.0.1`)** in the Receiver panel when streaming over USB so no ingest port is exposed on LAN interfaces.

### Android Pull Server (`RTSP` / `HTTP-MJPEG` / Remote Control)
- Configuring an **RTSP Username & Password** in Android stream settings protects **all** Android pull endpoints simultaneously:
  - Main RTSP server & standalone/companion PCM RTSP audio server;
  - HTTP control API (`/settings`, `/control`, `/audio`, `/activity`, `/status`, `/stats`) and MJPEG `/video` via HTTP Basic Auth;
  - Browser cross-origin requests (`Origin` header) are rejected with `403 Forbidden`.
- Credentials stored on Android (`rtspPassword`, `srtPassphrase`, `whipBearerToken`) are encrypted at rest with **AndroidKeyStore AES-256-GCM** and excluded from cloud/ADB backups (`android:allowBackup="false"`).

---

## 3. Firewall & Network Isolation Recommendations

- **Private network profile only**: The Windows installer configures the optional inbound rule for `mediamtx.exe` strictly on the **Private** Windows Firewall profile (`profile=private`). Keep your PC network profile set to **Public** on coffee-shop, hotel, or campus Wi-Fi so inbound LAN ports stay blocked by Windows Firewall.
- **Shared LANs**: Prefer **USB mode** (ADB loopback or USB RNDIS tethering) or **SRT with Passphrase + Publish Auth** over unencrypted LAN streaming.

---

## 4. ADB (USB Debugging) Best Practices

- `awacast-core` validates every ADB device serial against online authorized devices, restricts port forwarding/reversing to non-privileged TCP ports (`1024–65535`, max 4 ports), and clears tracked `adb forward` and `adb reverse` rules on exit.
- **User hygiene**:
  - Only authorize trusted host RSA keys on your Android device.
  - Disable **USB Debugging** when you are not actively using USB streaming, or revoke unused host authorizations periodically in Android Developer Options.
