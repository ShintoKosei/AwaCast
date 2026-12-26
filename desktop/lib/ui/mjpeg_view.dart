import 'dart:async';
import 'dart:typed_data';
import 'package:flutter/foundation.dart';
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
    this.clientFactory,
    this.reconnectDelay = const Duration(milliseconds: 900),
  });

  final String url;
  final bool active;
  final Map<String, String>? headers;
  final Widget? placeholder;
  final http.Client Function()? clientFactory;
  final Duration reconnectDelay;

  @override
  State<MjpegStreamView> createState() => _MjpegStreamViewState();
}

class _MjpegStreamViewState extends State<MjpegStreamView> {
  static const int _kMaxBufferBytes = 8 * 1024 * 1024;

  http.Client? _client;
  StreamSubscription<List<int>>? _sub;
  Timer? _reconnectTimer;
  Uint8List? _frame;
  int _connectionGen = 0;
  bool _disposed = false;

  @override
  void initState() {
    super.initState();
    if (widget.active) unawaited(_connect());
  }

  @override
  void didUpdateWidget(covariant MjpegStreamView oldWidget) {
    super.didUpdateWidget(oldWidget);
    if (widget.active != oldWidget.active ||
        widget.url != oldWidget.url ||
        !mapEquals(widget.headers, oldWidget.headers)) {
      _disconnect();
      if (widget.active) {
        unawaited(_connect());
      } else if (_frame != null) {
        setState(() => _frame = null);
      }
    }
  }

  Future<void> _connect() async {
    _disconnect();
    if (_disposed || !mounted || !widget.active) return;

    final gen = _connectionGen;
    final client = (widget.clientFactory ?? http.Client.new)();
    _client = client;

    try {
      final req = http.Request('GET', Uri.parse(widget.url));
      if (widget.headers != null) {
        req.headers.addAll(widget.headers!);
      }
      final resp = await client.send(req);
      if (_disposed || !mounted || !widget.active || gen != _connectionGen) {
        client.close();
        if (_client == client) _client = null;
        return;
      }
      if (resp.statusCode != 200) {
        client.close();
        if (_client == client) _client = null;
        _scheduleReconnect(gen);
        return;
      }

      final builder = BytesBuilder(copy: false);
      int soi = -1;
      int scanPos = 0;

      _sub = resp.stream.listen(
        (chunk) {
          if (_disposed || !mounted || !widget.active || gen != _connectionGen) {
            return;
          }
          if (chunk.isEmpty) return;

          builder.add(chunk);
          if (builder.length > _kMaxBufferBytes) {
            // Drop corrupted or EOI-less stream data instead of growing unboundedly.
            builder.clear();
            soi = -1;
            scanPos = 0;
            return;
          }

          final bytes = builder.toBytes();
          int consumed = 0;
          Uint8List? latestFrame;
          int searchFrom = scanPos;

          // Scan for JPEG SOI (0xFF 0xD8) and EOI (0xFF 0xD9), keeping only the
          // newest complete frame if multiple frames arrived in the same chunk.
          while (true) {
            if (soi == -1) {
              final start = searchFrom > consumed ? searchFrom : consumed;
              for (int i = start; i < bytes.length - 1; i++) {
                if (bytes[i] == 0xFF && bytes[i + 1] == 0xD8) {
                  soi = i;
                  searchFrom = i + 2;
                  break;
                }
              }
              if (soi == -1) {
                consumed = bytes.length > 1 ? bytes.length - 1 : 0;
                searchFrom = consumed;
                break;
              }
            }

            int eoi = -1;
            final eoiStart = searchFrom > soi + 2 ? searchFrom : soi + 2;
            for (int i = eoiStart; i < bytes.length - 1; i++) {
              if (bytes[i] == 0xFF && bytes[i + 1] == 0xD9) {
                eoi = i + 2;
                break;
              }
            }
            if (eoi == -1) {
              searchFrom = bytes.length > soi + 2 ? bytes.length - 1 : soi + 2;
              break;
            }

            latestFrame = Uint8List.fromList(bytes.sublist(soi, eoi));
            consumed = eoi;
            soi = -1;
            searchFrom = consumed;
          }

          builder.clear();
          if (consumed < bytes.length) {
            builder.add(Uint8List.sublistView(bytes, consumed));
            if (soi != -1) {
              soi -= consumed;
            }
            scanPos = (searchFrom - consumed).clamp(0, bytes.length - consumed);
          } else {
            soi = -1;
            scanPos = 0;
          }

          if (latestFrame != null &&
              !_disposed &&
              mounted &&
              widget.active &&
              gen == _connectionGen) {
            setState(() => _frame = latestFrame);
          }
        },
        onError: (_) {
          if (gen == _connectionGen) {
            _closeTransportOnly();
            _scheduleReconnect(gen);
          }
        },
        onDone: () {
          if (gen == _connectionGen) {
            _closeTransportOnly();
            _scheduleReconnect(gen);
          }
        },
        cancelOnError: true,
      );
    } catch (_) {
      if (gen == _connectionGen) {
        _closeTransportOnly();
        _scheduleReconnect(gen);
      } else {
        client.close();
      }
    }
  }

  void _closeTransportOnly() {
    final sub = _sub;
    _sub = null;
    if (sub != null) {
      unawaited(sub.cancel());
    }
    final client = _client;
    _client = null;
    client?.close();
  }

  void _scheduleReconnect(int gen) {
    if (_disposed || !mounted || !widget.active || gen != _connectionGen) {
      return;
    }
    _reconnectTimer?.cancel();
    _reconnectTimer = Timer(widget.reconnectDelay, () {
      _reconnectTimer = null;
      if (!_disposed && mounted && widget.active && gen == _connectionGen) {
        unawaited(_connect());
      }
    });
  }

  void _disconnect() {
    _connectionGen++;
    _reconnectTimer?.cancel();
    _reconnectTimer = null;
    _closeTransportOnly();
  }

  @override
  void dispose() {
    _disposed = true;
    _disconnect();
    _frame = null;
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
