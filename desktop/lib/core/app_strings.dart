class AppStrings {
  const AppStrings({required this.zh});
  final bool zh;

  String get appTitle => 'AwaCast';
  String get appSubtitle => zh ? '桌面控制中心' : 'Desktop Studio';

  // Navigation (5 pages)
  String get navDevices => zh ? '设备连接' : 'Devices';
  String get navPreview => zh ? '实时取景' : 'Preview';
  String get navVideo => zh ? '画质与相机' : 'Video & Cam';
  String get navAudio => zh ? '音频与同步' : 'Audio & Sync';
  String get navSettings => zh ? '外观与设置' : 'Appearance';

  // Common statuses
  String get connected => zh ? '已连接' : 'Connected';
  String get streaming => zh ? '拉流中' : 'Streaming';
  String get standby => zh ? '待机' : 'Standby';
  String get connecting => zh ? '连接中...' : 'Connecting...';
  String get backendStarting => zh ? '正在启动核心服务...' : 'Starting core engine...';
  String get backendReady => zh ? '核心引擎就绪' : 'Core Engine Ready';
  String get backendOffline => zh ? '核心引擎离线' : 'Core Engine Offline';
  String get startStream => zh ? '开始拉流' : 'Start Pull';
  String get stopStream => zh ? '停止拉流' : 'Stop Pull';
  String get virtualCam => zh ? '虚拟相机' : 'Virtual Cam';
  String get micMute => zh ? '静音' : 'Mute';
  String get micActive => zh ? '音频开启' : 'Audio On';
  String get refresh => zh ? '刷新' : 'Refresh';
  String get scanWifi => zh ? '扫描局域网' : 'Scan Wi-Fi';
  String get scanning => zh ? '扫描中...' : 'Scanning...';
  String get connect => zh ? '连接' : 'Connect';
  String get apply => zh ? '应用' : 'Apply';

  // Devices page
  String get secQuickConnect => zh ? '快速连接' : 'Quick Connect';
  String get secUsbDevices => zh ? 'USB 设备 (ADB)' : 'USB Devices (ADB)';
  String get secWifiDevices => zh ? '无线设备 (Wi-Fi / mDNS)' : 'Wireless Devices (Wi-Fi / mDNS)';
  String get secManualConnect => zh ? '手动地址连接' : 'Manual Connection';
  String get noUsbDevices => zh ? '未检测到已开启 USB 调试的手机' : 'No ADB USB devices detected';
  String get noWifiDevices => zh ? '点击「扫描局域网」自动发现手机端 AwaCast' : 'Tap Scan Wi-Fi to discover AwaCast on your LAN';
  String get ipHint => zh ? '手机 IP 地址 (如 192.168.1.100)' : 'Phone IP address (e.g. 192.168.1.100)';
  String get portHint => zh ? '视频端口 (默认 8554 / 8080)' : 'Video Port (default 8554 / 8080)';
  String get companionAudioPortHint => zh ? '伴随音频端口 (留空自动)' : 'Companion Audio Port (blank = auto)';
  String get rtspUserHint => zh ? 'RTSP 用户名 (可选)' : 'RTSP Username (optional)';
  String get rtspPassHint => zh ? 'RTSP 密码 (可选)' : 'RTSP Password (optional)';
  String get streamProtocol => zh ? '传输协议' : 'Stream Protocol';
  String get protocolRtsp => 'RTSP (H.264 / H.265 / AV1)';
  String get protocolMjpeg => 'MJPEG HTTP';
  String get modePull => zh ? '拉流模式 (连接手机)' : 'Pull Mode (Connect Phone)';
  String get modePush => zh ? '收流模式 (手机推流至电脑)' : 'Push Receiver (Phone → PC)';
  String get secReceiverConfig => zh ? '收流服务配置 (MediaMTX 极速网关)' : 'Ingest Server (MediaMTX)';
  String get secReceiverStatus => zh ? '收流状态与手机推流地址' : 'Ingest Status & Push URL';
  String get receiverProtocol => zh ? '收流协议' : 'Ingest Protocol';
  String get receiverPort => zh ? '监听端口' : 'Listen Port';
  String get receiverPath => zh ? '推流路径 / StreamID' : 'Stream Path / StreamID';
  String get receiverSrtPass => zh ? 'SRT 加密口令 (可选，10-79位)' : 'SRT Passphrase (optional, 10-79 chars)';
  String get receiverAuthUser => zh ? '推流鉴权用户名 (可选)' : 'Publish Username (optional)';
  String get receiverAuthPass => zh ? '推流鉴权密码 (可选)' : 'Publish Password (optional)';
  String get startReceiver => zh ? '启动收流' : 'Start Receiver';
  String get stopReceiver => zh ? '停止收流' : 'Stop Receiver';
  String get waitingPublisher => zh ? '等待手机推流...' : 'Waiting for publisher...';
  String get publisherConnected => zh ? '已接收推流 (自动解码中)' : 'Publisher Connected';
  String get copyUrl => zh ? '复制地址' : 'Copy URL';
  String get copied => zh ? '已复制' : 'Copied';
  String get openPreview => zh ? '查看画面' : 'View Feed';
  String get enableAdbReverse => zh ? '开启 USB 反向转发 (adb reverse)' : 'Enable USB Reverse (adb reverse)';
  String get disableAdbReverse => zh ? '关闭 USB 反向转发' : 'Disable USB Reverse';
  String get usbPushUrlLabel => zh ? 'USB 线缆推流地址 (127.0.0.1)' : 'USB Cable Push URL (127.0.0.1)';
  String get lanPushUrlLabel => zh ? '局域网推流地址 (复制到手机端)' : 'LAN Push URL (Copy to Phone)';
  String get udpOnlyHint => zh
      ? 'SRT / WebRTC (WHIP) 使用 UDP 媒体流，请通过同一局域网 Wi-Fi 或 USB 网络共享连接'
      : 'SRT / WebRTC (WHIP) use UDP media; connect via LAN Wi-Fi or USB tethering';
  String get mediamtxMissingTitle => zh ? '未检测到 mediamtx.exe' : 'mediamtx.exe Not Found';
  String get mediamtxMissingDesc => zh
      ? '请下载 MediaMTX Windows 版并放置于下方目录后重启收流即可启用 SRT / RTMP / RTSP / WHIP 收流服务：'
      : 'Place MediaMTX Windows binary at the path below to enable SRT / RTMP / RTSP / WHIP ingest:';

  // Preview & Camera page
  String get previewIdleTitle => zh ? '尚未开始实时画面' : 'No Active Video Feed';
  String get previewIdleSub => zh
      ? '在「设备连接」选择 USB 或 Wi-Fi 手机，或点击下方「开始拉流」'
      : 'Connect a phone in Devices or click Start Pull below';
  String get switchCamera => zh ? '切换镜头' : 'Flip Lens';
  String get flash => zh ? '闪光灯' : 'Flash';
  String get autoFocus => zh ? '自动对焦' : 'Auto Focus';
  String get manualFocus => zh ? '手动对焦' : 'Manual Focus';
  String get zoom => zh ? '变焦' : 'Zoom';
  String get exposure => zh ? '曝光补偿' : 'Exposure';
  String get flipH => zh ? '水平镜像' : 'Flip H';
  String get flipV => zh ? '垂直翻转' : 'Flip V';
  String get localPreview => zh ? '桌面实时预览' : 'Desktop Preview';

  // Video & Virtual Cam page
  String get secVirtualCam => zh ? '虚拟摄像头输出 (DirectShow / Softcam)' : 'Virtual Camera Output';
  String get enableVirtualCam => zh ? '启用虚拟摄像头' : 'Enable Virtual Camera';
  String get enableVirtualCamSub => zh ? '向 OBS / 腾讯会议 / Zoom 等软件输出画面' : 'Expose feed to OBS, Zoom, Teams, Discord';
  String get camOrientation => zh ? '画面旋转角度' : 'Output Rotation';
  String get camResolution => zh ? '虚拟相机分辨率' : 'Virtual Cam Resolution';
  String get targetFps => zh ? '目标帧率上限' : 'Target FPS Limit';
  String get fpsAuto => zh ? '跟随手机 (不限制)' : 'Follow Phone (Auto)';
  String get secPipeline => zh ? '解码与低延迟管道' : 'Decoder & Low Latency';
  String get decoderMode => zh ? '视频解码器' : 'Video Decoder';
  String get lowLatencyMode => zh ? '超低延迟模式' : 'Ultra Low-Latency Mode';
  String get lowLatencySub => zh ? '零队列丢旧帧 + 即时唤醒，降低端到端延迟' : 'Zero-queue frame handoff & instant wakeup';
  String get rtspTransport => zh ? 'RTSP 底层传输' : 'RTSP Transport';
  String get secLiveStats => zh ? '实时性能与延迟遥测' : 'Live Telemetry & Latency';

  // Audio & Sync page
  String get secAudioRouting => zh ? '音频路由 (WASAPI)' : 'Audio Routing (WASAPI)';
  String get enableAudio => zh ? '启用手机麦克风音频' : 'Enable Phone Audio';
  String get enableAudioSub => zh ? '接收 RTSP 音频流并输出至指定音频设备（如 VB-Cable）' : 'Route RTSP microphone audio to selected output device';
  String get outputDevice => zh ? '音频输出设备' : 'Output Device';
  String get defaultDevice => zh ? '系统默认输出设备' : 'System Default Output';
  String get muteAudio => zh ? '静音输出' : 'Mute Output';
  String get audioVolume => zh ? '输出音量' : 'Output Volume';
  String get secLipSync => zh ? '音画同步校准' : 'A/V Lip-Sync Calibration';
  String get autoLipSync => zh ? '自动音画对齐 (A/V Sync)' : 'Auto A/V Lip-Sync';
  String get autoLipSyncSub => zh ? '自动消除约 200ms 音画延迟偏移' : 'Automatically compensates ~200 ms A/V drift';
  String get manualDelay => zh ? '手动音频延迟微调' : 'Manual Audio Delay Offset';
  String get audioBufferPreset => zh ? '音频缓冲预设 (WASAPI)' : 'Audio Buffer Preset (WASAPI)';
  String get audioBufferRhythm => zh ? '20 ms 音游极速' : '20 ms Rhythm Ultra-Low';
  String get audioBufferLow => zh ? '25 ms 低延迟' : '25 ms Low Latency';
  String get audioBufferStandard => zh ? '55 ms 标准抗抖' : '55 ms Standard';
  String get audioBufferCustom => zh ? '自定义缓冲' : 'Custom';
  String get audioBufferTarget => zh ? '目标缓冲深度 (10–200 ms)' : 'Target Buffer Depth (10–200 ms)';
  String get secAudioStats => zh ? '音频引擎状态' : 'Audio Engine Telemetry';

  // Appearance & Settings page
  String get secDesignSystem => zh ? '设计语言与架构风格' : 'Design System & Style';
  String get uiEngine => zh ? '界面设计引擎' : 'UI Design Engine';
  String get miuixVersion => zh ? 'Miuix 视觉世代' : 'Miuix Generation';
  String get themeMode => zh ? '深浅色模式' : 'Color Mode';
  String get modeSystem => zh ? '跟随系统' : 'System';
  String get modeLight => zh ? '浅色' : 'Light';
  String get modeDark => zh ? '深色' : 'Dark';
  String get liquidGlass => zh ? 'HyperOS 4 液态玻璃材质' : 'HyperOS 4 Liquid Glass';
  String get liquidGlassSub => zh ? '底部悬浮栏与取景浮层使用原生折射玻璃着色器' : 'Real refractive shader glass on floating dock & overlays';
  String get blurEffect => zh ? '高斯与渐进模糊' : 'Gaussian & Progressive Blur';
  String get secColorPalette => zh ? '动态取色与配色方案' : 'Dynamic Color & Palette';
  String get windowsDynamicColor => zh ? '自适应 Windows 系统强调色' : 'Adaptive Windows Accent Color';
  String get windowsDynamicColorSub => zh ? '实时读取 Windows DWM 主题色生成莫奈色板' : 'Generates Monet palette from Windows DWM accent';
  String get paletteStyle => zh ? '莫奈色彩风格' : 'Monet Palette Style';
  String get accentPreset => zh ? '预设主题色' : 'Accent Color Presets';
  String get secGeneral => zh ? '语言与驱动维护' : 'Language & Virtual Driver';
  String get language => zh ? '界面语言' : 'Language';
  String get registerDriver => zh ? '注册 / 修复虚拟摄像头驱动' : 'Register / Repair Virtual Camera Driver';
  String get registerDriverSub => zh
      ? '调用 regsvr32 注册内置 DirectShow + Win11 MF 虚拟摄像头组件'
      : 'Runs regsvr32 on bundled DirectShow + Win11 MF virtual camera DLLs';
  String get aboutTitle => zh ? '关于 AwaCast' : 'About AwaCast';
  String get aboutSub => 'AwaCast v1.1.0 · Flutter + flutter_miuix 1.4.0 + Rust awacast-core';
}
