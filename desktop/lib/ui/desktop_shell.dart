import 'dart:async';
import 'dart:io';
import 'dart:ui' as ui;
import 'package:flutter/material.dart';
import 'package:flutter/rendering.dart';
import 'package:flutter_miuix/miuix.dart';
import '../core/app_settings.dart';
import '../core/app_strings.dart';
import '../core/awc_controller.dart';
import '../core/window_bridge.dart';
import 'adaptive_kit.dart';
import 'app_icons.dart';
import 'pages/audio_page.dart';
import 'pages/devices_page.dart';
import 'pages/preview_page.dart';
import 'pages/settings_page.dart';
import 'pages/video_page.dart';
import 'smooth_scroll.dart';

class DesktopShell extends StatefulWidget {
  const DesktopShell({
    super.key,
    required this.settings,
    required this.controller,
    this.initialTab = 0,
    this.screenshotPath,
  });

  final AppSettings settings;
  final AwcController controller;
  final int initialTab;
  final String? screenshotPath;

  @override
  State<DesktopShell> createState() => _DesktopShellState();
}

class _DesktopShellState extends State<DesktopShell> {
  late int _selectedIndex;
  bool _isMaximized = false;
  bool _sidebarExpanded = true;
  late final MiuixLayerBackdrop _backdrop;
  final GlobalKey _rootShotKey = GlobalKey();
  Timer? _screenshotTimer;

  @override
  void initState() {
    super.initState();
    _selectedIndex = widget.initialTab.clamp(0, 4);
    _backdrop = MiuixLayerBackdrop();
    if (widget.screenshotPath != null) {
      _screenshotTimer = Timer(
        const Duration(milliseconds: 1600),
        _captureAndExit,
      );
    }
  }

  Future<void> _captureAndExit() async {
    if (!mounted) return;
    try {
      final boundary = _rootShotKey.currentContext?.findRenderObject()
          as RenderRepaintBoundary?;
      if (boundary != null && widget.screenshotPath != null) {
        final img = await boundary.toImage(pixelRatio: 1.5);
        final data = await img.toByteData(format: ui.ImageByteFormat.png);
        if (data != null) {
          final f = File(widget.screenshotPath!);
          f.parent.createSync(recursive: true);
          f.writeAsBytesSync(data.buffer.asUint8List());
        }
      }
    } catch (_) {}
    if (!mounted) return;
    await widget.controller.shutdown();
    await WindowBridge.close();
  }

  @override
  void dispose() {
    _screenshotTimer?.cancel();
    _backdrop.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final settings = widget.settings;
    final ctrl = widget.controller;
    final s = AppStrings(zh: settings.isZh);
    final cs = Theme.of(context).colorScheme;

    final navItems = [
      (AppIcons.devices(settings), s.navDevices),
      (AppIcons.preview(settings), s.navPreview),
      (AppIcons.video(settings), s.navVideo),
      (AppIcons.audio(settings), s.navAudio),
      (AppIcons.settings(settings), s.navSettings),
    ];

    final pages = [
      DevicesPage(
        settings: settings,
        controller: ctrl,
        onJumpPreview: () => setState(() => _selectedIndex = 1),
      ),
      PreviewPage(
        settings: settings,
        controller: ctrl,
        backdrop: _backdrop,
      ),
      VideoPage(settings: settings, controller: ctrl),
      AudioPage(settings: settings, controller: ctrl),
      SettingsPage(settings: settings, controller: ctrl),
    ];

    return RepaintBoundary(
      key: _rootShotKey,
      child: Material(
      color: cs.surface,
      child: MiuixScaffold(
        containerColor: Colors.transparent,
        content: (_) => Column(
          children: [
            RepaintBoundary(
              child: _buildTitleBar(
                context,
                settings,
                ctrl,
                s,
                navItems[_selectedIndex].$2,
              ),
            ),
            Expanded(
              child: Row(
                children: [
                  RepaintBoundary(
                    child: _buildSidebar(context, settings, navItems),
                  ),
                  Expanded(
                    child: Stack(
                      children: [
                        Positioned.fill(
                          child: FadeThroughSwitcher(
                            duration: const Duration(milliseconds: 200),
                            enterOffsetY: 8.0,
                            child: KeyedSubtree(
                              key: ValueKey(_selectedIndex),
                              child: pages[_selectedIndex],
                            ),
                          ),
                        ),
                        // Mode-aware persistent bottom floating control dock
                        Positioned(
                          left: 24,
                          right: 24,
                          bottom: 14,
                          child: Center(
                            child: ConstrainedBox(
                              constraints: const BoxConstraints(maxWidth: 820),
                              child: ListenableBuilder(
                                listenable: ctrl,
                                builder: (ctx, _) => _buildFloatingDock(
                                  ctx,
                                  settings,
                                  ctrl,
                                  s,
                                ),
                              ),
                            ),
                          ),
                        ),
                      ],
                    ),
                  ),
                ],
              ),
            ),
          ],
        ),
      ),
      ),
    );
  }

  Widget _buildTitleBar(
    BuildContext context,
    AppSettings settings,
    AwcController ctrl,
    AppStrings s,
    String pageTitle,
  ) {
    final cs = Theme.of(context).colorScheme;
    final isDark = Theme.of(context).brightness == Brightness.dark;
    final isMiuix = settings.isMiuix;
    final blurOn = settings.effectiveBlur;

    final Widget titleBarBody = Container(
      height: 46,
      padding: const EdgeInsets.only(left: 16, right: 8),
      decoration: BoxDecoration(
        color: blurOn
            ? cs.surface.withValues(alpha: isDark ? 0.72 : 0.78)
            : cs.surface,
        border: Border(
          bottom: BorderSide(
            color: cs.outlineVariant.withValues(alpha: 0.32),
          ),
        ),
      ),
      child: Row(
        children: [
          ClipRRect(
            borderRadius: BorderRadius.circular(7),
            child: Image.asset(
              'assets/awacast_icon.png',
              width: 26,
              height: 26,
              filterQuality: FilterQuality.medium,
            ),
          ),
            const SizedBox(width: 10),
            Text(
              s.appTitle,
              style: TextStyle(
                fontSize: 13.5,
                fontWeight: FontWeight.w700,
                color: cs.onSurface,
              ),
            ),
            const SizedBox(width: 8),
            Text(
              '·  $pageTitle',
              style: TextStyle(
                fontSize: 13,
                fontWeight: FontWeight.w500,
                color: cs.onSurfaceVariant,
              ),
            ),
            const Spacer(),
            Container(
              padding: const EdgeInsets.symmetric(horizontal: 10, vertical: 4),
              decoration: BoxDecoration(
                color: cs.primaryContainer.withValues(alpha: 0.7),
                borderRadius: BorderRadius.circular(999),
              ),
              child: Text(
                isMiuix
                    ? 'Miuix ${settings.miuixVersion.name.toUpperCase()}'
                    : 'Material 3e',
                style: TextStyle(
                  fontSize: 11,
                  fontWeight: FontWeight.w700,
                  color: cs.onPrimaryContainer,
                ),
              ),
            ),
            const SizedBox(width: 12),
            // Isolated engine status indicator (structural state only — zero telemetry churn)
            ListenableBuilder(
              listenable: ctrl,
              builder: (_, _) {
                final dotColor = !ctrl.backendReady
                    ? const Color(0xFFD97706)
                    : (ctrl.streamRunning || ctrl.receiverPublisherConnected)
                        ? const Color(0xFF10B981)
                        : cs.outline;
                final label = !ctrl.backendReady
                    ? s.backendStarting
                    : ctrl.streamRunning
                        ? s.streaming
                        : (ctrl.receiverRunning
                            ? (settings.isZh ? '监听中' : 'Listening')
                            : s.backendReady);
                return Row(
                  mainAxisSize: MainAxisSize.min,
                  children: [
                    Container(
                      width: 7,
                      height: 7,
                      decoration: BoxDecoration(
                        shape: BoxShape.circle,
                        color: dotColor,
                      ),
                    ),
                    const SizedBox(width: 6),
                    Text(
                      label,
                      style: TextStyle(
                        fontSize: 11.5,
                        color: cs.onSurfaceVariant,
                      ),
                    ),
                  ],
                );
              },
            ),
            const SizedBox(width: 12),
            _WindowCaptionBtn(
              icon: Icons.remove_rounded,
              onTap: WindowBridge.minimize,
              color: cs.onSurface,
            ),
            _WindowCaptionBtn(
              icon: _isMaximized
                  ? Icons.filter_none_rounded
                  : Icons.crop_square_rounded,
              iconSize: _isMaximized ? 13 : 15,
              onTap: () async {
                final max = await WindowBridge.toggleMaximize();
                if (mounted) setState(() => _isMaximized = max);
              },
              color: cs.onSurface,
            ),
            _WindowCaptionBtn(
              icon: Icons.close_rounded,
              isClose: true,
              onTap: () async {
                await ctrl.shutdown();
                await WindowBridge.close();
              },
              color: cs.onSurface,
            ),
          ],
        ),
    );

    return GestureDetector(
      behavior: HitTestBehavior.translucent,
      onPanStart: (_) => WindowBridge.startDragging(),
      onDoubleTap: () async {
        final max = await WindowBridge.toggleMaximize();
        if (mounted) setState(() => _isMaximized = max);
      },
      child: blurOn
          ? ClipRect(
              child: BackdropFilter(
                filter: ui.ImageFilter.blur(sigmaX: 16, sigmaY: 16),
                child: titleBarBody,
              ),
            )
          : titleBarBody,
    );
  }

  Widget _buildSidebar(
    BuildContext context,
    AppSettings settings,
    List<(IconData, String)> items,
  ) {
    final cs = Theme.of(context).colorScheme;
    final isDark = Theme.of(context).brightness == Brightness.dark;
    final width = _sidebarExpanded ? 216.0 : 72.0;
    const itemHeight = 46.0;
    const itemGap = 6.0;

    return AnimatedContainer(
      duration: const Duration(milliseconds: 220),
      curve: const Cubic(0.2, 0.9, 0.2, 1.0),
      width: width,
      padding: const EdgeInsets.fromLTRB(12, 12, 12, 16),
      decoration: BoxDecoration(
        color: cs.surfaceContainerLow,
        border: Border(
          right: BorderSide(
            color: cs.outlineVariant.withValues(alpha: isDark ? 0.38 : 0.55),
          ),
        ),
      ),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          // Collapse toggle pinned on the exact same 48px icon axis (center=36px in 72px rail)
          // so rapid clicks never shift the button under the cursor.
          Align(
            alignment: Alignment.centerLeft,
            child: SizedBox(
              width: 46,
              height: 36,
              child: InteractiveSurface(
                onTap: () =>
                    setState(() => _sidebarExpanded = !_sidebarExpanded),
                borderRadius: BorderRadius.circular(11),
                child: Center(
                  child: AppIcon(
                    _sidebarExpanded
                        ? AppIcons.menuOpen(settings)
                        : AppIcons.menu(settings),
                    settings: settings,
                    size: 18,
                    color: cs.onSurfaceVariant,
                  ),
                ),
              ),
            ),
          ),
          const SizedBox(height: 10),
          SizedBox(
            height: items.length * (itemHeight + itemGap),
            child: Stack(
              children: [
                // Smooth sliding active capsule indicator
                AnimatedPositioned(
                  duration: const Duration(milliseconds: 220),
                  curve: const Cubic(0.16, 1.0, 0.3, 1.0),
                  top: _selectedIndex * (itemHeight + itemGap),
                  left: 0,
                  right: 0,
                  height: itemHeight,
                  child: Container(
                    decoration: BoxDecoration(
                      color: cs.primaryContainer,
                      borderRadius: BorderRadius.circular(14),
                      border: Border.all(
                        color: cs.primary.withValues(alpha: 0.22),
                      ),
                    ),
                  ),
                ),
                Column(
                  children: List.generate(items.length, (i) {
                    final sel = _selectedIndex == i;
                    final targetIconColor =
                        sel ? cs.onPrimaryContainer : cs.onSurfaceVariant;
                    return Padding(
                      padding: const EdgeInsets.only(bottom: itemGap),
                      child: SizedBox(
                        height: itemHeight,
                        child: InteractiveSurface(
                          onTap: () => setState(() => _selectedIndex = i),
                          borderRadius: BorderRadius.circular(14),
                          color: Colors.transparent,
                          hoverColor: sel
                              ? Colors.transparent
                              : cs.primary.withValues(alpha: 0.07),
                          hoverBorderColor: sel
                              ? Colors.transparent
                              : cs.primary.withValues(alpha: 0.20),
                          child: ClipRect(
                            child: Row(
                              children: [
                                // Fixed 44px icon column (fits 45px inner collapsed rail with 0px overflow & 0px shift!)
                                SizedBox(
                                  width: 44,
                                  child: Center(
                                    child: TweenAnimationBuilder<Color?>(
                                      duration:
                                          const Duration(milliseconds: 180),
                                      tween: ColorTween(end: targetIconColor),
                                      builder: (_, color, _) => AppIcon(
                                        items[i].$1,
                                        settings: settings,
                                        size: 20,
                                        filled: sel,
                                        color: color ?? targetIconColor,
                                      ),
                                    ),
                                  ),
                                ),
                                Expanded(
                                  child: AnimatedOpacity(
                                    opacity: _sidebarExpanded ? 1.0 : 0.0,
                                    duration: Duration(
                                      milliseconds: _sidebarExpanded ? 160 : 85,
                                    ),
                                    curve: Curves.easeOutCubic,
                                    child: Padding(
                                      padding: const EdgeInsets.only(right: 10),
                                      child: AnimatedDefaultTextStyle(
                                        duration:
                                            const Duration(milliseconds: 180),
                                        style: TextStyle(
                                          fontFamily: 'Microsoft YaHei UI',
                                          fontSize: 13.5,
                                          fontWeight: sel
                                              ? FontWeight.w700
                                              : FontWeight.w500,
                                          color: sel
                                              ? cs.onPrimaryContainer
                                              : cs.onSurface,
                                        ),
                                        child: Text(
                                          items[i].$2,
                                          maxLines: 1,
                                          softWrap: false,
                                          overflow: TextOverflow.clip,
                                        ),
                                      ),
                                    ),
                                  ),
                                ),
                              ],
                            ),
                          ),
                        ),
                      ),
                    );
                  }),
                ),
              ],
            ),
          ),
          const Spacer(),
        ],
      ),
    );
  }

  Widget _buildFloatingDock(
    BuildContext context,
    AppSettings settings,
    AwcController ctrl,
    AppStrings s,
  ) {
    final cs = Theme.of(context).colorScheme;
    final isPush = ctrl.receiverMode;
    final isConnecting = !isPush && ctrl.isConnecting;
    final isStopping = !isPush && ctrl.isStopping;
    final isActive = isPush ? ctrl.receiverRunning : (ctrl.isStreaming || isConnecting);
    final isConnected =
        isPush ? ctrl.receiverPublisherConnected : ctrl.isStreaming;

    final statusColor = isConnected
        ? const Color(0xFF10B981)
        : ((isActive || isConnecting) ? const Color(0xFFD97706) : cs.primary);

    final String titleText = isPush
        ? '${ctrl.receiverProtocol.toUpperCase()} :${ctrl.activeReceiverPort}'
        : (ctrl.activeDeviceLabel.isNotEmpty
            ? ctrl.activeDeviceLabel
            : ctrl.hostIp);

    return AdaptiveFloatingSurface(
      settings: settings,
      backdrop: _backdrop,
      cornerRadius: 24,
      padding: const EdgeInsets.symmetric(horizontal: 14, vertical: 10),
      child: Row(
        children: [
          Expanded(
            child: InteractiveSurface(
              onTap: () => setState(() => _selectedIndex = 1),
              borderRadius: BorderRadius.circular(14),
              padding: const EdgeInsets.symmetric(horizontal: 6, vertical: 4),
              child: AnimatedSwitcher(
                duration: const Duration(milliseconds: 160),
                child: Row(
                  key: ValueKey('dock-info-$isPush'),
                  children: [
                    Container(
                      width: 36,
                      height: 36,
                      decoration: BoxDecoration(
                        color: statusColor.withValues(alpha: 0.14),
                        borderRadius: BorderRadius.circular(12),
                      ),
                      child: AppIcon(
                        isPush
                            ? AppIcons.pushMode(settings)
                            : (ctrl.streamRunning
                                ? AppIcons.sensors(settings)
                                : AppIcons.preview(settings)),
                        settings: settings,
                        size: 19,
                        filled: isConnected || isActive,
                        color: statusColor,
                      ),
                    ),
                    const SizedBox(width: 10),
                    Expanded(
                      child: Column(
                        crossAxisAlignment: CrossAxisAlignment.start,
                        mainAxisSize: MainAxisSize.min,
                        children: [
                          Text(
                            titleText,
                            maxLines: 1,
                            overflow: TextOverflow.ellipsis,
                            style: TextStyle(
                              fontSize: 13.5,
                              fontWeight: FontWeight.w700,
                              color: cs.onSurface,
                            ),
                          ),
                          // Isolate 650ms FPS/latency text updates to this leaf widget so
                          // the dock glass surface and action buttons never rebuild.
                          ValueListenableBuilder<TelemetrySnapshot>(
                            valueListenable: ctrl.telemetry,
                            builder: (_, t, _) {
                              final bool isE2e =
                                  t.latencyMode == 'e2e_estimated';
                              final bool hasEncodeMs = t.encodeMs > 0;
                              final String latencyLabel = isE2e
                                  ? (hasEncodeMs
                                      ? '~${t.totalLatencyMs.toStringAsFixed(0)} ms'
                                      : (settings.isZh
                                          ? '传输+解码 ${t.totalLatencyMs.toStringAsFixed(1)} ms'
                                          : 'Net+Dec ${t.totalLatencyMs.toStringAsFixed(1)} ms'))
                                  : (settings.isZh
                                      ? '解码 ${t.decodePipelineMs.toStringAsFixed(1)} ms'
                                      : 'Decode ${t.decodePipelineMs.toStringAsFixed(1)} ms');
                              final String? latencyTooltip = (isConnected &&
                                      !isPush)
                                  ? (isE2e
                                      ? (hasEncodeMs
                                          ? (settings.isZh
                                              ? '编码 ${t.encodeMs.toStringAsFixed(1)} ms · 传输 ${t.transportMs.toStringAsFixed(1)} ms · 解码/缓冲 ${t.decodePipelineMs.toStringAsFixed(1)} ms'
                                              : 'Encode ${t.encodeMs.toStringAsFixed(1)} ms · Transport ${t.transportMs.toStringAsFixed(1)} ms · Decode/Buf ${t.decodePipelineMs.toStringAsFixed(1)} ms')
                                          : (settings.isZh
                                              ? '传输+解码 ${t.totalLatencyMs.toStringAsFixed(1)} ms · 传输 ${t.transportMs.toStringAsFixed(1)} ms · 解码/缓冲 ${t.decodePipelineMs.toStringAsFixed(1)} ms'
                                              : 'Transport+Decode ${t.totalLatencyMs.toStringAsFixed(1)} ms · Transport ${t.transportMs.toStringAsFixed(1)} ms · Decode/Buf ${t.decodePipelineMs.toStringAsFixed(1)} ms'))
                                      : (settings.isZh
                                          ? '仅本地管线延迟 · 解码 ${t.decodeMs.toStringAsFixed(1)} ms · 缓冲 ${t.bufferMs.toStringAsFixed(1)} ms'
                                          : 'Local pipeline only · Decode ${t.decodeMs.toStringAsFixed(1)} ms · Buffer ${t.bufferMs.toStringAsFixed(1)} ms'))
                                  : null;
                              final String subText = isPush
                                  ? (ctrl.receiverPublisherConnected
                                      ? '${s.publisherConnected} · ${t.clientFps.toStringAsFixed(0)} FPS · ${settings.isZh ? '解码' : 'Decode'} ${t.decodePipelineMs.toStringAsFixed(1)} ms'
                                      : (ctrl.receiverRunning
                                          ? s.waitingPublisher
                                          : (settings.isZh
                                              ? '收流待机'
                                              : 'Receiver Standby')))
                                  : (isStopping
                                      ? (settings.isZh
                                          ? '正在停止...'
                                          : 'Stopping...')
                                      : isConnecting
                                          ? '${s.connecting} · ${ctrl.protocol.toUpperCase()}'
                                          : ctrl.isStreaming
                                              ? '${t.clientFps.toStringAsFixed(0)} FPS · $latencyLabel · ${ctrl.protocol.toUpperCase()}'
                                              : '${s.standby} · ${ctrl.protocol.toUpperCase()}');
                              final text = Text(
                                subText,
                                maxLines: 1,
                                overflow: TextOverflow.ellipsis,
                                style: TextStyle(
                                  fontSize: 11.5,
                                  color: cs.onSurfaceVariant,
                                ),
                              );
                              if (latencyTooltip != null) {
                                return Tooltip(
                                  message: latencyTooltip,
                                  waitDuration:
                                      const Duration(milliseconds: 200),
                                  child: text,
                                );
                              }
                              return text;
                            },
                          ),
                        ],
                      ),
                    ),
                  ],
                ),
              ),
            ),
          ),
          const SizedBox(width: 10),
          _DockQuickPill(
            settings: settings,
            icon: AppIcons.virtualCam(settings),
            label: s.virtualCam,
            active: ctrl.camRunning,
            onTap: () => ctrl.setVirtualCamEnabled(!ctrl.camRunning),
          ),
          const SizedBox(width: 8),
          _DockQuickPill(
            settings: settings,
            icon: ctrl.audioMuted
                ? AppIcons.micOff(settings)
                : AppIcons.mic(settings),
            label: ctrl.audioMuted ? s.micMute : s.micActive,
            active: !ctrl.audioMuted && ctrl.audioEnabled,
            onTap: () => ctrl.setAudioMuted(!ctrl.audioMuted),
          ),
          const SizedBox(width: 10),
          AdaptiveButton(
            settings: settings,
            loading: isPush
                ? (ctrl.receiverStarting || ctrl.receiverStopping)
                : (isConnecting || isStopping),
            label: isPush
                ? (ctrl.receiverStarting
                    ? (settings.isZh ? '启动中...' : 'Starting...')
                    : ctrl.receiverStopping
                        ? (settings.isZh ? '停止中...' : 'Stopping...')
                        : (ctrl.receiverRunning
                            ? s.stopReceiver
                            : s.startReceiver))
                : (isConnecting
                    ? s.connecting
                    : isStopping
                        ? (settings.isZh ? '停止中...' : 'Stopping...')
                        : (ctrl.isStreaming ? s.stopStream : s.startStream)),
            icon: isActive ? AppIcons.stop(settings) : AppIcons.play(settings),
            primary: !isActive,
            danger: isActive && !isConnecting,
            onPressed: !ctrl.backendReady
                ? null
                : (isPush
                    ? ((!ctrl.receiverRunning && !ctrl.mediamtxAvailable)
                        ? null
                        : () {
                            if (ctrl.receiverRunning) {
                              ctrl.stopReceiver();
                            } else {
                              ctrl.startReceiver();
                            }
                          })
                    : ((isConnecting || isStopping) ? null : ctrl.toggleStream)),
          ),
        ],
      ),
    );
  }
}

class _DockQuickPill extends StatelessWidget {
  const _DockQuickPill({
    required this.settings,
    required this.icon,
    required this.label,
    required this.active,
    required this.onTap,
  });

  final AppSettings settings;
  final IconData icon;
  final String label;
  final bool active;
  final VoidCallback onTap;

  @override
  Widget build(BuildContext context) {
    final cs = Theme.of(context).colorScheme;
    return InteractiveSurface(
      onTap: onTap,
      borderRadius: BorderRadius.circular(14),
      color: active ? cs.primaryContainer : cs.surfaceContainerHighest,
      hoverColor: active
          ? Color.lerp(cs.primaryContainer, cs.primary, 0.12)
          : Color.lerp(cs.surfaceContainerHighest, cs.primary, 0.08),
      borderColor: active
          ? cs.primary.withValues(alpha: 0.25)
          : cs.outlineVariant.withValues(alpha: 0.45),
      padding: const EdgeInsets.symmetric(horizontal: 12, vertical: 8),
      child: Row(
        mainAxisSize: MainAxisSize.min,
        children: [
          AppIcon(
            icon,
            settings: settings,
            size: 16,
            filled: active,
            color: active ? cs.onPrimaryContainer : cs.onSurfaceVariant,
          ),
          const SizedBox(width: 6),
          Text(
            label,
            style: TextStyle(
              fontSize: 12.5,
              fontWeight: FontWeight.w600,
              color: active ? cs.onPrimaryContainer : cs.onSurface,
            ),
          ),
        ],
      ),
    );
  }
}

class _WindowCaptionBtn extends StatefulWidget {
  const _WindowCaptionBtn({
    required this.icon,
    required this.onTap,
    required this.color,
    this.isClose = false,
    this.iconSize = 16,
  });

  final IconData icon;
  final VoidCallback onTap;
  final Color color;
  final bool isClose;
  final double iconSize;

  @override
  State<_WindowCaptionBtn> createState() => _WindowCaptionBtnState();
}

class _WindowCaptionBtnState extends State<_WindowCaptionBtn> {
  bool _hovered = false;

  @override
  Widget build(BuildContext context) {
    final bg = _hovered
        ? (widget.isClose
            ? const Color(0xFFE81123)
            : widget.color.withValues(alpha: 0.09))
        : Colors.transparent;
    final fg = (_hovered && widget.isClose)
        ? Colors.white
        : widget.color.withValues(alpha: 0.82);

    return MouseRegion(
      cursor: SystemMouseCursors.click,
      onEnter: (_) => setState(() => _hovered = true),
      onExit: (_) => setState(() => _hovered = false),
      child: GestureDetector(
        onTap: widget.onTap,
        child: AnimatedContainer(
          duration: const Duration(milliseconds: 140),
          width: 38,
          height: 30,
          margin: const EdgeInsets.symmetric(horizontal: 2),
          decoration: BoxDecoration(
            color: bg,
            borderRadius: BorderRadius.circular(8),
          ),
          child: Icon(widget.icon, size: widget.iconSize, color: fg),
        ),
      ),
    );
  }
}
