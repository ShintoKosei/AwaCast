# AwaCast

<img src="assets/icon/awacast-icon.svg" align="right" width="96" height="96" alt="AwaCast Logo" />

**面向 Windows 的低延迟 Android 摄像头与屏幕投屏工具**

**简体中文** · [English](README.en.md)

通过 USB（ADB）或局域网 Wi-Fi 将 Android 设备作为高帧率虚拟摄像头、屏幕镜像及低延迟音频输入源接入 Windows。支持 RTSP / MJPEG 主动拉流与内置 MediaMTX 多协议推流接收（SRT / RTMP / WebRTC WHIP），并提供双端实时预览与相机远控能力。

![Android](https://img.shields.io/badge/Android-nl.awa.cast-8F4A4C?logo=android&logoColor=white)
![Windows](https://img.shields.io/badge/Windows%2010%20%7C%2011-x64-0078D4?logo=windows&logoColor=white)
![License](https://img.shields.io/badge/License-GPLv3-blue)

<br clear="right" />

---

## 核心特性

- **本地点对点传输**：基于 GPL-3.0 开源，所有音视频流与控制信令均在本地局域网或 USB 通道内点对点传输，无外部服务器依赖与遥测数据采集。
- **原生高帧率零拷贝预览与双架构虚拟摄像头**：桌面端采用 FFmpeg 硬件解码（D3D11VA / CUDA）与 Win32 三缓冲命名共享内存（Shared Memory），预览直出 Flutter 原生 `Texture` 支持 120fps+ 实时监看；虚拟摄像头支持 **NV12 零转换直出**，Windows 11 默认启用原生 `MFCreateVirtualCamera`（Media Foundation），Windows 10 自动回退 DirectShow 后端（亦可在设置中手动切换）。
- **低延迟 WASAPI 音频与音画同步**：支持独立的 Windows WASAPI 音频设备输出路由（可直接对接 VB-Cable 等虚拟声卡），提供 20 ms 音频缓冲预设、硬件输出延迟校准与动态音画同步（A/V Sync）补偿。
- **高刷屏幕采集与桌面端相机远控**：支持最高 1440p 120fps `MediaProjection` 屏幕采集；摄像头模式下支持电脑端远程控制（前后摄切换、闪光灯、曝光补偿、点按测光与对焦），移动端配备非线性阻尼变焦刻度盘及多画幅比例裁切（`1:1`、`4:3`、`16:9`、全屏）。
- **多协议接入与设备自动发现**：支持 `_awacast._tcp` mDNS 局域网自动发现与一键 `adb forward` / `adb reverse` 端口转发；内置 MediaMTX 服务，同时兼容主动拉流（RTSP / MJPEG）与推流接收（SRT / RTMP / WHIP）。
- **双 UI 引擎与动态配色**：Android 与 Windows 双端均支持 Material 3 Expressive 与 Miuix 两套界面规范实时切换，内置多套动态取色预设及深色 / 纯黑主题。

---

## 快速使用

1. **下载安装包**：前往 [Releases](../../releases) 页面，下载 Windows 端安装程序（`AwaCast-v*-windows-x86_64-setup.exe` 或免安装便携包 `AwaCast-v*-windows-x86_64-portable.zip`）与 Android 端安装包（推荐 64 位 `AwaCast-v*-android-arm64-v8a.apk`，32 位设备选 `armeabi-v7a`，通用选 `universal`）。
2. **安装并配置连接**：在电脑和手机上分别安装并启动 AwaCast：
   - **Wi-Fi 模式**：确保手机与电脑处于同一局域网。
   - **USB 模式**：在手机「开发者选项」中开启「USB 调试」并通过数据线连接电脑。
3. **建立连接**：在桌面端设备发现列表（或 USB 设备列表）中点击连接；连接成功后即可在 OBS、腾讯会议、Zoom、Discord 等软件中选择 **AwaCast** 虚拟摄像头及对应音频设备。

---

<details>
<summary><strong>协议与编解码矩阵（点击展开）</strong></summary>

| 工作模式 | 协议 | 视频编码 | 音频编码 | 传输链路 | 典型适用场景 |
| :--- | :--- | :--- | :--- | :--- | :--- |
| **拉流 (手机 → 电脑)** | **RTSP** | H.264 / H.265 (HEVC) / AV1 | Opus / AAC / PCM (伴音流) | USB (`adb forward`) / Wi-Fi | 默认高帧率摄像头与投屏，支持桌面端相机远控 |
| **拉流 (手机 → 电脑)** | **MJPEG HTTP** | 硬件 JPEG | 伴音 RTSP PCM | USB / Wi-Fi | 基础兼容性回退方案 |
| **收流 (MediaMTX)** | **SRT (Caller → Listener)** | H.264 / H.265 | Opus / AAC | Wi-Fi / USB 共享网络 (UDP) | 抗丢包低延迟无线推流 |
| **收流 (MediaMTX)** | **RTMP / Enhanced RTMP** | H.264 / H.265 / AV1 | AAC | USB (`adb reverse`) / Wi-Fi | 高码率有线/无线推流 |
| **收流 (MediaMTX)** | **RTSP Push** | H.264 / H.265 | Opus / AAC | USB (`adb reverse`) / Wi-Fi | 低开销推流（支持可选鉴权） |
| **收流 (MediaMTX)** | **WebRTC (WHIP)** | H.264 / VP8 / VP9 / AV1 | Opus | Wi-Fi / USB 共享网络 (UDP) | 低延迟交互级浏览器/桌面推流接入 |

</details>

<details>
<summary><strong>架构总览（点击展开）</strong></summary>

- **Preview**：三缓冲 Win32 命名共享内存（`Local\AwaCast_Preview_<pid>`）+ Flutter 原生 `Texture` 渲染器
- **Discovery & Transport**：`_awacast._tcp` mDNS 自动发现、一键 `adb forward` / `adb reverse`、内置 MediaMTX Sidecar
- **Audio & Sync**：独立 WASAPI 输出路由 + 硬件延迟校准与动态音画同步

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

## 从源码构建

### 克隆仓库
```powershell
git clone https://github.com/ShintoKosei/AwaCast.git
```

### 环境要求
- **Android 端**：JDK 21，Android SDK（API 37.1）
- **Windows 桌面端**：Visual Studio 2022（MSVC x64 C++）、Rust 工具链（Edition 2024）、FFmpeg 9.1 shared 开发库（`FFMPEG_DIR`）、`libclang`（`LIBCLANG_PATH`）、Flutter SDK（已开启 Windows 桌面支持）、可选 NSIS（`makensis`）

### 准备第三方运行时依赖（全新克隆仓库）
大体积第三方二进制默认不纳入 Git 跟踪。全新克隆仓库构建桌面端前请按需准备：
1. **FFmpeg 9.1 & libclang**：配置环境变量 `FFMPEG_DIR`（指向含 `bin/`、`include/`、`lib/` 的 FFmpeg 9.1 shared 目录）与 `LIBCLANG_PATH`（供 `bindgen` 使用）。
2. **MediaMTX**：运行 `.\scripts\fetch-mediamtx.ps1` 自动下载 `third_party/mediamtx/mediamtx.exe` 及许可证文件。
3. **ADB Platform-Tools**：从 Android SDK `platform-tools` 复制 `adb.exe`、`AdbWinApi.dll`、`AdbWinUsbApi.dll` 至 `third_party/adb/`。
> 虚拟摄像头组件（`native/dshow-vcam` 与 `native/mf-vcam`）随桌面端 CMake 自动编译，无需额外手动下载。

### 1. 构建 Android APK（`nl.awa.cast`）
```powershell
cd android
.\gradlew.bat testDebugUnitTest assembleDebug assembleRelease --no-daemon --console=plain
```
- Debug APK（`nl.awa.cast.dev`）：`android/app/build/outputs/apk/debug/app-debug.apk`
- Release APK（`nl.awa.cast`）：`android/app/build/outputs/apk/release/app-release.apk`

### 2. 构建与测试 Rust 核心引擎（`awacast-core.exe`）
```powershell
cd core
cargo test
cargo build --release
```

### 3. 构建与测试 Flutter 桌面端（`awacast-desktop.exe`）
```powershell
cd desktop
flutter pub get
flutter analyze --no-fatal-infos --no-fatal-warnings lib/
flutter test
flutter build windows --release
```

### 4. 打包 Windows 安装程序与便携包
```powershell
.\scripts\build-desktop-release.ps1
```
产物输出至 `dist/`：
- `AwaCast-v<version>-windows-x86_64-setup.exe`（NSIS 安装包，自动注册 DirectShow 与 Win11 MF 虚拟摄像头及可选本地防火墙规则）
- `AwaCast-v<version>-windows-x86_64-portable.zip`（免安装独立便携包，内含一键注册/注销虚拟摄像头脚本）
- Android Release 构建同步在 `dist/` 输出 `AwaCast-v<version>-android-{arm64-v8a,armeabi-v7a,universal}.apk` 三包。

---

## 隐私与安全声明

- **纯本地点对点传输**：AwaCast 仅通过局域网 Wi-Fi 或 USB（ADB）在您的 Android 设备与 Windows 电脑之间直接传输音视频流，不连接任何外部云服务器，不收集遥测统计，也不上传任何个人数据。
- **纵深安全加固**：本地 `awacast-core` 控制 API 仅监听 `127.0.0.1` 并强制按次随机令牌鉴权、拦截跨站浏览器请求；MediaMTX 收流默认启用随机推流凭据并支持 **仅本机 (`127.0.0.1`) 监听** 与 **SRT 加密口令**；Android 端配置认证密码后会同步保护 RTSP 流、MJPEG 与 HTTP 远控接口，且本地凭据经 AndroidKeyStore AES-GCM 加密存储并禁止自动备份。详见 [安全加固指南 (docs/SECURITY.md)](docs/SECURITY.md)。
- **干净安装与卸载**：Windows 安装程序仅打包核心客户端、FFmpeg 运行时、MediaMTX 收流网关、ADB 工具集及开源 DirectShow / Windows 11 Media Foundation 虚拟摄像头组件。执行卸载程序时会完整注销虚拟摄像头 COM 组件、移除本地防火墙规则并清理全部应用文件。

---

## 致谢与开源许可

本项目使用了以下开源项目：

- [soubhagyajit/Android-Webcam-Project](https://github.com/soubhagyajit/Android-Webcam-Project) — 上游基础项目参考
- [obsproject/obs-studio](https://github.com/obsproject/obs-studio) — NV12 共享内存环形队列与缩放器参考（GPL-2.0-or-later）
- [bluenviron/mediamtx](https://github.com/bluenviron/mediamtx) — 多协议流媒体收流网关（MIT）
- [FFmpeg](https://ffmpeg.org/) — 音视频解封装与硬件加速解码（LGPL / GPL）
- [pedroSG94/RootEncoder](https://github.com/pedroSG94/RootEncoder) — Android 端音视频编码与推流引擎（Apache-2.0）
- [compose-miuix-ui/miuix](https://github.com/compose-miuix-ui/miuix) / [sky24n/flutter_miuix](https://github.com/sky24n/flutter_miuix) — 双端 Miuix 界面组件库（Apache-2.0）

本项目基于 **GNU General Public License v3.0 (GPL-3.0)** 开源发布，完整条款请参阅 [LICENSE](LICENSE)，第三方组件版权声明请参阅 [THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md)。