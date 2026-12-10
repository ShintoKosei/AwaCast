import 'dart:convert';
import 'package:flutter_test/flutter_test.dart';
import 'package:awacast_desktop/core/awc_controller.dart';

void main() {
  group('AwcController security hardening', () {
    test('generates unique 256-bit local core auth tokens', () {
      final a = AwcController();
      final b = AwcController();
      final tokA = a.coreAuthHeaders['X-AwaCast-Token'];
      final tokB = b.coreAuthHeaders['X-AwaCast-Token'];

      expect(tokA, isNotNull);
      expect(tokA!.length, 64);
      expect(RegExp(r'^[0-9a-f]{64}$').hasMatch(tokA), isTrue);
      expect(tokA, isNot(equals(tokB)));
    });

    test('pre-populates strong random MediaMTX receiver credentials by default', () {
      final ctrl = AwcController();
      expect(ctrl.receiverAuthUser, equals('awacast'));
      expect(ctrl.receiverAuthPass.length, equals(16));

      final firstPass = ctrl.receiverAuthPass;
      ctrl.regenerateReceiverCredentials();
      expect(ctrl.receiverAuthPass.length, equals(16));
      expect(ctrl.receiverAuthPass, isNot(equals(firstPass)));

      ctrl.clearReceiverCredentials();
      expect(ctrl.receiverAuthUser, isEmpty);
      expect(ctrl.receiverAuthPass, isEmpty);
    });

    test('builds HTTP Basic Auth header for Android control API only when configured', () {
      final ctrl = AwcController();
      expect(ctrl.buildPhoneAuthHeaders(), isEmpty);

      ctrl.rtspUsername = 'studio';
      ctrl.rtspPassword = '';
      expect(ctrl.buildPhoneAuthHeaders(), isEmpty);

      ctrl.rtspPassword = 's3cr3t!';
      final headers = ctrl.buildPhoneAuthHeaders(jsonContent: true);
      expect(headers['Content-Type'], equals('application/json'));
      expect(
        headers['Authorization'],
        equals('Basic ${base64Encode(utf8.encode('studio:s3cr3t!'))}'),
      );
    });
  });
}
