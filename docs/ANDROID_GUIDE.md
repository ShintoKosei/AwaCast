---
description: AWA Android webcam app build, camera lifecycle, persistence, and Xiaomi Camera / Miuix / M3E UI invariants.
---

# AWA Project Rules

## Build & Real-Device Verification
- **Keep R8 disabled** (`isMinifyEnabled = false`, `isShrinkResources = false` in `app/build.gradle.kts`) while on AGP 9.2.1 + Kotlin 2.5.0 (R8 stalls on Kotlin 2.5.0 metadata).
- Build release APKs with JDK 21 and Android SDK configured via `JAVA_HOME` and `ANDROID_HOME`:
  - Command: `.\gradlew.bat assembleRelease --console=plain`
- Deploy & verify on a connected Android device via `adb`:
  - Wireless ADB ports rotate frequently; check `adb mdns services` and `adb devices` before asking for a new port.
  - After installing, verify `pidof nl.awa.cast` (or `pidof nl.awa.cast.dev` for debug) and check `adb logcat -d -s AWA:D AndroidRuntime:E libc:F DEBUG:F` (especially for Android 16 `libhwui.so` crashes when touching blur/glass layers).

## Camera & Preview Lifecycle Invariants
- **Prevent preview freeze on rotation / resolution / FPS / bitrate restart**:
  - Always call `(camera?.glInterface as? GlStreamInterface)?.deAttachPreview()` before `stopStream()` in `stopRtspCamera()`.
  - Increment `previewSurfaceEpoch` after `startStream()` and on MJPEG rebind; wrap `TextureView` / `PreviewView` in `key(surfaceEpoch)` inside `CameraPreview.kt` so `GlStreamInterface` always binds to a fresh EGL `Surface` rather than reusing a detached producer.
  - Keep `Preview()` in a single stable Compose tree slot across portrait/landscape (never split across `if (isLandscape)` branches).
- **Single touch owner on the viewfinder**: Do NOT attach `TextureView.setOnTouchListener` returning `true` in `CameraPreview.kt`. Compose's parent `Box.pointerInput` owns tap-to-focus, vertical EV drag, and pinch-to-zoom uniformly for both RTSP and MJPEG.
- **Persist all camera & stream preferences** in `SharedPreferences("awacast_settings")`: `stream_mode`, `resolution_key`, `target_fps`, `jpeg_quality`, `rtsp_bitrate_kbps`, `lens_facing`, `audio_enabled`, `audio_muted`, `audio_sample_rate`, `preview_aspect_ratio`, `low_latency_mode`, `background_streaming_enabled`, `statistics_enabled`, `wireless_discovery_enabled`. Always restore saved preferences in `CameraViewModel.initialize()` *before* querying resolutions or starting services.
- **Probe real device capabilities**: Read hardware `CONTROL_ZOOM_RATIO_RANGE` + physical multi-camera focal lengths for zoom stops, and test `AudioRecord.getMinBufferSize` for supported mic sample rates.

## UI & UX Contracts
- **Fullscreen camera home**: Hide the system status bar on `AwaRoute.Camera` in **both portrait and landscape**; restore the status bar when entering `Settings` or subpages.
- **Camera home layout**:
  - Top bar: Left = Settings icon (direct entry) + Mic mute; Center = actual `WxH · live/target FPS` dropdown trigger; Right = Flash + OLED dim.
  - Top-down control sheet: No 3-button action row; use animated sliding HyperOS segmented bars (auto-centering selected resolution/FPS on open) + horizontal Exposure (EV) & Manual Focus (AF/MF) sliders + Aspect Ratio (`1:1`, `4:3`, `16:9`, `宽幅`, `全屏`, default `全屏`), switching to a 2-column grid in landscape.
  - Bottom deck: Left = adaptive non-clipping status badge; Center = stock Xiaomi video shutter (outer ring stays pure white; only inner red circle morphs to a rounded red square while camera is invoked); Right = switch camera; Above = dynamic-size optical stop dots + curved arc zoom dial with monotonic local `dragFrac` (zero readout jitter).
- **Dual UI engine rules**:
  - **Material 3 Expressive (`M3E`)**: Strictly **solid opaque surfaces (no blur)**, real 36-token HCT tonal scheme via `com.materialkolor:material-color-utilities`, click-anchored `DropdownMenu` via `awaitFirstDown(requireUnconsumed = false)`.
  - **Miuix**: Version labels are bare `OS4` / `OS3` (no parenthetical descriptions); Bitrate auto label is bare `自动` / `Auto`. Never wrap `AndroidView(TextureView)` in `LayerBackdrop` inside `MiuixScaffold` (triggers Android 16 `libhwui.so` recursion); only attach `LayerBackdrop` on a sibling viewfinder `Box` for localized `textureBlur` on the dark camera sheet.
- **Settings specifics**: Battery optimization is a toggle row (checked & disabled gray when already ignored, refreshed on `ON_RESUME`); mic sample rate expands with animation under the mic switch; show a standalone `AWA 版本` row at the bottom.
