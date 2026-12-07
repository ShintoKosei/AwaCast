import 'package:flutter/material.dart';
import 'package:material_symbols_icons/symbols.dart';
import '../core/app_settings.dart';

/// Unified dual-engine icon mapping:
/// - In M3e mode: uses genuine Material Symbols Rounded (`material_symbols_icons`)
///   with Expressive filled (selected) / outlined (unselected) weight transitions.
/// - In Miuix mode: uses clean rounded HyperOS-compatible glyphs.
class AppIcons {
  const AppIcons._();

  static IconData devices(AppSettings s) =>
      s.isMiuix ? Icons.devices_rounded : Symbols.devices_rounded;

  static IconData preview(AppSettings s) =>
      s.isMiuix ? Icons.videocam_rounded : Symbols.videocam_rounded;

  static IconData video(AppSettings s) =>
      s.isMiuix ? Icons.tune_rounded : Symbols.tune_rounded;

  static IconData audio(AppSettings s) =>
      s.isMiuix ? Icons.graphic_eq_rounded : Symbols.graphic_eq_rounded;

  static IconData settings(AppSettings s) =>
      s.isMiuix ? Icons.palette_rounded : Symbols.palette_rounded;

  static IconData usb(AppSettings s) =>
      s.isMiuix ? Icons.usb_rounded : Symbols.usb_rounded;

  static IconData usbOff(AppSettings s) =>
      s.isMiuix ? Icons.usb_off_rounded : Symbols.usb_off_rounded;

  static IconData wifi(AppSettings s) =>
      s.isMiuix ? Icons.wifi_rounded : Symbols.wifi_rounded;

  static IconData wifiScan(AppSettings s) =>
      s.isMiuix ? Icons.wifi_find_rounded : Symbols.wifi_find_rounded;

  static IconData smartphone(AppSettings s) =>
      s.isMiuix ? Icons.smartphone_rounded : Symbols.smartphone_rounded;

  static IconData pullMode(AppSettings s) =>
      s.isMiuix ? Icons.download_rounded : Symbols.download_rounded;

  static IconData pushMode(AppSettings s) =>
      s.isMiuix ? Icons.cell_tower_rounded : Symbols.cell_tower_rounded;

  static IconData link(AppSettings s) =>
      s.isMiuix ? Icons.link_rounded : Symbols.link_rounded;

  static IconData copy(AppSettings s) =>
      s.isMiuix ? Icons.copy_rounded : Symbols.content_copy_rounded;

  static IconData check(AppSettings s) =>
      s.isMiuix ? Icons.check_rounded : Symbols.check_rounded;

  static IconData close(AppSettings s) =>
      s.isMiuix ? Icons.close_rounded : Symbols.close_rounded;

  static IconData play(AppSettings s) =>
      s.isMiuix ? Icons.play_arrow_rounded : Symbols.play_arrow_rounded;

  static IconData stop(AppSettings s) =>
      s.isMiuix ? Icons.stop_rounded : Symbols.stop_rounded;

  static IconData playCircle(AppSettings s) =>
      s.isMiuix ? Icons.play_circle_rounded : Symbols.play_circle_rounded;

  static IconData stopCircle(AppSettings s) =>
      s.isMiuix ? Icons.stop_circle_rounded : Symbols.stop_circle_rounded;

  static IconData refresh(AppSettings s) =>
      s.isMiuix ? Icons.refresh_rounded : Symbols.refresh_rounded;

  static IconData camera(AppSettings s) =>
      s.isMiuix ? Icons.photo_camera_rounded : Symbols.photo_camera_rounded;

  static IconData screenShare(AppSettings s) =>
      s.isMiuix ? Icons.screen_share_rounded : Symbols.screen_share_rounded;

  static IconData cameraSwitch(AppSettings s) =>
      s.isMiuix ? Icons.cameraswitch_rounded : Symbols.cameraswitch_rounded;

  static IconData flashOn(AppSettings s) =>
      s.isMiuix ? Icons.flash_on_rounded : Symbols.flash_on_rounded;

  static IconData flashOff(AppSettings s) =>
      s.isMiuix ? Icons.flash_off_rounded : Symbols.flash_off_rounded;

  static IconData focus(AppSettings s) => s.isMiuix
      ? Icons.center_focus_strong_rounded
      : Symbols.center_focus_strong_rounded;

  static IconData flipH(AppSettings s) =>
      s.isMiuix ? Icons.flip_rounded : Symbols.flip_rounded;

  static IconData flipV(AppSettings s) => s.isMiuix
      ? Icons.flip_camera_android_rounded
      : Symbols.flip_camera_android_rounded;

  static IconData virtualCam(AppSettings s) =>
      s.isMiuix ? Icons.camera_enhance_rounded : Symbols.linked_camera_rounded;

  static IconData mic(AppSettings s) =>
      s.isMiuix ? Icons.mic_rounded : Symbols.mic_rounded;

  static IconData micOff(AppSettings s) =>
      s.isMiuix ? Icons.mic_off_rounded : Symbols.mic_off_rounded;

  static IconData sensors(AppSettings s) =>
      s.isMiuix ? Icons.sensors_rounded : Symbols.sensors_rounded;

  static IconData menuOpen(AppSettings s) =>
      s.isMiuix ? Icons.menu_open_rounded : Symbols.menu_open_rounded;

  static IconData menu(AppSettings s) =>
      s.isMiuix ? Icons.menu_rounded : Symbols.menu_rounded;

  static IconData chevronRight(AppSettings s) =>
      s.isMiuix ? Icons.chevron_right_rounded : Symbols.chevron_right_rounded;

  static IconData unfoldMore(AppSettings s) =>
      s.isMiuix ? Icons.unfold_more_rounded : Symbols.unfold_more_rounded;

  static IconData info(AppSettings s) =>
      s.isMiuix ? Icons.info_outline_rounded : Symbols.info_rounded;

  static IconData warning(AppSettings s) =>
      s.isMiuix ? Icons.warning_amber_rounded : Symbols.warning_rounded;

  static IconData error(AppSettings s) =>
      s.isMiuix ? Icons.error_outline_rounded : Symbols.error_rounded;

  static IconData checkCircle(AppSettings s) => s.isMiuix
      ? Icons.check_circle_outline_rounded
      : Symbols.check_circle_rounded;
}

/// Renders an icon with Material Symbols variable-font `fill` & `weight` in M3e mode.
class AppIcon extends StatelessWidget {
  const AppIcon(
    this.icon, {
    super.key,
    required this.settings,
    this.size = 18,
    this.color,
    this.filled = false,
  });

  final IconData icon;
  final AppSettings settings;
  final double size;
  final Color? color;
  final bool filled;

  @override
  Widget build(BuildContext context) {
    if (settings.isMiuix) {
      return Icon(icon, size: size, color: color);
    }
    return Icon(
      icon,
      size: size,
      color: color,
      fill: filled ? 1.0 : 0.0,
      weight: filled ? 500 : 400,
      opticalSize: size.clamp(20, 48),
    );
  }
}
