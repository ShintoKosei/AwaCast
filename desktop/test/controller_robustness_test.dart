import 'dart:async';
import 'dart:convert';
import 'package:awacast_desktop/core/app_settings.dart';
import 'package:awacast_desktop/core/awc_controller.dart';
import 'package:awacast_desktop/ui/desktop_shell.dart';
import 'package:flutter/material.dart';
import 'package:flutter_miuix/miuix.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:http/http.dart' as http;
import 'package:http/testing.dart';

Map<String, dynamic> _statePayload({
  bool running = false,
  bool stopping = false,
  String sessionState = 'idle',
  int sessionId = 0,
  String errorDetail = '',
  List<int> streamSize = const [0, 0],
  double fps = 0,
  double bitrateMbps = 0,
  double cpu = 0,
  double decodeMs = 0,
  double bufferMs = 0,
  bool audioActive = false,
  double audioBufferMs = 0,
}) =>
    {
      'running': running,
      'stopping': stopping,
      'session_state': sessionState,
      'session_id': sessionId,
      'error_detail': errorDetail,
      'decoder_mode': running ? 'hardware' : 'none',
      'last_end_reason': '',
      'stream_size': streamSize,
      'cam': {
        'running': false,
        'connected': false,
        'backend': 'dshow',
        'backend_mode': 'auto',
        'win11_mf_supported': true,
      },
      'stats': {
        'client_fps': fps,
        'client_rx_mbps': bitrateMbps,
        'client_cpu_percent': cpu,
      },
      'latency': {
        'latency_mode': 'local_only',
        'total_latency_ms': decodeMs + bufferMs,
        'encode_ms': 0,
        'transport_ms': 0,
        'rtt_ms': 0,
        'decode_ms': decodeMs,
        'buffer_ms': bufferMs,
        'decode_pipeline_ms': decodeMs + bufferMs,
        'vc_handoff_ms': 0,
        'dropped_frames': 0,
      },
      'audio': {
        'active': audioActive,
        'buffer_ms': audioBufferMs,
        'target_ms': 55.0,
        'hw_latency_ms': 0,
        'av_sync_ms': 0,
      },
      'receiver': {
        'mediamtx_available': true,
        'expected_path': '',
        'running': false,
        'publisher_connected': false,
        'local_ip': '192.168.1.10',
        'push_url': '',
        'adb_reverse_active': false,
        'auth_enabled': false,
      },
    };

void main() {
  TestWidgetsFlutterBinding.ensureInitialized();

  group('AwcController disposal and shutdown safety', () {
    test('dispose() during in-flight HTTP calls never throws or notifies', () async {
      final stateCompleter = Completer<http.Response>();
      final adbCompleter = Completer<http.Response>();
      final wifiCompleter = Completer<http.Response>();
      final featuresCompleter = Completer<http.Response>();

      final client = MockClient((req) {
        switch (req.url.path) {
          case '/api/state':
            return stateCompleter.future;
          case '/api/adb/devices':
            return adbCompleter.future;
          case '/api/discover':
            return wifiCompleter.future;
          case '/features':
            return featuresCompleter.future;
          default:
            return Future.value(http.Response('{}', 200));
        }
      });

      final ctrl = AwcController(
        httpClient: client,
        initialPort: 45123,
        initialBackendReady: true,
      )
        ..streamRunning = true
        ..hostIp = '192.168.1.22';

      int structuralCalls = 0;
      int telemetryCalls = 0;
      ctrl.addListener(() => structuralCalls++);
      ctrl.telemetry.addListener(() => telemetryCalls++);

      final pollF = ctrl.pollStateForTest();
      final adbF = ctrl.refreshAdbDevices();
      final wifiF = ctrl.scanWifiDevices();
      final featF = ctrl.syncPhoneFeaturesForTest(syncSettings: true);

      // Flush initial loading notifications before disposing.
      await Future<void>.delayed(Duration.zero);
      final structuralBeforeDispose = structuralCalls;
      final telemetryBeforeDispose = telemetryCalls;

      ctrl.dispose();
      expect(ctrl.isDisposed, isTrue);

      // Complete all pending HTTP responses after dispose().
      stateCompleter.complete(
        http.Response(
          jsonEncode(_statePayload(
            running: true,
            sessionState: 'streaming',
            streamSize: const [1920, 1080],
            fps: 60.0,
          )),
          200,
        ),
      );
      adbCompleter.complete(
        http.Response(
          jsonEncode([
            {'id': 'SER123', 'model': 'Pixel 9'}
          ]),
          200,
        ),
      );
      wifiCompleter.complete(
        http.Response(
          jsonEncode({
            'devices': [
              {'name': 'Phone', 'ip': '192.168.1.99', 'port': 8554, 'protocol': 'rtsp'}
            ]
          }),
          200,
        ),
      );
      featuresCompleter.complete(
        http.Response(jsonEncode({'input_source': 'screen'}), 200),
      );

      await Future.wait([pollF, adbF, wifiF, featF]);

      expect(structuralCalls, equals(structuralBeforeDispose));
      expect(telemetryCalls, equals(telemetryBeforeDispose));
      expect(ctrl.adbDevices, isEmpty);
      expect(ctrl.wifiDevices, isEmpty);
      expect(ctrl.inputSource, equals('camera'));
    });

    test('dispose() cancels periodic polling timer and stops HTTP polls', () async {
      int pollCount = 0;
      final client = MockClient((req) async {
        if (req.url.path == '/api/state') {
          pollCount++;
          return http.Response(jsonEncode(_statePayload()), 200);
        }
        return http.Response('{}', 200);
      });

      final ctrl = AwcController(
        httpClient: client,
        initialPort: 45124,
        initialBackendReady: true,
      );
      ctrl.startPollingForTest(interval: const Duration(milliseconds: 15));

      await Future<void>.delayed(const Duration(milliseconds: 50));
      expect(pollCount, greaterThan(0));

      ctrl.dispose();
      final countAtDispose = pollCount;

      await Future<void>.delayed(const Duration(milliseconds: 80));
      expect(pollCount, equals(countAtDispose));
    });

    test('shutdown() is idempotent and posts /api/shutdown once', () async {
      int shutdownPosts = 0;
      final client = MockClient((req) async {
        if (req.url.path == '/api/shutdown') {
          shutdownPosts++;
          return http.Response(jsonEncode({'ok': true}), 200);
        }
        return http.Response('{}', 200);
      });

      final ctrl = AwcController(
        httpClient: client,
        initialPort: 45125,
        initialBackendReady: true,
      );

      await ctrl.shutdown();
      await ctrl.shutdown();

      expect(shutdownPosts, equals(1));
      expect(ctrl.isDisposed, isTrue);
    });

    test('AppSettings.dispose() suppresses late load() notifications', () async {
      final settings = AppSettings();
      int calls = 0;
      settings.addListener(() => calls++);
      final loadFuture = settings.load();
      settings.dispose();
      await loadFuture;
      expect(calls, equals(0));
    });
  });

  group('AwcController async race and transport-switch protection', () {
    test('stale /api/state poll cannot clobber newer Wi-Fi connection', () async {
      final stalePollCompleter = Completer<http.Response>();
      int stateCalls = 0;

      final client = MockClient((req) {
        if (req.url.path == '/api/state') {
          stateCalls++;
          if (stateCalls == 1) {
            return stalePollCompleter.future;
          }
          return Future.value(
            http.Response(
              jsonEncode(_statePayload(
                running: true,
                sessionState: 'streaming',
                sessionId: 7,
                streamSize: const [1920, 1080],
                fps: 60,
                bitrateMbps: 10.5,
              )),
              200,
            ),
          );
        }
        if (req.url.path == '/api/sender/start') {
          return Future.value(
            http.Response(jsonEncode({'ok': true, 'session_id': 7}), 200),
          );
        }
        return Future.value(http.Response(jsonEncode({'ok': true}), 200));
      });

      final ctrl = AwcController(
        httpClient: client,
        initialPort: 45126,
        initialBackendReady: true,
      );
      addTearDown(ctrl.dispose);

      // Kick off an earlier poll that stays in flight across the Wi-Fi connect.
      final stalePoll = ctrl.pollStateForTest();
      await Future<void>.delayed(Duration.zero);

      await ctrl.connectWifiDevice(
        const WifiDevice(
          name: 'Studio Phone',
          ip: '192.168.1.50',
          port: 8554,
          protocol: 'rtsp',
        ),
      );
      expect(ctrl.sessionState, equals('streaming'));
      expect(ctrl.hostIp, equals('192.168.1.50'));
      expect(ctrl.connectionError, isNull);

      // Resolve the older poll with stale idle + error data.
      stalePollCompleter.complete(
        http.Response(
          jsonEncode(_statePayload(
            running: false,
            sessionState: 'idle',
            sessionId: 1,
            errorDetail: 'stale USB disconnect error',
          )),
          200,
        ),
      );
      await stalePoll;

      // Newer Wi-Fi streaming state must remain intact.
      expect(ctrl.sessionState, equals('streaming'));
      expect(ctrl.streamRunning, isTrue);
      expect(ctrl.hostIp, equals('192.168.1.50'));
      expect(ctrl.connectionError, isNull);
      expect(ctrl.streamWidth, equals(1920));
    });

    test('rapid USB -> Wi-Fi switch discards late /api/adb/connect completion', () async {
      final adbConnectCompleter = Completer<http.Response>();
      final startedHosts = <String>[];

      final client = MockClient((req) {
        if (req.url.path == '/api/adb/connect') {
          return adbConnectCompleter.future;
        }
        if (req.url.path == '/api/sender/start') {
          final body = jsonDecode(req.body) as Map<String, dynamic>;
          startedHosts.add(body['host'] as String);
          return Future.value(
            http.Response(jsonEncode({'ok': true, 'session_id': 9}), 200),
          );
        }
        if (req.url.path == '/api/state') {
          return Future.value(
            http.Response(
              jsonEncode(_statePayload(
                running: true,
                sessionState: 'streaming',
                sessionId: 9,
                streamSize: const [1280, 720],
                fps: 60,
              )),
              200,
            ),
          );
        }
        return Future.value(http.Response(jsonEncode({'ok': true}), 200));
      });

      final ctrl = AwcController(
        httpClient: client,
        initialPort: 45127,
        initialBackendReady: true,
      );
      addTearDown(ctrl.dispose);

      // Start slow USB connect, then immediately switch to Wi-Fi before ADB returns.
      final usbFuture = ctrl.connectAdbDevice(
        const AdbDevice(id: 'USB_DEV_1', model: 'Pixel USB'),
      );
      await Future<void>.delayed(Duration.zero);

      await ctrl.connectWifiDevice(
        const WifiDevice(
          name: 'WiFi Phone',
          ip: '192.168.1.88',
          port: 8554,
          protocol: 'rtsp',
        ),
      );

      // Now the superseded USB connect succeeds late.
      adbConnectCompleter.complete(
        http.Response(jsonEncode({'ok': true}), 200),
      );
      final usbResult = await usbFuture;

      expect(usbResult, isFalse);
      expect(ctrl.hostIp, equals('192.168.1.88'));
      expect(ctrl.activeDeviceKey, equals('wifi:192.168.1.88:8554'));
      expect(ctrl.activeDeviceLabel, equals('WiFi Phone (192.168.1.88)'));
      expect(startedHosts, equals(['192.168.1.88']));
    });

    test('out-of-order ADB hotplug refresh keeps only newest device list', () async {
      final firstRefresh = Completer<http.Response>();
      int call = 0;

      final client = MockClient((req) {
        if (req.url.path == '/api/adb/devices') {
          call++;
          if (call == 1) {
            return firstRefresh.future;
          }
          return Future.value(
            http.Response(
              jsonEncode([
                {'id': 'NEW_USB', 'model': 'Pixel 9 Pro'}
              ]),
              200,
            ),
          );
        }
        return Future.value(http.Response('{}', 200));
      });

      final ctrl = AwcController(
        httpClient: client,
        initialPort: 45128,
        initialBackendReady: true,
      );
      addTearDown(ctrl.dispose);

      final r1 = ctrl.refreshAdbDevices();
      await Future<void>.delayed(Duration.zero);
      final r2 = ctrl.refreshAdbDevices();
      await r2;

      expect(ctrl.adbDevices.length, equals(1));
      expect(ctrl.adbDevices.first.id, equals('NEW_USB'));
      expect(ctrl.isLoadingAdb, isFalse);

      // First slow call resolves with empty list after hotplug already succeeded.
      firstRefresh.complete(http.Response(jsonEncode([]), 200));
      await r1;

      expect(ctrl.adbDevices.length, equals(1));
      expect(ctrl.adbDevices.first.id, equals('NEW_USB'));
      expect(ctrl.isLoadingAdb, isFalse);
    });

    test('stale phone /features response after stopStream is ignored', () async {
      final featuresCompleter = Completer<http.Response>();

      final client = MockClient((req) {
        if (req.url.path == '/features') {
          return featuresCompleter.future;
        }
        if (req.url.path == '/api/state') {
          return Future.value(http.Response(jsonEncode(_statePayload()), 200));
        }
        return Future.value(http.Response(jsonEncode({'ok': true}), 200));
      });

      final ctrl = AwcController(
        httpClient: client,
        initialPort: 45129,
        initialBackendReady: true,
      )
        ..streamRunning = true
        ..sessionState = 'streaming'
        ..hostIp = '192.168.1.66';
      addTearDown(ctrl.dispose);

      final syncFuture = ctrl.syncPhoneFeaturesForTest();
      await Future<void>.delayed(Duration.zero);

      await ctrl.stopStream();
      expect(ctrl.sessionState, equals('idle'));

      // Late /features arrives claiming screen mode & zoom bounds from stopped stream.
      featuresCompleter.complete(
        http.Response(
          jsonEncode({
            'input_source': 'screen',
            'zoom_min': 2.0,
            'zoom_max': 10.0,
          }),
          200,
        ),
      );
      await syncFuture;

      expect(ctrl.inputSource, equals('camera'));
      expect(ctrl.cameraControlAvailable, isFalse);
      expect(ctrl.zoomMin, equals(1.0));
    });
  });

  group('Telemetry deduplication and UI rebuild isolation', () {
    test('deduplicates identical telemetry and structural polls', () async {
      Map<String, dynamic> currentPayload = _statePayload();
      final client = MockClient((req) async {
        if (req.url.path == '/api/state') {
          return http.Response(jsonEncode(currentPayload), 200);
        }
        return http.Response('{}', 404);
      });

      final ctrl = AwcController(
        httpClient: client,
        initialPort: 45130,
        initialBackendReady: true,
      );
      addTearDown(ctrl.dispose);

      int structuralNotifies = 0;
      int telemetryNotifies = 0;
      ctrl.addListener(() => structuralNotifies++);
      ctrl.telemetry.addListener(() => telemetryNotifies++);

      // Repeated idle polls with identical zero metrics produce 0 notifications.
      for (int i = 0; i < 4; i++) {
        await ctrl.pollStateForTest();
      }
      expect(structuralNotifies, equals(1)); // initial receiver/cam snapshot change
      expect(telemetryNotifies, equals(0));
      expect(ctrl.telemetryTick.value, equals(0));

      // Streaming starts -> 1 structural + 1 telemetry notification.
      currentPayload = _statePayload(
        running: true,
        sessionState: 'streaming',
        sessionId: 1,
        streamSize: const [1920, 1080],
        fps: 60.0,
        bitrateMbps: 12.0,
        cpu: 4.2,
        decodeMs: 2.1,
        bufferMs: 3.4,
        audioActive: true,
        audioBufferMs: 42.0,
      );
      await ctrl.pollStateForTest();
      expect(structuralNotifies, equals(2));
      expect(telemetryNotifies, equals(1));
      expect(ctrl.telemetryTick.value, equals(1));

      // Three identical streaming polls -> 0 additional structural & 0 telemetry rebuilds.
      for (int i = 0; i < 3; i++) {
        await ctrl.pollStateForTest();
      }
      expect(structuralNotifies, equals(2));
      expect(telemetryNotifies, equals(1));
      expect(ctrl.telemetryTick.value, equals(1));

      // Telemetry-only change (FPS & bitrate) -> telemetry updates, 0 structural notifies.
      currentPayload = _statePayload(
        running: true,
        sessionState: 'streaming',
        sessionId: 1,
        streamSize: const [1920, 1080],
        fps: 120.0,
        bitrateMbps: 18.5,
        cpu: 5.1,
        decodeMs: 1.9,
        bufferMs: 2.8,
        audioActive: true,
        audioBufferMs: 40.0,
      );
      await ctrl.pollStateForTest();
      expect(structuralNotifies, equals(2));
      expect(telemetryNotifies, equals(2));
      expect(ctrl.telemetryTick.value, equals(2));
      expect(ctrl.telemetry.value.clientFps, equals(120.0));
      expect(ctrl.telemetry.value.bitrateMbps, equals(18.5));
    });

    testWidgets('DesktopShell telemetry updates refresh HUD text without structural rebuilds',
        (tester) async {
      tester.view.physicalSize = const Size(1440, 900);
      tester.view.devicePixelRatio = 1.0;
      addTearDown(tester.view.resetPhysicalSize);
      addTearDown(tester.view.resetDevicePixelRatio);

      Map<String, dynamic> payload = _statePayload(
        running: true,
        sessionState: 'streaming',
        sessionId: 1,
        streamSize: const [1920, 1080],
        fps: 60.0,
        bitrateMbps: 10.0,
        decodeMs: 2.0,
        bufferMs: 1.5,
      );
      final client = MockClient((req) async {
        if (req.url.path == '/api/state') {
          return http.Response(jsonEncode(payload), 200);
        }
        return http.Response('{}', 200);
      });

      final settings = AppSettings()
        ..language = AppLanguage.en
        ..liquidGlass = false
        ..blurEnabled = false;
      final ctrl = AwcController(
        httpClient: client,
        initialPort: 45131,
        initialBackendReady: true,
      )..previewEnabled = false;
      addTearDown(ctrl.dispose);
      addTearDown(settings.dispose);

      await ctrl.pollStateForTest();

      int structuralNotifies = 0;
      ctrl.addListener(() => structuralNotifies++);

      await tester.pumpWidget(
        MaterialApp(
          home: MiuixTheme(
            data: MiuixThemeData.of(Brightness.light),
            child: DesktopShell(
              settings: settings,
              controller: ctrl,
              initialTab: 1,
            ),
          ),
        ),
      );
      await tester.pump();
      expect(find.textContaining('60 FPS'), findsWidgets);

      // Update FPS/bitrate only -> HUD & dock subtitle update with 0 structural notifications.
      payload = _statePayload(
        running: true,
        sessionState: 'streaming',
        sessionId: 1,
        streamSize: const [1920, 1080],
        fps: 120.0,
        bitrateMbps: 16.4,
        decodeMs: 1.8,
        bufferMs: 1.2,
      );
      await ctrl.pollStateForTest();
      await tester.pump();

      expect(structuralNotifies, equals(0));
      expect(find.textContaining('120 FPS'), findsWidgets);
    });
  });
}
