import 'dart:async';
import 'dart:typed_data';
import 'package:flutter/material.dart';
import 'package:http/http.dart' as http;

/// Pure-Dart low-latency MJPEG stream renderer for awacast-core `/api/preview.mjpeg`.
class MjpegStreamView extends StatefulWidget {
  const MjpegStreamView({
    super.key,
    required this.url,
    required this.active,
    this.headers,
    this.placeholder,
  });

  final String url;
  final bool active;
  final Map<String, String>? headers;
  final Widget? placeholder;

  @override
  State<MjpegStreamView> createState() => _MjpegStreamViewState();
}

class _MjpegStreamViewState extends State<MjpegStreamView> {
  http.Client? _client;
  StreamSubscription<List<int>>? _sub;
  Uint8List? _frame;
  bool _disposed = false;

  @override
  void initState() {
    super.initState();
    if (widget.active) _connect();
  }

  @override
  void didUpdateWidget(covariant MjpegStreamView oldWidget) {
    super.didUpdateWidget(oldWidget);
    if (widget.active != oldWidget.active || widget.url != oldWidget.url) {
      _disconnect();
      if (widget.active) {
        _connect();
      } else {
        setState(() => _frame = null);
      }
    }
  }

  Future<void> _connect() async {
    _disconnect();
    final client = http.Client();
    _client = client;
    try {
      final req = http.Request('GET', Uri.parse(widget.url));
      if (widget.headers != null) {
        req.headers.addAll(widget.headers!);
      }
      final resp = await client.send(req);
      if (resp.statusCode != 200) return;

      final buffer = <int>[];
      int soi = -1;
      _sub = resp.stream.listen(
        (chunk) {
          buffer.addAll(chunk);
          // Scan for JPEG SOI (0xFF 0xD8) and EOI (0xFF 0xD9)
          while (true) {
            if (soi == -1) {
              for (int i = 0; i < buffer.length - 1; i++) {
                if (buffer[i] == 0xFF && buffer[i + 1] == 0xD8) {
                  soi = i;
                  break;
                }
              }
              if (soi == -1) {
                if (buffer.length > 4) buffer.removeRange(0, buffer.length - 2);
                break;
              }
            }
            int eoi = -1;
            for (int i = soi + 2; i < buffer.length - 1; i++) {
              if (buffer[i] == 0xFF && buffer[i + 1] == 0xD9) {
                eoi = i + 2;
                break;
              }
            }
            if (eoi == -1) break;
            final jpeg = Uint8List.fromList(buffer.sublist(soi, eoi));
            buffer.removeRange(0, eoi);
            soi = -1;
            if (!_disposed && mounted) {
              setState(() => _frame = jpeg);
            }
          }
        },
        onError: (_) => _scheduleReconnect(),
        onDone: () => _scheduleReconnect(),
        cancelOnError: true,
      );
    } catch (_) {
      _scheduleReconnect();
    }
  }

  void _scheduleReconnect() {
    if (_disposed || !mounted || !widget.active) return;
    Future.delayed(const Duration(milliseconds: 900), () {
      if (!_disposed && mounted && widget.active) _connect();
    });
  }

  void _disconnect() {
    _sub?.cancel();
    _sub = null;
    _client?.close();
    _client = null;
  }

  @override
  void dispose() {
    _disposed = true;
    _disconnect();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final frame = _frame;
    if (!widget.active || frame == null) {
      return widget.placeholder ?? const SizedBox.shrink();
    }
    return Image.memory(
      frame,
      gaplessPlayback: true,
      fit: BoxFit.contain,
      filterQuality: FilterQuality.medium,
    );
  }
}
