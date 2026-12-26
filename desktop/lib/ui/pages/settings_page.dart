import 'dart:math' as math;
import 'package:flutter/material.dart';
import 'package:flutter_miuix/miuix.dart';
import '../../core/app_settings.dart';
import '../../core/app_strings.dart';
import '../../core/awc_controller.dart';
import '../adaptive_kit.dart';
import '../app_icons.dart';
import '../smooth_scroll.dart';

/// 1:1 source-level aligned with Android `AppearanceSettingsScreen` in `SettingsScreens.kt`,
/// with Windows-specific virtual camera driver maintenance at the bottom.
class SettingsPage extends StatefulWidget {
  const SettingsPage({
    super.key,
    required this.settings,
    required this.controller,
  });

  final AppSettings settings;
  final AwcController controller;

  @override
  State<SettingsPage> createState() => _SettingsPageState();
}

class _SettingsPageState extends State<SettingsPage> {
  String? _driverMsg;

  static const _palettes = [
    (MiuixThemePaletteStyle.tonalSpot, 'TonalSpot'),
    (MiuixThemePaletteStyle.vibrant, 'Vibrant'),
    (MiuixThemePaletteStyle.expressive, 'Expressive'),
    (MiuixThemePaletteStyle.neutral, 'Neutral'),
    (MiuixThemePaletteStyle.monochrome, 'Monochrome'),
    (MiuixThemePaletteStyle.fidelity, 'Fidelity'),
  ];

  @override
  Widget build(BuildContext context) {
    final settings = widget.settings;
    final ctrl = widget.controller;
    final s = AppStrings(zh: settings.isZh);
    final cs = Theme.of(context).colorScheme;
    final zh = settings.isZh;

    final paletteIdx = _palettes
        .indexWhere((p) => p.$1 == settings.paletteStyle)
        .clamp(0, _palettes.length - 1);
    final scalePct = (settings.uiScale * 100).round();

    final leftCol = Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        // 1. UI Engine & Miuix Version (matches Android Section 1)
        AdaptiveSectionTitle(
          zh ? '界面风格' : 'Theme Style',
          settings: settings,
        ),
        AdaptiveGroupCard(
          settings: settings,
          children: [
            AdaptiveDropdownTile(
              settings: settings,
              title: s.uiEngine,
              items: const ['Miuix (HyperOS)', 'Google Material 3 (M3e)'],
              selectedIndex: settings.uiEngine == UiEngine.miuix ? 0 : 1,
              onSelected: (i) => settings.update(() {
                settings.uiEngine = i == 0 ? UiEngine.miuix : UiEngine.m3e;
              }),
            ),
            if (settings.isMiuix)
              AdaptiveDropdownTile(
                settings: settings,
                title: s.miuixVersion,
                items: const ['HyperOS 4 (OS4)', 'HyperOS 3 (OS3)'],
                selectedIndex: settings.miuixVersion.index,
                onSelected: (i) => settings.update(() {
                  settings.miuixVersion = MiuixVersion.values[i];
                }),
              ),
          ],
        ),

        const SizedBox(height: 6),

        // 2. Display Scale & Language (strict 5% steps 85%–120%, matches Android Section 4)
        AdaptiveSectionTitle(
          zh ? '显示缩放与语言' : 'Display Scale & Language',
          settings: settings,
        ),
        AdaptiveGroupCard(
          settings: settings,
          children: [
            AdaptiveSliderTile(
              settings: settings,
              title: zh ? '界面缩放' : 'UI Scale',
              summary: zh
                  ? '点击右侧数值可快速重置为 100%'
                  : 'Tap the percentage badge to reset to 100%',
              value: settings.uiScale.clamp(0.85, 1.20),
              min: 0.85,
              max: 1.20,
              divisions: 7, // exact 5% integer steps: 85,90,95,100,105,110,115,120
              valueText: '$scalePct%',
              onValueTap: () => settings.update(() => settings.uiScale = 1.0),
              onChanged: (v) {
                final snapped = ((v * 20).round() / 20.0).clamp(0.85, 1.20);
                settings.update(() => settings.uiScale = snapped);
              },
            ),
            AdaptiveDropdownTile(
              settings: settings,
              title: s.language,
              items: const ['System / 跟随系统', '简体中文', 'English'],
              selectedIndex: settings.language.index,
              onSelected: (i) => settings.update(() {
                settings.language = AppLanguage.values[i];
              }),
            ),
          ],
        ),
      ],
    );

    final rightCol = Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        // 3. Miuix / Material 3 Theme & Colors (1:1 aligned with Android Section 2)
        AdaptiveSectionTitle(
          settings.isMiuix ? 'Miuix' : 'Google Material 3',
          settings: settings,
        ),
        AdaptiveGroupCard(
          settings: settings,
          children: [
            if (settings.isMiuix) ...[
              AdaptiveSwitchTile(
                settings: settings,
                title: s.blurEffect,
                value: settings.blurEnabled,
                onChanged: (v) =>
                    settings.update(() => settings.blurEnabled = v),
              ),
              if (settings.miuixVersion == MiuixVersion.os4)
                AdaptiveSwitchTile(
                  settings: settings,
                  title: s.liquidGlass,
                  summary: s.liquidGlassSub,
                  value: settings.liquidGlass,
                  onChanged: (v) =>
                      settings.update(() => settings.liquidGlass = v),
                ),
            ],
            AdaptiveDropdownTile(
              settings: settings,
              title: s.themeMode,
              items: [s.modeSystem, s.modeLight, s.modeDark],
              selectedIndex: settings.themeMode.index,
              onSelected: (i) => settings.update(() {
                settings.themeMode = ThemeMode.values[i];
              }),
            ),
            AdaptiveSwitchTile(
              settings: settings,
              title: zh ? '纯黑深色模式' : 'Pure Black Dark Mode',
              summary: zh
                  ? '深色模式下背景使用纯黑 #000000'
                  : 'Use pure #000000 OLED surfaces in dark mode',
              value: settings.pureBlack,
              onChanged: (v) => settings.update(() => settings.pureBlack = v),
            ),
            AdaptiveSwitchTile(
              settings: settings,
              title: zh ? '自定义颜色' : 'Custom Color',
              summary: zh
                  ? '开启后可使用预设主题色或 Windows 动态强调色'
                  : 'Use curated accent presets or Windows dynamic color',
              value: settings.useCustomColor,
              onChanged: (v) =>
                  settings.update(() => settings.useCustomColor = v),
            ),
            if (settings.useCustomColor) ...[
              AdaptiveSwitchTile(
                settings: settings,
                title: s.windowsDynamicColor,
                summary: s.windowsDynamicColorSub,
                value: settings.useWindowsAccent,
                onChanged: (v) =>
                    settings.update(() => settings.useWindowsAccent = v),
              ),
              AdaptiveDropdownTile(
                settings: settings,
                title: s.paletteStyle,
                items: _palettes.map((p) => p.$2).toList(),
                selectedIndex: paletteIdx,
                onSelected: (i) => settings.update(() {
                  settings.paletteStyle = _palettes[i].$1;
                }),
              ),
              if (!settings.useWindowsAccent)
                Padding(
                  padding: const EdgeInsets.fromLTRB(16, 14, 16, 18),
                  child: Column(
                    crossAxisAlignment: CrossAxisAlignment.start,
                    children: [
                      Text(
                        s.accentPreset,
                        style: TextStyle(
                          fontSize: 13.5,
                          fontWeight: FontWeight.w600,
                          color: cs.onSurface,
                        ),
                      ),
                      const SizedBox(height: 14),
                      // 1:1 aligned with Android `MaterialColorSwatchCard` (3-arc Material You swatch grid)
                      LayoutBuilder(
                        builder: (context, c) {
                          final cols = c.maxWidth >= 340 ? 4 : 3;
                          final rows = <List<AccentPreset>>[];
                          for (int i = 0; i < kAccentPresets.length; i += cols) {
                            rows.add(kAccentPresets.sublist(
                              i,
                              math.min(i + cols, kAccentPresets.length),
                            ));
                          }
                          return Column(
                            children: [
                              for (int r = 0; r < rows.length; r++) ...[
                                if (r > 0) const SizedBox(height: 14),
                                Row(
                                  children: [
                                    for (final preset in rows[r])
                                      Expanded(
                                        child: _AndroidStyleColorSwatch(
                                          settings: settings,
                                          preset: preset,
                                          label: zh ? preset.labelZh : preset.labelEn,
                                          selected: settings.accentId == preset.id,
                                          onTap: () => settings.update(
                                              () => settings.accentId = preset.id),
                                        ),
                                      ),
                                    for (int pad = rows[r].length; pad < cols; pad++)
                                      const Expanded(child: SizedBox.shrink()),
                                  ],
                                ),
                              ],
                            ],
                          );
                        },
                      ),
                    ],
                  ),
                ),
            ],
          ],
        ),
      ],
    );

    return SmoothDesktopScrollView(
      maxWidth: 1020,
      padding: const EdgeInsets.fromLTRB(24, 16, 24, 184),
      blurEnabled: settings.effectiveBlur,
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Text(
            s.navSettings,
            style: TextStyle(
              fontSize: 26,
              fontWeight: FontWeight.w800,
              letterSpacing: -0.3,
              color: cs.onSurface,
            ),
          ),
          const SizedBox(height: 12),
          LayoutBuilder(
            builder: (context, constraints) {
              if (constraints.maxWidth < 760) {
                return Column(
                  crossAxisAlignment: CrossAxisAlignment.stretch,
                  children: [leftCol, const SizedBox(height: 10), rightCol],
                );
              }
              return Row(
                crossAxisAlignment: CrossAxisAlignment.start,
                children: [
                  Expanded(child: leftCol),
                  const SizedBox(width: 18),
                  Expanded(child: rightCol),
                ],
              );
            },
          ),
          const SizedBox(height: 12),
          // 4. Windows-only Virtual Camera Driver Maintenance (bottom card)
          AdaptiveSectionTitle(
            zh ? '虚拟摄像头驱动维护 (Windows)' : 'Virtual Camera Driver (Windows)',
            settings: settings,
          ),
          AdaptiveGroupCard(
            settings: settings,
            children: [
              ListenableBuilder(
                listenable: ctrl,
                builder: (_, _) => AdaptiveDropdownTile(
                  settings: settings,
                  title: zh ? '虚拟摄像头后端' : 'Virtual Camera Backend',
                  summary: zh
                      ? '当前生效：${ctrl.camBackend == 'mf' ? 'Win11 Media Foundation (NV12)' : 'DirectShow (NV12)'}'
                      : 'Active: ${ctrl.camBackend == 'mf' ? 'Win11 Media Foundation (NV12)' : 'DirectShow (NV12)'}',
                  selectedIndex: switch (ctrl.camBackendMode) {
                    'mf' => 1,
                    'dshow' => 2,
                    _ => 0,
                  },
                  items: zh
                      ? const [
                          '自动 (Win11 原生优先)',
                          'Windows 11 原生 (MF)',
                          'DirectShow (通用 NV12)',
                        ]
                      : const [
                          'Auto (Win11 Native First)',
                          'Windows 11 Native (MF)',
                          'DirectShow (NV12)',
                        ],
                  onSelected: (i) {
                    final mode = i == 1 ? 'mf' : (i == 2 ? 'dshow' : 'auto');
                    ctrl.setCamBackendMode(mode);
                  },
                ),
              ),
              AdaptiveArrowTile(
                settings: settings,
                title: s.registerDriver,
                summary: _driverMsg ?? s.registerDriverSub,
                onTap: () async {
                  final res = await ctrl.registerDriver();
                  if (mounted) setState(() => _driverMsg = 'Result: $res');
                },
              ),
              AdaptiveArrowTile(
                settings: settings,
                leading: ClipRRect(
                  borderRadius: BorderRadius.circular(8),
                  child: Image.asset(
                    'assets/awacast_icon.png',
                    width: 32,
                    height: 32,
                    filterQuality: FilterQuality.medium,
                  ),
                ),
                title: s.aboutTitle,
                summary: s.aboutSub,
              ),
            ],
          ),
        ],
      ),
    );
  }
}

/// 1:1 desktop port of Android `MaterialColorSwatchCard` item in `SettingsScreens.kt`:
/// rounded 56×56 tonal container + 3-arc Material You pie swatch + center primary dot + check badge.
class _AndroidStyleColorSwatch extends StatelessWidget {
  const _AndroidStyleColorSwatch({
    required this.settings,
    required this.preset,
    required this.label,
    required this.selected,
    required this.onTap,
  });

  final AppSettings settings;
  final AccentPreset preset;
  final String label;
  final bool selected;
  final VoidCallback onTap;

  @override
  Widget build(BuildContext context) {
    final cs = Theme.of(context).colorScheme;
    final swatchScheme = ColorScheme.fromSeed(
      seedColor: preset.color,
      brightness: Brightness.light,
    );
    return InteractiveSurface(
      onTap: onTap,
      borderRadius: BorderRadius.circular(16),
      padding: const EdgeInsets.symmetric(vertical: 6, horizontal: 4),
      child: Column(
        mainAxisSize: MainAxisSize.min,
        children: [
          AnimatedContainer(
            duration: const Duration(milliseconds: 180),
            width: 56,
            height: 56,
            decoration: BoxDecoration(
              color: swatchScheme.surfaceContainerHigh,
              borderRadius: BorderRadius.circular(18),
              border: Border.all(
                color: selected
                    ? cs.primary
                    : cs.outlineVariant.withValues(alpha: 0.35),
                width: selected ? 2.2 : 1.0,
              ),
            ),
            child: Stack(
              alignment: Alignment.center,
              children: [
                CustomPaint(
                  size: const Size(40, 40),
                  painter: _SwatchPiePainter(
                    topArc: swatchScheme.primaryContainer,
                    leftArc: swatchScheme.tertiaryContainer,
                    rightArc: swatchScheme.secondaryContainer,
                    coreDot: swatchScheme.primary,
                  ),
                ),
                if (selected)
                  AppIcon(
                    AppIcons.check(settings),
                    settings: settings,
                    size: 15,
                    filled: true,
                    color: swatchScheme.onPrimary,
                  ),
              ],
            ),
          ),
          const SizedBox(height: 6),
          Text(
            label,
            maxLines: 1,
            overflow: TextOverflow.ellipsis,
            textAlign: TextAlign.center,
            style: TextStyle(
              fontSize: 11.5,
              fontWeight: selected ? FontWeight.w700 : FontWeight.w500,
              color: selected ? cs.primary : cs.onSurface,
            ),
          ),
        ],
      ),
    );
  }
}

class _SwatchPiePainter extends CustomPainter {
  const _SwatchPiePainter({
    required this.topArc,
    required this.leftArc,
    required this.rightArc,
    required this.coreDot,
  });

  final Color topArc;
  final Color leftArc;
  final Color rightArc;
  final Color coreDot;

  @override
  void paint(Canvas canvas, Size size) {
    final rect = Offset.zero & size;
    canvas.drawArc(rect, math.pi, math.pi, true, Paint()..color = topArc);
    canvas.drawArc(rect, math.pi / 2, math.pi / 2, true, Paint()..color = leftArc);
    canvas.drawArc(rect, 0, math.pi / 2, true, Paint()..color = rightArc);
    canvas.drawCircle(
      Offset(size.width / 2, size.height / 2),
      size.shortestSide * 0.28,
      Paint()..color = coreDot,
    );
  }

  @override
  bool shouldRepaint(covariant _SwatchPiePainter old) =>
      old.topArc != topArc ||
      old.leftArc != leftArc ||
      old.rightArc != rightArc ||
      old.coreDot != coreDot;
}
