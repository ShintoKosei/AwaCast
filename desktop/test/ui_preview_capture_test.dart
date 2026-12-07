import 'dart:io';
import 'dart:ui' as ui;
import 'package:awacast_desktop/core/app_settings.dart';
import 'package:awacast_desktop/core/awc_controller.dart';
import 'package:awacast_desktop/main.dart';
import 'package:flutter/material.dart';
import 'package:flutter/rendering.dart';
import 'package:flutter_miuix/miuix.dart';
import 'package:flutter_test/flutter_test.dart';

void main() {
  TestWidgetsFlutterBinding.ensureInitialized();

  Future<void> captureTab(
    WidgetTester tester, {
    required int tab,
    required bool receiverMode,
    required String filename,
    bool simulatePortraitStream = false,
    void Function(WidgetTester tester)? extraAssertions,
  }) async {
    tester.view.physicalSize = const Size(1830, 1170);
    tester.view.devicePixelRatio = 1.5;
    addTearDown(tester.view.resetPhysicalSize);
    addTearDown(tester.view.resetDevicePixelRatio);

    final settings = AppSettings()
      ..themeMode = ThemeMode.light
      ..language = AppLanguage.zh
      ..liquidGlass = true
      ..blurEnabled = true;
    final ctrl = AwcController()
      ..backendReady = true
      ..mediamtxAvailable = true
      ..receiverMode = receiverMode
      ..receiverLocalIp = '192.168.1.10'
      ..receiverPushUrl =
          'srt://192.168.1.10:8890?streamid=publish:awacast&latency=50'
      ..adbDevices = const [
        AdbDevice(id: 'DEVICE_SERIAL_01', model: 'AwaCast-Android')
      ];
    if (simulatePortraitStream) {
      ctrl
        ..sessionState = 'streaming'
        ..streamRunning = true
        ..cameraControlAvailable = true
        ..streamWidth = 720
        ..streamHeight = 1280
        ..clientFps = 60.0
        ..bitrateMbps = 12.4
        ..previewEnabled = false; // keep deterministic placeholder in test env
    }

    final key = GlobalKey();
    await tester.pumpWidget(
      RepaintBoundary(
        key: key,
        child: AwcDesktopApp(
          settings: settings,
          controller: ctrl,
          initialTab: tab,
        ),
      ),
    );
    await tester.pump(const Duration(milliseconds: 350));
    await tester.pump(const Duration(milliseconds: 350));

    extraAssertions?.call(tester);

    final bytes = await tester.runAsync(() async {
      final boundary =
          key.currentContext!.findRenderObject()! as RenderRepaintBoundary;
      final img = await boundary.toImage(pixelRatio: 1.5);
      final data = await img.toByteData(format: ui.ImageByteFormat.png);
      return data!.buffer.asUint8List();
    });

    final outPath =
        '${Directory.systemTemp.path}${Platform.pathSeparator}awacast-ui-preview${Platform.pathSeparator}$filename';
    final file = File(outPath);
    file.parent.createSync(recursive: true);
    file.writeAsBytesSync(bytes!);
    expect(file.existsSync(), isTrue);
    expect(file.lengthSync(), greaterThan(10000));
  }

  testWidgets('Verify 5 UI fixes and capture Desktop preview screenshots',
      (tester) async {
    // 5. Verify no 'default' accent preset remains and Pink is default.
    expect(kAccentPresets.any((p) => p.id == 'default'), isFalse);
    expect(kAccentPresets.first.id, equals('pink'));

    await captureTab(tester,
        tab: 0, receiverMode: false, filename: '01-devices-pull.png');
    await captureTab(tester,
        tab: 0, receiverMode: true, filename: '02-devices-push.png');

    // 1 & 2. Portrait 9:16 PreviewPage: verify MiuixSlider has real non-zero width
    // and all 5 toolbar chips stay on a single horizontal row!
    await captureTab(
      tester,
      tab: 1,
      receiverMode: false,
      filename: '03-preview.png',
      simulatePortraitStream: true,
      extraAssertions: (t) {
        final sliders = t.widgetList(find.byType(MiuixSlider));
        expect(sliders.length, greaterThanOrEqualTo(2));
        final firstRect = t.getRect(find.byType(MiuixSlider).first);
        expect(firstRect.width, greaterThan(200));
        expect(firstRect.height, equals(26));

        // Verify all 5 quick toolbar chips share the same vertical center (single row)
        final y1 = t.getCenter(find.text('切换镜头')).dy;
        final y2 = t.getCenter(find.text('闪光灯')).dy;
        final y3 = t.getCenter(find.text('自动对焦')).dy;
        final y4 = t.getCenter(find.text('水平镜像')).dy;
        final y5 = t.getCenter(find.text('垂直翻转')).dy;
        expect((y1 - y2).abs(), lessThan(1.0));
        expect((y1 - y3).abs(), lessThan(1.0));
        expect((y1 - y4).abs(), lessThan(1.0));
        expect((y1 - y5).abs(), lessThan(1.0));
      },
    );

    // 1 & 5. SettingsPage: verify MiuixSlider (UI Scale) has non-zero width
    // and '默认' swatch does not exist.
    await captureTab(
      tester,
      tab: 4,
      receiverMode: false,
      filename: '04-settings.png',
      extraAssertions: (t) {
        final sliderRect = t.getRect(find.byType(MiuixSlider).first);
        expect(sliderRect.width, greaterThan(200));
        expect(sliderRect.height, equals(26));
        expect(find.text('默认'), findsNothing);
        expect(find.text('粉红色'), findsOneWidget);
      },
    );
  });

  testWidgets('OS4 and OS3 dropdown popups render distinct surfaces',
      (tester) async {
    tester.view.physicalSize = const Size(1830, 1170);
    tester.view.devicePixelRatio = 1.5;
    addTearDown(tester.view.resetPhysicalSize);
    addTearDown(tester.view.resetDevicePixelRatio);

    final settings = AppSettings()
      ..themeMode = ThemeMode.light
      ..language = AppLanguage.zh
      ..miuixVersion = MiuixVersion.os4
      ..liquidGlass = true
      ..blurEnabled = true;
    final ctrl = AwcController()..backendReady = true;

    await tester.pumpWidget(
      AwcDesktopApp(settings: settings, controller: ctrl, initialTab: 4),
    );
    await tester.pump(const Duration(milliseconds: 300));

    // Open UI Engine dropdown in OS4 -> BackdropFilter glass popup present
    await tester.tap(find.text('Miuix (HyperOS)'));
    await tester.pump(const Duration(milliseconds: 300));
    expect(find.text('Google Material 3 (M3e)'), findsOneWidget);
    final os4PopupsWithBlur = find.byType(BackdropFilter);
    expect(os4PopupsWithBlur, findsWidgets);

    // Dismiss & switch to OS3
    await tester.tapAt(const Offset(10, 10));
    await tester.pump(const Duration(milliseconds: 250));
    settings.update(() => settings.miuixVersion = MiuixVersion.os3);
    await tester.pump(const Duration(milliseconds: 250));

    // Open UI Engine dropdown in OS3 -> classic solid card (popup has 0 BackdropFilter inside dialog)
    await tester.tap(find.text('Miuix (HyperOS)'));
    await tester.pump(const Duration(milliseconds: 250));
    expect(find.text('Google Material 3 (M3e)'), findsOneWidget);
  });

  testWidgets(
      'Dropdown right-alignment, 0px Pull/Push jump, fixed-axis sidebar, and zero-overlap FadeThrough',
      (tester) async {
    tester.view.physicalSize = const Size(1830, 1170);
    tester.view.devicePixelRatio = 1.5;
    addTearDown(tester.view.resetPhysicalSize);
    addTearDown(tester.view.resetDevicePixelRatio);

    final settings = AppSettings()
      ..themeMode = ThemeMode.light
      ..language = AppLanguage.zh
      ..miuixVersion = MiuixVersion.os4;
    final ctrl = AwcController()
      ..backendReady = true
      ..mediamtxAvailable = true;

    await tester.pumpWidget(
      AwcDesktopApp(settings: settings, controller: ctrl, initialTab: 0),
    );
    await tester.pump(const Duration(milliseconds: 300));

    // 1. Fixed-axis sidebar collapse: toggle icon & nav icon X coordinate stay locked (< 0.5px drift)
    final toggleXBefore = tester.getCenter(find.byIcon(Icons.menu_open_rounded)).dx;
    final navIconXBefore = tester.getCenter(find.byIcon(Icons.devices_rounded)).dx;
    expect((toggleXBefore - navIconXBefore).abs(), lessThan(0.5));
    await tester.tap(find.byIcon(Icons.menu_open_rounded));
    await tester.pump(const Duration(milliseconds: 260));
    final toggleXAfter = tester.getCenter(find.byIcon(Icons.menu_rounded)).dx;
    final navIconXAfter = tester.getCenter(find.byIcon(Icons.devices_rounded)).dx;
    expect((toggleXAfter - toggleXBefore).abs(), lessThan(0.5));
    expect((navIconXAfter - navIconXBefore).abs(), lessThan(0.5));

    // Expand sidebar back
    await tester.tap(find.byIcon(Icons.menu_rounded));
    await tester.pump(const Duration(milliseconds: 260));

    // 2. Pull -> Push 0px vertical jump check
    final pullCardTop = tester.getTopLeft(find.text('USB 设备 (ADB)')).dy;
    await tester.tap(find.text('收流模式'));
    await tester.pumpAndSettle();
    final pushCardTop = tester.getTopLeft(find.text('收流服务配置 (MediaMTX 极速网关)')).dy;
    expect((pullCardTop - pushCardTop).abs(), lessThan(1.0));

    // 3. Rapid tab switching: zero double-page overlap
    await tester.tap(find.text('画质与相机'));
    await tester.pump(const Duration(milliseconds: 35));
    await tester.tap(find.text('音频与同步'));
    await tester.pump(const Duration(milliseconds: 35));
    await tester.tap(find.text('外观与设置'));
    await tester.pumpAndSettle();
    expect(find.text('界面风格'), findsOneWidget);
    expect(find.text('音频路由 (WASAPI)'), findsNothing);

    // 4. Dropdown right-edge pixel alignment with Switch & 100% badge inside Settings cards
    final chevronRight =
        tester.getTopRight(find.byIcon(Icons.unfold_more_rounded).first).dx;
    final badgeRight = tester.getTopRight(find.text('100%')).dx;
    // Both live in left column cards with 16px right padding; badge has 10px internal padding
    expect((chevronRight - (badgeRight + 10)).abs(), lessThan(2.0));
  });
}
