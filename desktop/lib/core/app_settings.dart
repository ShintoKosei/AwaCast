import 'dart:convert';
import 'dart:io';
import 'package:flutter/material.dart';
import 'package:flutter_miuix/miuix.dart';
import 'window_bridge.dart';

enum UiEngine { miuix, m3e }

enum MiuixVersion { os4, os3 }

enum AppLanguage { system, zh, en }

class AccentPreset {
  const AccentPreset(this.id, this.labelZh, this.labelEn, this.color);
  final String id;
  final String labelZh;
  final String labelEn;
  final Color color;
}

/// Curated accent presets aligned with Android `ThemeAccentColor` (default = Pink, no 'default' blue entry).
const List<AccentPreset> kAccentPresets = [
  AccentPreset('pink', '粉红色', 'Pink', Color(0xFF8F4A4C)),
  AccentPreset('red', '红色', 'Red', Color(0xFFBA1A1A)),
  AccentPreset('orange', '橙色', 'Orange', Color(0xFFE65100)),
  AccentPreset('amber', '琥珀色', 'Amber', Color(0xFFD97706)),
  AccentPreset('yellow', '黄色', 'Yellow', Color(0xFFC0A000)),
  AccentPreset('emerald', '绿色', 'Emerald', Color(0xFF10B981)),
  AccentPreset('teal', '蓝绿色', 'Teal', Color(0xFF00796B)),
  AccentPreset('cyan', '青色', 'Cyan', Color(0xFF00838F)),
  AccentPreset('lightblue', '浅蓝色', 'Light Blue', Color(0xFF0288D1)),
  AccentPreset('indigo', '靛蓝色', 'Indigo', Color(0xFF3949AB)),
  AccentPreset('purple', '紫色', 'Purple', Color(0xFF6750A4)),
];

class AppSettings extends ChangeNotifier {
  bool _disposed = false;
  UiEngine uiEngine = UiEngine.miuix;
  MiuixVersion miuixVersion = MiuixVersion.os4;
  ThemeMode themeMode = ThemeMode.system;
  bool pureBlack = false;
  bool useCustomColor = true;
  bool useWindowsAccent = false;
  Color windowsAccent = const Color(0xFF8F4A4C);
  String accentId = 'pink';
  MiuixThemePaletteStyle paletteStyle = MiuixThemePaletteStyle.tonalSpot;
  bool liquidGlass = true;
  bool blurEnabled = true;
  double uiScale = 1.0; // 0.85..1.20 in strict 5% steps
  AppLanguage language = AppLanguage.system;

  bool get isMiuix => uiEngine == UiEngine.miuix;
  bool get isDefaultM3ePink =>
      useCustomColor && !useWindowsAccent && accentId == 'pink';
  bool get effectiveGlass =>
      isMiuix && miuixVersion == MiuixVersion.os4 && liquidGlass;
  bool get effectiveBlur => isMiuix && blurEnabled;

  Color get effectiveSeed {
    if (!useCustomColor) return const Color(0xFF3482FF);
    if (useWindowsAccent) return windowsAccent;
    return kAccentPresets
        .firstWhere((e) => e.id == accentId, orElse: () => kAccentPresets.first)
        .color;
  }

  bool get isZh {
    if (language == AppLanguage.zh) return true;
    if (language == AppLanguage.en) return false;
    final locale = WidgetsBinding.instance.platformDispatcher.locale;
    return locale.languageCode.toLowerCase().startsWith('zh');
  }

  File _settingsFile() {
    final appData = Platform.environment['APPDATA'] ?? Directory.systemTemp.path;
    final dir = Directory('$appData${Platform.pathSeparator}AWC');
    if (!dir.existsSync()) dir.createSync(recursive: true);
    return File('${dir.path}${Platform.pathSeparator}ui_settings.json');
  }

  Future<void> load() async {
    final accent = await WindowBridge.getAccentColor();
    if (_disposed) return;
    windowsAccent = accent;
    try {
      final f = _settingsFile();
      if (f.existsSync()) {
        final map = jsonDecode(f.readAsStringSync()) as Map<String, dynamic>;
        uiEngine = UiEngine.values.firstWhere(
          (e) => e.name == map['uiEngine'],
          orElse: () => UiEngine.miuix,
        );
        miuixVersion = map['miuixVersion'] == 'os3' || map['miuixVersion'] == 'os2'
            ? MiuixVersion.os3
            : MiuixVersion.os4;
        themeMode = ThemeMode.values.firstWhere(
          (e) => e.name == map['themeMode'],
          orElse: () => ThemeMode.system,
        );
        pureBlack = (map['pureBlack'] as bool?) ?? false;
        useCustomColor = (map['useCustomColor'] as bool?) ?? true;
        useWindowsAccent = (map['useWindowsAccent'] as bool?) ?? false;
        final rawAccent = (map['accentId'] as String?) ?? 'pink';
        accentId = (rawAccent == 'm3e_pink' ||
                rawAccent == 'rose' ||
                rawAccent == 'default' ||
                rawAccent == 'hyper_blue')
            ? 'pink'
            : rawAccent;
        paletteStyle = MiuixThemePaletteStyle.values.firstWhere(
          (e) => e.name == map['paletteStyle'],
          orElse: () => MiuixThemePaletteStyle.tonalSpot,
        );
        liquidGlass = (map['liquidGlass'] as bool?) ?? true;
        blurEnabled = (map['blurEnabled'] as bool?) ?? true;
        final rawScale = ((map['uiScale'] as num?) ?? 1.0).toDouble();
        uiScale = ((rawScale * 20).round() / 20.0).clamp(0.85, 1.20);
        language = AppLanguage.values.firstWhere(
          (e) => e.name == map['language'],
          orElse: () => AppLanguage.system,
        );
      }
    } catch (_) {}
    if (!_disposed) {
      notifyListeners();
    }
  }

  void _save() {
    try {
      _settingsFile().writeAsStringSync(jsonEncode({
        'uiEngine': uiEngine.name,
        'miuixVersion': miuixVersion.name,
        'themeMode': themeMode.name,
        'pureBlack': pureBlack,
        'useCustomColor': useCustomColor,
        'useWindowsAccent': useWindowsAccent,
        'accentId': accentId,
        'paletteStyle': paletteStyle.name,
        'liquidGlass': liquidGlass,
        'blurEnabled': blurEnabled,
        'uiScale': uiScale,
        'language': language.name,
      }));
    } catch (_) {}
  }

  void update(VoidCallback fn) {
    if (_disposed) return;
    fn();
    _save();
    notifyListeners();
  }

  @override
  void dispose() {
    _disposed = true;
    super.dispose();
  }
}
