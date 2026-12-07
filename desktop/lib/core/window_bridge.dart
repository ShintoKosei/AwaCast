import 'package:flutter/services.dart';

/// Native Win32 frameless window & DWM accent color bridge (zero symlink plugins).
class WindowBridge {
  static const _channel = MethodChannel('awc/window');

  static Future<void> startDragging() async {
    try {
      await _channel.invokeMethod('startDragging');
    } catch (_) {}
  }

  static Future<void> minimize() async {
    try {
      await _channel.invokeMethod('minimize');
    } catch (_) {}
  }

  static Future<bool> toggleMaximize() async {
    try {
      final res = await _channel.invokeMethod<bool>('toggleMaximize');
      return res ?? false;
    } catch (_) {
      return false;
    }
  }

  static Future<bool> isMaximized() async {
    try {
      final res = await _channel.invokeMethod<bool>('isMaximized');
      return res ?? false;
    } catch (_) {
      return false;
    }
  }

  static Future<void> close() async {
    try {
      await _channel.invokeMethod('close');
    } catch (_) {}
  }

  static Future<Color> getAccentColor() async {
    try {
      final argb = await _channel.invokeMethod<int>('getAccentColor');
      if (argb != null && argb != 0) {
        return Color(argb | 0xFF000000);
      }
    } catch (_) {}
    return const Color(0xFF0D84FF);
  }
}
