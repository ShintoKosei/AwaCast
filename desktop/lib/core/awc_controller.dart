import 'dart:async';
import 'dart:convert';
import 'dart:io';
import 'dart:math';
import 'package:flutter/foundation.dart';
import 'package:flutter/services.dart';
import 'package:http/http.dart' as http;

class AdbDevice {
  const AdbDevice({required this.id, required this.model});
  final String id;
  final String model;
}

class WifiDevice {
  const WifiDevice({
    required this.name,
    required this.ip,
    required this.port,
    required this.protocol,
    this.controlPort = 8080,
    this.source = 'camera',
  });
  final String name;
  final String ip;
  final int port;
  final String protocol;
  final int controlPort;
  final String source;
}

class AudioDeviceItem {
  const AudioDeviceItem({required this.name, required this.isDefault});
  final String name;
  final bool isDefault;
}

class AwcController extends ChangeNotifier {
  static const _nativePreviewChannel = MethodChannel('awacast/native_preview');

  /// High-frequency telemetry tick (650ms) isolated from structural `notifyListeners()`
  /// so scroll views and form inputs never rebuild on live FPS/CPU/audio updates.
  final ValueNotifier<int> telemetryTick = ValueNotifier<int>(0);

  Process? _coreProcess;
  int? _port;
  Timer? _pollTimer;
  final http.Client _http = http.Client();
  final String _coreToken = generateSecureToken(32);

  static String generateSecureToken([int numBytes = 32]) {
    final rng = Random.secure();
    final buf = StringBuffer();
    for (int i = 0; i < numBytes; i++) {
      buf.write(rng.nextInt(256).toRadixString(16).padLeft(2, '0'));
    }
    return buf.toString();
  }

  static String generateReceiverPassword([int length = 16]) {
    const alphabet =
        'ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz23456789';
    final rng = Random.secure();
    final buf = StringBuffer();
    for (int i = 0; i < length; i++) {
      buf.write(alphabet[rng.nextInt(alphabet.length)]);
    }
    return buf.toString();
  }

  Map<String, String> get coreAuthHeaders => {
        'X-AwaCast-Token': _coreToken,
      };

  Map<String, String> buildPhoneAuthHeaders({bool jsonContent = false}) {
    final headers = <String, String>{};
    if (jsonContent) {
      headers['Content-Type'] = 'application/json';
    }
    final user = rtspUsername.trim();
    if (user.isNotEmpty && rtspPassword.isNotEmpty) {
      final token = base64Encode(utf8.encode('$user:$rtspPassword'));
      headers['Authorization'] = 'Basic $token';
    }
    return headers;
  }

  bool backendReady = false;
  String? statusBanner;
  String? connectionError;
  int controlPort = 8080;
  String inputSource = 'camera'; // 'camera' | 'screen'
  bool _manualInputSourceOverride = false;

  void setInputSource(String source, {bool manual = true}) {
    final normalized = source.toLowerCase() == 'screen' ? 'screen' : 'camera';
    if (manual) _manualInputSourceOverride = true;
    if (inputSource != normalized) {
      inputSource = normalized;
      notifyListeners();
    }
  }

  // Connection state
  bool receiverMode = false; // false = Pull (Client), true = Push Receiver (MediaMTX)
  String hostIp = '127.0.0.1';
  int streamPort = 8554;
  String rtspUsername = '';
  String rtspPassword = '';
  int? companionAudioPort;
  String protocol = 'rtsp'; // 'rtsp' | 'mjpeg'
  String activeDeviceLabel = '';
  bool isScanningWifi = false;
  bool isLoadingAdb = false;
  List<AdbDevice> adbDevices = [];
  List<WifiDevice> wifiDevices = [];

  // Receiver (MediaMTX Sidecar) state
  bool mediamtxAvailable = false;
  String mediamtxExpectedPath = '';
  bool receiverRunning = false;
  bool receiverStarting = false;
  bool receiverStopping = false;
  bool receiverPublisherConnected = false;
  String receiverProtocol = 'srt'; // 'srt' | 'rtmp' | 'rtsp' | 'whip'
  int receiverRtspPort = 8554;
  int receiverSrtPort = 8890;
  int receiverRtmpPort = 1935;
  int receiverWhipPort = 8889;
  int receiverSrtLatencyMs = 50;
  String receiverPath = 'awacast';
  String receiverSrtPassphrase = '';
  // Secure default: pre-populate a per-session random publish credential for LAN MediaMTX ingest.
  // Users may regenerate or explicitly clear both fields to allow unauthenticated LAN publishing.
  String receiverAuthUser = 'awacast';
  String receiverAuthPass = generateReceiverPassword(16);
  bool receiverBindLoopbackOnly = false;
  bool receiverAuthEnabled = false;
  bool phoneAuthRequired = false;
  String receiverLocalIp = '';
  String? receiverUsbTetherIp;
  String receiverPushUrl = '';
  String? receiverUsbPushUrl;
  String? receiverError;
  bool adbReverseActive = false;
  String? adbReverseDeviceId;

  // Live backend state snapshot
  String sessionState = 'idle'; // 'idle' | 'connecting' | 'streaming' | 'stopping'
  int sessionId = 0;
  String? activeDeviceKey;
  bool cameraControlAvailable = false;
  bool streamRunning = false;
  bool streamStopping = false;

  bool get isConnecting => sessionState == 'connecting';
  bool get isStreaming => sessionState == 'streaming';
  bool get isStopping => sessionState == 'stopping' || streamStopping;
  bool get isStreamActive => isConnecting || isStreaming;

  String decoderRunningMode = 'none';
  String lastEndReason = '';
  int streamWidth = 0;
  int streamHeight = 0;
  double clientFps = 0;
  double bitrateMbps = 0;
  double clientCpu = 0;
  String latencyMode = 'local_only'; // 'e2e_estimated' | 'local_only'
  double totalLatencyMs = 0;
  double encodeMs = 0;
  double transportMs = 0;
  double rttMs = 0;
  double decodeMs = 0;
  double bufferMs = 0;
  double decodePipelineMs = 0;
  double vcHandoffMs = 0;
  int droppedFrames = 0;

  // Virtual cam state
  bool camRunning = false;
  String camBackend = 'dshow';
  String camBackendMode = 'auto';
  bool win11MfSupported = false;
  bool camClientConnected = false;
  bool camActive = true;
  String? camError;
  int camWidth = 1280;
  int camHeight = 720;
  int camRotation = 0;
  int targetFps = 0; // 0 = auto
  String decoderPref = 'auto';
  bool lowLatencyMode = true;
  String rtspTransport = 'auto';
  bool flipH = false;
  bool flipV = false;
  bool previewEnabled = true;

  // Native Windows Flutter Texture (SHM triple-buffer) state
  String? previewShmName;
  String? previewEventName;
  int? nativeTextureId;
  bool nativePreviewFailed = false;
  double nativePreviewFps = 0;
  int nativePreviewFrameSeq = 0;
  String? _attachedShmName;
  bool _attachingNativePreview = false;

  bool get usingNativeTexture =>
      Platform.isWindows && nativeTextureId != null && !nativePreviewFailed;

  // Phone camera remote controls
  bool flashOn = false;
  bool manualFocus = false;
  double zoom = 1.0;
  double zoomMin = 1.0;
  double zoomMax = 8.0;
  double exposure = 0.0;
  double focusDistance = 0.5;

  // Audio state
  List<AudioDeviceItem> audioDevices = [];
  bool audioEnabled = true;
  String? selectedAudioDevice;
  bool audioMuted = false;
  double audioVolume = 1.0;
  bool autoLipSync = true;
  int audioDelayMs = 0;
  double audioTargetBufferMs = 55.0;
  double audioEffectiveTargetMs = 55.0;
  double audioHwLatencyMs = 0;
  bool audioPlaying = false;
  double audioBufferMs = 0;
  double audioAvSyncMs = 0;

  String get baseUrl => 'http://127.0.0.1:${_port ?? 0}';
  String get previewStreamUrl => '$baseUrl/api/preview.mjpeg';

  Future<void> start({Stopwatch? bootWatch}) async {
    await _spawnCore();
    if (backendReady) {
      if (bootWatch != null) {
        debugPrint('[startup] awc_core_ready=+${bootWatch.elapsedMilliseconds}ms');
      }
      // Non-blocking startup: poll state immediately; defer heavy WASAPI & ADB daemon warmup
      unawaited(_pollState());
      unawaited(_post('/api/sender/low_latency', {'enabled': lowLatencyMode}));
      unawaited(_post('/api/audio/lip_sync', {'enabled': autoLipSync}));
      unawaited(_post('/api/audio/target_buffer', {'target_ms': audioTargetBufferMs}));
      unawaited(_post('/api/audio/enabled', {'enabled': audioEnabled}));
      _pollTimer = Timer.periodic(
        const Duration(milliseconds: 650),
        (_) => _pollState(),
      );
      Future.delayed(const Duration(milliseconds: 400), () {
        if (backendReady) unawaited(refreshAudioDevices());
      });
      Future.delayed(const Duration(milliseconds: 1200), () async {
        if (backendReady) {
          await refreshAdbDevices();
          if (bootWatch != null) {
            debugPrint('[startup] adb_devices_ready=+${bootWatch.elapsedMilliseconds}ms');
          }
        }
      });
    }
  }

  String _resolveCoreExe() {
    final sep = Platform.pathSeparator;
    final exeDir = File(Platform.resolvedExecutable).parent;
    final direct = '${exeDir.path}${sep}awacast-core.exe';
    if (File(direct).existsSync()) return direct;

    // Dev fallback: walk up from executable or cwd to locate core/target/{release,debug}/awacast-core.exe
    for (final start in [exeDir, Directory.current]) {
      Directory dir = start;
      for (int depth = 0; depth < 8; depth++) {
        for (final profile in const ['release', 'debug']) {
          final candidate =
              '${dir.path}${sep}core${sep}target$sep$profile${sep}awacast-core.exe';
          if (File(candidate).existsSync()) return candidate;
        }
        final parent = dir.parent;
        if (parent.path == dir.path) break;
        dir = parent;
      }
    }
    return direct;
  }

  Future<void> _spawnCore() async {
    final exe = _resolveCoreExe();
    if (!File(exe).existsSync()) {
      statusBanner = 'awacast-core.exe not found at $exe';
      notifyListeners();
      return;
    }

    try {
      final completer = Completer<int>();
      final env = Map<String, String>.from(Platform.environment);
      // Pass per-session secret via child environment (never CLI args) so process listings cannot read it.
      env['AWACAST_CORE_TOKEN'] = _coreToken;
      final ffmpegDir = env['FFMPEG_DIR'];
      if (ffmpegDir != null && ffmpegDir.isNotEmpty) {
        final ffmpegBin = '$ffmpegDir${Platform.pathSeparator}bin';
        if (Directory(ffmpegBin).existsSync()) {
          final existingPath = env['PATH'] ?? env['Path'] ?? '';
          env['PATH'] = '$ffmpegBin;$existingPath';
        }
      }
      _coreProcess = await Process.start(
        exe,
        const ['--port', '0'],
        workingDirectory: File(exe).parent.path,
        environment: env,
      );
      _coreProcess!.stdout
          .transform(utf8.decoder)
          .transform(const LineSplitter())
          .listen((line) {
        if (line.startsWith('AWACAST_CORE_PORT=') && !completer.isCompleted) {
          final parsed = int.tryParse(line.substring('AWACAST_CORE_PORT='.length).trim());
          if (parsed != null) completer.complete(parsed);
        }
      });
      _port = await completer.future.timeout(const Duration(seconds: 6));
      backendReady = true;
      statusBanner = null;
      notifyListeners();
    } catch (e) {
      statusBanner = 'Core start failed: $e';
      notifyListeners();
    }
  }

  Future<Map<String, dynamic>?> _getJson(String path) async {
    if (!backendReady || _port == null) return null;
    try {
      final r = await _http
          .get(Uri.parse('$baseUrl$path'), headers: coreAuthHeaders)
          .timeout(const Duration(seconds: 4));
      if (r.statusCode == 200) {
        final decoded = jsonDecode(r.body);
        if (decoded is Map<String, dynamic>) return decoded;
      }
    } catch (_) {}
    return null;
  }

  Future<dynamic> _getRaw(String path) async {
    if (!backendReady || _port == null) return null;
    try {
      final r = await _http
          .get(Uri.parse('$baseUrl$path'), headers: coreAuthHeaders)
          .timeout(const Duration(seconds: 10));
      if (r.statusCode == 200) return jsonDecode(r.body);
    } catch (_) {}
    return null;
  }

  Future<Map<String, dynamic>?> _post(String path, Map<String, dynamic> body,
      {Duration timeout = const Duration(seconds: 5)}) async {
    if (!backendReady || _port == null) return null;
    try {
      final r = await _http
          .post(
            Uri.parse('$baseUrl$path'),
            headers: {
              'Content-Type': 'application/json',
              ...coreAuthHeaders,
            },
            body: jsonEncode(body),
          )
          .timeout(timeout);
      if (r.body.isNotEmpty) {
        final decoded = jsonDecode(r.body);
        if (decoded is Map<String, dynamic>) return decoded;
      }
    } catch (_) {}
    return null;
  }

  Future<void> _pollState() async {
    final data = await _getJson('/api/state');
    if (data == null) return;

    final prevStreamRunning = streamRunning;
    final prevStreamStopping = streamStopping;
    final prevStreamW = streamWidth;
    final prevStreamH = streamHeight;
    final prevCamRunning = camRunning;
    final prevCamConnected = camClientConnected;
    final prevCamError = camError;
    final prevSessionState = sessionState;
    final prevConnError = connectionError;
    final prevCamCtl = cameraControlAvailable;
    final prevMediamtxAvail = mediamtxAvailable;
    final prevRecRunning = receiverRunning;
    final prevRecPub = receiverPublisherConnected;
    final prevRecUrl = receiverPushUrl;
    final prevRecUsbUrl = receiverUsbPushUrl;
    final prevRecUsbIp = receiverUsbTetherIp;
    final prevAdbRev = adbReverseActive;

    streamRunning = (data['running'] as bool?) ?? false;
    streamStopping = (data['stopping'] as bool?) ?? false;
    final rawState = (data['session_state'] as String?) ?? '';
    if (rawState == 'idle' ||
        rawState == 'connecting' ||
        rawState == 'streaming' ||
        rawState == 'stopping') {
      sessionState = rawState;
    } else {
      sessionState = streamStopping
          ? 'stopping'
          : (streamRunning ? 'streaming' : 'idle');
    }
    sessionId = (data['session_id'] as num?)?.toInt() ?? sessionId;
    decoderRunningMode = (data['decoder_mode'] as String?) ?? 'none';
    lastEndReason = (data['last_end_reason'] as String?) ?? '';
    final errDetail = (data['error_detail'] as String?) ?? '';
    if (sessionState == 'idle' && errDetail.isNotEmpty) {
      connectionError = errDetail;
    } else if (sessionState == 'streaming') {
      connectionError = null;
      statusBanner = null;
    }
    final size = data['stream_size'];
    if (size is List && size.length == 2) {
      streamWidth = (size[0] as num).toInt();
      streamHeight = (size[1] as num).toInt();
    }
    if (sessionState == 'idle' || sessionState == 'stopping') {
      streamWidth = 0;
      streamHeight = 0;
      nativePreviewFps = 0;
      nativePreviewFrameSeq = 0;
      cameraControlAvailable = false;
    }
    final cam = data['cam'] as Map<String, dynamic>?;
    if (cam != null) {
      camRunning = (cam['running'] as bool?) ?? false;
      camClientConnected = (cam['connected'] as bool?) ?? false;
      camBackend = (cam['backend'] as String?) ?? camBackend;
      camBackendMode = (cam['backend_mode'] as String?) ?? camBackendMode;
      win11MfSupported = (cam['win11_mf_supported'] as bool?) ?? win11MfSupported;
      camError = cam['error'] as String?;
    }
    final stats = data['stats'] as Map<String, dynamic>?;
    if (stats != null) {
      clientFps = ((stats['client_fps'] as num?) ?? 0).toDouble();
      bitrateMbps = ((stats['client_rx_mbps'] as num?) ??
              (stats['client_bitrate_mbps'] as num?) ??
              0)
          .toDouble();
      clientCpu = ((stats['client_cpu_percent'] as num?) ?? 0).toDouble();
    }
    final lat = data['latency'] as Map<String, dynamic>?;
    if (lat != null) {
      latencyMode = (lat['latency_mode'] as String?) ?? 'local_only';
      totalLatencyMs = ((lat['total_latency_ms'] as num?) ?? 0).toDouble();
      encodeMs = ((lat['encode_ms'] as num?) ?? 0).toDouble();
      transportMs = ((lat['transport_ms'] as num?) ?? 0).toDouble();
      rttMs = ((lat['rtt_ms'] as num?) ?? 0).toDouble();
      decodeMs = ((lat['decode_ms'] as num?) ?? 0).toDouble();
      bufferMs = ((lat['buffer_ms'] as num?) ?? 0).toDouble();
      decodePipelineMs =
          ((lat['decode_pipeline_ms'] as num?) ?? (decodeMs + bufferMs))
              .toDouble();
      vcHandoffMs = ((lat['vc_handoff_ms'] as num?) ?? 0).toDouble();
      droppedFrames = ((lat['dropped_frames'] as num?) ?? 0).toInt();
    }
    final aud = data['audio'] as Map<String, dynamic>?;
    if (aud != null) {
      audioPlaying = (aud['active'] as bool?) ?? (aud['playing'] as bool?) ?? false;
      audioBufferMs = ((aud['buffer_ms'] as num?) ?? 0).toDouble();
      audioEffectiveTargetMs =
          ((aud['target_ms'] as num?) ?? audioTargetBufferMs).toDouble();
      audioHwLatencyMs = ((aud['hw_latency_ms'] as num?) ?? 0).toDouble();
      audioAvSyncMs = ((aud['av_sync_ms'] as num?) ?? 0).toDouble();
    }
    final rec = data['receiver'] as Map<String, dynamic>?;
    if (rec != null) {
      _applyReceiverSnapshot(rec);
    }
    final shm = data['preview_shm'] as Map<String, dynamic>?;
    if (shm != null && Platform.isWindows) {
      final avail = (shm['available'] as bool?) ?? false;
      final shmName = (shm['shm_name'] as String?) ?? '';
      final evtName = (shm['event_name'] as String?) ?? '';
      if (avail && shmName.isNotEmpty && evtName.isNotEmpty) {
        if (previewShmName != shmName) {
          previewShmName = shmName;
          previewEventName = evtName;
          nativePreviewFailed = false;
        }
        if (_attachedShmName != shmName &&
            !_attachingNativePreview &&
            !nativePreviewFailed) {
          unawaited(_attachNativePreview(shmName, evtName));
        }
      }
    }
    if (usingNativeTexture && isStreaming && previewEnabled) {
      unawaited(_pollNativePreviewStats());
    } else if (!isStreaming) {
      nativePreviewFps = 0;
    }

    final structuralChanged = prevSessionState != sessionState ||
        prevConnError != connectionError ||
        prevCamCtl != cameraControlAvailable ||
        prevStreamRunning != streamRunning ||
        prevStreamStopping != streamStopping ||
        prevStreamW != streamWidth ||
        prevStreamH != streamHeight ||
        prevCamRunning != camRunning ||
        prevCamConnected != camClientConnected ||
        prevCamError != camError ||
        prevMediamtxAvail != mediamtxAvailable ||
        prevRecRunning != receiverRunning ||
        prevRecPub != receiverPublisherConnected ||
        prevRecUrl != receiverPushUrl ||
        prevRecUsbUrl != receiverUsbPushUrl ||
        prevRecUsbIp != receiverUsbTetherIp ||
        prevAdbRev != adbReverseActive;

    telemetryTick.value++;
    _maybePeriodicFeatureSync();
    if (structuralChanged) {
      notifyListeners();
    }
  }

  int _featureSyncCounter = 0;

  void _maybePeriodicFeatureSync() {
    if (!streamRunning) {
      _featureSyncCounter = 0;
      return;
    }
    _featureSyncCounter++;
    // Re-sync phone input_source (camera/screen) & lens ranges every ~2.6s (4 * 650ms)
    if (_featureSyncCounter % 4 == 0) {
      unawaited(_syncPhoneFeatures());
    }
  }

  Future<void> _attachNativePreview(String shmName, String eventName) async {

  int _featureSyncCounter = 0;

  void _maybePeriodicFeatureSync() {
    if (!streamRunning) {
      _featureSyncCounter = 0;
      return;
    }
    _featureSyncCounter++;
    // Re-sync phone input_source (camera/screen) & lens ranges every ~2.6s (4 * 650ms)
    if (_featureSyncCounter % 4 == 0) {
      unawaited(_syncPhoneFeatures());
    }
  }
    _attachingNativePreview = true;
    try {
      final res = await _nativePreviewChannel.invokeMapMethod<String, dynamic>(
        'attach',
        {'shm_name': shmName, 'event_name': eventName},
      );
      final tid = (res?['texture_id'] as num?)?.toInt();
      if (tid != null && tid >= 0) {
        nativeTextureId = tid;
        _attachedShmName = shmName;
        nativePreviewFailed = false;
      } else {
        nativeTextureId = null;
        _attachedShmName = null;
        nativePreviewFailed = true;
      }
    } catch (_) {
      nativeTextureId = null;
      _attachedShmName = null;
      nativePreviewFailed = true;
    } finally {
      _attachingNativePreview = false;
      notifyListeners();
    }
  }

  Future<void> _pollNativePreviewStats() async {
    if (!usingNativeTexture) return;
    try {
      final res = await _nativePreviewChannel.invokeMapMethod<String, dynamic>('stats');
      if (res != null) {
        nativePreviewFps = ((res['fps'] as num?) ?? 0).toDouble();
        nativePreviewFrameSeq = ((res['frame_seq'] as num?) ?? 0).toInt();
      }
    } catch (_) {}
  }

  Future<void> detachNativePreview() async {
    if (!Platform.isWindows) return;
    nativeTextureId = null;
    _attachedShmName = null;
    nativePreviewFps = 0;
    try {
      await _nativePreviewChannel.invokeMethod('detach');
    } catch (_) {}
  }

  void _applyReceiverSnapshot(Map<String, dynamic> rec) {
    mediamtxAvailable = (rec['mediamtx_available'] as bool?) ?? false;
    mediamtxExpectedPath = (rec['expected_path'] as String?) ?? '';
    receiverRunning = (rec['running'] as bool?) ?? false;
    receiverPublisherConnected = (rec['publisher_connected'] as bool?) ?? false;
    receiverLocalIp = (rec['local_ip'] as String?) ?? '';
    receiverUsbTetherIp = rec['usb_tether_ip'] as String?;
    receiverPushUrl = (rec['push_url'] as String?) ?? '';
    receiverUsbPushUrl = rec['usb_push_url'] as String?;
    receiverError = rec['error'] as String?;
    adbReverseActive = (rec['adb_reverse_active'] as bool?) ?? false;
    adbReverseDeviceId = rec['adb_reverse_device'] as String?;
    receiverAuthEnabled = (rec['auth_enabled'] as bool?) ?? false;
    if (receiverRunning) {
      receiverBindLoopbackOnly =
          (rec['bind_loopback_only'] as bool?) ?? receiverBindLoopbackOnly;
    }
    // Prevent state tearing: if receiver is running cleanly, clear any stale error banner.
    if (receiverRunning && receiverError == null) {
      if (statusBanner != null &&
          (statusBanner!.contains('Failed to start receiver') ||
              statusBanner!.contains('收流'))) {
        statusBanner = null;
      }
      connectionError = null;
    }
    if (!receiverRunning) {
      adbReverseActive = false;
      adbReverseDeviceId = null;
    }
  }

  Future<void> setConnectionMode(bool isReceiver) async {
    if (receiverMode == isReceiver) return;
    receiverMode = isReceiver;
    if (!isReceiver && adbReverseActive) {
      await clearAdbReverse();
    }
    notifyListeners();
  }

  void setReceiverProtocol(String proto) {
    receiverProtocol = proto;
    notifyListeners();
  }

  void regenerateReceiverCredentials() {
    if (receiverAuthUser.trim().isEmpty) {
      receiverAuthUser = 'awacast';
    }
    receiverAuthPass = generateReceiverPassword(16);
    notifyListeners();
  }

  void clearReceiverCredentials() {
    receiverAuthUser = '';
    receiverAuthPass = '';
    notifyListeners();
  }

  void setReceiverBindLoopbackOnly(bool value) {
    if (receiverBindLoopbackOnly == value) return;
    receiverBindLoopbackOnly = value;
    notifyListeners();
  }

  int get activeReceiverPort {
    switch (receiverProtocol) {
      case 'rtmp':
        return receiverRtmpPort;
      case 'rtsp':
        return receiverRtspPort;
      case 'whip':
        return receiverWhipPort;
      default:
        return receiverSrtPort;
    }
  }

  void setActiveReceiverPort(int port) {
    if (port <= 0 || port > 65535) return;
    switch (receiverProtocol) {
      case 'rtmp':
        receiverRtmpPort = port;
        break;
      case 'rtsp':
        receiverRtspPort = port;
        break;
      case 'whip':
        receiverWhipPort = port;
        break;
      default:
        receiverSrtPort = port;
        break;
    }
  }

  Future<bool> startReceiver() async {
    if (receiverStarting || receiverStopping) return false;
    receiverStarting = true;
    receiverError = null;
    connectionError = null;
    statusBanner = null;
    notifyListeners();
    try {
      final res = await _post('/api/receiver/start', {
        'protocol': receiverProtocol,
        'rtsp_port': receiverRtspPort,
        'srt_port': receiverSrtPort,
        'rtmp_port': receiverRtmpPort,
        'whip_port': receiverWhipPort,
        'srt_latency_ms': receiverSrtLatencyMs,
        'path': receiverPath.trim().isEmpty ? 'awacast' : receiverPath.trim(),
        'srt_passphrase': receiverSrtPassphrase,
        'auth_user': receiverAuthUser.trim(),
        'auth_pass': receiverAuthPass,
        'bind_loopback_only': receiverBindLoopbackOnly,
      }, timeout: const Duration(seconds: 6));
      final rec = res?['receiver'] as Map<String, dynamic>?;
      if (rec != null) _applyReceiverSnapshot(rec);
      final ok = (res?['ok'] as bool?) ?? false;
      if (ok && receiverRunning) {
        activeDeviceLabel = '${receiverProtocol.toUpperCase()} Receiver';
        receiverError = null;
        connectionError = null;
        statusBanner = null;
      } else {
        // Re-sync actual backend state once so UI never tears if timeout raced startup.
        await _pollState();
        if (receiverRunning && receiverError == null) {
          activeDeviceLabel = '${receiverProtocol.toUpperCase()} Receiver';
          statusBanner = null;
          return true;
        }
        receiverError =
            (res?['error'] as String?) ?? receiverError ?? '启动收流失败，请检查端口占用或 mediamtx.exe';
        statusBanner = null;
      }
      return ok || receiverRunning;
    } finally {
      receiverStarting = false;
      notifyListeners();
    }
  }

  Future<void> stopReceiver() async {
    if (receiverStopping || receiverStarting) return;
    receiverStopping = true;
    receiverError = null;
    statusBanner = null;
    notifyListeners();
    try {
      final res = await _post(
        '/api/receiver/stop',
        {},
        timeout: const Duration(seconds: 4),
      );
      final rec = res?['receiver'] as Map<String, dynamic>?;
      if (rec != null) _applyReceiverSnapshot(rec);
      receiverRunning = false;
      receiverPublisherConnected = false;
      adbReverseActive = false;
      adbReverseDeviceId = null;
    } finally {
      receiverStopping = false;
      notifyListeners();
    }
  }

  Future<bool> enableAdbReverse(AdbDevice dev) async {
    final port = activeReceiverPort;
    final res = await _post('/api/adb/reverse', {
      'device_id': dev.id,
      'ports': [port],
    }, timeout: const Duration(seconds: 8));
    final ok = (res?['ok'] as bool?) ?? false;
    if (ok) {
      adbReverseActive = true;
      adbReverseDeviceId = dev.id;
      statusBanner = 'ADB Reverse tcp:$port (${dev.model})';
    } else {
      statusBanner = (res?['error'] as String?) ?? 'ADB reverse failed';
    }
    notifyListeners();
    return ok;
  }

  Future<void> clearAdbReverse() async {
    await _post('/api/adb/reverse/clear', {
      'device_id': adbReverseDeviceId ?? '',
    });
    adbReverseActive = false;
    adbReverseDeviceId = null;
    notifyListeners();
  }

  Future<void> refreshAdbDevices() async {
    isLoadingAdb = true;
    notifyListeners();
    final res = await _getRaw('/api/adb/devices');
    if (res is List) {
      adbDevices = res
          .whereType<Map<String, dynamic>>()
          .map((e) => AdbDevice(
                id: (e['id'] as String?) ?? '',
                model: (e['model'] as String?) ?? 'Android',
              ))
          .toList();
    }
    isLoadingAdb = false;
    notifyListeners();
  }

  List<int> _computeAdbForwardPorts() {
    final ports = <int>{8080};
    if (streamPort > 0 && streamPort <= 65535) {
      ports.add(streamPort);
    }
    final companion = companionAudioPort ??
        (protocol == 'mjpeg'
            ? 8554
            : (streamPort < 65535 ? streamPort + 1 : 0));
    if (companion > 0 && companion <= 65535) {
      ports.add(companion);
    }
    return ports.toList()..sort();
  }

  Future<bool> connectAdbDevice(AdbDevice dev) async {
    connectionError = null;
    statusBanner = 'ADB: ${dev.model}...';
    if (protocol == 'rtsp' && streamPort == 8080) {
      streamPort = 8554;
    }
    notifyListeners();
    final res = await _post('/api/adb/connect', {
      'device_id': dev.id,
      'device_model': dev.model,
      'ports': _computeAdbForwardPorts(),
    }, timeout: const Duration(seconds: 10));
    final ok = (res?['ok'] as bool?) ?? false;
    if (ok) {
      hostIp = '127.0.0.1';
      controlPort = 8080;
      _manualInputSourceOverride = false;
      activeDeviceLabel = '${dev.model} (USB)';
      statusBanner = null;
      await startStream();
    } else {
      connectionError = (res?['error'] as String?) ?? 'ADB 端口转发失败，请检查手机 USB 调试授权';
      statusBanner = connectionError;
    }
    notifyListeners();
    return ok;
  }

  Future<void> scanWifiDevices() async {
    isScanningWifi = true;
    notifyListeners();
    final res = await _post(
      '/api/discover',
      {'request_id': DateTime.now().millisecondsSinceEpoch},
      timeout: const Duration(seconds: 15),
    );
    if (res == null || res['ok'] == false) {
      statusBanner = (res?['error'] as String?) ?? '局域网扫描失败，请检查网络连接';
    } else if (statusBanner != null &&
        (statusBanner!.contains('扫描失败') || statusBanner!.contains('mDNS'))) {
      statusBanner = null;
    }
    final list = res?['devices'];
    if (list is List) {
      wifiDevices = list
          .whereType<Map<String, dynamic>>()
          .map((e) {
            final proto = (e['protocol'] as String?) ?? 'rtsp';
            final isRtsp = proto.toLowerCase().contains('rtsp');
            final rawStream = ((e['streamPort'] as num?) ?? (e['port'] as num?) ?? 0).toInt();
            final resolvedPort = isRtsp
                ? ((rawStream <= 0 || rawStream == 8080) ? 8554 : rawStream)
                : (rawStream > 0 ? rawStream : 8080);
            return WifiDevice(
              name: (e['name'] as String?) ?? 'Android Phone',
              ip: (e['ip'] as String?) ?? '',
              port: resolvedPort,
              protocol: proto,
              controlPort: ((e['controlPort'] as num?) ?? 8080).toInt(),
              source: ((e['source'] as String?) ?? 'camera').toLowerCase(),
            );
          })
          .toList();
    }
    isScanningWifi = false;
    notifyListeners();
  }

  Future<void> connectWifiDevice(WifiDevice dev) async {
    connectionError = null;
    activeDeviceKey = 'wifi:${dev.ip}:${dev.port}';
    hostIp = dev.ip;
    controlPort = dev.controlPort > 0 ? dev.controlPort : 8080;
    _manualInputSourceOverride = false;
    inputSource = dev.source == 'screen' ? 'screen' : 'camera';
    activeDeviceLabel = '${dev.name} (${dev.ip})';
    if (dev.protocol.toLowerCase().contains('mjpeg')) {
      protocol = 'mjpeg';
      streamPort = dev.port > 0 ? dev.port : 8080;
    } else {
      protocol = 'rtsp';
      // Guard against legacy 8080 control port being mistaken for RTSP stream port
      streamPort = (dev.port > 0 && dev.port != 8080) ? dev.port : 8554;
    }
    notifyListeners();
    await startStream();
  }

  void setProtocol(String value) {
    if (protocol != value) {
      protocol = value;
      if (value == 'mjpeg' && streamPort == 8554) {
        streamPort = 8080;
      } else if (value == 'rtsp' && streamPort == 8080) {
        streamPort = 8554;
      }
    }
    notifyListeners();
  }

  Future<void> startStream() async {
    if (isConnecting || isStopping) return;
    final ip = hostIp.trim();
    if (ip.isEmpty) {
      connectionError = '请先填写手机 IP 地址或选择设备';
      statusBanner = connectionError;
      notifyListeners();
      return;
    }
    connectionError = null;
    if (activeDeviceLabel.isEmpty) activeDeviceLabel = ip;
    final port = (protocol == 'rtsp' && (streamPort <= 0 || streamPort == 8080))
        ? 8554
        : (streamPort > 0 && streamPort <= 65535
            ? streamPort
            : (protocol == 'mjpeg' ? 8080 : 8554));
    streamPort = port;
    final url = protocol == 'mjpeg'
        ? 'http://$ip:$port/video'
        : 'rtsp://$ip:$port/';

    // Immediately enter connecting state and clear stale dimensions/frames.
    sessionState = 'connecting';
    streamRunning = true;
    streamStopping = false;
    streamWidth = 0;
    streamHeight = 0;
    clientFps = 0;
    bitrateMbps = 0;
    nativePreviewFps = 0;
    nativePreviewFrameSeq = 0;
    cameraControlAvailable = false;
    statusBanner = '正在连接 $url ...';
    notifyListeners();

    await _post('/api/sender/preview_enabled', {'enabled': previewEnabled});
    final res = await _post(
      '/api/sender/start',
      {
        'source': protocol,
        'host': ip,
        'port': port,
        'control_port': controlPort > 0 ? controlPort : 8080,
        'username': rtspUsername.trim(),
        'password': rtspPassword,
        if (companionAudioPort != null && companionAudioPort! > 0)
          'companion_audio_port': companionAudioPort,
        'url': url,
      },
      timeout: const Duration(seconds: 6),
    );
    final ok = (res?['ok'] as bool?) ?? false;
    if (!ok) {
      final detail = (res?['detail'] as String?)?.trim();
      final errCode = (res?['error_code'] as String?)?.trim();
      final reason = (detail != null && detail.isNotEmpty)
          ? detail
          : (errCode != null && errCode.isNotEmpty)
              ? errCode
              : '无法连接核心引擎（请检查 awacast-core 状态）';
      sessionState = 'idle';
      streamRunning = false;
      connectionError = '启动拉流失败 ($url)：$reason';
      statusBanner = connectionError;
      notifyListeners();
      return;
    }
    sessionId = (res?['session_id'] as num?)?.toInt() ?? sessionId;
    await _pollState();
    unawaited(_syncPhoneFeatures(syncSettings: true));
  }

  Future<void> stopStream() async {
    if (isStopping) return;
    sessionState = 'stopping';
    streamStopping = true;
    streamWidth = 0;
    streamHeight = 0;
    clientFps = 0;
    bitrateMbps = 0;
    nativePreviewFps = 0;
    nativePreviewFrameSeq = 0;
    cameraControlAvailable = false;
    connectionError = null;
    statusBanner = null;
    notifyListeners();

    await _post('/api/sender/stop', {}, timeout: const Duration(seconds: 4));
    sessionState = 'idle';
    streamRunning = false;
    streamStopping = false;
    await _pollState();
    notifyListeners();
  }

  Future<void> toggleStream() async {
    if (isConnecting || isStopping) return;
    if (isStreaming || streamRunning) {
      await stopStream();
    } else {
      await startStream();
    }
  }

  // Virtual camera controls
  Future<void> setVirtualCamEnabled(bool on) async {
    await _post('/api/cam/init', {
      'on': on,
      'width': camWidth,
      'height': camHeight,
      'rotation': camRotation,
      'fps': targetFps > 0 ? targetFps.toDouble() : 60.0,
    });
    await _post('/api/cam/active', {'active': on});
    camActive = on;
    await _pollState();
  }

  Future<void> updateVirtualCamConfig({
    int? width,
    int? height,
    int? rotation,
  }) async {
    if (width != null) camWidth = width;
    if (height != null) camHeight = height;
    if (rotation != null) camRotation = rotation;
    notifyListeners();
    if (camRunning) {
      await setVirtualCamEnabled(true);
    }
  }

  Future<void> setTargetFps(int fps) async {
    targetFps = fps;
    notifyListeners();
    await _post('/api/sender/target_fps', {'fps': fps});
  }

  Future<void> setDecoderMode(String mode) async {
    decoderPref = mode;
    notifyListeners();
    await _post('/api/sender/decoder', {'mode': mode});
  }

  Future<void> setLowLatency(bool enabled) async {
    lowLatencyMode = enabled;
    notifyListeners();
    await _post('/api/sender/low_latency', {'enabled': enabled});
  }

  Future<void> setRtspTransport(String mode) async {
    rtspTransport = mode;
    notifyListeners();
    await _post('/api/sender/rtsp_transport', {'mode': mode});
  }

  Future<void> setFlip({bool? h, bool? v}) async {
    if (h != null) flipH = h;
    if (v != null) flipV = v;
    notifyListeners();
    await _post('/api/flip', {'horizontal': flipH, 'vertical': flipV});
  }

  Future<void> setPreviewEnabled(bool enabled) async {
    previewEnabled = enabled;
    notifyListeners();
    await _post('/api/sender/preview_enabled', {'enabled': enabled});
  }

  // Phone HTTP camera controls (controlPort, default 8080)
  // Matches Android `VideoStreamServer.kt`: GET /features, GET /settings, POST /settings.
  Future<void> _syncPhoneFeatures({bool syncSettings = false}) async {
    final authHeaders = buildPhoneAuthHeaders();
    try {
      final r = await _http
          .get(Uri.parse('http://$hostIp:$controlPort/features'),
              headers: authHeaders)
          .timeout(const Duration(seconds: 2));
      if (r.statusCode == 200) {
        final m = jsonDecode(r.body) as Map<String, dynamic>;
        final prevSource = inputSource;
        zoomMin = ((m['zoom_min'] as num?) ?? (m['zoomMin'] as num?) ?? 1.0)
            .toDouble();
        zoomMax = ((m['zoom_max'] as num?) ?? (m['zoomMax'] as num?) ?? 8.0)
            .toDouble();
        if (zoom < zoomMin || zoom > zoomMax) {
          zoom = zoom.clamp(zoomMin, zoomMax);
        }
        final rawSrc = (m['input_source'] as String?)?.toLowerCase();
        final resolvedSrc = rawSrc == 'screen' ? 'screen' : 'camera';
        final prevCtl = cameraControlAvailable;
        phoneAuthRequired = (m['auth_required'] as bool?) ?? false;
        inputSource = resolvedSrc;
        cameraControlAvailable = resolvedSrc != 'screen';
        if (syncSettings || prevSource != inputSource || prevCtl != cameraControlAvailable) {
          notifyListeners();
        }
      }
    } catch (e) {
      if (cameraControlAvailable) {
        cameraControlAvailable = false;
        notifyListeners();
      }
      debugPrint('[control] GET /features ($hostIp:$controlPort) failed: $e');
    }
    if (syncSettings) {
      try {
        final sr = await _http
            .get(Uri.parse('http://$hostIp:$controlPort/settings'),
                headers: authHeaders)
            .timeout(const Duration(seconds: 2));
        if (sr.statusCode == 200) {
          final sm = jsonDecode(sr.body) as Map<String, dynamic>;
          zoom = ((sm['zoom'] as num?) ?? zoom).toDouble().clamp(zoomMin, zoomMax);
          flashOn = (sm['flash'] as bool?) ?? flashOn;
          exposure = ((sm['exposure_index'] as num?) ?? exposure).toDouble();
          manualFocus = ((sm['focus_mode'] as num?) ?? 0).toInt() == 1;
          notifyListeners();
        } else if (sr.statusCode == 401) {
          cameraControlAvailable = false;
          phoneAuthRequired = true;
          statusBanner = '手机端已启用鉴权，请在连接设置中填写匹配的用户名和密码';
          notifyListeners();
        }
      } catch (e) {
        debugPrint('[control] GET /settings ($hostIp:$controlPort) failed: $e');
      }
    }
  }

  Future<bool> sendPhoneSettings(Map<String, dynamic> body) async {
    final uri = Uri.parse('http://$hostIp:$controlPort/settings');
    try {
      final r = await _http
          .post(
            uri,
            headers: buildPhoneAuthHeaders(jsonContent: true),
            body: jsonEncode(body),
          )
          .timeout(const Duration(seconds: 3));
      if (r.statusCode >= 200 && r.statusCode < 300) {
        return true;
      }
      if (r.statusCode == 401) {
        phoneAuthRequired = true;
        statusBanner = '手机端鉴权失败 (HTTP 401)，请检查用户名和密码';
        notifyListeners();
      }
      debugPrint('[control] POST $uri -> HTTP ${r.statusCode}');
      return false;
    } catch (e) {
      debugPrint('[control] POST $uri failed: $e');
      return false;
    }
  }

  Future<void> switchPhoneCamera() async {
    final ok = await sendPhoneSettings({'switchCamera': true});
    if (ok) {
      // Refresh zoom/flash/exposure limits for the newly selected lens.
      Future.delayed(
        const Duration(milliseconds: 500),
        () => unawaited(_syncPhoneFeatures(syncSettings: true)),
      );
    }
  }

  Future<void> toggleFlash() async {
    flashOn = !flashOn;
    notifyListeners();
    await sendPhoneSettings({'flash': flashOn});
  }

  Future<void> toggleManualFocus() async {
    manualFocus = !manualFocus;
    notifyListeners();
    await sendPhoneSettings({
      'focus_mode': manualFocus ? 1 : 0,
      'autofocus': !manualFocus,
    });
  }

  Future<void> setZoom(double z) async {
    zoom = z.clamp(zoomMin, zoomMax);
    notifyListeners();
    await sendPhoneSettings({'zoom': zoom});
  }

  Future<void> setExposure(double ev) async {
    exposure = ev;
    notifyListeners();
    await sendPhoneSettings({'exposure_index': ev.round()});
  }

  Future<void> setFocusDistance(double d) async {
    focusDistance = d.clamp(0.0, 1.0);
    notifyListeners();
    // Android VideoStreamServer expects 1..1000 range for focus_distance
    await sendPhoneSettings({
      'focus_mode': 1,
      'focus_distance': 1.0 + focusDistance * 999.0,
    });
  }

  // Audio controls
  Future<void> refreshAudioDevices() async {
    final res = await _getRaw('/api/audio/devices');
    if (res is List) {
      audioDevices = res
          .whereType<Map<String, dynamic>>()
          .map((e) => AudioDeviceItem(
                name: (e['name'] as String?) ?? '',
                isDefault: (e['is_default'] as bool?) ?? false,
              ))
          .toList();
      notifyListeners();
    }
  }

  Future<void> setAudioEnabled(bool enabled) async {
    audioEnabled = enabled;
    notifyListeners();
    await _post('/api/audio/enabled', {'enabled': enabled});
  }

  Future<void> setAudioDevice(String? name) async {
    selectedAudioDevice = name;
    notifyListeners();
    await _post('/api/audio/device', {'device_name': name});
  }

  Future<void> setAudioMuted(bool muted) async {
    audioMuted = muted;
    notifyListeners();
    await _post('/api/audio/muted', {'muted': muted});
  }

  Future<void> setAudioVolume(double vol) async {
    audioVolume = vol;
    notifyListeners();
    await _post('/api/audio/volume', {'volume': vol});
  }

  Future<void> setAutoLipSync(bool enabled) async {
    autoLipSync = enabled;
    notifyListeners();
    await _post('/api/audio/lip_sync', {'enabled': enabled});
  }

  Future<void> setAudioDelayMs(int ms) async {
    audioDelayMs = ms;
    notifyListeners();
    await _post('/api/audio/delay', {'delay_ms': ms});
  }

  Future<void> setAudioTargetBufferMs(double ms) async {
    audioTargetBufferMs = ms.clamp(10.0, 600.0);
    notifyListeners();
    await _post('/api/audio/target_buffer', {'target_ms': audioTargetBufferMs});
  }

  Future<void> setCamBackendMode(String mode) async {
    camBackendMode = mode;
    notifyListeners();
    final res = await _post('/api/cam/backend', {'mode': mode});
    final cam = res?['cam'] as Map<String, dynamic>?;
    if (cam != null) {
      camBackend = (cam['backend'] as String?) ?? camBackend;
      camBackendMode = (cam['backend_mode'] as String?) ?? camBackendMode;
      win11MfSupported = (cam['win11_mf_supported'] as bool?) ?? win11MfSupported;
      notifyListeners();
    }
  }

  Future<String> registerDriver() async {
    final res = await _post('/api/driver/register', {});
    if ((res?['ok'] as bool?) == true) {
      return 'OK';
    }
    return (res?['error'] as String?) ?? 'Failed';
  }

  Future<void> shutdown() async {
    _pollTimer?.cancel();
    await detachNativePreview();
    await _post('/api/shutdown', {}, timeout: const Duration(milliseconds: 500));
    _coreProcess?.kill();
    _http.close();
    telemetryTick.dispose();
  }
}
