import 'dart:async';
import 'dart:typed_data';
import 'package:awacast_desktop/ui/mjpeg_view.dart';
import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:http/http.dart' as http;

// Minimal valid 1x1 JPEG image bytes (SOI 0xFF 0xD8 .. EOI 0xFF 0xD9).
final Uint8List _kSampleJpeg = Uint8List.fromList([
  0xFF, 0xD8, 0xFF, 0xE0, 0x00, 0x10, 0x4A, 0x46, 0x49, 0x46, 0x00, 0x01,
  0x01, 0x00, 0x00, 0x01, 0x00, 0x01, 0x00, 0x00, 0xFF, 0xDB, 0x00, 0x43,
  0x00, 0x03, 0x02, 0x02, 0x03, 0x02, 0x02, 0x03, 0x03, 0x03, 0x03, 0x04,
  0x03, 0x03, 0x04, 0x05, 0x08, 0x05, 0x05, 0x04, 0x04, 0x05, 0x0A, 0x07,
  0x07, 0x06, 0x08, 0x0C, 0x0A, 0x0C, 0x0C, 0x0B, 0x0A, 0x0B, 0x0B, 0x0D,
  0x0E, 0x12, 0x10, 0x0D, 0x0E, 0x11, 0x0E, 0x0B, 0x0B, 0x10, 0x16, 0x10,
  0x11, 0x13, 0x14, 0x15, 0x15, 0x15, 0x0C, 0x0F, 0x17, 0x18, 0x16, 0x14,
  0x18, 0x12, 0x14, 0x15, 0x14, 0xFF, 0xC0, 0x00, 0x0B, 0x08, 0x00, 0x01,
  0x00, 0x01, 0x01, 0x01, 0x11, 0x00, 0xFF, 0xC4, 0x00, 0x14, 0x00, 0x01,
  0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
  0x00, 0x00, 0x00, 0x08, 0xFF, 0xC4, 0x00, 0x14, 0x10, 0x01, 0x00, 0x00,
  0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
  0x00, 0x00, 0xFF, 0xDA, 0x00, 0x08, 0x01, 0x01, 0x00, 0x00, 0x3F, 0x00,
  0x7F, 0x00, 0xFF, 0xD9,
]);

class _FakeStreamClient extends http.BaseClient {
  _FakeStreamClient(this._onSend);

  final Future<http.StreamedResponse> Function(http.BaseRequest req) _onSend;
  bool closed = false;

  @override
  Future<http.StreamedResponse> send(http.BaseRequest request) =>
      _onSend(request);

  @override
  void close() {
    closed = true;
    super.close();
  }
}

void main() {
  testWidgets('MjpegStreamView decodes split SOI/EOI markers across chunks',
      (tester) async {
    final streamCtrl = StreamController<List<int>>();
    late _FakeStreamClient fakeClient;

    await tester.pumpWidget(
      MaterialApp(
        home: MjpegStreamView(
          url: 'http://127.0.0.1:9999/api/preview.mjpeg',
          active: true,
          placeholder: const Text('IDLE'),
          clientFactory: () {
            fakeClient = _FakeStreamClient(
              (_) async => http.StreamedResponse(streamCtrl.stream, 200),
            );
            return fakeClient;
          },
        ),
      ),
    );
    await tester.pump();
    expect(find.text('IDLE'), findsOneWidget);

    // Split right across SOI (0xFF | 0xD8) and EOI (0xFF | 0xD9).
    streamCtrl.add([0x2D, 0x2D, 0xFF]);
    await tester.pump();
    await tester.pump();
    streamCtrl.add(_kSampleJpeg.sublist(1, _kSampleJpeg.length - 1));
    await tester.pump();
    await tester.pump();
    expect(find.text('IDLE'), findsOneWidget);

    streamCtrl.add([0xD9]);
    await tester.pump();
    await tester.pump();
    expect(find.byType(Image), findsOneWidget);

    await tester.pumpWidget(const SizedBox.shrink());
    expect(fakeClient.closed, isTrue);
    expect(streamCtrl.hasListener, isFalse);
    unawaited(streamCtrl.close());
  });

  testWidgets(
      'MjpegStreamView disposes cleanly while HTTP headers are pending (rapid route switch)',
      (tester) async {
    final sendCompleter = Completer<http.StreamedResponse>();
    final streamCtrl = StreamController<List<int>>();
    late _FakeStreamClient fakeClient;

    await tester.pumpWidget(
      MaterialApp(
        home: MjpegStreamView(
          url: 'http://127.0.0.1:9999/api/preview.mjpeg',
          active: true,
          clientFactory: () {
            fakeClient = _FakeStreamClient((_) => sendCompleter.future);
            return fakeClient;
          },
        ),
      ),
    );
    await tester.pump();

    // Unmount immediately (rapid tab switch) before server responds.
    await tester.pumpWidget(const SizedBox.shrink());
    expect(fakeClient.closed, isTrue);

    // Server responds late -> must NOT subscribe or call setState.
    sendCompleter.complete(http.StreamedResponse(streamCtrl.stream, 200));
    await tester.pump();
    expect(streamCtrl.hasListener, isFalse);
    unawaited(streamCtrl.close());
  });

  testWidgets('MjpegStreamView cancels pending reconnect timer on dispose and active=false',
      (tester) async {
    int connectAttempts = 0;

    await tester.pumpWidget(
      MaterialApp(
        home: MjpegStreamView(
          url: 'http://127.0.0.1:9999/api/preview.mjpeg',
          active: true,
          reconnectDelay: const Duration(milliseconds: 200),
          clientFactory: () {
            connectAttempts++;
            return _FakeStreamClient(
              (_) async => http.StreamedResponse(const Stream.empty(), 503),
            );
          },
        ),
      ),
    );
    await tester.pump();
    expect(connectAttempts, equals(1));

    // Toggle inactive before reconnectDelay fires -> timer must be cancelled.
    await tester.pumpWidget(
      MaterialApp(
        home: MjpegStreamView(
          url: 'http://127.0.0.1:9999/api/preview.mjpeg',
          active: false,
          reconnectDelay: const Duration(milliseconds: 200),
          clientFactory: () {
            connectAttempts++;
            return _FakeStreamClient(
              (_) async => http.StreamedResponse(const Stream.empty(), 503),
            );
          },
        ),
      ),
    );
    await tester.pump(const Duration(milliseconds: 500));
    expect(connectAttempts, equals(1));
  });

  testWidgets('MjpegStreamView caps corrupt EOI-less stream and recovers on valid JPEG',
      (tester) async {
    final streamCtrl = StreamController<List<int>>();

    await tester.pumpWidget(
      MaterialApp(
        home: MjpegStreamView(
          url: 'http://127.0.0.1:9999/api/preview.mjpeg',
          active: true,
          placeholder: const Text('IDLE'),
          clientFactory: () => _FakeStreamClient(
            (_) async => http.StreamedResponse(streamCtrl.stream, 200),
          ),
        ),
      ),
    );
    await tester.pump();

    // Send SOI followed by > 8 MiB without EOI to trigger buffer cap reset.
    streamCtrl.add([0xFF, 0xD8]);
    final junkChunk = Uint8List(2 * 1024 * 1024);
    for (int i = 0; i < 5; i++) {
      streamCtrl.add(junkChunk);
    }
    await tester.pump();
    expect(find.text('IDLE'), findsOneWidget);

    // Next valid JPEG must still decode and render cleanly.
    streamCtrl.add(_kSampleJpeg);
    await tester.pump();
    await tester.pump();
    expect(find.byType(Image), findsOneWidget);

    await tester.pumpWidget(const SizedBox.shrink());
    unawaited(streamCtrl.close());
  });
}
