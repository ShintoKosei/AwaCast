import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:awacast_desktop/core/app_settings.dart';
import 'package:awacast_desktop/core/awc_controller.dart';
import 'package:awacast_desktop/main.dart';

void main() {
  testWidgets('AwcDesktopApp renders shell smoke test', (WidgetTester tester) async {
    tester.view.physicalSize = const Size(1280, 800);
    tester.view.devicePixelRatio = 1.0;
    addTearDown(tester.view.resetPhysicalSize);
    addTearDown(tester.view.resetDevicePixelRatio);

    final settings = AppSettings();
    final controller = AwcController();
    await tester.pumpWidget(AwcDesktopApp(
      settings: settings,
      controller: controller,
    ));
    await tester.pump();
    expect(find.byType(AwcDesktopApp), findsOneWidget);
  });
}
