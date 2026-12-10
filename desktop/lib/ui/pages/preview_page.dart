import 'package:flutter/material.dart';
import 'package:flutter_miuix/miuix.dart';
import '../../core/app_settings.dart';
import '../../core/app_strings.dart';
import '../../core/awc_controller.dart';
import '../adaptive_kit.dart';
import '../app_icons.dart';
import '../mjpeg_view.dart';
import '../smooth_scroll.dart';

class PreviewPage extends StatelessWidget {
  const PreviewPage({
    super.key,
    required this.settings,
    required this.controller,
    required this.backdrop,
  });

  final AppSettings settings;
  final AwcController controller;
  final MiuixBackdrop backdrop;

  @override
  Widget build(BuildContext context) {
    final s = AppStrings(zh: settings.isZh);
    final cs = Theme.of(context).colorScheme;
    final isDark = Theme.of(context).brightness == Brightness.dark;

    return SmoothDesktopScrollView(
      maxWidth: 1060,
      padding: const EdgeInsets.fromLTRB(24, 16, 24, 176),
      blurEnabled: settings.effectiveBlur,
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          // Top header: title + auto-detected source badge (no manual switch) + error banner
          ListenableBuilder(
            listenable: controller,
            builder: (context, _) {
              final isScreen = controller.inputSource == 'screen';
              return Column(
                crossAxisAlignment: CrossAxisAlignment.stretch,
                children: [
                  Row(
                    children: [
                      Expanded(
                        child: Text(
                          s.navPreview,
                          style: TextStyle(
                            fontSize: 26,
                            fontWeight: FontWeight.w800,
                            letterSpacing: -0.3,
                            color: cs.onSurface,
                          ),
                        ),
                      ),
                      if (controller.isStreaming)
                        Container(
                          padding: const EdgeInsets.symmetric(
                              horizontal: 12, vertical: 6),
                          decoration: BoxDecoration(
                            color: cs.secondaryContainer.withValues(alpha: 0.7),
                            borderRadius: BorderRadius.circular(999),
                          ),
                          child: Row(
                            mainAxisSize: MainAxisSize.min,
                            children: [
                              AppIcon(
                                isScreen
                                    ? AppIcons.screenShare(settings)
                                    : AppIcons.camera(settings),
                                settings: settings,
                                size: 15,
                                color: cs.onSecondaryContainer,
                              ),
                              const SizedBox(width: 6),
                              Text(
                                isScreen
                                    ? (settings.isZh ? '投屏模式' : 'Screen Cast')
                                    : (settings.isZh ? '摄像头模式' : 'Camera Mode'),
                                style: TextStyle(
                                  fontSize: 12,
                                  fontWeight: FontWeight.w700,
                                  color: cs.onSecondaryContainer,
                                ),
                              ),
                            ],
                          ),
                        ),
                    ],
                  ),
                  if (controller.connectionError != null) ...[
                    const SizedBox(height: 12),
                    Container(
                      padding: const EdgeInsets.symmetric(
                          horizontal: 14, vertical: 10),
                      decoration: BoxDecoration(
                        color: cs.errorContainer.withValues(alpha: 0.7),
                        borderRadius: BorderRadius.circular(14),
                        border: Border.all(
                            color: cs.error.withValues(alpha: 0.45)),
                      ),
                      child: Row(
                        children: [
                          AppIcon(AppIcons.error(settings),
                              settings: settings,
                              size: 18,
                              color: cs.onErrorContainer),
                          const SizedBox(width: 8),
                          Expanded(
                            child: Text(
                              controller.connectionError!,
                              style: TextStyle(
                                fontSize: 12.5,
                                fontWeight: FontWeight.w600,
                                color: cs.onErrorContainer,
                              ),
                            ),
                          ),
                        ],
                      ),
                    ),
                  ],
                  const SizedBox(height: 18),
                ],
              );
            },
          ),

          // Stable 2-column Studio Layout on wide desktop (>=780px):
          // Prevents jarring vertical layout jumps or Dock overlap between idle / connecting / streaming.
          ListenableBuilder(
            listenable: controller,
            builder: (context, _) {
              final bool isScreen = controller.inputSource == 'screen';
              final bool showCameraControls = controller.isStreaming &&
                  !isScreen &&
                  controller.cameraControlAvailable;
              final bool hasDims = controller.isStreaming &&
                  controller.streamWidth > 0 &&
                  controller.streamHeight > 0;
              final int quarterTurns = (controller.camRotation ~/ 90) % 4;
              final bool swapAspect = quarterTurns == 1 || quarterTurns == 3;
              final double rawAspect = hasDims
                  ? (controller.streamWidth / controller.streamHeight)
                      .clamp(0.45, 2.5)
                  : 16 / 9;
              final double dynamicAspect = swapAspect
                  ? (1.0 / rawAspect).clamp(0.45, 2.5)
                  : rawAspect;
              final bool isPortrait = dynamicAspect < 0.9;

              final Widget stageAndToolbar = Column(
                crossAxisAlignment: CrossAxisAlignment.stretch,
                children: [
                  _buildStage(
                    context: context,
                    s: s,
                    cs: cs,
                    isDark: isDark,
                    isScreen: isScreen,
                    isPortrait: isPortrait,
                    dynamicAspect: dynamicAspect,
                  ),
                  const SizedBox(height: 12),
                  _buildQuickToolbar(
                    context: context,
                    s: s,
                    cs: cs,
                    isDark: isDark,
                    showCameraControls: showCameraControls,
                  ),
                ],
              );

              final Widget controlsPanel = _buildControlsPanel(
                context: context,
                s: s,
                isScreen: isScreen,
                showCameraControls: showCameraControls,
              );

              return LayoutBuilder(
                builder: (context, constraints) {
                  if (constraints.maxWidth >= 780) {
                    return Row(
                      crossAxisAlignment: CrossAxisAlignment.start,
                      children: [
                        Expanded(flex: 13, child: stageAndToolbar),
                        const SizedBox(width: 20),
                        Expanded(flex: 8, child: controlsPanel),
                      ],
                    );
                  }
                  return Column(
                    crossAxisAlignment: CrossAxisAlignment.stretch,
                    children: [
                      stageAndToolbar,
                      const SizedBox(height: 10),
                      controlsPanel,
                    ],
                  );
                },
              );
            },
          ),
        ],
      ),
    );
  }

  Widget _buildStage({
    required BuildContext context,
    required AppStrings s,
    required ColorScheme cs,
    required bool isDark,
    required bool isScreen,
    required bool isPortrait,
    required double dynamicAspect,
  }) {
    final double outerRadius = settings.isMiuix ? 22.0 : 26.0;
    const double hudInset = 12.0;
    final double innerHudRadius = outerRadius - hudInset;
    final double stageHeight =
        (MediaQuery.sizeOf(context).height * 0.56).clamp(380.0, 520.0);

    return ListenableBuilder(
      listenable: Listenable.merge([controller, controller.telemetryTick]),
      builder: (context, _) {
        final bool previewActive =
            controller.isStreaming && controller.previewEnabled;
        final bool isConnecting = controller.isConnecting;
        final bool useNative = controller.usingNativeTexture;
        final double displayFps =
            (useNative && controller.nativePreviewFps > 0)
                ? controller.nativePreviewFps
                : controller.clientFps;
        final String backendTag = useNative ? 'Native Texture' : 'MJPEG';
        final String sourceTag = isScreen
            ? (settings.isZh ? '投屏' : 'Screen')
            : (settings.isZh ? '相机' : 'Camera');

        final String targetName = controller.activeDeviceLabel.isNotEmpty
            ? controller.activeDeviceLabel
            : controller.hostIp;

        final Widget idlePlaceholder = Center(
          child: Column(
            mainAxisSize: MainAxisSize.min,
            children: [
              if (isConnecting) ...[
                SizedBox(
                  width: 44,
                  height: 44,
                  child: CircularProgressIndicator(
                    strokeWidth: 3.2,
                    color: cs.primary,
                  ),
                ),
                const SizedBox(height: 16),
                Text(
                  settings.isZh
                      ? '正在连接 $targetName...'
                      : 'Connecting to $targetName...',
                  style: TextStyle(
                    fontSize: 16,
                    fontWeight: FontWeight.w700,
                    color: cs.onSurface,
                  ),
                ),
                const SizedBox(height: 5),
                Text(
                  settings.isZh
                      ? '正在等待手机端首帧画面'
                      : 'Waiting for first video frame',
                  style: TextStyle(
                    fontSize: 13,
                    color: cs.onSurfaceVariant,
                  ),
                ),
              ] else ...[
                Container(
                  width: 60,
                  height: 60,
                  decoration: BoxDecoration(
                    color: cs.primaryContainer,
                    borderRadius: BorderRadius.circular(20),
                  ),
                  child: AppIcon(
                    isScreen
                        ? AppIcons.screenShare(settings)
                        : AppIcons.preview(settings),
                    settings: settings,
                    size: 30,
                    filled: true,
                    color: cs.onPrimaryContainer,
                  ),
                ),
                const SizedBox(height: 14),
                Text(
                  s.previewIdleTitle,
                  style: TextStyle(
                    fontSize: 16.5,
                    fontWeight: FontWeight.w700,
                    color: cs.onSurface,
                  ),
                ),
                const SizedBox(height: 5),
                Text(
                  s.previewIdleSub,
                  style: TextStyle(
                    fontSize: 13,
                    color: cs.onSurfaceVariant,
                  ),
                ),
              ],
            ],
          ),
        );

        final Widget rawVideoSurface = useNative
            ? (previewActive &&
                    (controller.nativePreviewFrameSeq > 0 ||
                        controller.streamWidth > 0))
                ? Texture(
                    textureId: controller.nativeTextureId!,
                    filterQuality: FilterQuality.medium,
                  )
                : idlePlaceholder
            : MjpegStreamView(
                url: controller.previewStreamUrl,
                active: previewActive,
                headers: controller.coreAuthHeaders,
                placeholder: idlePlaceholder,
              );

        // Apply horizontal/vertical mirror & rotation directly on GPU preview surface
        // so Native Texture and Softcam stay 100% in sync at 0% extra CPU cost.
        final int quarterTurns = (controller.camRotation ~/ 90) % 4;
        final Widget videoSurface = previewActive
            ? Transform.flip(
                flipX: controller.flipH,
                flipY: controller.flipV,
                child: quarterTurns == 0
                    ? rawVideoSurface
                    : RotatedBox(
                        quarterTurns: quarterTurns,
                        child: rawVideoSurface,
                      ),
              )
            : rawVideoSurface;

        return ClipRRect(
          borderRadius: BorderRadius.circular(outerRadius),
          child: Container(
            height: stageHeight,
            width: double.infinity,
            decoration: BoxDecoration(
              color: previewActive
                  ? (isDark ? const Color(0xFF0E0B0B) : const Color(0xFF1A1515))
                  : cs.surfaceContainerLow,
              borderRadius: BorderRadius.circular(outerRadius),
              border: Border.all(
                color: cs.outlineVariant.withValues(alpha: isDark ? 0.45 : 0.65),
              ),
              gradient: previewActive
                  ? null
                  : RadialGradient(
                      center: const Alignment(-0.35, -0.3),
                      radius: 1.35,
                      colors: [
                        cs.primaryContainer
                            .withValues(alpha: isDark ? 0.25 : 0.45),
                        cs.surfaceContainer,
                      ],
                    ),
            ),
            child: Stack(
              fit: StackFit.expand,
              children: [
                // Centered aspect-ratio video filling full stage height on portrait
                Center(
                  child: previewActive
                      ? AspectRatio(
                          aspectRatio: dynamicAspect,
                          child: videoSurface,
                        )
                      : idlePlaceholder,
                ),
                // Top-left live telemetry HUD anchored to the OUTER wide stage (never clipped!)
                Positioned(
                  left: hudInset,
                  top: hudInset,
                  right: hudInset,
                  child: Align(
                    alignment: Alignment.topLeft,
                    child: AdaptiveFloatingSurface(
                      settings: settings,
                      backdrop: backdrop,
                      cornerRadius: innerHudRadius,
                      padding: const EdgeInsets.symmetric(
                          horizontal: 12, vertical: 6),
                      child: Row(
                        mainAxisSize: MainAxisSize.min,
                        children: [
                          Container(
                            width: 8,
                            height: 8,
                            decoration: BoxDecoration(
                              shape: BoxShape.circle,
                              color: controller.streamRunning
                                  ? const Color(0xFF10B981)
                                  : cs.primary,
                            ),
                          ),
                          const SizedBox(width: 8),
                          Flexible(
                            child: Text(
                              controller.streamRunning
                                  ? '$sourceTag · $backendTag · ${controller.streamWidth}×${controller.streamHeight} · ${displayFps.toStringAsFixed(0)} FPS · ${controller.bitrateMbps.toStringAsFixed(1)} Mbps'
                                  : '$sourceTag · $backendTag · ${s.standby}',
                              maxLines: 1,
                              overflow: TextOverflow.ellipsis,
                              style: TextStyle(
                                fontSize: 12,
                                fontWeight: FontWeight.w600,
                                color: cs.onSurface,
                              ),
                            ),
                          ),
                        ],
                      ),
                    ),
                  ),
                ),
              ],
            ),
          ),
        );
      },
    );
  }

  /// Dedicated horizontal single-row quick toolbar below the stage (never overlaps video).
  Widget _buildQuickToolbar({
    required BuildContext context,
    required AppStrings s,
    required ColorScheme cs,
    required bool isDark,
    required bool showCameraControls,
  }) {
    final radius = settings.isMiuix ? 16.0 : 20.0;
    return Container(
      padding: const EdgeInsets.symmetric(horizontal: 10, vertical: 8),
      decoration: BoxDecoration(
        color: cs.surfaceContainerLow,
        borderRadius: BorderRadius.circular(radius),
        border: Border.all(
          color: cs.outlineVariant.withValues(alpha: isDark ? 0.42 : 0.65),
        ),
      ),
      child: SingleChildScrollView(
        scrollDirection: Axis.horizontal,
        child: Row(
          mainAxisSize: MainAxisSize.min,
          children: [
            if (showCameraControls) ...[
              _HudChip(
                settings: settings,
                icon: AppIcons.cameraSwitch(settings),
                label: s.switchCamera,
                active: false,
                onTap: controller.switchPhoneCamera,
              ),
              const SizedBox(width: 6),
              _HudChip(
                settings: settings,
                icon: controller.flashOn
                    ? AppIcons.flashOn(settings)
                    : AppIcons.flashOff(settings),
                label: s.flash,
                active: controller.flashOn,
                onTap: controller.toggleFlash,
              ),
              const SizedBox(width: 6),
              _HudChip(
                settings: settings,
                icon: AppIcons.focus(settings),
                label: controller.manualFocus ? s.manualFocus : s.autoFocus,
                active: controller.manualFocus,
                onTap: controller.toggleManualFocus,
              ),
              const SizedBox(width: 6),
            ],
            _HudChip(
              settings: settings,
              icon: AppIcons.flipH(settings),
              label: s.flipH,
              active: controller.flipH,
              onTap: () => controller.setFlip(h: !controller.flipH),
            ),
            const SizedBox(width: 6),
            _HudChip(
              settings: settings,
              icon: AppIcons.flipV(settings),
              label: s.flipV,
              active: controller.flipV,
              onTap: () => controller.setFlip(v: !controller.flipV),
            ),
          ],
        ),
      ),
    );
  }

  Widget _buildControlsPanel({
    required BuildContext context,
    required AppStrings s,
    required bool isScreen,
    required bool showCameraControls,
  }) {
    final cs = Theme.of(context).colorScheme;
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        AdaptiveSectionTitle(
          showCameraControls
              ? '${s.zoom} / ${s.exposure}'
              : (settings.isZh ? '画面与控制' : 'Preview & Controls'),
          settings: settings,
        ),
        AdaptiveGroupCard(
          settings: settings,
          children: [
            AdaptiveSwitchTile(
              settings: settings,
              title: s.localPreview,
              value: controller.previewEnabled,
              onChanged: controller.setPreviewEnabled,
            ),
            if (showCameraControls) ...[
              AdaptiveSliderTile(
                settings: settings,
                title: s.zoom,
                value: controller.zoom,
                min: controller.zoomMin,
                max: controller.zoomMax > controller.zoomMin
                    ? controller.zoomMax
                    : controller.zoomMin + 1,
                valueText: '${controller.zoom.toStringAsFixed(1)}×',
                onChanged: controller.setZoom,
              ),
              AdaptiveSliderTile(
                settings: settings,
                title: s.exposure,
                value: controller.exposure,
                min: -12,
                max: 12,
                divisions: 24,
                valueText:
                    '${controller.exposure >= 0 ? '+' : ''}${controller.exposure.round()} EV',
                onChanged: controller.setExposure,
              ),
              if (controller.manualFocus)
                AdaptiveSliderTile(
                  settings: settings,
                  title: s.manualFocus,
                  value: controller.focusDistance,
                  min: 0.0,
                  max: 1.0,
                  valueText: '${(controller.focusDistance * 100).round()}%',
                  onChanged: controller.setFocusDistance,
                ),
            ] else
              Padding(
                padding:
                    const EdgeInsets.symmetric(horizontal: 18, vertical: 14),
                child: Text(
                  controller.isConnecting
                      ? (settings.isZh
                          ? '正在连接设备并自动识别画面源...'
                          : 'Connecting and auto-detecting source...')
                      : (controller.isStreaming && isScreen)
                          ? (settings.isZh
                              ? '当前为投屏模式，已自动隐藏镜头光学参数。'
                              : 'Screen cast active; optical camera controls hidden.')
                          : (settings.isZh
                              ? '连接摄像头后将自动展开镜头切换、变焦与曝光控制。'
                              : 'Camera controls appear automatically once a camera feed is live.'),
                  style: TextStyle(
                    fontSize: 12.5,
                    color: cs.onSurfaceVariant,
                  ),
                ),
              ),
          ],
        ),
      ],
    );
  }
}

class _HudChip extends StatelessWidget {
  const _HudChip({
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
      borderRadius: BorderRadius.circular(12),
      color: active ? cs.primaryContainer : cs.surfaceContainerLowest,
      hoverColor: active
          ? Color.lerp(cs.primaryContainer, cs.primary, 0.12)
          : cs.primary.withValues(alpha: 0.09),
      borderColor: active
          ? cs.primary.withValues(alpha: 0.28)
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
            color: active ? cs.onPrimaryContainer : cs.onSurface,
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
