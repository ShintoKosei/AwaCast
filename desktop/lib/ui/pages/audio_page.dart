import 'package:flutter/material.dart';
import '../../core/app_settings.dart';
import '../../core/app_strings.dart';
import '../../core/awc_controller.dart';
import '../adaptive_kit.dart';
import '../app_icons.dart';
import '../smooth_scroll.dart';

class AudioPage extends StatelessWidget {
  const AudioPage({
    super.key,
    required this.settings,
    required this.controller,
  });

  final AppSettings settings;
  final AwcController controller;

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
          Row(
            children: [
              Expanded(
                child: Text(
                  s.navAudio,
                  style: TextStyle(
                    fontSize: 26,
                    fontWeight: FontWeight.w800,
                    letterSpacing: -0.3,
                    color: cs.onSurface,
                  ),
                ),
              ),
              AdaptiveButton(
                settings: settings,
                label: s.refresh,
                icon: AppIcons.refresh(settings),
                primary: false,
                onPressed: controller.refreshAudioDevices,
              ),
            ],
          ),
          const SizedBox(height: 12),
          ListenableBuilder(
            listenable: controller,
            builder: (context, _) {
              final devNames = [
                s.defaultDevice,
                ...controller.audioDevices.map((d) => d.name),
              ];
              final devIdx = controller.selectedAudioDevice == null
                  ? 0
                  : (controller.audioDevices.indexWhere(
                              (d) => d.name == controller.selectedAudioDevice) +
                          1)
                      .clamp(0, devNames.length - 1);

              final routingCol = Column(
                crossAxisAlignment: CrossAxisAlignment.stretch,
                children: [
                  AdaptiveSectionTitle(s.secAudioRouting, settings: settings),
                  AdaptiveGroupCard(
                    settings: settings,
                    children: [
                      AdaptiveSwitchTile(
                        settings: settings,
                        title: s.enableAudio,
                        summary: s.enableAudioSub,
                        value: controller.audioEnabled,
                        onChanged: controller.setAudioEnabled,
                      ),
                      AdaptiveDropdownTile(
                        settings: settings,
                        title: s.outputDevice,
                        items: devNames,
                        selectedIndex: devIdx,
                        enabled: controller.audioEnabled,
                        onSelected: (i) => controller.setAudioDevice(
                          i == 0 ? null : controller.audioDevices[i - 1].name,
                        ),
                      ),
                      AdaptiveSwitchTile(
                        settings: settings,
                        title: s.muteAudio,
                        value: controller.audioMuted,
                        enabled: controller.audioEnabled,
                        onChanged: controller.setAudioMuted,
                      ),
                      AdaptiveSliderTile(
                        settings: settings,
                        title: s.audioVolume,
                        value: controller.audioVolume,
                        min: 0.0,
                        max: 2.0,
                        valueText: '${(controller.audioVolume * 100).round()}%',
                        onChanged: controller.setAudioVolume,
                      ),
                    ],
                  ),
                ],
              );

              final syncCol = Column(
                crossAxisAlignment: CrossAxisAlignment.stretch,
                children: [
                  AdaptiveSectionTitle(s.secLipSync, settings: settings),
                  AdaptiveGroupCard(
                    settings: settings,
                    children: [
                      AdaptiveDropdownTile(
                        settings: settings,
                        title: s.audioBufferPreset,
                        items: [
                          s.audioBufferRhythm,
                          s.audioBufferLow,
                          s.audioBufferStandard,
                          s.audioBufferCustom,
                        ],
                        selectedIndex: controller.audioTargetBufferMs.round() ==
                                20
                            ? 0
                            : controller.audioTargetBufferMs.round() == 25
                                ? 1
                                : controller.audioTargetBufferMs.round() == 55
                                    ? 2
                                    : 3,
                        enabled: controller.audioEnabled,
                        onSelected: (i) {
                          if (i == 0) {
                            controller.setAudioTargetBufferMs(20);
                          } else if (i == 1) {
                            controller.setAudioTargetBufferMs(25);
                          } else if (i == 2) {
                            controller.setAudioTargetBufferMs(55);
                          }
                        },
                      ),
                      AdaptiveSliderTile(
                        settings: settings,
                        title: s.audioBufferTarget,
                        value:
                            controller.audioTargetBufferMs.clamp(10.0, 200.0),
                        min: 10,
                        max: 200,
                        divisions: 38,
                        valueText:
                            '${controller.audioTargetBufferMs.round()} ms',
                        onChanged: (v) => controller
                            .setAudioTargetBufferMs(v.roundToDouble()),
                      ),
                      AdaptiveSwitchTile(
                        settings: settings,
                        title: s.autoLipSync,
                        summary: s.autoLipSyncSub,
                        value: controller.autoLipSync,
                        onChanged: controller.setAutoLipSync,
                      ),
                      AdaptiveSliderTile(
                        settings: settings,
                        title: s.manualDelay,
                        value: controller.audioDelayMs.toDouble(),
                        min: -500,
                        max: 500,
                        divisions: 100,
                        valueText:
                            '${controller.audioDelayMs >= 0 ? '+' : ''}${controller.audioDelayMs} ms',
                        onChanged: (v) =>
                            controller.setAudioDelayMs(v.round()),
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
                      children: [routingCol, const SizedBox(height: 10), syncCol],
                    );
                  }
                  return Row(
                    crossAxisAlignment: CrossAxisAlignment.start,
                    children: [
                      Expanded(child: routingCol),
                      const SizedBox(width: 18),
                      Expanded(child: syncCol),
                    ],
                  );
                },
              );
            },
          ),

          const SizedBox(height: 8),
          AdaptiveSectionTitle(s.secAudioStats, settings: settings),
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
                      _AudioStat('Status',
                          controller.audioPlaying ? 'Playing' : 'Idle'),
                      _AudioStat('Buffer',
                          '${controller.audioBufferMs.toStringAsFixed(1)} ms'),
                      _AudioStat('Target',
                          '${controller.audioEffectiveTargetMs.toStringAsFixed(0)} ms'),
                      _AudioStat('DAC HW',
                          '${controller.audioHwLatencyMs.toStringAsFixed(1)} ms'),
                      _AudioStat('A/V Offset',
                          '${controller.audioAvSyncMs.toStringAsFixed(1)} ms'),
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

class _AudioStat extends StatelessWidget {
  const _AudioStat(this.label, this.value);
  final String label;
  final String value;

  @override
  Widget build(BuildContext context) {
    final cs = Theme.of(context).colorScheme;
    return Container(
      width: 145,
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
