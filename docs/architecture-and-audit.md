# AwaCast 端到端架构图谱与深度健壮性安全审计报告

> **文档范围**：覆盖 AwaCast 全栈四层架构（Android 采集编码端、Rust 核心引擎 `awacast-core`、Windows 原生 DirectShow / Media Foundation 虚拟摄像头、Flutter Windows 桌面端及 C++ Runner）
> **审计基线**：`7ad4fe3`（`fix(vcam): check TokenOwner alongside TokenUser for elevated SHM reuse`）
> **主干落盘基线**：`main` @ `82c0016`（共 **17** 个 GPG `[G]` 签名原子提交，涉及 **40** 个文件，零违规越界修改）
> **质量门禁结论**：Track 1–4 全部通过独立只读门禁审查（`@verifier`），所有二进制共享内存 Wire ABI 零破坏，CI/打包/签名/依赖铁律 100% 满足

---

## 第一部分：端到端系统架构图谱

### 1.1 四层系统架构与核心模块职责

AwaCast 采用“**移动端本地采集编码 + 桌面端 Rust 媒体与控制中枢 + Win32 命名共享内存零拷贝桥梁 + 原生虚拟摄像头 / Flutter 纹理消费端**”的四层纯本地点对点架构，所有音视频流与远控信令均仅在 USB（ADB 端口转发/反向代理/USB RNDIS）或局域网 Wi-Fi 内直连传输。

| 架构层级 | 核心目录与产物 | 关键模块与核心职责 |
| :--- | :--- | :--- |
| **Tier 1：Android 采集与推/供流端** | `android/app/src/main/java/nl/awa/cast/`（`nl.awa.cast`） | `CameraView.kt`（CameraX/Camera2）、`ScreenCaptureService.kt`（Android 14+ 合规 `MediaProjection` 前台服务）、`StreamForegroundService.kt`（`WakeLock` + 低延迟 `WifiLock`）；`RootEncoderStreamEngine.kt` / `RootEncoderScreenEngine.kt`（RTSP/SRT/Enhanced RTMP + `AvSyncClock` 单调时钟对齐）；`WebRtcWhipStreamEngine.kt` + `WhipSignalingClient.kt`（RFC 9725 WHIP/ICE）；`HardwareJpegEncoder.kt`（`MediaCodec image/jpeg` 硬件编码回退 `YuvImage`）；`StandaloneRtspAudioEngine.kt`（L16/L24 大端无损 PCM 或 Opus/AAC 伴音）；`VideoStreamServer.kt`（Ktor CIO `:8080` 远控、`/video` MJPEG、`/ping` RTT、常量时间 SHA-256 Basic Auth）；`AwaDiscovery.kt`（`_awacast._tcp` mDNS）；`SecretPrefsCipher.kt`（AndroidKeyStore AES-256-GCM 凭据加密） |
| **Tier 2：Rust 核心引擎** | `core/src/`（`awacast-core.exe`） | `main.rs`（仅监听 `127.0.0.1:0` 的 HTTP/1.1 控制面，强制每会话 256-bit `AWACAST_CORE_TOKEN` 常量时间鉴权与跨站 `Origin` 拦截）；`discovery.rs`（`_awacast._tcp.local.` mDNS 浏览 + `/24` 子网 `/features` 兜底扫描）；`adb.rs`（严格设备序列号校验、`1024..=65535` 最多 4 端口 `adb forward`/`reverse` 生命周期管理）；`mediamtx.rs`（内置 `mediamtx.exe` Sidecar，绑定 Win32 `KillOnCloseJob` 与私有目录随机 YAML，将 SRT/RTMP/RTSP/WHIP 统一收口为回环 `rtsp://127.0.0.1`）；`mjpeg.rs`（有界异步多部分 JPEG 解析器）；`sender.rs`（FFmpeg 9.1 硬件解码 D3D11VA/CUDA 与自动软解回退、`AVIOInterruptCB` 超时保护、`PtsTracker` 32/33-bit 回绕追踪、`/ping` + `/status` 延迟探针、`ShmPreviewWorker`、伴音解码线程）；`audio.rs`（`cpal` WASAPI 输出 + 无锁 SPSC `HeapRb<f32>` + QPC DAC 硬件延迟校准与动态漂移补偿）；`vc_windows.rs` / `preview_shm.rs` / `fit.rs` / `flip.rs`（双路命名 SHM 生产者与图像变换热路径） |
| **Tier 3：Windows 原生虚拟摄像头** | `native/dshow-vcam/`、`native/mf-vcam/`（`awacast-dshow-vcam.dll`、`awacast-mf-vcam.dll`） | `shared-memory-queue.c/.h`（只读 `FILE_MAP_READ` 消费 3 槽 NV12 队列 `AwaCastVideoQueue`）；`tiny-nv12-scale.c/.h`（NV12 -> NV12/I420/YUY2 缩放与色彩转换）；`sleepto.c/.h`（高精度可中断 100ns 帧率定时）；`vcam_raii.hpp`（零依赖 C++17 COM/Win32 RAII 封装）；`awacast_dshow_filter.cpp`（DirectShow 捕获源 Filter）；`awacast_mf_vcam.cpp`（Win11 `mfsensorgroup.dll!MFCreateVirtualCamera` 生命周期 C ABI 与 FrameServer `IMFMediaSourceEx`/`IMFMediaStream2` 实现） |
| **Tier 4：Flutter 桌面端与 Win32 Runner** | `desktop/windows/runner/`、`desktop/lib/`（`awacast-desktop.exe`） | `flutter_window.cpp`（无边框 DWM 圆角窗口与 `awc/window` 通道）；`native_preview_texture.cpp/.h`（`awacast/native_preview` 通道，只读映射预览 SHM + Seqlock 帧校验 + `BufferPool` 零撕裂租赁给 Flutter 光栅线程）；`awc_controller.dart`（拉起 `awacast-core.exe`、多代际防竞态状态机、高频遥测去重 `TelemetrySnapshot`、手机端 HTTP 远控）；`mjpeg_view.dart`（HTTP MJPEG 回退渲染器）；`desktop_shell.dart` 与 `pages/*.dart`（双引擎 Miuix / M3E 界面与 GPU 预览翻转/旋转） |

---

### 1.2 端到端数据流与控制面架构图

```mermaid
flowchart LR
    subgraph Android["Android 采集编码端 (nl.awa.cast)"]
        Cam["CameraX / Camera2"]
        Scr["MediaProjection (ScreenCaptureService)"]
        Mic["AudioRecord (Mic / Internal / Mix)"]
        Clock["AvSyncClock (单调纳秒时钟源)"]
        EncRE["RootEncoder (RTSP / SRT / Enhanced RTMP)"]
        EncWHIP["WebRtcWhipStreamEngine (RFC 9725 WHIP)"]
        EncJPEG["HardwareJpegEncoder / YuvImage"]
        AudioSrv["StandaloneRtspAudioEngine (L16/L24 PCM)"]
        Ktor["VideoStreamServer (Ktor CIO :8080)"]
        NSD["AwaDiscovery (_awacast._tcp mDNS)"]

        Cam --> EncRE
        Cam --> EncWHIP
        Cam --> EncJPEG
        Scr --> EncRE
        Scr --> EncWHIP
        Mic --> Clock
        Clock --> EncRE
        Clock --> AudioSrv
        EncJPEG --> Ktor
    end

    subgraph Transport["本地点对点传输链路 (USB / Wi-Fi)"]
        ADB["USB ADB Forward / Reverse (127.0.0.1)"]
        LAN["局域网 Wi-Fi / USB RNDIS 网络共享"]
    end

    subgraph Core["Rust 核心引擎 (awacast-core.exe)"]
        API["Localhost HTTP API (127.0.0.1:0 + Token)"]
        Disc["mDNS & 子网发现 / ADB 端口管理"]
        MTX["MediaMTX Sidecar (KillOnCloseJob)"]
        MjpegRx["mjpeg.rs (有界异步多部分解析)"]
        FFmpeg["sender.rs (FFmpeg 9.1 D3D11VA/CUDA/SW + PtsTracker)"]
        Probe["控制面延迟探针 (GET /ping + /status)"]
        ShmW["ShmPreviewWorker (Nv12WorkerPool)"]
        VcamW["vc_windows.rs (Condvar NV12 Worker)"]
        Wasapi["audio.rs (WASAPI + HeapRb + A/V 同步)"]

        MTX -->|"回环 RTSP (127.0.0.1)"| FFmpeg
        MjpegRx -->|"JPEG 帧"| VcamW
        MjpegRx -->|"RGBA 预览"| ShmW
        FFmpeg -->|"av_frame_clone 零拷贝引用"| ShmW
        FFmpeg -->|"NV12 平面直推 (push_nv12_planes + 对象池)"| VcamW
        FFmpeg -->|"ne_f32 零拷贝切片 (push_ne_f32_bytes)"| Wasapi
        Probe -.->|"min-RTT / Encode ms"| API
    end

    subgraph SHM["Win32 命名共享内存 (SHM)"]
        PreviewSHM["AwaCast_Preview_pid (Local 命名空间 RGBA32 x3 + Event)"]
        VcamSHM["AwaCastVideoQueue (NV12 x3 + 只读 SDDL)"]
    end

    subgraph Consumers["Windows 消费端与桌面 UI"]
        Runner["Win32 Runner (NativePreviewTexture + Seqlock/BufferPool)"]
        FlutterUI["Flutter Desktop UI (AwcController + Texture)"]
        MF["awacast-mf-vcam.dll (Win11 FrameServer)"]
        DShow["awacast-dshow-vcam.dll (DirectShow)"]
        Apps["OBS / 腾讯会议 / Zoom / 浏览器"]
        AudioOut["Windows WASAPI 声卡 / VB-Cable"]
    end

    EncRE -->|"RTSP 拉流 / Push / SRT / RTMP"| Transport
    EncWHIP -->|"WHIP SDP + SRTP/UDP"| LAN
    Ktor -->|"HTTP /video & /settings & /ping"| Transport
    AudioSrv -->|"伴音 RTSP 音频流"| Transport
    NSD -.->|"mDNS 广播"| Disc

    Transport -->|"Push 收流 (SRT / RTMP / RTSP / WHIP)"| MTX
    Transport -->|"Pull 拉流 (RTSP / 伴音)"| FFmpeg
    Transport -->|"Pull 拉流 (HTTP-MJPEG)"| MjpegRx
    Probe -->|"HTTP /ping & /status"| Ktor

    ShmW -->|"Atomic Release + SetEvent"| PreviewSHM
    VcamW -->|"Atomic Release (read_idx)"| VcamSHM
    PreviewSHM -->|"WaitForMultipleObjects + CopyPixelBuffer"| Runner
    Runner -->|"Flutter Texture ID"| FlutterUI
    FlutterUI <-->|"X-AwaCast-Token JSON API"| API
    FlutterUI -->|"HTTP Basic Auth /features & /settings"| Ktor

    VcamSHM -->|"FILE_MAP_READ 只读映射"| MF
    VcamSHM -->|"FILE_MAP_READ 只读映射"| DShow
    MF --> Apps
    DShow --> Apps
    Wasapi --> AudioOut
```

---

### 1.3 核心时序图 A：多协议建链、`/ping` RTT 遥测、断线指数退避与 USB/Wi-Fi 切换

该时序图刻画了加固后主干（`main` @ `82c0016`）中 **Pull（RTSP / MJPEG）** 与 **Push（MediaMTX 收流：SRT / Enhanced RTMP / RTSP / WHIP）** 双模式的完整连接状态机、独立延迟探针、有界指数退避重连，以及 `AwcController` 单调代际号（`_transportEpoch`）与 `sender.rs` `SENDER_LIFECYCLE_LOCK` 保护下的安全 USB ↔ Wi-Fi 热切换流程。

```mermaid
sequenceDiagram
    autonumber
    participant UI as Flutter UI (AwcController)
    participant API as awacast-core (main.rs / adb.rs)
    participant MTX as MediaMTX Sidecar (mediamtx.rs)
    participant Sender as sender.rs / mjpeg.rs
    participant Phone as Android 端 (VideoStreamServer / Engines)

    Note over UI,Phone: 阶段 1A：USB Pull 模式建链 (RTSP / HTTP-MJPEG)
    UI->>UI: _transportEpoch++ 并取消旧轮询/扫描
    UI->>API: POST /api/adb/connect (device_id, ports 8080/8554/8555)
    API->>API: validate_device_id + kill_on_drop adb forward
    API-->>UI: 200 OK (127.0.0.1 端口就绪)
    UI->>API: POST /api/sender/start (source, host=127.0.0.1, port, control_port)
    API->>Sender: 获取 SENDER_LIFECYCLE_LOCK，先停旧收流/拉流再递增 session_gen
    Sender->>Phone: 发起 RTSP DESCRIBE/PLAY (whitelist=rtp,udp,tcp) 或 GET /video
    Phone-->>Sender: 首帧音视频流抵达 -> STATE_STREAMING

    par 后台延迟与编码遥测 (每 2s 周期，仅限 Pull 模式)
        loop is_session_active(session_gen)
            Sender->>Phone: GET /ping (no_proxy, 600ms timeout)
            Phone-->>Sender: 200 OK (ts_ms, ts_us)
            Sender->>Sender: 5 样本滑窗取 min-RTT，写入 transport_ms = min_rtt / 2
            Sender->>Phone: GET /status (Basic Auth, <=64KB 上限)
            Phone-->>Sender: 200 OK (encode_latency_ms)
            Sender->>Sender: 更新 LAT_ENCODE_MS_BITS (供 /api/state 汇总)
        end
    and 瞬时断流与有界指数退避重连
        Phone--xSender: 网络抖动 / EOF / 连续坏包 / 5s Stall
        Sender->>Sender: 判断是否可重试 (4xx/非法 Content-Type 短路终止)
        loop is_session_active(session_gen)
            Note over Sender: ExponentialBackoff + sleep_interruptible (RTSP 100ms..2s / MJPEG 200ms..3s / 伴音 150ms..5s)
            Sender->>Phone: 携带独立 RtspInterrupt/CompanionInterrupt 发起重连
            Phone-->>Sender: 恢复媒体流 -> 重置 backoff 与 PtsTracker 会话窗口
        end
    end

    Note over UI,Phone: 阶段 1B：Push 收流模式 (SRT / Enhanced RTMP / RTSP / WHIP)
    UI->>API: POST /api/receiver/start (protocol, auth, srt_passphrase, loopback_only)
    API->>MTX: 获取 RECEIVER_LIFECYCLE_LOCK，写入私有随机 YAML 并绑定 KillOnCloseJob
    opt TCP 协议 (RTSP / RTMP) 且检测到在线 USB 设备
        API->>API: 自动配置 adb reverse tcp:active_port
    end
    Phone->>MTX: 主动推流 (SRT / RTMP / RTSP / WHIP SDP+ICE)
    loop run_mediamtx_monitor (ExponentialBackoff 200ms..2s)
        MTX->>MTX: GET http://127.0.0.1:api_port/v3/paths/get/path
        MTX->>Sender: ready==true -> 拉起回环 rtsp://127.0.0.1:rtsp_port/path (is_push_receiver=true)
    end

    Note over UI,Phone: 阶段 2：USB 切换至 Wi-Fi 设备 (防旧回调覆写)
    UI->>API: POST /api/discover (mDNS 3s + /24 子网兜底)
    API-->>UI: 返回 WifiDevice 列表
    UI->>UI: 用户点击 Wi-Fi 设备 -> _transportEpoch++，丢弃旧 epoch 异步结果
    UI->>API: POST /api/sender/start (新 Wi-Fi IP & 协议)
    API->>MTX: 若收流运行中，先 stop_receiver + clear_all_reverses
    API->>Sender: stop_sender_and_wait (SENDER_STOP_CV 即时唤醒) -> 启动新 session_gen
    Sender->>Phone: 直连 Wi-Fi 端口并重新开启 /ping 遥测
```

---

### 1.4 核心时序图 B：帧解码 -> 双路命名 SHM -> 虚拟摄像头与 Flutter 纹理生命周期

该时序图展示了单帧视频从 FFmpeg 解码器（或 MJPEG 解码器）产出后，通过**两条完全解耦、零背压的 Win32 命名共享内存通道**，分别送达 Windows 虚拟摄像头（DirectShow / Win11 FrameServer MF）和 Flutter 桌面端原生 `Texture` 的全生命周期与回收顺序。

```mermaid
sequenceDiagram
    autonumber
    participant Dec as sender.rs (FFmpeg 解码循环)
    participant ShmW as ShmPreviewWorker (preview_shm.rs)
    participant PShm as AwaCast_Preview_pid (RGBA32 x3 + Event)
    participant Runner as Win32 Runner (NativePreviewTexture)
    participant Flutter as Flutter 光栅线程 / UI
    participant VcamW as vc_windows.rs (awacast-vcam 线程)
    participant VShm as AwaCastVideoQueue (NV12 x3 只读 SDDL)
    participant VCam as DShow / Win11 MF VCam DLL

    Note over Dec,VCam: 启动阶段：双路 SHM 初始化与消费端附着
    VcamW->>VShm: CreateFileMappingW (SDDL SY/BA/IU:GA, LS/AC/LPAC:GR) + TokenOwner/TokenUser 校验
    VcamW->>VShm: 原地零分配写入黑场待机帧 (Y=16, UV=128) -> state=READY
    opt Windows 11 Build >= 22000 且开启 MF
        VcamW->>VCam: LoadLibrary(awacast-mf-vcam.dll) -> awacast_mf_vcam_start (Session 级虚拟摄像头)
    end
    Flutter->>Runner: MethodChannel attach (shm_name, event_name)
    Runner->>PShm: OpenFileMappingW(FILE_MAP_READ) + VirtualQuery(MEM_COMMIT) 一次性快照 slot_capacity
    Runner->>PShm: OpenEventW(SYNCHRONIZE) + 注册 PixelBufferTexture -> 返回 texture_id
    Runner->>Runner: 启动 listener 线程 (WaitForMultipleObjects: shm_event / stop_event)

    Note over Dec,VCam: 热路径循环：单帧并行分发 (零相互阻塞)
    Dec->>Dec: avcodec_receive_frame (D3D11VA/CUDA 经 av_hwframe_transfer_data 转 NV12 或 SW)

    par 预览通道 (120fps+ 原生纹理)
        Dec->>ShmW: av_frame_clone 写入单槽最新帧 + Condvar notify_one
        ShmW->>ShmW: Nv12WorkerPool 持久线程池 (2 行配对色度复用 BT.709 NV12->RGBA32)
        ShmW->>PShm: 持 write_lock 直接写槽位 (active+1)%3 -> 更新元数据 -> Release active_slot & frame_seq
        ShmW->>PShm: 释放 write_lock 后触发 SetEvent(preview_event)
        PShm-->>Runner: listener 线程唤醒，读取 frame_seq(Acquire)
        Runner->>Flutter: MarkTextureFrameAvailable(texture_id)
        Flutter->>Runner: 光栅线程回调 CopyPixelBuffer()
        Runner->>PShm: Seqlock 循环读 seq1 -> active_slot -> 校验越界 -> 拷贝至 BufferPool 私有缓冲 -> seq_cst 验 seq2
        Runner-->>Flutter: 返回 PixelBufferLease (release_callback 归还 BufferPool)
    and 虚拟摄像头通道 (OBS / 会议软件 / FrameServer)
        Dec->>VcamW: push_frame (单槽覆盖 + Condvar notify_one，旧帧在锁外回收)
        VcamW->>VShm: 写槽位 (write_idx+1)%3 (Y/UV 平面 + 100ns QPC 时间戳) -> Release read_idx & state=READY
        VCam->>VShm: video_queue_state() 单次快照校验头与 RegionSize
        VCam->>VShm: video_queue_read() MemoryBarrier 后经 tiny-nv12-scale 缩放/转码 (NV12/I420/YUY2)
        alt DirectShow 后端 (awacast-dshow-vcam.dll)
            VCam->>VCam: 锁外调用 IMemInputPin::Receive(sample) + sleepto_100ns_interruptible 控帧
        else Win11 MF 后端 (awacast-mf-vcam.dll)
            VCam->>VCam: RequestSample 填充 IMFSample，锁外 QueueEventParamUnk(MEMediaSample)
        end
    end

    Note over Dec,VCam: 安全销毁阶段 (严防 UAF 与死锁)
    Flutter->>Runner: MethodChannel detach 或 FlutterWindow::OnDestroy
    Runner->>Runner: 设 stop=true + SetEvent(stop_event) -> 阻塞 join listener 线程
    Runner->>Flutter: UnregisterTexture(tid, keep_alive lambda 延寿至光栅线程完成注销)
    VcamW->>VShm: Drop 置 state=STOPPING -> UnmapViewOfFile + CloseHandle
    VcamW->>VCam: 若已启动 MF 则 awacast_mf_vcam_stop + FreeLibrary
```

---

### 1.5 跨进程二进制共享内存（SHM）ABI 与安全策略契约

本轮全部 4 个并行 Track 均以**编译期静态断言 + 单元测试**严格锁定以下两份跨进程二进制 Wire ABI，保证 `awacast-core.exe`、`awacast-dshow-vcam.dll`、`awacast-mf-vcam.dll` 与 `awacast-desktop.exe` 之间 100% 二进制兼容：

1. **虚拟摄像头队列 `AwaCastVideoQueue`**（`core/src/vc_windows.rs::QueueHeader` ↔ `native/dshow-vcam/shared-memory-queue.c::struct queue_header`）
   - 结构体总长：**80 字节**（`_Static_assert` 与 Rust `size_of`/`offset_of` 双向锁定全部 9 个字段偏移：`write_idx@0`、`read_idx@4`、`state@8`、`offsets[3]@12`、`type@24`、`cx@28`、`cy@32`、`interval@40`、`reserved[8]@48`）。
   - 数据布局：3 槽环形 NV12 帧（每槽 32 字节对齐，含 32 字节帧头存储 `uint64_t timestamp_100ns` + 紧排 `cx * cy * 3 / 2` 字节 NV12）。
   - SDDL 最小权限：`D:(A;;GA;;;SY)(A;;GA;;;BA)(A;;GA;;;IU)(A;;GR;;;LS)(A;;GR;;;AC)(A;;GR;;;S-1-15-2-2)`，仅授予 `SYSTEM`/管理员/交互用户完全控制，对 Windows 11 FrameServer（`LS`）、AppContainer（`AC`）及 LPAC（`S-1-15-2-2`）**严格只读（`GR`）**；写入端在 `ERROR_ALREADY_EXISTS` 时核验 `TokenOwner` 与 `TokenUser` 防止他账号名称抢注。
2. **原生预览三缓冲 `Local\AwaCast_Preview_<pid>` + 事件 `Local\AwaCast_Preview_Evt_<pid>`**（`core/src/preview_shm.rs::PreviewShmHeader` ↔ `desktop/windows/runner/native_preview_texture.h::PreviewShmHeader`）
   - 结构体总长：**128 字节**（Rust 单测与 C++ `static_assert` 锁定全部 14 个字段偏移：`magic="AWAP"@0`、`version=1@4`、`width@8`、`height@12`、`stride@16`、`format=RGBA32@20`、`active_slot@24`、`frame_seq@32`、`slot_capacity@40`、`max_width@44`、`max_height@48`、`slot_width[3]@56`、`slot_height[3]@68`、`slot_stride[3]@80`）。
   - 数据布局：3 槽 RGBA32，每槽上限 `2800 × 1600 × 4`（总映射约 51.27 MiB），按槽独立记录 `(slot_width, slot_height, slot_stride)` 以支持横竖屏无缝瞬切。

---

## 第二部分：全量安全与健壮性隐患审计清单及自动修复记录

### 2.1 审计交付总览

| 轨道（Track） | 负责域 | 主干提交数（均为 GPG `[G]`） | 修改文件数 | 新增测试 / 基准覆盖 | 门禁结论 |
| :--- | :--- | :---: | :---: | :--- | :---: |
| **Track 1**（`track1-proto`） | Rust 协议解析、状态机、时间戳、MediaMTX/ADB/HTTP 安全 | 3（`a701dcd`、`4144aed`、`644d7ca`） | 8 | **+22** 项测试（12 项单元/异步状态机测试 + 10 项 `proptest` 属性模糊测试） | PASS（66 passed，0 warnings） |
| **Track 2**（`track2-hotpath`） | Rust 音视频/SHM 热路径零拷贝、内存池、并发锁加固 | 6（`169996c`..`070b4dc`） | 5 | **+23** 项单元与 1080p 确定性微基准测试（Release 实测最高提速 **6.63×**） | PASS（68 passed，0 warnings） |
| **Track 3**（`track3-vcam`） | C/C++ DirectShow & Win11 MF 虚拟摄像头、RAII、SHM 边界 | 4（`c42c559`..`529d2ee`） | 9 | 5 套 MSVC `/W4` x64 运行时压力/重入/边界测试套件（5/5 PASS）+ 导出表核验 | PASS（0 errors，0 warnings） |
| **Track 4**（`track4-desktop`） | Flutter Win32 Runner C++ FFI、Dart IPC 竞态与 UI 隔离 | 4（`cf8c3fa`..`82c0016`） | 18 | **+14** 项 Flutter 回归测试（总计 21 passed）+ `/W4 /WX` `_HAS_EXCEPTIONS=0` 编译 | PASS（0 errors，0 warnings） |
| **合计** | **全栈 4 个核心子系统** | **17 个 GPG `[G]` 提交** | **40 个文件（零重叠）** | **+59 项仓库内自动化测试 + 5 套原生运行时测试套件** | **100% PASS** |

---

### 2.2 Track 1：核心协议、状态机、时间戳与生命周期安全（`core`）

**对应主干 Commit（GPG `[G]`）**：
- `a701dcd` `fix(core): harden mjpeg parser, sender state machine, backoff, and pts wraparound`
- `4144aed` `fix(core): harden mediamtx, adb, discovery, and http server lifecycle safety`
- `644d7ca` `test(core): add proptest and protocol, state machine, and timestamp regression suites`

| 编号 | 风险等级 | 模块 / 文件 | 隐患根因 | 修复方案 | 主干 Commit |
| :---: | :---: | :--- | :--- | :--- | :---: |
| **T1-01** | **CRITICAL** | `core/src/sender.rs` | **双次 `stop_sender()` 永久状态机卡死与并发 `start_sender` 线程泄漏**：连续两次 `stop_sender()` 会二次递增 `SENDER_SESSION_GEN` 并跳过第二次 join，导致首次 join 校验 `gen == stop_gen` 失败，永久遗留 `SENDER_STOPPING=true` / `STATE_STOPPING`；并发 `start_sender_with_options` 存在 TOCTOU 竞态导致 `JoinHandle` 被覆盖泄漏。 | 引入全局 `SENDER_LIFECYCLE_LOCK` 串行化启停状态转移与 `SENDER_STOP_CV` 条件变量即时唤醒 `stop_sender_and_wait`；幂等保护 `stop_sender()` 避免停止中重复递增代际；改用 `thread::Builder::new().spawn` 并在失败时完整回滚状态。 | `a701dcd` |
| **T1-02** | **CRITICAL** | `core/src/sender.rs` | **旧会话幽灵干扰与 `static mut` 未定义行为**：`rtsp_interrupt_cb`、`companion_interrupt_cb` 和 `run_mjpeg` 检查全局 `SENDER_RUNNING` 而非本会话 `session_gen`，快速停启时正在退出的旧线程不会中止；`static mut HW_PIX_FMT` 存在跨线程无同步数据竞争 UB。 | 引入按会话绑定的 `RtspInterrupt { session_gen, deadline_ms }` 与 `CompanionInterrupt { session_gen, ... }`；`run_mjpeg` 切换为 `is_session_active(session_gen)`；将 `HW_PIX_FMT` 替换为 `AtomicI32` 并在 `get_hw_format` 增加空指针守卫，同步清零 10 项 Rust 2024 `unsafe_op_in_unsafe_fn` 告警。 | `a701dcd` |
| **T1-03** | **CRITICAL** | `core/src/mediamtx.rs` | **并发 `start_receiver` 孤儿子进程泄漏与崩溃假在线**：并发启动可留下未回收的 `mediamtx.exe` 与监控线程；子进程异常退出后 `is_receiver_running()` 与 `receiver_status()` 仍误报 `running: true`。 | 以 `RECEIVER_LIFECYCLE_LOCK` 串行化启停；加固 `ActiveReceiver::drop` 强制置位 `stop_flag` 并 `kill()+wait()` 子进程；在状态查询中联查 `!monitor_exited`；将监控线程 join 等待延长至 `500ms`（覆盖 250ms HTTP 超时）并在 join 后补调 `sender::stop_sender()` 防竞态。 | `4144aed` |
| **T1-04** | **HIGH** | `core/src/mjpeg.rs` | **`usize` 整数溢出切片 Panic 与对抗性内存增长**：`header_end + 4 + content_length` 在超大 `Content-Length`（如 `usize::MAX`）下溢出 Panic；重复/冲突的 `Content-Length`、前导 CR/LF、0 字节分块刷新 `last_data` 绕过超时及超大缓冲未收缩均存在健壮性缺口。 | 使用 `checked_add` 防止溢出，拒绝 `content_length == 0` 或超过 `MAX_BUFFER`（8 MiB）及冲突重复头，限制单段头部扫描 `<= 16 KiB`（`MAX_PART_HEADER_BYTES`）；在 `extend_from_slice` **之前**检查 `bytes_since_last_frame <= MAX_BUFFER`；0 字节 chunk 不刷新 `last_data`；跳过段间冗余 CR/LF；禁用系统代理（`.no_proxy()`）并在大帧后收缩过量缓冲区容量。 | `a701dcd` |
| **T1-05** | **HIGH** | `core/src/sender.rs`、`core/src/mediamtx.rs` | **多协议缺乏有界指数退避与生产路径 `.expect()`/`.unwrap()` Panic**：断线后紧密重试引发重连风暴，MJPEG 瞬断直接退出，且 `run_mjpeg` 存在 `.expect("tokio runtime for mjpeg")` 及多处 `Mutex::lock().unwrap()` 毒锁传播崩溃。 | 统一引入 `ExponentialBackoff` + `sleep_interruptible`：`run_mjpeg`（200ms..3s，对 4xx/非法 Content-Type 短路不重试）、`run_rtsp`（100ms..2s）、`run_companion_rtsp_audio`（150ms..5s）与 `run_mediamtx_monitor`（200ms..2s）；消除所有生产 `.expect()`/`.unwrap()`，全面采用 `lock_unpoisoned`。 | `a701dcd`、`4144aed` |
| **T1-06** | **HIGH** | `core/src/sender.rs` | **PTS/DTS 32/33-bit 回绕卡死、毛刺污染与像素/音频整数溢出**：朴素 `latest_pts.max()` 与 `newest - frame_pts` 在 RTP 32-bit（约 13.2h@90kHz）或 MPEG-TS/SRT/RTMP 33-bit（约 26.5h）回绕、`AV_NOPTS_VALUE`（`i64::MIN`）或单包毛刺下产生永久滞后或溢出；`PreviewEncoder`、`ShmPreviewWorker`、NV12/音频切片长度乘法缺少溢出检查。 | 实现 `PtsTracker`（`i128` 差值、`AV_NOPTS_VALUE` 过滤并回退 DTS、32/33-bit 回绕展开与迟到旧包乱序容忍、单包跳变毛刺剔除、3 包一致纪元重锚定、退化 timebase 与有限 A/V 差值校验）；所有缓冲大小计算改为 `checked_mul`/`saturating_*`，增加 `av.format >= 0`、偶数高度、NaN/Inf 过滤与延迟探针 `.no_proxy()` + 64 KiB 响应体上限。 | `a701dcd` |
| **T1-07** | **HIGH** | `core/src/adb.rs` | **超时遗留僵尸 `adb.exe` 子进程与退出阻塞**：`run_adb_timeout` 超时返回时未终止子进程；`adb_kill_server` 无超时阻塞且弹窗；循环转发部分失败时丢弃已生效端口追踪导致后续清理遗漏。 | 在 `run_adb_timeout` 启用 `.kill_on_drop(true)` 与 `Stdio::null()`；`adb_kill_server` 增加 `CREATE_NO_WINDOW` 与 1500ms 有界等待+强制强杀回收；中途中止时仍记录已激活端口；新增 `parse_adb_devices_output` 过滤守护进程启动横幅并校验序列号；清除全部 `.lock().unwrap()`。 | `4144aed` |
| **T1-08** | **HIGH** | `core/src/main.rs` | **本地 HTTP 服务启动 Panic、请求走私/截断 EOF、无上限并发连接与阻塞关闭**：启动绑定/CSPRNG 使用 `panic!`/`.expect()`；未拒绝 `Transfer-Encoding` 或冲突 `Content-Length`；慢预览客户端可无限期钉住 `MjpegSubscriberGuard`；`accept` 无并发上限。 | 改为可失败 `Result` 优雅退出；引入 `Semaphore(128)` 限制并发连接与 20ms `accept()` 错误退避；抽离 `parse_http_request_head` 严格拒绝冲突 `Content-Length`、`Transfer-Encoding`、超 16 KiB 请求头（`431`）、超 64 KiB 请求体（`413`）及截断 EOF（`400`）；为 MJPEG/JPEG/JSON 写路径加装 `REQUEST_IO_TIMEOUT`；校验并钳位 JSON 数值（防 NaN/Inf/截断）；将 `/api/shutdown` 清理移入有界 `spawn_blocking`。 | `4144aed` |
| **T1-09** | **MEDIUM** | `core/src/mediamtx.rs`、`core/src/discovery.rs` | **SRT `streamid` 查询参数注入、端口冲突、热点自探测与无界响应体**：SRT 凭据未做百分号编码；RTMP/WHIP 端口可能与内部 `rtsp_port` 冲突；`yaml_escape` 切片假设与 `webrtcAdditionalHosts` 字符串替换脆弱；子网发现未排除本机热点 IP、受系统代理干扰且 JSON 体无上限。 | 对 SRT `streamid` 凭据百分号编码，校验 TCP 端口冲突与 `pick_free_localhost_port_excluding`，改用 `strip_prefix`/`strip_suffix` 与 `generate_mediamtx_yaml_with_hosts`（`bind_loopback_only` 时清空外部 hosts）；`discovery.rs` 排除自探测热点 IP、强制 `.no_proxy()` + `Policy::none()` + 64 KiB 上限、过滤 `server_port == 0`、`wrapping_add(1)` 代际与 250ms mDNS 优雅关闭。 | `4144aed` |

**Track 1 验证测试与属性测试结果**（`644d7ca`，仅在 `[dev-dependencies]` 添加 `proptest = "1"`）：
- 新增 **22 项测试**（12 项单元/异步 `127.0.0.1:0` 临时端口/状态机并发测试 + 10 项 `proptest` 属性测试，覆盖畸形/截断 MJPEG 二进制模糊输入、HTTP 头/请求走私、MediaMTX YAML/SRT 转义、ADB 输出解析、快速启停状态机竞争及 32/33-bit PTS 回绕与高丢包乱序抖动）。
- `cargo check --workspace -j 6`：PASS（0 errors，0 warnings，清零 12 项既有告警）；`cargo clippy --workspace --all-targets -j 6`：全部 6 个归属文件 **0 errors，0 warnings**；`cargo test --workspace -j 6`：**66 passed，0 failed**。

---

### 2.3 Track 2：热路径零拷贝、内存池化、并发锁与实测基准（`core`）

**对应主干 Commit（GPG `[G]`）**：
- `169996c` `fix(core): isolate vcam SHM tests with unique PID-counter queue names`
- `9247f71` `perf(core): eliminate hot-path allocations in fit and flip transforms`
- `6a6b1d1` `perf(core): pool NV12-to-RGBA workers and fix preview SHM writer concurrency`
- `fb8c889` `perf(core): batch-consume audio ringbuf slices and harden lock recovery`
- `41c80a2` `perf(core): eliminate vcam standby/conversion allocations and fix MF lifecycle`
- `070b4dc` `fix(core): prevent odd-height NV12 OOB, worker-pool spawn gap, and vcam start/stop deadlock`（`@verifier` 审查 #14 发现的 3 项边界 Bug 二次加固）

| 编号 | 风险等级 | 模块 / 文件 | 隐患根因 | 修复方案 | 主干 Commit |
| :---: | :---: | :--- | :--- | :--- | :---: |
| **T2-01** | **CRITICAL** | `core/src/vc_windows.rs` | **`/api/state` 轮询触发活跃 MF 虚拟摄像头误关停**：`cam_status()` 每次 HTTP 轮询均调用两次 `win11_mf_supported()`，临时 `LoadLibrary(awacast-mf-vcam.dll)` 并在 `MfVcamLib::drop()` 中无条件调用 `awacast_mf_vcam_stop()`，直接杀停正在推流的 Win11 虚拟摄像头并引发 DLL 加载器锁抖动。 | 为 `MfVcamLib` 增加 `started: bool` 守卫（仅实际启动的实例执行 stop），并用 `OnceLock<bool>` 永久缓存 `is_windows_11_or_greater()` 与 `win11_mf_supported()` 探测结果。 | `41c80a2` |
| **T2-02** | **HIGH** | `core/src/preview_shm.rs` | **`&mut` 别名 UB、并发写入竞态与每帧派生 OS 线程**：`ShmPublisher::header(&self) -> &mut PreviewShmHeader` 违反 `Sync` 别名规则并使 `publish_rgba*`/`clear()`/`info()` 竞态；`convert_nv12_to_rgba_parallel` 每帧经 `thread::scope` 创建最多 4 个 OS 线程（60fps = 240 次/秒线程建销），且每 2×2 块重复加载色度。 | 用 `write_lock: Mutex<()>` 串行化写入（`SetEvent` 置于锁外），改为裸指针/`AtomicU32::from_ptr` 原子更新，`clear()` 优先 `Release` 清零 `frame_seq`，`info()` 走无锁缓存原子读；以持久线程池 `Nv12WorkerPool`（带 Panic 安全守卫 `WaitWorkersOnDrop`/`DecrementOnDrop` 及小图/竞争内联回退）与 2 行配对色度复用取代每帧建线程。 | `6a6b1d1` |
| **T2-03** | **HIGH** | `core/src/vc_windows.rs` | **虚拟摄像头每帧 3.11 MB 堆分配风暴、全局测试 SHM 冲突与启停生命周期缺陷**：待机每 tick 分配 `vec![16]`+`vec![128]`，BGR/JPEG 转 NV12 分配多份中间缓冲，测试共用全局 `AwaCastVideoQueue` 相互踩踏；中途重建失败遗留 `CAM_RUNNING=true` 僵尸态。 | 新增内部 `create_named` 使测试使用 PID+原子计数唯一名 `AwaCastVideoQueueTest_<pid>_<seq>`（生产保持 `AwaCastVideoQueue`）；新增 `write_nv12_in_place` 原地填充待机帧与 `rgb_or_bgr_to_nv12_into<IS_BGR>` 直写 SHM 槽，复用 `jpeg_rgb_scratch` + `decode_into`；新增有界 `FrameBufferPool` 及向后兼容零拷贝 API（`push_nv12_planes` 等），将旧帧丢弃/回收移至 `LATEST_FRAME` 锁外，缓存 QPC 频率（`u128` 运算）并修复毒锁/线程错误恢复。 | `169996c`、`41c80a2` |
| **T2-04** | **HIGH** | `core/src/audio.rs` | **WASAPI 实时音频回调内堆分配、高频逐采样原子操作与声道错位风险**：`I16`/`U16` 回调内可能动态扩容 `scratch`；每采样调用 `try_pop()` 产生约 960 次原子操作/回调；部分写入 ringbuf 未按帧（`channels`）对齐可导致 L/R 声道永久交换。 | 在 `build_output_stream` 前预分配 100ms `f32` 暂存缓冲实现 RT 回调零分配；提炼 `AudioResampleEngine` 以单次 `as_slices()` + 单次 `skip()` 将原子操作从约 960 次降至 2 次并内置寄存器驻留立体声快路径；新增 `push_aligned_f32_frames` 强制整帧对齐写入与零拷贝 `push_ne_f32_bytes` 辅助接口，加固零采样率/零声道守卫与 `Acquire`/`Release` 配对。 | `fb8c889` |
| **T2-05** | **HIGH** | `core/src/preview_shm.rs`、`core/src/vc_windows.rs` | **`@verifier` 二次审查拦截的 3 项边界 Panic/死锁隐患**：(1) `convert_nv12_to_rgba_parallel` 对奇数高度按 `height/2 - 1` 校验 UV 平面导致最后一行越界 Panic；(2) `Nv12WorkerPool::new` 部分线程派生失败产生稀疏槽位导致 `WaitWorkersOnDrop` 永久死锁；(3) 快速 `init_cam(true) -> init_cam(false)` 窗口内工作线程把 `CAM_RUNNING` 覆写回 `true` 导致 `handle.join()` 死锁。 | (1) 改为 `(height - 1) >> 1` 严格校验 UV 行数并补奇数高度回归测试；(2) 使用致密 `slot_idx = spawned` 并在首次 spawn 失败时 `break`；(3) 在 `init_cam(true)` 持锁派生前即设置 `CAM_RUNNING=true`，移除工作线程无条件覆写并在入口/MF 启动前/主循环双检 `CAM_RUNNING && CAM_WANTED`，新增防死锁回归测试。 | `070b4dc` |
| **T2-06** | **MEDIUM** | `core/src/fit.rs`、`core/src/flip.rs` | **每帧 LUT 分配、全屏清空冗余与 H/V 翻转原子撕裂**：`fit.rs` 每帧分配 `cols`/`rows` 向量并在黑边场景清空整幅画面；`flip.rs` 将 `FLIP_H`/`FLIP_V` 拆为两个独立原子变量，可能读出撕裂态 `(h, !v)`。 | `fit.rs` 引入 `TransformScratch` + 线程局部缓存字节偏移 LUT（稳态 0 分配）、仅清空实际黑边条带并做溢出安全乘法；`flip.rs` 合并为单字节 `AtomicU8`（`Acquire`/`Release`）并采用单趟 `as_chunks_mut::<3>().0.reverse()` 加速 180° H+V 翻转。 | `9247f71` |

**Track 2 热路径确定性微基准实测对比（Before → After）**：
（Release 基准命令：`cargo test --release --workspace -j 6 bench_ -- --test-threads=1 --nocapture`；Debug 对照：`--test-threads=4`）

| 基准场景（1080p / 48kHz） | 优化前（Release） | 优化后（Release） | Release 加速比与内存收益 | Debug 加速比对照 |
| :--- | :---: | :---: | :--- | :---: |
| `preview_shm` NV12 → RGBA32（1080p） | `19.539 ms/frame` | **`2.947 ms/frame`** | **6.63×**（每帧 OS 线程创建 `4 -> 0`） | `75.260 -> 30.052 ms`（2.50×） |
| `vcam` 待机黑场写入（1080p） | `1.358 ms/tick`（3.11 MB/tick） | **`0.227 ms/tick`** | **5.99×**（堆分配 `3.11 MB -> 0 B`） | `1.065 -> 0.259 ms`（4.11×） |
| `vcam` NV12 池化交接（1080p） | `0.795 ms/frame`（3.11 MB/frame） | **`0.162 ms/frame`** | **4.91×**（稳态堆分配 `0 B`） | `1.455 -> 0.317 ms`（4.59×） |
| `vcam` BGR → NV12 + SHM（1080p） | `8.113 ms/frame`（3.11 MB/frame） | **`3.379 ms/frame`** | **2.40×**（堆分配 `3.11 MB -> 0 B`） | `98.647 -> 62.412 ms`（1.58×） |
| `flip` 1080p H+V 180° 原地翻转 | `5.831 ms/frame` | **`1.785 ms/frame`** | **3.27×**（单趟块反转 + 零撕裂） | `329.499 -> 8.241 ms`（39.98×） |
| `audio` 回调 10s@48kHz 立体声（1000×480f） | `14.139 ms` | **`6.612 ms`** | **2.14×**（RT 回调 0 分配，原子操作 ~960→2） | `440.153 -> 57.678 ms`（7.63×） |
| `fit` 1080p→720p 旋 90° 柱状黑边 | `1.776 ms/frame`（2 Vec + 全帧清零） | **`1.778 ms/frame`** | 稳态 **0 分配** + 仅清黑边条（受纵向缓存步幅受限） | `17.357 -> 6.680 ms`（2.60×） |
| `vc_handoff` 轮询 vs Condvar 唤醒 | `7.19 ms` 平均 | **`0.08 ms`** 平均 | **~90×** 唤醒延迟压缩 | `13.83 -> 0.67 ms` |

- **验证统计**：`cargo test --workspace -j 6 -- --test-threads=4` **68 passed，0 failed**（**+23 项新单元与微基准测试**）；`cargo clippy --workspace --all-targets -j 6` 全部 5 个归属文件 **0 errors，0 warnings**。

---

### 2.4 Track 3：原生 Windows 虚拟摄像头 COM / RAII / SHM 边界加固（`native`）

**对应主干 Commit（GPG `[G]`）**：
- `c42c559` `fix(native): harden SHM queue validation, NV12 scaler bounds, and interruptible timers`
- `136709f` `refactor(native): add zero-dependency C++17 RAII wrappers for COM and Win32 handles`
- `c48c2f2` `fix(native): harden DirectShow virtual camera COM lifecycle, locks, and streaming`
- `529d2ee` `fix(native): harden Win11 MF virtual camera lifecycle, locking, and IMFMediaStream2`

| 编号 | 风险等级 | 模块 / 文件 | 隐患根因 | 修复方案 | 主干 Commit |
| :---: | :---: | :--- | :--- | :--- | :---: |
| **T3-01** | **CRITICAL** | `native/dshow-vcam/shared-memory-queue.c`、`tiny-nv12-scale.c` | **SHM 头部 TOCTOU 越界读取、32-bit 缩放索引溢出与停滞闪烁**：消费端未一次性快照受恶意/崩溃写入端影响的 `type/cx/cy/offsets[3]`；`tiny-nv12-scale.c` 使用 32-bit `int` 计算坐标与步幅，奇数分辨率或大图存在越界与除零风险；`dup_counter == 10` 仅在恰好等于 10 时返回 false，后续帧又恢复读出造成画面闪烁与有符号溢出。 | 单次 volatile 快照全部头字段并经 `VirtualQuery`（`MEM_COMMIT`、可读属性、`RegionSize`）与 64-bit 溢出检查 `cx*cy*3/2` 校验，支持就地缩放重校验；`video_queue_read` 使用只读安全的 `volatile` + `MemoryBarrier()`（严禁对 `FILE_MAP_READ` 调用 `Interlocked*`），校验 `scale->src_cx/src_cy` 与缓存维度一致，将停滞计数改为饱和 `>= 10`；`tiny-nv12-scale.c` 全面迁移至 `size_t` 并强制 `[2..16384]` 偶数尺寸及空指针/格式校验。 | `c42c559` |
| **T3-02** | **HIGH** | `native/dshow-vcam/sleepto.c`、`sleepto.h` | **QPF 非线程安全初始化、`double` 精度漂移与停止响应慢**：`have_clockfreq` 初始化竞态；`double` 换算 100ns 随系统运行时长累积精度丢失；普通 `Sleep` 无法在宿主 `Stop()` 时即时唤醒。 | 以 `InterlockedCompareExchange64` 原子初始化 QPF，采用无损 64-bit 整数 100ns 算术；新增最小权限高精度可中断等待定时器 `sleepto_100ns_interruptible`，停止事件触发即时退出。 | `c42c559` |
| **T3-03** | **CRITICAL** | `native/dshow-vcam/awacast_dshow_filter.cpp`、`vcam_raii.hpp` | **DirectShow 持锁回调死锁、3s 超时 UAF 与多处 COM 边界缺陷**：持 `mu_` 调用下游 `ReceiveConnection`/`Commit`/`Decommit`/`WaitForSingleObject`/`Receive`，宿主（OBS、抖音直播伴侣、浏览器 WebRTC）重入 `Stop()` 必发死锁；`StopStreaming` 3 秒超时强行退出致线程悬垂 UAF；`SetSyncSource` 自赋值释放悬垂指针；`ExtractFormat` 对 `INT32_MIN` 取反 UB；`BuildVideoMediaType` 32-bit 溢出；枚举器 `Skip` 溢出与 `Next` OOM 泄漏；`DllRegisterServer` 未处理 `RPC_E_CHANGED_MODE` 导致 COM 引用失衡与 `MAX_PATH` 截断。 | 引入零依赖 C++17 RAII 头 `vcam_raii.hpp`（`ComPtr<T>`、`ScopedHandle`、`CritSec`、`ScopedCritSec`、`ScopedSrwLock`、`ScopedRegKey`、`ScopedHModule`、`ScopedComInit`、`ScopedVideoQueue`、`ScopedMediaType` 等）；强制锁序 `transition_cs_ -> state_cs_ -> pin->cs_`，全面锁外调用下游 COM；以持有 `ComPtr` 的 `StreamContext` + 无限 join + `IsStreamingThread()` 自线程重入检测 + 无锁 `TryAddRef()` 保活彻底消除 UAF；修复 `SetSyncSource`、`ExtractFormat`、`BuildVideoMediaType`、`Enum*`、`SetFormat` 协商优先级、`new (std::nothrow)`、动态模块路径及崩溃写入端 SHM 自动重开恢复。 | `136709f`、`c48c2f2` |
| **T3-04** | **CRITICAL** | `native/mf-vcam/awacast_mf_vcam.cpp`、`CMakeLists.txt` | **Win11 MF 持锁投递事件死锁、`source_` 悬垂 UAF、缺失 `IMFMediaStream2` 与平台句柄泄漏**：持锁调用 `IMFMediaEventQueue::QueueEvent*`/`GetEvent`/`Shutdown` 可与 FrameServer 回调互锁；`AwaCastMFStream::source_` 裸指针在 `Source` 销毁后 UAF；缺少 `IMFMediaStream2` 与 `pPD` 媒体类型协商及重启 `MEUpdatedStream`；`awacast_mf_vcam_start/stop` 未成对平衡 `MFStartup`/`MFShutdown`、`CoInitializeEx`/`CoUninitialize` 与 `FreeLibrary`。 | 释放 `CritSec` 后再执行一切事件队列及跨对象调用；通过 `AwaCastMFSource::TryAddRef()` + `DetachSource()` 消除 `source_` UAF 且无循环引用；实现 `IMFMediaStream2`（`SetStreamState`/`GetStreamState`），在 `Start()` 中尊重调用方 `pPD` 协商分辨率并按规范发出 `MEUpdatedStream`；完善 `AwaCastMFActivator` 生命周期与 `attrs_` 空指针守卫；校验 `MFCreateMemoryBuffer`/`Lock`/`max_len` 与 64-bit 边界；全路径严格配平 `MFStartup`/`MFShutdown`、线程匹配 `CoUninitialize` 与 `FreeLibrary`；在两个 CMake 目标启用 `/W4`。 | `529d2ee` |

**Track 3 验证结果**：
- MSVC `19.44.35230.0` x64 `Release` `/W4` 全量清洁构建 `awacast-dshow-vcam.dll` 与 `awacast-mf-vcam.dll`：**0 errors，0 warnings**。
- `dumpbin /EXPORTS` 导出表核验：`awacast-dshow-vcam.dll` 4/4 导出符号完整；`awacast-mf-vcam.dll` 7/7 导出符号（含 3 个 C ABI 控制函数）完整。
- 5 套独立 MSVC x64 `/W4` 运行时验证测试 **5/5 PASS**：(1) NV12/I420/YUY2 缩放精度与奇偶/越界防护；(2) 多线程 `gettime_100ns` 单调性与 10s 定时器 `<110ms` 即时中断；(3) SHM ABI、恶意偏移/尺寸/类型/状态注入及 `dup_counter >= 10` 恢复；(4) DirectShow 枚举器 + `ReceiveConnection`/`Receive` 重入 `Stop()` 防死锁 + 15 轮快速启停 + `DllCanUnloadNow() == S_OK`；(5) MF `IMFMediaStream2` + `pPD` 640×480 协商 + `MEUpdatedStream` + 异步重入回调 + 悬垂源 UAF 防护 + `DllCanUnloadNow() == S_OK`。

---

### 2.5 Track 4：Win32 Runner C++ FFI、Flutter IPC 竞态与 UI 重建隔离（`desktop`）

**对应主干 Commit（GPG `[G]`）**：
- `cf8c3fa` `fix(desktop): harden Win32 runner SHM texture, FFI lifetime, and handle safety`
- `20d99cd` `fix(desktop): guard controller IPC races, disposal lifecycle, and MJPEG teardown`
- `d22535e` `perf(desktop): deduplicate telemetry notifications and isolate high-frequency UI rebuilds`
- `82c0016` `test(desktop): add regression tests for disposal safety, async races, MJPEG teardown, and telemetry dedup`

| 编号 | 风险等级 | 模块 / 文件 | 隐患根因 | 修复方案 | 主干 Commit |
| :---: | :---: | :--- | :--- | :--- | :---: |
| **T4-01** | **CRITICAL** | `desktop/windows/runner/native_preview_texture.h/.cpp` | **SHM `FlutterDesktopPixelBuffer` 槽位回卷撕裂、`uint32_t`/`size_t` 溢出、TOCTOU 与监听线程停机迟滞**：`CopyPixelBuffer()` 直接将可变 SHM 裸指针交给 Flutter/ANGLE，3 槽回卷、`clear()` 或横竖屏切换时正在上传 GPU 的像素会被写入端覆盖撕裂；`w * 4` 与 `offset + needed` 可溢出，且每帧重复读取不可信 `hdr->slot_capacity`；`WaitForSingleObject(..., 100)` 停机存在 100ms 延迟；`Utf8ToWide` 未拒绝非法 UTF-8 或内嵌 NUL。 | 改用有界重试 **Seqlock**（先读 `frame_seq` 再读 `active_slot`，以 `seq_cst` 屏障校验 `seq2 >= seq1 && (seq2 - seq1) <= 1`）并拷贝至 `BufferPool` 复用的自有缓冲区，由 `PixelBufferLease`（`new (std::nothrow)`，兼容 `_HAS_EXCEPTIONS=0`，回调通过 `weak_ptr<BufferPool>` 归还）承载生命周期；初始化时经 `VirtualQuery`（`MEM_COMMIT`）一次校验并冻结不可变 `ShmMapping::slot_capacity`（上限 64 MiB）与 `uint64_t` 无溢出尺寸检查（`w,h <= 16384`）；引入每会话手动重置 `stop_event` + `WaitForMultipleObjects` 即时唤醒并确保 `listener.join()` 严格先于 `UnregisterTexture`；实现严格 `Utf8ToWideStrict`（`MB_ERR_INVALID_CHARS` + NUL/长度检查）。 | `cf8c3fa` |
| **T4-02** | **HIGH** | `desktop/windows/runner/{flutter_window.h/.cpp, win32_window.cpp, utils.cpp, main.cpp}` | **静态 MethodChannel 悬垂 `[this]`、`WM_FONTCHANGE` 空指针解引用与 Win32 句柄泄漏**：`OnCreate` 中的函数局部 `static window_channel` 捕获裸 `this` 且生命周期长于 `flutter_controller_`；`WM_FONTCHANGE` 未判空 `flutter_controller_`；`WM_NCCALCSIZE`/`WM_GETMINMAXINFO`/`WM_DPICHANGED` 未判空 `lparam`；`WM_NCDESTROY` 后仍用已清空的 `window_handle_` 调 `DefWindowProc`；`main.cpp` 原始句柄与 COM 缺少 RAII。 | 将 `window_channel_` 提升为成员变量并在 `OnDestroy()` 中早于 `native_preview_plugin_` 和 `flutter_controller_` 摘除重置；补齐 `HWND`/`flutter_controller_`/`lparam` 全路径空值守卫；`WM_NCDESTROY` 清理 `GWLP_USERDATA` 并传递参数 `hwnd`；改用 `GetModuleHandleW(L"user32.dll")`、零初始化 `GetClientArea()`、严格校验 `Utf8FromUtf16` 长度并在 `main.cpp` 落地 `ScopedWin32Handle` 与 `ScopedComApartment`。 | `cf8c3fa` |
| **T4-03** | **HIGH** | `desktop/lib/core/{awc_controller.dart, app_settings.dart}`、`desktop/lib/ui/{desktop_shell.dart, pages/devices_page.dart}` | **销毁后异步回调崩溃、`stderr` 管道写满死锁与跨传输切换竞态**：`AwcController` 存在 `dispose()` 后 `notifyListeners()` 抛异常与不可取消 `Future.delayed`；未排空 `awacast-core` 的 `stderr` 管道在 Windows 下可填满阻塞子进程；慢速 `/api/state`、`/api/adb/connect`、`/api/discover` 或 `/features` 晚归响应会覆写更新的 USB ↔ Wi-Fi 切换与 `stopStream()` 状态；`_attachNativePreview` 内残留重复嵌套函数且忽略了 `_manualInputSourceOverride`。 | 落地 `_disposed`/`_shuttingDown` 守卫、幂等 `shutdown()`、可取消 `Timer`、`_notifySafe()` 与 `stderr` 持续排空及订阅清理；引入 8 组单调代际守卫（`_transportEpoch`、`_pollGeneration` + `_inFlightPolls`、`_adbRefreshGen`、`_wifiScanGen`、`_audioRefreshGen`、`_featureSyncGen`、`_nativePreviewEpoch`、`_receiverOpEpoch`）彻底拦截过期异步回写；清理嵌套死代码并尊重 `_manualInputSourceOverride`；加固 `AppSettings`、`DesktopShell`（`_screenshotTimer`）与 `DevicesPage`（`_copiedResetTimer`、`mounted`）。 | `20d99cd` |
| **T4-04** | **HIGH** | `desktop/lib/ui/mjpeg_view.dart` | **快速切页导致的 HTTP 流泄漏、重连风暴与无界字节缓冲**：`await client.send(req)` 返回前组件重建或销毁时旧流无人取消；`Future.delayed` 重连不可取消且未覆盖非 200 状态码；装箱 `List<int>` 在缺省 EOI 时无限增长且跨 chunk 拆分的 `0xFF 0xD8`/`0xFF 0xD9` 边界可漏检。 | 引入单调 `_connectionGen` 守卫连接、流事件、错误与重连；改用可取消 `_reconnectTimer`（覆盖非 200 响应）；以 `BytesBuilder` + 8 MiB 硬上限 + 跨 chunk 边界 SOI/EOI 扫描 + 单 chunk 合并最新帧替代装箱列表，在 `dispose()` 中及时释放 `_frame` 字节引用。 | `20d99cd` |
| **T4-05** | **MEDIUM** | `desktop/lib/core/awc_controller.dart`、`desktop/lib/ui/{desktop_shell.dart, pages/{preview,audio,video,settings}_page.dart}` | **高频遥测引发整块预览舞台与悬浮底栏无谓重建**：每 650ms 无条件递增 `telemetryTick` 并在 `DesktopShell` 外层玻璃底栏、标题栏和 `PreviewPage` 整个视频舞台订阅 `telemetryTick`，导致空载或稳态下 `Texture`/`MjpegStreamView` 反复重建。 | 抽离不可变值语义 `TelemetrySnapshot`（`ValueNotifier<TelemetrySnapshot> telemetry` + 非有限浮点净化），相同快照发射 **0** 次遥测与结构通知；完整 diff 结构字段与 Setter 幂等去重；将 `ValueListenableBuilder<TelemetrySnapshot>` 精准收缩至 HUD 文本、底栏副标题及音视频指标叶节点卡片，使 `Texture`/`MjpegStreamView` 在高频遥测期间 **0 次**重建。 | `d22535e` |

**Track 4 验证结果**（`82c0016`）：
- `flutter build windows --debug`（MSVC 2022 `x64`，`/W4 /WX` + `_HAS_EXCEPTIONS=0`）：**PASS**（0 errors，0 warnings）。
- `flutter analyze --no-fatal-infos --no-fatal-warnings lib/`：**0 errors，0 warnings**（清零 `awc_controller.dart` 全部 4 项既有告警/提示）。
- `flutter test`：**21 passed，0 failed**（**+14 项新增回归测试**：`test/controller_robustness_test.dart` 10 项覆盖销毁安全、USB↔Wi-Fi 乱序竞态、ADB/Wi-Fi 扫描代际取消、遥测值去重与结构隔离；`test/mjpeg_view_test.dart` 4 项覆盖跨 chunk 分片、超限截断、快速 URL/active 切换与销毁零泄漏；外加 7 项既有测试全绿）。

---

### 2.6 铁律合规与安全边界核验摘要

- **零禁区修改**：经 `git diff --name-only 7ad4fe3..82c0016` 与 `@verifier` 逐轨核验，零改动 `.github/workflows/**`、`packaging/**`、`scripts/**`、SignPath 签名配置、`android/**`、`desktop/pubspec.yaml`、`desktop/windows/CMakeLists.txt`、`desktop/windows/flutter/**` 以及 `core/Cargo.toml` 的 `[dependencies]`/`[profile.*]`。
- **全量 GPG 签名**：主干 `7ad4fe3..82c0016` 全部 17 个提交经 `git log --format="%h %G? %s"` 校验均为有效签名 `[G]`。
- **零 ABI 与接口回归**：所有公共 Rust API 签名、DLL 导出符号表及两份 Win32 SHM 二进制头结构 100% 保持前向与二进制兼容。

---

## 第三部分：架构级后续优化建议（暂未自动动刀的结构性演进与权衡）

以下 7 项建议涉及**跨模块契约变更、二进制 SHM ABI 升级、GPU 驱动管线重构或移动端代码改动**，在本轮审计中为严格保护 ABI 稳定性与文件域边界而**刻意未自动修改**，建议按优先级分阶段规划演进。

### 3.1 [已完成 · 已合入主干] 在 `sender.rs` 接入 Track 2 零拷贝热路径入口

- **落地状态**：**已完成接线与集成回归验证**（本节保留架构演进脉络并记录最终热路径数据流）。
- **最终视频 NV12 热路径数据流**：
  1. `sender.rs` 新增 `nv12_planes_from_video_frame` / `push_video_frame_nv12_to_vcam`，绕过 `ffmpeg-next` 对空/零步幅帧会 panic 的 `stride()`/`data()` 封装，直接校验原始 `AVFrame` 指针、正 `linesize` 与末尾有效像素边界 `(h - 1) * stride + row_bytes`（兼容 `apply_cropping` 指针偏移与 `linesize > width` 行填充）。
  2. `run_rtsp` 在解码像素格式为 `AV_PIX_FMT_NV12` 时直接调用 `vc::push_nv12_planes`；`push_nv12_planes` 在归还/复用 `FrameBufferPool` 池化缓冲的同时，一次性剥离行填充并将奇数或非 4/16 对齐裁剪分辨率（如 `854×480`、`65×37`、`1919×1079`）无损对齐至 `align4` 偶数色度边界，防止 UV 越界、绿边渗漏与二次逐行拷贝，使下游 `VideoQueueWriter::write_nv12` 恒定命中单次连续 `copy_from_slice` 快路径；非 NV12 软解回退（如 `YUV420P`）先经 `SwsSlot` 转至 4 对齐 `NV12` 后同样复用 `push_video_frame_nv12_to_vcam` 池化投递，彻底消除 `186 MB/s @ 1080p60` 的 `.to_vec()` 堆周转。
  3. 同步加固 `ShmPreviewWorker` 1:1 NV12→RGBA 快路径，补齐偶数宽度与紧致末行长度校验（奇数宽自动走 `sws_scale` RGBA 回退），确保虚拟摄像头与桌面端预览纹理同时开启时共享只读 `AVFrame` 零借用冲突、零边缘脏像素。
- **最终音频 `ne_f32` 热路径数据流**：
  1. 抽离 `PackedF32AudioResampler` 与 `packed_f32_bytes_from_audio_frame`，统一接管 `run_rtsp` 与 `run_companion_rtsp_audio` 两条音频链路并彻底删除中间 `pcm_scratch: Vec<f32>`。
  2. 解码产物若已为匹配输出采样率与声道布局的 packed `AV_SAMPLE_FMT_FLT`（`ne_f32`），直接跳过 `SwrContext` 零重采样直推 `AudioPlayer::push_ne_f32_bytes`；对 planar（如 Opus/AAC `FLTP`）、非匹配采样率/声道或 `S16`/`S32` PCM 显式走 `SwrContext` 转成 packed `F32` 后再直推，同时拦截 `nb_samples == 0` / `linesize[0] == 0` 防止 `ffmpeg-next` panic，并在输出设备切换、禁用音频或断流重连时即时释放 WASAPI 并重置 `SwrContext`。
  3. `AudioPlayer::push_ne_f32_bytes`（经 `decode_or_borrow_ne_f32_samples`）按整声道帧长 `channels * 4` 裁剪残缺尾字节：4 字节对齐切片经 `align_to::<f32>()` 零拷贝入环，非对齐输入自动回退至复用 `byte_decode_scratch` 逐 4 字节安全解码，杜绝未对齐指针强转 UB 与 L/R 声道错位。
- **集成回归覆盖**：新增 `vc_windows`、`audio` 与 `sender` 回归测试，覆盖 `linesize > width`（`0x00` 绿边投毒）+ 奇数/非 16 对齐 NV12 跨 SHM 实测与预览并发共存、对齐/非对齐（`+1..+3`）/残缺尾部 `ne_f32` 字节直推、Planar `FLTP` 交错转换与中途采样率/声道切换，以及高频并发 `start/stop` 压测。

### 3.2 [P1 · 核心性能跃迁] 端到端 D3D11 / DXGI 共享纹理零拷贝管线

- **现状瓶颈**：即便启用了 D3D11VA / CUDA 硬件解码，`sender.rs` 仍需调用 `av_hwframe_transfer_data` 将每帧 NV12 经 PCIe 回读至系统内存，再由 CPU `Nv12WorkerPool` 转为 RGBA32 写入 51 MiB 预览 SHM，最后经 Flutter `PixelBufferTexture` 再次上传 GPU；MF 虚拟摄像头同样经系统内存拷贝而非 GPU 纹理传递。在 1440p120 / 4K60 场景下，PCIe 带宽与内存拷贝仍是天花板。
- **演进方向**：
  - 解码端直接使用 D3D11VA `ID3D11Texture2D`（`NV12`），通过 `ID3D11VideoProcessor` 在 GPU 侧完成色彩转换/缩放/镜像旋转，导出 NT Shared Handle（`IDXGIResource1::CreateSharedHandle`）与 `IDXGIKeyedMutex` / `ID3D11Fence` 跨进程同步。
  - Flutter Windows 预览端迁移至 `FlutterDesktopGpuSurfaceDescriptor`（ANGLE DXGI 纹理直绑），消除 51 MiB 预览 SHM 与 CPU NV12→RGBA 转换。
  - Win11 MF 虚拟摄像头端真正实现 `IMFMediaSourceEx::SetD3DManager` + `IMFDXGIBuffer`，与 Windows FrameServer 共享 GPU 表面。
- **未动刀权衡**：需处理多 GPU/笔记本双显（核显/独显）的 DXGI Adapter LUID 协商、跨进程句柄继承与 `TDR` 设备丢失重建（`DXGI_ERROR_DEVICE_REMOVED`），且必须保留现有 CPU SHM 管线作为无 D3D11 / 软解 / 老显卡回退路径，工程复杂度较高。

### 3.3 [P1 · ABI v2 演进] `AwaCastVideoQueue` v2：消费者在席感知、预分配上限画布与动态分辨率协商

- **现状结构性局限**：
  1. **只读 SDDL 与心跳写入矛盾**：为防止低权限沙箱（AppContainer/LPAC/FrameServer）篡改虚拟摄像头队列元数据，`video_queue_open()` 强制以 `FILE_MAP_READ` 只读映射，使 `can_write_heartbeat = false`，导致 `reserved[0]` 消费端心跳计数无法递增，Rust 端 `cam_client_connected()` 无法准确区分“虚拟摄像头仅开启待机”与“OBS/会议软件已拉流”。
  2. **动态升分辨率复用冲突**：若用户在 OBS 已打开 720p 队列期间将推流切换至 1440p，由于消费者持有旧内核 Section 句柄，`CreateFileMappingW` 会返回较小的旧映射（`ERROR_ALREADY_EXISTS`），触发 `VirtualQuery` `RegionSize` 校验失败并终止虚拟摄像头线程。
  3. **最近邻 CPU 缩放画质限制**：`tiny-nv12-scale.c` 在流尺寸与宿主协商尺寸不一致时使用最近邻缩放，文字投屏场景容易出现锯齿。
- **演进方向（ABI v2）**：
  - 保持主帧数据 SHM 严格只读（`GR`），新增独立的最小权限消费者在席通道（如命名事件/信号量或独立极小 64 字节只含原子心跳的辅助映射，绝不承载偏移/尺寸等控制元数据）恢复精确客户端在线状态检测。
  - 为 `AwaCastVideoQueue` 采用固定上限画布预分配（如对齐 4K NV12 槽容量，或版本号命名递增映射 `AwaCastVideoQueue_v2_<gen>`）彻底解决运行中升分辨率冲突；同时在 DirectShow (`QueryAccept`) 与 MF (`MEStreamFormatChanged`) 支持动态格式重协商，并将 `tiny-nv12-scale.c` 升级为 SIMD（SSE2/AVX2）双线性缩放。
- **未动刀权衡**：涉及 Rust 端、DirectShow DLL 与 MF DLL 三方协议同步升级及安装器新旧 DLL 混装兼容问题，需单独发布周期统筹。

### 3.4 [P1 · 功能一致性] NV12 虚拟摄像头快路径的镜像翻转与旋转对齐

- **现状观察**：经源码核验，`sender.rs:run_rtsp` 在走 NV12 零拷贝快路径推送 `vc_windows.rs` 时，直接绕过了仅处理 BGR24 的 `flip.rs`（`flip_in_place`）与 `fit.rs`（`transform_bgr`）；而 Flutter 桌面端 `PreviewPage` 是通过 GPU `Transform.flip` / `RotatedBox` 渲染翻转与旋转。这导致用户开启水平/垂直镜像或 90°/270° 旋转时，桌面端预览生效而 NV12 虚拟摄像头输出保持原始朝向。
- **演进方向**：在 `vc_windows.rs`（或结合 3.2 节 GPU `VideoProcessor`）实现原生平面 NV12 原地/直写翻转与 90°/180°/270° 旋转（Y 平面按字节、UV 平面按 2 字节 `(U,V)` 对操作，保持色度交错序），在不引入 BGR24 转换开销的前提下实现预览与虚拟摄像头 100% 所见即所得。
- **未动刀权衡**：NV12 90°/270° 旋转会交换 `(cx, cy)` 维度，与 3.3 节动态尺寸/预分配画布强耦合，宜与 ABI v2 或 GPU 管线一并落地。

### 3.5 [P2 · 控制面演进] 升级 `awacast-core` 本地控制面 IPC（Keep-Alive + SSE 或命名管道）

- **现状观察**：`core/src/main.rs` 手工解析 HTTP/1.1 且强制 `Connection: close`，配合 `AwcController` 650ms 周期轮询 `/api/state`，高频建立/关闭本机短连接不仅引入持续的 `TIME_WAIT` 端口周转，也使状态变更通知存在最高 650ms 的感知延迟。
- **演进方向**：引入轻量级异步 HTTP 栈（支持 HTTP/1.1 Keep-Alive + Server-Sent Events 状态推送）或基于 Windows Named Pipe（原生绑定当前用户 SID DACL，彻底绕过本机 TCP 端口与防火墙/本地代理干扰）的二进制/JSON-RPC 通道，以事件驱动替代定时轮询。
- **未动刀权衡**：需要变更 `core/Cargo.toml` 依赖或跨 Rust/Dart 重写整套 IPC 协议，与本轮“零生产依赖变更”原则相悖，适合作为 v2.0 控制面专项升级。

### 3.6 [P2 · 推流延迟优化] MediaMTX Sidecar 回环跳数权衡评估

- **现状观察**：Push 模式（SRT / Enhanced RTMP / RTSP Push / WebRTC WHIP）下，数据路径为 `Android -> MediaMTX (子进程) -> 127.0.0.1 Loopback RTSP -> FFmpeg (awacast-core)`，比直连多出一跳本地 RTP 封包/解包与回环 TCP/UDP 拷贝。
- **演进与权衡**：
  - **保留 MediaMTX 的核心价值**：零维护成本即获得经过大规模验证的 RFC 9725 WHIP/ICE/DTLS/SRTP、Enhanced RTMP（H.265/AV1）及 SRT 完整协议栈与鉴权体系，本地回环延迟通常仅 ~1–3 ms，性价比极高。
  - **可选优化方向**：若未来追求极限竞技级低延迟（如音游投屏），可仅为 SRT 评估进程内 `libsrt`/FFmpeg `srt://` 监听直连模式（省去 MediaMTX 子进程与回环 RTSP 跳数），同时保留 MediaMTX 承载 WHIP 与 Enhanced RTMP。

### 3.7 [P2 · Android 端纵深安全] 凭据加密 Fail-Closed 与移动端服务生命周期收敛

- **现状观察**：在 Phase 1 对 Android 端的全量架构审阅中发现两处值得在下一轮移动端专项中加固的点：
  1. `SecretPrefsCipher.kt` 在解密路径严格 Fail-Closed（认证失败自动清空并按需轮换 KeyStore 别名），但在 `encrypt()` 路径当 `AndroidKeyStore` 不可用或抛非预期异常时，仍会静默回退返回明文 `plain`（写路径 Fail-Open），存在极端机型将密码明文落盘至 `SharedPreferences` 的风险。建议改为显式返回加密状态并仅保留内存会话凭据或向用户弹出不可持久化提示。
  2. `VideoStreamServer.kt` 与 `StandaloneRtspAudioEngine.kt` 当前各自管理独立协程作用域/原始 `ServerSocket` 线程，在快速切换协议或系统回收 `MediaProjection` 时，可收敛至统一的结构化 `CoroutineScope` 与确定性超时关闭器，确保端口瞬时释放无 `EADDRINUSE` 残留。
- **未动刀权衡**：本轮审计聚焦桌面端与原生虚拟摄像头，严格锁定 `android/**` 只读；上述两点可在下一轮 Android 端健壮性迭代中独立实施并配合仪器化测试验证。
