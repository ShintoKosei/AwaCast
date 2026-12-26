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

@immutable
class TelemetrySnapshot {
  const TelemetrySnapshot({
    this.clientFps = 0,
    this.bitrateMbps = 0,
    this.clientCpu = 0,
    this.latencyMode = 'local_only',
    this.totalLatencyMs = 0,
    this.encodeMs = 0,
    this.transportMs = 0,
    this.rttMs = 0,
    this.decodeMs = 0,
    this.bufferMs = 0,
    this.decodePipelineMs = 0,
    this.vcHandoffMs = 0,
    this.droppedFrames = 0,
    this.audioPlaying = false,
    this.audioBufferMs = 0,
    this.audioEffectiveTargetMs = 55.0,
    this.audioHwLatencyMs = 0,
    this.audioAvSyncMs = 0,
    this.nativePreviewFps = 0,
  });

  final double clientFps;
  final double bitrateMbps;
  final double clientCpu;
  final String latencyMode;
  final double totalLatencyMs;
  final double encodeMs;
  final double transportMs;
  final double rttMs;
  final double decodeMs;
  final double bufferMs;
  final double decodePipelineMs;
  final double vcHandoffMs;
  final int droppedFrames;
  final bool audioPlaying;
  final double audioBufferMs;
  final double audioEffectiveTargetMs;
  final double audioHwLatencyMs;
  final double audioAvSyncMs;
  final double nativePreviewFps;

  @override
  bool operator ==(Object other) =>
      identical(this, other) ||
      other is TelemetrySnapshot &&
          clientFps == other.clientFps &&
          bitrateMbps == other.bitrateMbps &&
          clientCpu == other.clientCpu &&
          latencyMode == other.latencyMode &&
          totalLatencyMs == other.totalLatencyMs &&
          encodeMs == other.encodeMs &&
          transportMs == other.transportMs &&
          rttMs == other.rttMs &&
          decodeMs == other.decodeMs &&
          bufferMs == other.bufferMs &&
          decodePipelineMs == other.decodePipelineMs &&
          vcHandoffMs == other.vcHandoffMs &&
          droppedFrames == other.droppedFrames &&
          audioPlaying == other.audioPlaying &&
          audioBufferMs == other.audioBufferMs &&
          audioEffectiveTargetMs == other.audioEffectiveTargetMs &&
          audioHwLatencyMs == other.audioHwLatencyMs &&
          audioAvSyncMs == other.audioAvSyncMs &&
          nativePreviewFps == other.nativePreviewFps;

  @override
  int get hashCode => Object.hash(
        clientFps,
        bitrateMbps,
        clientCpu,
        latencyMode,
        totalLatencyMs,
        encodeMs,
        transportMs,
        rttMs,
        decodeMs,
        bufferMs,
        decodePipelineMs,
        vcHandoffMs,
        droppedFrames,
        audioPlaying,
        audioBufferMs,
        audioEffectiveTargetMs,
        audioHwLatencyMs,
        audioAvSyncMs,
        nativePreviewFps,
      );
}

double _finiteDouble(dynamic value, [double fallback = 0.0]) {
  final d = ((value as num?) ?? fallback).toDouble();
  return d.isFinite ? d : fallback;
}

class AwcController extends ChangeNotifier {
  AwcController({
    http.Client? httpClient,
    int? initialPort,
    bool initialBackendReady = false,
  })  : _http = httpClient ?? http.Client(),
        _port = initialPort,
        backendReady = initialBackendReady;

  static const _nativePreviewChannel = MethodChannel('awacast/native_preview');

  /// High-frequency telemetry tick (value-deduplicated) isolated from structural
  /// `notifyListeners()` so scroll views, video surfaces, and forms never rebuild
  /// on live FPS/CPU/audio updates.
  final ValueNotifier<int> telemetryTick = ValueNotifier<int>(0);

  /// Value-equated telemetry snapshot notifier; only emits when a displayed metric
  /// actually changes (0 notifications while idle or steady).
  final ValueNotifier<TelemetrySnapshot> telemetry =
      ValueNotifier<TelemetrySnapshot>(const TelemetrySnapshot());

  Process? _coreProcess;
  StreamSubscription<String>? _coreStdoutSub;
  StreamSubscription<List<int>>? _coreStderrSub;
  int? _port;
  Timer? _pollTimer;
  Timer? _startupAudioTimer;
  Timer? _startupAdbTimer;
  Timer? _cameraSwitchSyncTimer;
  final http.Client _http;
  final String _coreToken = generateSecureToken(32);

  bool _disposed = false;
  bool _shuttingDown = false;
  bool _telemetryDisposed = false;

  // Monotonic generation / epoch guards against out-of-order async responses.
  int _transportEpoch = 0;
  int _pollGeneration = 0;
  int _inFlightPolls = 0;
  int _adbRefreshGen = 0;
  int _wifiScanGen = 0;
  int _audioRefreshGen = 0;
  int _featureSyncGen = 0;
  int _nativePreviewEpoch = 0;
  int _receiverOpEpoch = 0;

  bool get isDisposed => _disposed;
  bool get _inactive => _disposed || _shuttingDown;

  void _notifySafe() {
    if (!_disposed) {
      notifyListeners();
    }
  }

  TelemetrySnapshot _buildTelemetrySnapshot() => TelemetrySnapshot(
        clientFps: clientFps,
        bitrateMbps: bitrateMbps,
        clientCpu: clientCpu,
        latencyMode: latencyMode,
        totalLatencyMs: totalLatencyMs,
        encodeMs: encodeMs,
        transportMs: transportMs,
        rttMs: rttMs,
        decodeMs: decodeMs,
        bufferMs: bufferMs,
        decodePipelineMs: decodePipelineMs,
        vcHandoffMs: vcHandoffMs,
        droppedFrames: droppedFrames,
        audioPlaying: audioPlaying,
        audioBufferMs: audioBufferMs,
        audioEffectiveTargetMs: audioEffectiveTargetMs,
        audioHwLatencyMs: audioHwLatencyMs,
        audioAvSyncMs: audioAvSyncMs,
        nativePreviewFps: nativePreviewFps,
      );

  void _publishTelemetryIfChanged() {
    if (_telemetryDisposed || _disposed) return;
    final next = _buildTelemetrySnapshot();
    if (next != telemetry.value) {
      telemetry.value = next;
      telemetryTick.value++;
    }
  }

  int _beginTransportTransition() {
    _pollGeneration++;
    _featureSyncGen++;
    _cameraSwitchSyncTimer?.cancel();
    _cameraSwitchSyncTimer = null;
    return ++_transportEpoch;
  }

  void _cancelTimers() {
    _pollTimer?.cancel();
    _pollTimer = null;
    _startupAudioTimer?.cancel();
    _startupAudioTimer = null;
    _startupAdbTimer?.cancel();
    _startupAdbTimer = null;
    _cameraSwitchSyncTimer?.cancel();
    _cameraSwitchSyncTimer = null;
  }

  void _cancelProcessSubscriptions() {
    unawaited(_coreStdoutSub?.cancel());
    _coreStdoutSub = null;
    unawaited(_coreStderrSub?.cancel());
    _coreStderrSub = null;
  }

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

  bool backendReady;
  String? statusBanner;
  String? connectionError;
  int controlPort = 8080;
  String inputSource = 'camera'; // 'camera' | 'screen'
  bool _manualInputSourceOverride = false;

  void clearConnectionError() {
    if (connectionError == null && statusBanner == null) return;
    connectionError = null;
    statusBanner = null;
    _notifySafe();
  }

  void setInputSource(String source, {bool manual = true}) {
    final normalized = source.toLowerCase() == 'screen' ? 'screen' : 'camera';
    if (manual) _manualInputSourceOverride = true;
    if (inputSource != normalized) {
      inputSource = normalized;
      _notifySafe();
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
  bool get hasNativePreviewFrame => nativePreviewFrameSeq > 0;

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
    if (_inactive) return;
    await _spawnCore();
    if (!_inactive && backendReady) {
      if (bootWatch != null) {
        debugPrint('[startup] awc_core_ready=+${bootWatch.elapsedMilliseconds}ms');
      }
      // Non-blocking startup: poll state immediately; defer heavy WASAPI & ADB daemon warmup
      unawaited(_pollState());
      unawaited(_post('/api/sender/low_latency', {'enabled': lowLatencyMode}));
      unawaited(_post('/api/audio/lip_sync', {'enabled': autoLipSync}));
      unawaited(_post('/api/audio/target_buffer', {'target_ms': audioTargetBufferMs}));
      unawaited(_post('/api/audio/enabled', {'enabled': audioEnabled}));
      _pollTimer?.cancel();
      _pollTimer = Timer.periodic(
        const Duration(milliseconds: 650),
        (_) {
          if (!_inactive) unawaited(_pollState());
        },
      );
      _startupAudioTimer?.cancel();
      _startupAudioTimer = Timer(const Duration(milliseconds: 400), () {
        if (!_inactive && backendReady) unawaited(refreshAudioDevices());
      });
      _startupAdbTimer?.cancel();
      _startupAdbTimer = Timer(const Duration(milliseconds: 1200), () async {
        if (!_inactive && backendReady) {
          await refreshAdbDevices();
          if (!_inactive && bootWatch != null) {
            debugPrint('[startup] adb_devices_ready=+${bootWatch.elapsedMilliseconds}ms');
          }
        }
      });
    }
  }

  @visibleForTesting
  Future<void> pollStateForTest({bool force = false}) =>
      _pollState(force: force);

  @visibleForTesting
  void startPollingForTest({
    Duration interval = const Duration(milliseconds: 650),
  }) {
    if (_inactive) return;
    _pollTimer?.cancel();
    _pollTimer = Timer.periodic(interval, (_) {
      if (!_inactive) unawaited(_pollState());
    });
  }

  @visibleForTesting
  Future<void> syncPhoneFeaturesForTest({bool syncSettings = false}) =>
      _syncPhoneFeatures(syncSettings: syncSettings);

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
    if (_inactive) return;
    final exe = _resolveCoreExe();
    if (!File(exe).existsSync()) {
      statusBanner = 'awacast-core.exe not found at $exe';
      _notifySafe();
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
      final proc = await Process.start(
        exe,
        const ['--port', '0'],
        workingDirectory: File(exe).parent.path,
        environment: env,
      );
      if (_inactive) {
        proc.kill();
        return;
      }
      _coreProcess = proc;
      _coreStdoutSub = proc.stdout
          .transform(utf8.decoder)
          .transform(const LineSplitter())
          .listen(
        (line) {
          if (line.startsWith('AWACAST_CORE_PORT=') && !completer.isCompleted) {
            final parsed =
                int.tryParse(line.substring('AWACAST_CORE_PORT='.length).trim());
            if (parsed != null) completer.complete(parsed);
          }
        },
        onError: (_) {},
      );
      // Continuously drain stderr so child logs can never block on a full OS pipe.
      _coreStderrSub = proc.stderr.listen((_) {}, onError: (_) {});

      final port = await completer.future.timeout(const Duration(seconds: 6));
      if (_inactive) {
        _cancelProcessSubscriptions();
        proc.kill();
        if (_coreProcess == proc) _coreProcess = null;
        return;
      }
      _port = port;
      backendReady = true;
      statusBanner = null;
      _notifySafe();
    } catch (e) {
      if (_inactive) return;
      _cancelProcessSubscriptions();
      _coreProcess?.kill();
      _coreProcess = null;
      statusBanner = 'Core start failed: $e';
      _notifySafe();
    }
  }

  Future<Map<String, dynamic>?> _getJson(String path) async {
    if (_inactive || !backendReady || _port == null) return null;
    try {
      final r = await _http
          .get(Uri.parse('$baseUrl$path'), headers: coreAuthHeaders)
          .timeout(const Duration(seconds: 4));
      if (_inactive) return null;
      if (r.statusCode == 200) {
        final decoded = jsonDecode(r.body);
        if (decoded is Map<String, dynamic>) return decoded;
      }
    } catch (_) {}
    return null;
  }

  Future<dynamic> _getRaw(String path) async {
    if (_inactive || !backendReady || _port == null) return null;
    try {
      final r = await _http
          .get(Uri.parse('$baseUrl$path'), headers: coreAuthHeaders)
          .timeout(const Duration(seconds: 10));
      if (_inactive) return null;
      if (r.statusCode == 200) return jsonDecode(r.body);
    } catch (_) {}
    return null;
  }

  Future<Map<String, dynamic>?> _post(
    String path,
    Map<String, dynamic> body, {
    Duration timeout = const Duration(seconds: 5),
    bool allowDuringShutdown = false,
  }) async {
    if (_disposed || (!allowDuringShutdown && _shuttingDown)) return null;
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
      if (_disposed || (!allowDuringShutdown && _shuttingDown)) return null;
      if (r.body.isNotEmpty) {
        final decoded = jsonDecode(r.body);
        if (decoded is Map<String, dynamic>) return decoded;
      }
    } catch (_) {}
    return null;
  }

  Future<void> _pollState({bool force = false}) async {
    if (_inactive || !backendReady || _port == null) return;
    if (!force && _inFlightPolls > 0) return;

    final pollGen = ++_pollGeneration;
    final pollEpoch = _transportEpoch;
    _inFlightPolls++;
    Map<String, dynamic>? data;
    try {
      data = await _getJson('/api/state');
    } finally {
      _inFlightPolls--;
    }
    if (data == null ||
        _inactive ||
        pollGen != _pollGeneration ||
        pollEpoch != _transportEpoch) {
      return;
    }

    final prevStreamRunning = streamRunning;
    final prevStreamStopping = streamStopping;
    final prevStreamW = streamWidth;
    final prevStreamH = streamHeight;
    final prevDecoderMode = decoderRunningMode;
    final prevCamRunning = camRunning;
    final prevCamConnected = camClientConnected;
    final prevCamBackend = camBackend;
    final prevCamBackendMode = camBackendMode;
    final prevWin11Mf = win11MfSupported;
    final prevCamError = camError;
    final prevSessionState = sessionState;
    final prevConnError = connectionError;
    final prevStatusBanner = statusBanner;
    final prevCamCtl = cameraControlAvailable;
    final prevHasNativeFrame = hasNativePreviewFrame;
    final prevMediamtxAvail = mediamtxAvailable;
    final prevRecRunning = receiverRunning;
    final prevRecPub = receiverPublisherConnected;
    final prevRecLocalIp = receiverLocalIp;
    final prevRecUrl = receiverPushUrl;
    final prevRecUsbUrl = receiverUsbPushUrl;
    final prevRecUsbIp = receiverUsbTetherIp;
    final prevRecError = receiverError;
    final prevRecAuth = receiverAuthEnabled;
    final prevRecLoopback = receiverBindLoopbackOnly;
    final prevAdbRev = adbReverseActive;
    final prevAdbRevDev = adbReverseDeviceId;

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
      clientFps = _finiteDouble(stats['client_fps']);
      bitrateMbps = _finiteDouble(
        stats['client_rx_mbps'] ?? stats['client_bitrate_mbps'],
      );
      clientCpu = _finiteDouble(stats['client_cpu_percent']);
    }
    final lat = data['latency'] as Map<String, dynamic>?;
    if (lat != null) {
      latencyMode = (lat['latency_mode'] as String?) ?? 'local_only';
      totalLatencyMs = _finiteDouble(lat['total_latency_ms']);
      encodeMs = _finiteDouble(lat['encode_ms']);
      transportMs = _finiteDouble(lat['transport_ms']);
      rttMs = _finiteDouble(lat['rtt_ms']);
      decodeMs = _finiteDouble(lat['decode_ms']);
      bufferMs = _finiteDouble(lat['buffer_ms']);
      decodePipelineMs = _finiteDouble(
        lat['decode_pipeline_ms'],
        decodeMs + bufferMs,
      );
      vcHandoffMs = _finiteDouble(lat['vc_handoff_ms']);
      droppedFrames = ((lat['dropped_frames'] as num?) ?? 0).toInt();
    }
    final aud = data['audio'] as Map<String, dynamic>?;
    if (aud != null) {
      audioPlaying = (aud['active'] as bool?) ?? (aud['playing'] as bool?) ?? false;
      audioBufferMs = _finiteDouble(aud['buffer_ms']);
      audioEffectiveTargetMs =
          _finiteDouble(aud['target_ms'], audioTargetBufferMs);
      audioHwLatencyMs = _finiteDouble(aud['hw_latency_ms']);
      audioAvSyncMs = _finiteDouble(aud['av_sync_ms']);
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
        prevStatusBanner != statusBanner ||
        prevCamCtl != cameraControlAvailable ||
        prevHasNativeFrame != hasNativePreviewFrame ||
        prevStreamRunning != streamRunning ||
        prevStreamStopping != streamStopping ||
        prevStreamW != streamWidth ||
        prevStreamH != streamHeight ||
        prevDecoderMode != decoderRunningMode ||
        prevCamRunning != camRunning ||
        prevCamConnected != camClientConnected ||
        prevCamBackend != camBackend ||
        prevCamBackendMode != camBackendMode ||
        prevWin11Mf != win11MfSupported ||
        prevCamError != camError ||
        prevMediamtxAvail != mediamtxAvailable ||
        prevRecRunning != receiverRunning ||
        prevRecPub != receiverPublisherConnected ||
        prevRecLocalIp != receiverLocalIp ||
        prevRecUrl != receiverPushUrl ||
        prevRecUsbUrl != receiverUsbPushUrl ||
        prevRecUsbIp != receiverUsbTetherIp ||
        prevRecError != receiverError ||
        prevRecAuth != receiverAuthEnabled ||
        prevRecLoopback != receiverBindLoopbackOnly ||
        prevAdbRev != adbReverseActive ||
        prevAdbRevDev != adbReverseDeviceId;

    _publishTelemetryIfChanged();
    _maybePeriodicFeatureSync();
    if (structuralChanged) {
      _notifySafe();
    }
  }

  int _featureSyncCounter = 0;

  void _maybePeriodicFeatureSync() {
    if (_inactive || !streamRunning) {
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
    if (_inactive) return;
    final epoch = ++_nativePreviewEpoch;
    _attachingNativePreview = true;
    try {
      final res = await _nativePreviewChannel.invokeMapMethod<String, dynamic>(
        'attach',
        {'shm_name': shmName, 'event_name': eventName},
      );
      if (_inactive || epoch != _nativePreviewEpoch) return;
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
      if (_inactive || epoch != _nativePreviewEpoch) return;
      nativeTextureId = null;
      _attachedShmName = null;
      nativePreviewFailed = true;
    } finally {
      if (epoch == _nativePreviewEpoch) {
        _attachingNativePreview = false;
        _notifySafe();
      }
    }
  }

  Future<void> _pollNativePreviewStats() async {
    if (_inactive || !usingNativeTexture) return;
    final previewEpoch = _nativePreviewEpoch;
    final transportEpoch = _transportEpoch;
    try {
      final res = await _nativePreviewChannel.invokeMapMethod<String, dynamic>('stats');
      if (_inactive ||
          previewEpoch != _nativePreviewEpoch ||
          transportEpoch != _transportEpoch ||
          !usingNativeTexture ||
          !isStreaming) {
        return;
      }
      if (res != null) {
        final prevHasFrame = hasNativePreviewFrame;
        nativePreviewFps = _finiteDouble(res['fps']);
        nativePreviewFrameSeq = ((res['frame_seq'] as num?) ?? 0).toInt();
        _publishTelemetryIfChanged();
        if (prevHasFrame != hasNativePreviewFrame) {
          _notifySafe();
        }
      }
    } catch (_) {}
  }

  Future<void> detachNativePreview() async {
    if (!Platform.isWindows) return;
    _nativePreviewEpoch++;
    _attachingNativePreview = false;
    nativeTextureId = null;
    _attachedShmName = null;
    nativePreviewFps = 0;
    nativePreviewFrameSeq = 0;
    _publishTelemetryIfChanged();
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
    if (_inactive || receiverMode == isReceiver) return;
    final epoch = _beginTransportTransition();
    receiverMode = isReceiver;
    _notifySafe();
    if (!isReceiver && adbReverseActive) {
      await clearAdbReverse();
      if (_inactive || epoch != _transportEpoch) return;
    }
  }

  void setReceiverProtocol(String proto) {
    if (_inactive || receiverProtocol == proto) return;
    receiverProtocol = proto;
    _notifySafe();
  }

  void regenerateReceiverCredentials() {
    if (_inactive) return;
    if (receiverAuthUser.trim().isEmpty) {
      receiverAuthUser = 'awacast';
    }
    receiverAuthPass = generateReceiverPassword(16);
    _notifySafe();
  }

  void clearReceiverCredentials() {
    if (_inactive) return;
    receiverAuthUser = '';
    receiverAuthPass = '';
    _notifySafe();
  }

  void setReceiverBindLoopbackOnly(bool value) {
    if (_inactive || receiverBindLoopbackOnly == value) return;
    receiverBindLoopbackOnly = value;
    _notifySafe();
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
    if (_inactive || receiverStarting || receiverStopping) return false;
    final epoch = _beginTransportTransition();
    final opEpoch = ++_receiverOpEpoch;
    receiverStarting = true;
    receiverError = null;
    connectionError = null;
    statusBanner = null;
    _notifySafe();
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
      if (_inactive || epoch != _transportEpoch) return false;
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
        await _pollState(force: true);
        if (_inactive || epoch != _transportEpoch) return false;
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
      if (opEpoch == _receiverOpEpoch) {
        receiverStarting = false;
      }
      _notifySafe();
    }
  }

  Future<void> stopReceiver() async {
    if (_inactive || receiverStopping || receiverStarting) return;
    final epoch = _beginTransportTransition();
    final opEpoch = ++_receiverOpEpoch;
    receiverStopping = true;
    receiverError = null;
    statusBanner = null;
    _notifySafe();
    try {
      final res = await _post(
        '/api/receiver/stop',
        {},
        timeout: const Duration(seconds: 4),
      );
      if (_inactive || epoch != _transportEpoch) return;
      final rec = res?['receiver'] as Map<String, dynamic>?;
      if (rec != null) _applyReceiverSnapshot(rec);
      receiverRunning = false;
      receiverPublisherConnected = false;
      adbReverseActive = false;
      adbReverseDeviceId = null;
    } finally {
      if (opEpoch == _receiverOpEpoch) {
        receiverStopping = false;
      }
      _notifySafe();
    }
  }

  Future<bool> enableAdbReverse(AdbDevice dev) async {
    if (_inactive) return false;
    final epoch = _transportEpoch;
    final port = activeReceiverPort;
    final res = await _post('/api/adb/reverse', {
      'device_id': dev.id,
      'ports': [port],
    }, timeout: const Duration(seconds: 8));
    if (_inactive || epoch != _transportEpoch) return false;
    final ok = (res?['ok'] as bool?) ?? false;
    if (ok) {
      adbReverseActive = true;
      adbReverseDeviceId = dev.id;
      statusBanner = 'ADB Reverse tcp:$port (${dev.model})';
    } else {
      statusBanner = (res?['error'] as String?) ?? 'ADB reverse failed';
    }
    _notifySafe();
    return ok;
  }

  Future<void> clearAdbReverse() async {
    if (_inactive) return;
    final epoch = _transportEpoch;
    await _post('/api/adb/reverse/clear', {
      'device_id': adbReverseDeviceId ?? '',
    });
    if (_inactive || epoch != _transportEpoch) return;
    adbReverseActive = false;
    adbReverseDeviceId = null;
    _notifySafe();
  }

  Future<void> refreshAdbDevices() async {
    if (_inactive) return;
    final gen = ++_adbRefreshGen;
    isLoadingAdb = true;
    _notifySafe();
    final res = await _getRaw('/api/adb/devices');
    if (_inactive || gen != _adbRefreshGen) return;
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
    _notifySafe();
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
    if (_inactive) return false;
    final epoch = _beginTransportTransition();
    connectionError = null;
    activeDeviceKey = 'adb:${dev.id}';
    statusBanner = 'ADB: ${dev.model}...';
    if (protocol == 'rtsp' && streamPort == 8080) {
      streamPort = 8554;
    }
    _notifySafe();
    final res = await _post('/api/adb/connect', {
      'device_id': dev.id,
      'device_model': dev.model,
      'ports': _computeAdbForwardPorts(),
    }, timeout: const Duration(seconds: 10));
    if (_inactive || epoch != _transportEpoch) return false;
    final ok = (res?['ok'] as bool?) ?? false;
    if (ok) {
      hostIp = '127.0.0.1';
      controlPort = 8080;
      _manualInputSourceOverride = false;
      activeDeviceLabel = '${dev.model} (USB)';
      statusBanner = null;
      await _startStreamInternal(expectedEpoch: epoch, allowPreempt: true);
    } else {
      connectionError = (res?['error'] as String?) ?? 'ADB 端口转发失败，请检查手机 USB 调试授权';
      statusBanner = connectionError;
    }
    if (!_inactive && epoch == _transportEpoch) {
      _notifySafe();
    }
    return ok && !_inactive && epoch == _transportEpoch;
  }

  Future<void> scanWifiDevices() async {
    if (_inactive) return;
    final gen = ++_wifiScanGen;
    isScanningWifi = true;
    _notifySafe();
    final res = await _post(
      '/api/discover',
      {'request_id': DateTime.now().millisecondsSinceEpoch},
      timeout: const Duration(seconds: 15),
    );
    if (_inactive || gen != _wifiScanGen) return;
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
    _notifySafe();
  }

  Future<void> connectWifiDevice(WifiDevice dev) async {
    if (_inactive) return;
    final epoch = _beginTransportTransition();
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
    _notifySafe();
    await _startStreamInternal(expectedEpoch: epoch, allowPreempt: true);
  }

  void setProtocol(String value) {
    if (_inactive || protocol == value) return;
    protocol = value;
    if (value == 'mjpeg' && streamPort == 8554) {
      streamPort = 8080;
    } else if (value == 'rtsp' && streamPort == 8080) {
      streamPort = 8554;
    }
    _notifySafe();
  }

  Future<void> startStream() => _startStreamInternal();

  Future<void> _startStreamInternal({
    int? expectedEpoch,
    bool allowPreempt = false,
  }) async {
    if (_inactive) return;
    if (!allowPreempt && (isConnecting || isStopping)) return;
    final epoch = expectedEpoch ?? _beginTransportTransition();
    final ip = hostIp.trim();
    if (ip.isEmpty) {
      connectionError = '请先填写手机 IP 地址或选择设备';
      statusBanner = connectionError;
      _notifySafe();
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
    _publishTelemetryIfChanged();
    _notifySafe();

    await _post('/api/sender/preview_enabled', {'enabled': previewEnabled});
    if (_inactive || epoch != _transportEpoch) return;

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
    if (_inactive || epoch != _transportEpoch) return;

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
      _notifySafe();
      return;
    }
    sessionId = (res?['session_id'] as num?)?.toInt() ?? sessionId;
    await _pollState(force: true);
    if (_inactive || epoch != _transportEpoch) return;
    unawaited(_syncPhoneFeatures(syncSettings: true));
  }

  Future<void> stopStream() async {
    if (_inactive || isStopping) return;
    final epoch = _beginTransportTransition();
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
    _publishTelemetryIfChanged();
    _notifySafe();

    await _post('/api/sender/stop', {}, timeout: const Duration(seconds: 4));
    if (_inactive || epoch != _transportEpoch) return;
    sessionState = 'idle';
    streamRunning = false;
    streamStopping = false;
    _notifySafe();
    await _pollState(force: true);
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
    if (_inactive) return;
    await _post('/api/cam/init', {
      'on': on,
      'width': camWidth,
      'height': camHeight,
      'rotation': camRotation,
      'fps': targetFps > 0 ? targetFps.toDouble() : 60.0,
    });
    if (_inactive) return;
    await _post('/api/cam/active', {'active': on});
    if (_inactive) return;
    camActive = on;
    await _pollState(force: true);
  }

  Future<void> updateVirtualCamConfig({
    int? width,
    int? height,
    int? rotation,
  }) async {
    if (_inactive) return;
    bool changed = false;
    if (width != null && camWidth != width) {
      camWidth = width;
      changed = true;
    }
    if (height != null && camHeight != height) {
      camHeight = height;
      changed = true;
    }
    if (rotation != null && camRotation != rotation) {
      camRotation = rotation;
      changed = true;
    }
    if (changed) _notifySafe();
    if (camRunning) {
      await setVirtualCamEnabled(true);
    }
  }

  Future<void> setTargetFps(int fps) async {
    if (_inactive) return;
    if (targetFps != fps) {
      targetFps = fps;
      _notifySafe();
    }
    await _post('/api/sender/target_fps', {'fps': fps});
  }

  Future<void> setDecoderMode(String mode) async {
    if (_inactive) return;
    if (decoderPref != mode) {
      decoderPref = mode;
      _notifySafe();
    }
    await _post('/api/sender/decoder', {'mode': mode});
  }

  Future<void> setLowLatency(bool enabled) async {
    if (_inactive) return;
    if (lowLatencyMode != enabled) {
      lowLatencyMode = enabled;
      _notifySafe();
    }
    await _post('/api/sender/low_latency', {'enabled': enabled});
  }

  Future<void> setRtspTransport(String mode) async {
    if (_inactive) return;
    if (rtspTransport != mode) {
      rtspTransport = mode;
      _notifySafe();
    }
    await _post('/api/sender/rtsp_transport', {'mode': mode});
  }

  Future<void> setFlip({bool? h, bool? v}) async {
    if (_inactive) return;
    bool changed = false;
    if (h != null && flipH != h) {
      flipH = h;
      changed = true;
    }
    if (v != null && flipV != v) {
      flipV = v;
      changed = true;
    }
    if (changed) _notifySafe();
    await _post('/api/flip', {'horizontal': flipH, 'vertical': flipV});
  }

  Future<void> setPreviewEnabled(bool enabled) async {
    if (_inactive) return;
    if (previewEnabled != enabled) {
      previewEnabled = enabled;
      _notifySafe();
    }
    await _post('/api/sender/preview_enabled', {'enabled': enabled});
  }

  // Phone HTTP camera controls (controlPort, default 8080)
  // Matches Android `VideoStreamServer.kt`: GET /features, GET /settings, POST /settings.
  Future<void> _syncPhoneFeatures({bool syncSettings = false}) async {
    if (_inactive || !streamRunning) return;
    final gen = ++_featureSyncGen;
    final epoch = _transportEpoch;
    final targetHost = hostIp;
    final targetPort = controlPort;
    final authHeaders = buildPhoneAuthHeaders();

    bool isStale() =>
        _inactive ||
        gen != _featureSyncGen ||
        epoch != _transportEpoch ||
        !streamRunning ||
        hostIp != targetHost ||
        controlPort != targetPort;

    try {
      final r = await _http
          .get(Uri.parse('http://$targetHost:$targetPort/features'),
              headers: authHeaders)
          .timeout(const Duration(seconds: 2));
      if (isStale()) return;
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
        if (!_manualInputSourceOverride) {
          inputSource = resolvedSrc;
        }
        cameraControlAvailable = inputSource != 'screen';
        if (syncSettings ||
            prevSource != inputSource ||
            prevCtl != cameraControlAvailable) {
          _notifySafe();
        }
      }
    } catch (e) {
      if (isStale()) return;
      if (cameraControlAvailable) {
        cameraControlAvailable = false;
        _notifySafe();
      }
      debugPrint('[control] GET /features ($targetHost:$targetPort) failed: $e');
    }
    if (syncSettings && !isStale()) {
      try {
        final sr = await _http
            .get(Uri.parse('http://$targetHost:$targetPort/settings'),
                headers: authHeaders)
            .timeout(const Duration(seconds: 2));
        if (isStale()) return;
        if (sr.statusCode == 200) {
          final sm = jsonDecode(sr.body) as Map<String, dynamic>;
          zoom = ((sm['zoom'] as num?) ?? zoom).toDouble().clamp(zoomMin, zoomMax);
          flashOn = (sm['flash'] as bool?) ?? flashOn;
          exposure = ((sm['exposure_index'] as num?) ?? exposure).toDouble();
          manualFocus = ((sm['focus_mode'] as num?) ?? 0).toInt() == 1;
          _notifySafe();
        } else if (sr.statusCode == 401) {
          cameraControlAvailable = false;
          phoneAuthRequired = true;
          statusBanner = '手机端已启用鉴权，请在连接设置中填写匹配的用户名和密码';
          _notifySafe();
        }
      } catch (e) {
        debugPrint('[control] GET /settings ($targetHost:$targetPort) failed: $e');
      }
    }
  }

  Future<bool> sendPhoneSettings(Map<String, dynamic> body) async {
    if (_inactive) return false;
    final epoch = _transportEpoch;
    final uri = Uri.parse('http://$hostIp:$controlPort/settings');
    try {
      final r = await _http
          .post(
            uri,
            headers: buildPhoneAuthHeaders(jsonContent: true),
            body: jsonEncode(body),
          )
          .timeout(const Duration(seconds: 3));
      if (_inactive || epoch != _transportEpoch) return false;
      if (r.statusCode >= 200 && r.statusCode < 300) {
        return true;
      }
      if (r.statusCode == 401) {
        phoneAuthRequired = true;
        statusBanner = '手机端鉴权失败 (HTTP 401)，请检查用户名和密码';
        _notifySafe();
      }
      debugPrint('[control] POST $uri -> HTTP ${r.statusCode}');
      return false;
    } catch (e) {
      debugPrint('[control] POST $uri failed: $e');
      return false;
    }
  }

  Future<void> switchPhoneCamera() async {
    if (_inactive) return;
    final epoch = _transportEpoch;
    final ok = await sendPhoneSettings({'switchCamera': true});
    if (ok && !_inactive && epoch == _transportEpoch) {
      // Refresh zoom/flash/exposure limits for the newly selected lens.
      _cameraSwitchSyncTimer?.cancel();
      _cameraSwitchSyncTimer = Timer(const Duration(milliseconds: 500), () {
        if (!_inactive && epoch == _transportEpoch && streamRunning) {
          unawaited(_syncPhoneFeatures(syncSettings: true));
        }
      });
    }
  }

  Future<void> toggleFlash() async {
    if (_inactive) return;
    flashOn = !flashOn;
    _notifySafe();
    await sendPhoneSettings({'flash': flashOn});
  }

  Future<void> toggleManualFocus() async {
    if (_inactive) return;
    manualFocus = !manualFocus;
    _notifySafe();
    await sendPhoneSettings({
      'focus_mode': manualFocus ? 1 : 0,
      'autofocus': !manualFocus,
    });
  }

  Future<void> setZoom(double z) async {
    if (_inactive) return;
    zoom = z.clamp(zoomMin, zoomMax);
    _notifySafe();
    await sendPhoneSettings({'zoom': zoom});
  }

  Future<void> setExposure(double ev) async {
    if (_inactive) return;
    exposure = ev;
    _notifySafe();
    await sendPhoneSettings({'exposure_index': ev.round()});
  }

  Future<void> setFocusDistance(double d) async {
    if (_inactive) return;
    focusDistance = d.clamp(0.0, 1.0);
    _notifySafe();
    // Android VideoStreamServer expects 1..1000 range for focus_distance
    await sendPhoneSettings({
      'focus_mode': 1,
      'focus_distance': 1.0 + focusDistance * 999.0,
    });
  }

  // Audio controls
  Future<void> refreshAudioDevices() async {
    if (_inactive) return;
    final gen = ++_audioRefreshGen;
    final res = await _getRaw('/api/audio/devices');
    if (_inactive || gen != _audioRefreshGen) return;
    if (res is List) {
      audioDevices = res
          .whereType<Map<String, dynamic>>()
          .map((e) => AudioDeviceItem(
                name: (e['name'] as String?) ?? '',
                isDefault: (e['is_default'] as bool?) ?? false,
              ))
          .toList();
      _notifySafe();
    }
  }

  Future<void> setAudioEnabled(bool enabled) async {
    if (_inactive) return;
    if (audioEnabled != enabled) {
      audioEnabled = enabled;
      _notifySafe();
    }
    await _post('/api/audio/enabled', {'enabled': enabled});
  }

  Future<void> setAudioDevice(String? name) async {
    if (_inactive) return;
    if (selectedAudioDevice != name) {
      selectedAudioDevice = name;
      _notifySafe();
    }
    await _post('/api/audio/device', {'device_name': name});
  }

  Future<void> setAudioMuted(bool muted) async {
    if (_inactive) return;
    if (audioMuted != muted) {
      audioMuted = muted;
      _notifySafe();
    }
    await _post('/api/audio/muted', {'muted': muted});
  }

  Future<void> setAudioVolume(double vol) async {
    if (_inactive) return;
    if (audioVolume != vol) {
      audioVolume = vol;
      _notifySafe();
    }
    await _post('/api/audio/volume', {'volume': vol});
  }

  Future<void> setAutoLipSync(bool enabled) async {
    if (_inactive) return;
    if (autoLipSync != enabled) {
      autoLipSync = enabled;
      _notifySafe();
    }
    await _post('/api/audio/lip_sync', {'enabled': enabled});
  }

  Future<void> setAudioDelayMs(int ms) async {
    if (_inactive) return;
    if (audioDelayMs != ms) {
      audioDelayMs = ms;
      _notifySafe();
    }
    await _post('/api/audio/delay', {'delay_ms': ms});
  }

  Future<void> setAudioTargetBufferMs(double ms) async {
    if (_inactive) return;
    final clamped = ms.clamp(10.0, 600.0);
    if (audioTargetBufferMs != clamped) {
      audioTargetBufferMs = clamped;
      _notifySafe();
    }
    await _post('/api/audio/target_buffer', {'target_ms': audioTargetBufferMs});
  }

  Future<void> setCamBackendMode(String mode) async {
    if (_inactive) return;
    if (camBackendMode != mode) {
      camBackendMode = mode;
      _notifySafe();
    }
    final res = await _post('/api/cam/backend', {'mode': mode});
    if (_inactive) return;
    final cam = res?['cam'] as Map<String, dynamic>?;
    if (cam != null) {
      final nextBackend = (cam['backend'] as String?) ?? camBackend;
      final nextMode = (cam['backend_mode'] as String?) ?? camBackendMode;
      final nextMf = (cam['win11_mf_supported'] as bool?) ?? win11MfSupported;
      if (nextBackend != camBackend ||
          nextMode != camBackendMode ||
          nextMf != win11MfSupported) {
        camBackend = nextBackend;
        camBackendMode = nextMode;
        win11MfSupported = nextMf;
        _notifySafe();
      }
    }
  }

  Future<String> registerDriver() async {
    if (_inactive) return 'Disposed';
    final res = await _post('/api/driver/register', {});
    if ((res?['ok'] as bool?) == true) {
      return 'OK';
    }
    return (res?['error'] as String?) ?? 'Failed';
  }

  Future<void> shutdown() async {
    if (_shuttingDown || _disposed) return;
    _shuttingDown = true;
    _transportEpoch++;
    _pollGeneration++;
    _nativePreviewEpoch++;
    _cancelTimers();
    await detachNativePreview();
    if (backendReady && _port != null) {
      await _post(
        '/api/shutdown',
        {},
        timeout: const Duration(milliseconds: 500),
        allowDuringShutdown: true,
      );
    }
    _cancelProcessSubscriptions();
    _coreProcess?.kill();
    _coreProcess = null;
    dispose();
  }

  @override
  void dispose() {
    if (_disposed) return;
    _disposed = true;
    _shuttingDown = true;
    _transportEpoch++;
    _pollGeneration++;
    _nativePreviewEpoch++;
    _cancelTimers();
    _cancelProcessSubscriptions();
    _coreProcess?.kill();
    _coreProcess = null;
    _http.close();
    if (!_telemetryDisposed) {
      _telemetryDisposed = true;
      telemetry.dispose();
      telemetryTick.dispose();
    }
    super.dispose();
  }
}
