import 'package:flutter/material.dart';
import '../../core/app_settings.dart';
import '../../core/app_strings.dart';
import '../../core/awc_controller.dart';
import '../adaptive_kit.dart';
import '../smooth_scroll.dart';

class VideoPage extends StatelessWidget {
  const VideoPage({
    super.key,
    required this.settings,
    required this.controller,
  });

  final AppSettings settings;
  final AwcController controller;

  static const _resolutions = [
    (2560, 1440, '2560 × 1440 (1440p)'),
    (1920, 1080, '1920 × 1080 (1080p)'),
    (1280, 720, '1280 × 720 (720p)'),
    (960, 540, '960 × 540 (540p)'),
    (640, 480, '640 × 480 (480p)'),
  ];
  static const _rotations = [0, 90, 180, 270];
  static const _fpsOptions = [0, 165, 144, 120, 90, 60, 30, 24, 15];
  static const _decoders = ['auto', 'hardware', 'software'];
  static const _transports = ['auto', 'tcp', 'udp'];

  @override
  Widget build(BuildContext context) {
    final s = AppStrings(zh: settings.isZh);
    final cs = Theme.of(context).colorScheme;

    return SmoothDesktopScrollView(
      maxWidth: 1020,
      padding: const EdgeInsets.fromLTRB(24, 16, 24, 168),
      blurEnabled: settings.effectiveBlur,
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Text(
            s.navVideo,
            style: TextStyle(
              fontSize: 26,
              fontWeight: FontWeight.w800,
              letterSpacing: -0.3,
              color: cs.onSurface,
            ),
          ),
          const SizedBox(height: 12),
          // Structural config cards (do not rebuild on 650ms telemetry ticks)
          ListenableBuilder(
            listenable: controller,
            builder: (context, _) {
              final resIdx = _resolutions
                  .indexWhere((r) =>
                      r.$1 == controller.camWidth &&
                      r.$2 == controller.camHeight)
                  .clamp(0, _resolutions.length - 1);
              final rotIdx = _rotations
                  .indexOf(controller.camRotation)
                  .clamp(0, _rotations.length - 1);
              final fpsIdx = _fpsOptions
                  .indexOf(controller.targetFps)
                  .clamp(0, _fpsOptions.length - 1);
              final decIdx = _decoders
                  .indexOf(controller.decoderPref)
                  .clamp(0, _decoders.length - 1);
              final trIdx = _transports
                  .indexOf(controller.rtspTransport)
                  .clamp(0, _transports.length - 1);

              final camCol = Column(
                crossAxisAlignment: CrossAxisAlignment.stretch,
                children: [
                  AdaptiveSectionTitle(s.secVirtualCam, settings: settings),
                  AdaptiveGroupCard(
                    settings: settings,
                    children: [
                      AdaptiveSwitchTile(
                        settings: settings,
                        title: s.enableVirtualCam,
                        summary: controller.camError ?? s.enableVirtualCamSub,
                        value: controller.camRunning,
                        onChanged: controller.setVirtualCamEnabled,
                      ),
                      AdaptiveDropdownTile(
                        settings: settings,
                        title: s.camResolution,
                        items: _resolutions.map((e) => e.$3).toList(),
                        selectedIndex: resIdx,
                        onSelected: (i) => controller.updateVirtualCamConfig(
                          width: _resolutions[i].$1,
                          height: _resolutions[i].$2,
                        ),
                      ),
                      AdaptiveDropdownTile(
                        settings: settings,
                        title: s.camOrientation,
                        items: _rotations.map((e) => '$e°').toList(),
                        selectedIndex: rotIdx,
                        onSelected: (i) => controller.updateVirtualCamConfig(
                            rotation: _rotations[i]),
                      ),
                      AdaptiveDropdownTile(
                        settings: settings,
                        title: s.targetFps,
                        items: _fpsOptions
                            .map((f) => f == 0 ? s.fpsAuto : '$f FPS')
                            .toList(),
                        selectedIndex: fpsIdx,
                        onSelected: (i) =>
                            controller.setTargetFps(_fpsOptions[i]),
                      ),
                    ],
                  ),
                ],
              );

              final pipeCol = Column(
                crossAxisAlignment: CrossAxisAlignment.stretch,
                children: [
                  AdaptiveSectionTitle(s.secPipeline, settings: settings),
                  AdaptiveGroupCard(
                    settings: settings,
                    children: [
                      AdaptiveDropdownTile(
                        settings: settings,
                        title: s.decoderMode,
                        summary:
                            'Active: ${controller.decoderRunningMode.toUpperCase()}',
                        items: const [
                          'Auto (GPU → CPU)',
                          'Hardware (NVDEC / D3D11VA)',
                          'Software (CPU)',
                        ],
                        selectedIndex: decIdx,
                        onSelected: (i) =>
                            controller.setDecoderMode(_decoders[i]),
                      ),
                      AdaptiveSwitchTile(
                        settings: settings,
                        title: s.lowLatencyMode,
                        summary: s.lowLatencySub,
                        value: controller.lowLatencyMode,
                        onChanged: controller.setLowLatency,
                      ),
                      AdaptiveDropdownTile(
                        settings: settings,
                        title: s.rtspTransport,
                        items: const [
                          'Auto',
                          'TCP (Stable)',
                          'UDP (Lowest Latency)',
                        ],
                        selectedIndex: trIdx,
                        onSelected: (i) =>
                            controller.setRtspTransport(_transports[i]),
                      ),
                    ],
                  ),
                ],
              );

              return LayoutBuilder(
                builder: (context, constraints) {
                  if (constraints.maxWidth < 760) {
                    return Column(
                      crossAxisAlignment: CrossAxisAlignment.stretch,
                      children: [camCol, const SizedBox(height: 10), pipeCol],
                    );
                  }
                  return Row(
                    crossAxisAlignment: CrossAxisAlignment.start,
                    children: [
                      Expanded(child: camCol),
                      const SizedBox(width: 18),
                      Expanded(child: pipeCol),
                    ],
                  );
                },
              );
            },
          ),

          const SizedBox(height: 8),
          AdaptiveSectionTitle(s.secLiveStats, settings: settings),
          // Leaf telemetry listener — only this card repaints every 650ms
          ValueListenableBuilder<int>(
            valueListenable: controller.telemetryTick,
            builder: (context, _, _) {
              return AdaptiveGroupCard(
                settings: settings,
                padding: const EdgeInsets.all(16),
                children: [
                  Wrap(
                    spacing: 12,
                    runSpacing: 12,
                    children: [
                      _MetricTile('FPS', controller.clientFps.toStringAsFixed(1)),
                      _MetricTile('Bitrate',
                          '${controller.bitrateMbps.toStringAsFixed(2)} Mbps'),
                      _MetricTile(
                        controller.latencyMode == 'e2e_estimated'
                            ? (controller.encodeMs > 0
                                ? (settings.isZh ? '估算总延迟' : 'Est. E2E')
                                : (settings.isZh ? '传输+解码' : 'Transport+Decode'))
                            : (settings.isZh ? '本地解码延迟' : 'Local Pipe'),
                        controller.latencyMode == 'e2e_estimated'
                            ? (controller.encodeMs > 0
                                ? '~${controller.totalLatencyMs.toStringAsFixed(0)} ms'
                                : '${controller.totalLatencyMs.toStringAsFixed(1)} ms')
                            : '${controller.decodePipelineMs.toStringAsFixed(1)} ms',
                      ),
                      if (controller.encodeMs > 0)
                        _MetricTile(
                          settings.isZh ? '编码 (手机)' : 'Encode',
                          '${controller.encodeMs.toStringAsFixed(1)} ms',
                        ),
                      _MetricTile(
                        settings.isZh ? '传输 (RTT/2)' : 'Transport',
                        controller.transportMs > 0
                            ? '${controller.transportMs.toStringAsFixed(1)} ms'
                            : '—',
                      ),
                      _MetricTile(
                        settings.isZh ? '解码' : 'Decode',
                        '${controller.decodeMs.toStringAsFixed(1)} ms',
                      ),
                      _MetricTile(
                        settings.isZh ? '缓冲' : 'Buffer',
                        '${controller.bufferMs.toStringAsFixed(1)} ms',
                      ),
                      _MetricTile('VC Handoff',
                          '${controller.vcHandoffMs.toStringAsFixed(1)} ms'),
                      _MetricTile(
                          'CPU', '${controller.clientCpu.toStringAsFixed(1)}%'),
                      _MetricTile('Dropped', '${controller.droppedFrames}'),
                    ],
                  ),
                ],
              );
            },
          ),
        ],
      ),
    );
  }
}

class _MetricTile extends StatelessWidget {
  const _MetricTile(this.label, this.value);
  final String label;
  final String value;

  @override
  Widget build(BuildContext context) {
    final cs = Theme.of(context).colorScheme;
    return Container(
      width: 132,
      padding: const EdgeInsets.symmetric(horizontal: 14, vertical: 10),
      decoration: BoxDecoration(
        color: cs.surfaceContainerLowest,
        borderRadius: BorderRadius.circular(14),
        border: Border.all(color: cs.outlineVariant.withValues(alpha: 0.5)),
      ),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Text(
            label,
            style: TextStyle(
              fontSize: 11.5,
              color: cs.onSurfaceVariant,
              fontWeight: FontWeight.w500,
            ),
          ),
          const SizedBox(height: 4),
          Text(
            value,
            style: TextStyle(
              fontSize: 16,
              fontWeight: FontWeight.w800,
              color: cs.onSurface,
            ),
          ),
        ],
      ),
    );
  }
}
