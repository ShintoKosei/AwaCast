import 'dart:async';
import 'package:flutter/material.dart';
import 'package:flutter/services.dart';
import '../../core/app_settings.dart';
import '../../core/app_strings.dart';
import '../../core/awc_controller.dart';
import '../adaptive_kit.dart';
import '../app_icons.dart';
import '../smooth_scroll.dart';

class DevicesPage extends StatefulWidget {
  const DevicesPage({
    super.key,
    required this.settings,
    required this.controller,
    required this.onJumpPreview,
  });

  final AppSettings settings;
  final AwcController controller;
  final VoidCallback onJumpPreview;

  @override
  State<DevicesPage> createState() => _DevicesPageState();
}

class _DevicesPageState extends State<DevicesPage> {
  late final TextEditingController _ipCtrl;
  late final TextEditingController _portCtrl;
  late final TextEditingController _audioPortCtrl;
  late final TextEditingController _userCtrl;
  late final TextEditingController _passCtrl;
  late final TextEditingController _recPortCtrl;
  late final TextEditingController _recPathCtrl;
  late final TextEditingController _recSrtPassCtrl;
  late final TextEditingController _recUserCtrl;
  late final TextEditingController _recPassCtrl;
  Timer? _copiedResetTimer;
  String? _copiedTag;

  static const _receiverProtocols = [
    ('srt', 'SRT Listener (H.264 / H.265)'),
    ('rtmp', 'RTMP / Enhanced RTMP'),
    ('rtsp', 'RTSP Server (Client 推流)'),
    ('whip', 'WebRTC (WHIP)'),
  ];

  @override
  void initState() {
    super.initState();
    final ctrl = widget.controller;
    _ipCtrl = TextEditingController(text: ctrl.hostIp);
    _portCtrl = TextEditingController(text: ctrl.streamPort.toString());
    _audioPortCtrl = TextEditingController(
      text: ctrl.companionAudioPort?.toString() ?? '',
    );
    _userCtrl = TextEditingController(text: ctrl.rtspUsername);
    _passCtrl = TextEditingController(text: ctrl.rtspPassword);
    _recPortCtrl =
        TextEditingController(text: ctrl.activeReceiverPort.toString());
    _recPathCtrl = TextEditingController(text: ctrl.receiverPath);
    _recSrtPassCtrl = TextEditingController(text: ctrl.receiverSrtPassphrase);
    _recUserCtrl = TextEditingController(text: ctrl.receiverAuthUser);
    _recPassCtrl = TextEditingController(text: ctrl.receiverAuthPass);
  }

  @override
  void dispose() {
    _copiedResetTimer?.cancel();
    _ipCtrl.dispose();
    _portCtrl.dispose();
    _audioPortCtrl.dispose();
    _userCtrl.dispose();
    _passCtrl.dispose();
    _recPortCtrl.dispose();
    _recPathCtrl.dispose();
    _recSrtPassCtrl.dispose();
    _recUserCtrl.dispose();
    _recPassCtrl.dispose();
    super.dispose();
  }

  Future<void> _copyText(String text, String tag) async {
    await Clipboard.setData(ClipboardData(text: text));
    if (!mounted) return;
    setState(() => _copiedTag = tag);
    _copiedResetTimer?.cancel();
    _copiedResetTimer = Timer(const Duration(seconds: 2), () {
      if (mounted && _copiedTag == tag) {
        setState(() => _copiedTag = null);
      }
    });
  }

  Widget _buildInputField({
    required BuildContext context,
    required TextEditingController controller,
    required String label,
    String? hint,
    required ValueChanged<String> onChanged,
    bool obscureText = false,
  }) {
    final cs = Theme.of(context).colorScheme;
    final isDark = Theme.of(context).brightness == Brightness.dark;
    final isMiuix = widget.settings.isMiuix;
    return Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        Padding(
          padding: const EdgeInsets.only(left: 2, bottom: 6),
          child: Text(
            label,
            maxLines: 1,
            overflow: TextOverflow.ellipsis,
            style: TextStyle(
              fontSize: 12.5,
              fontWeight: FontWeight.w600,
              color: cs.onSurfaceVariant,
            ),
          ),
        ),
        SizedBox(
          height: 44,
          child: TextField(
            controller: controller,
            obscureText: obscureText,
            onChanged: onChanged,
            style: TextStyle(fontSize: 13.5, color: cs.onSurface),
            decoration: InputDecoration(
              hintText: hint,
              hintStyle: TextStyle(
                fontSize: 13,
                color: cs.onSurfaceVariant.withValues(alpha: 0.55),
              ),
              filled: true,
              fillColor: isMiuix
                  ? cs.surfaceContainerLowest
                  : cs.surfaceContainerHighest.withValues(alpha: 0.55),
              contentPadding:
                  const EdgeInsets.symmetric(horizontal: 14, vertical: 12),
              enabledBorder: OutlineInputBorder(
                borderRadius: BorderRadius.circular(isMiuix ? 12 : 14),
                borderSide: BorderSide(
                  color: cs.outlineVariant.withValues(alpha: isDark ? 0.45 : 0.65),
                  width: 1,
                ),
              ),
              focusedBorder: OutlineInputBorder(
                borderRadius: BorderRadius.circular(isMiuix ? 12 : 14),
                borderSide: BorderSide(color: cs.primary, width: 1.5),
              ),
            ),
          ),
        ),
      ],
    );
  }

  @override
  Widget build(BuildContext context) {
    final settings = widget.settings;
    final ctrl = widget.controller;
    final s = AppStrings(zh: settings.isZh);
    final cs = Theme.of(context).colorScheme;

    return ListenableBuilder(
      listenable: ctrl,
      builder: (context, _) {
        final zh = settings.isZh;
        return SmoothDesktopScrollView(
          maxWidth: 1020,
          padding: const EdgeInsets.fromLTRB(24, 16, 24, 168),
          blurEnabled: settings.effectiveBlur,
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: [
              // Top header: title on left, spacious mode switcher aligned on right
              LayoutBuilder(
                builder: (context, constraints) {
                  final compact = constraints.maxWidth < 680;
                  final titleBlock = Column(
                    crossAxisAlignment: CrossAxisAlignment.start,
                    children: [
                      Text(
                        s.navDevices,
                        style: TextStyle(
                          fontSize: 26,
                          fontWeight: FontWeight.w800,
                          letterSpacing: -0.3,
                          color: cs.onSurface,
                        ),
                      ),
                      const SizedBox(height: 3),
                      Text(
                        ctrl.streamRunning
                            ? '${s.streaming} · ${ctrl.activeDeviceLabel}'
                            : (ctrl.receiverRunning
                                ? '${ctrl.receiverProtocol.toUpperCase()} :${ctrl.activeReceiverPort} · ${ctrl.receiverPublisherConnected ? s.publisherConnected : s.waitingPublisher}'
                                : s.appSubtitle),
                        style: TextStyle(
                          fontSize: 13,
                          color: cs.onSurfaceVariant,
                        ),
                      ),
                    ],
                  );
                  final modeSwitcher = ConstrainedBox(
                    constraints: BoxConstraints(
                      maxWidth: compact ? double.infinity : 352,
                    ),
                    child: SlidingSegmentedControl(
                      settings: settings,
                      height: 44,
                      items: [
                        (AppIcons.pullMode(settings), zh ? '拉流模式' : 'Pull Mode'),
                        (AppIcons.pushMode(settings), zh ? '收流模式' : 'Push Receiver'),
                      ],
                      selectedIndex: ctrl.receiverMode ? 1 : 0,
                      onChanged: (idx) => ctrl.setConnectionMode(idx == 1),
                    ),
                  );
                  if (compact) {
                    return Column(
                      crossAxisAlignment: CrossAxisAlignment.stretch,
                      children: [
                        titleBlock,
                        const SizedBox(height: 14),
                        modeSwitcher,
                      ],
                    );
                  }
                  return Row(
                    crossAxisAlignment: CrossAxisAlignment.center,
                    children: [
                      Expanded(child: titleBlock),
                      const SizedBox(width: 16),
                      SizedBox(width: 340, child: modeSwitcher),
                    ],
                  );
                },
              ),

              const SizedBox(height: 16),

              if (ctrl.connectionError != null) ...[
                Container(
                  padding: const EdgeInsets.symmetric(
                      horizontal: 14, vertical: 10),
                  margin: const EdgeInsets.only(bottom: 12),
                  decoration: BoxDecoration(
                    color: cs.errorContainer.withValues(alpha: 0.72),
                    borderRadius: BorderRadius.circular(14),
                    border:
                        Border.all(color: cs.error.withValues(alpha: 0.45)),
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
                          ctrl.connectionError!,
                          style: TextStyle(
                            fontSize: 12.5,
                            fontWeight: FontWeight.w600,
                            color: cs.onErrorContainer,
                          ),
                        ),
                      ),
                      InteractiveSurface(
                        onTap: ctrl.clearConnectionError,
                        borderRadius: BorderRadius.circular(8),
                        padding: const EdgeInsets.all(4),
                        child: AppIcon(AppIcons.close(settings),
                            settings: settings,
                            size: 16,
                            color: cs.onErrorContainer),
                      ),
                    ],
                  ),
                ),
              ],

              // Responsive 2-column Bento grid with zero-overlap FadeThrough & 0px vertical jump
              LayoutBuilder(
                builder: (context, constraints) {
                  final wide = constraints.maxWidth >= 760;
                  final content = ctrl.receiverMode
                      ? KeyedSubtree(
                          key: const ValueKey('bento-push'),
                          child: _buildReceiverBento(
                            context: context,
                            settings: settings,
                            ctrl: ctrl,
                            s: s,
                            wide: wide,
                          ),
                        )
                      : KeyedSubtree(
                          key: const ValueKey('bento-pull'),
                          child: _buildPullBento(
                            context: context,
                            settings: settings,
                            ctrl: ctrl,
                            s: s,
                            wide: wide,
                          ),
                        );
                  return FadeThroughSwitcher(
                    duration: const Duration(milliseconds: 180),
                    enterOffsetY: 6.0,
                    child: content,
                  );
                },
              ),
            ],
          ),
        );
      },
    );
  }

  Widget _buildPullBento({
    required BuildContext context,
    required AppSettings settings,
    required AwcController ctrl,
    required AppStrings s,
    required bool wide,
  }) {
    final cs = Theme.of(context).colorScheme;

    final leftCol = Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        AdaptiveSectionTitle(
          s.secUsbDevices,
          settings: settings,
          trailing: _SectionActionChip(
            settings: settings,
            icon: AppIcons.refresh(settings),
            label: ctrl.isLoadingAdb ? '...' : s.refresh,
            loading: ctrl.isLoadingAdb,
            onTap: ctrl.isLoadingAdb ? null : ctrl.refreshAdbDevices,
          ),
        ),
        AdaptiveGroupCard(
          settings: settings,
          children: ctrl.adbDevices.isEmpty
              ? [
                  Padding(
                    padding: const EdgeInsets.symmetric(
                        horizontal: 18, vertical: 20),
                    child: Row(
                      children: [
                        AppIcon(AppIcons.usbOff(settings),
                            settings: settings,
                            size: 20,
                            color: cs.onSurfaceVariant),
                        const SizedBox(width: 12),
                        Expanded(
                          child: Text(
                            s.noUsbDevices,
                            style: TextStyle(
                              fontSize: 13,
                              color: cs.onSurfaceVariant,
                            ),
                          ),
                        ),
                      ],
                    ),
                  ),
                ]
              : ctrl.adbDevices
                  .map(
                    (dev) {
                      final isThisActive = (ctrl.isStreaming || ctrl.isConnecting) &&
                          (ctrl.activeDeviceKey == 'adb:${dev.id}' ||
                              (ctrl.hostIp == '127.0.0.1' &&
                                  dev.model.isNotEmpty &&
                                  ctrl.activeDeviceLabel.contains(dev.model)));
                      final actionLabel = isThisActive
                          ? (ctrl.isConnecting
                              ? s.connecting
                              : (settings.isZh ? '已连接 · 断开' : 'Connected · Stop'))
                          : s.connect;
                      return AdaptiveArrowTile(
                        settings: settings,
                        leading: Container(
                          width: 36,
                          height: 36,
                          decoration: BoxDecoration(
                            color: isThisActive
                                ? const Color(0xFF10B981).withValues(alpha: 0.18)
                                : cs.primaryContainer,
                            borderRadius: BorderRadius.circular(11),
                          ),
                          child: AppIcon(AppIcons.smartphone(settings),
                              settings: settings,
                              color: isThisActive
                                  ? const Color(0xFF10B981)
                                  : cs.onPrimaryContainer,
                              filled: true,
                              size: 19),
                        ),
                        title: dev.model.isEmpty ? 'Android Device' : dev.model,
                        summary: 'ADB · ${dev.id}',
                        trailingText: actionLabel,
                        onTap: () async {
                          if (isThisActive) {
                            await ctrl.stopStream();
                            return;
                          }
                          ctrl.activeDeviceKey = 'adb:${dev.id}';
                          widget.onJumpPreview();
                          await ctrl.connectAdbDevice(dev);
                        },
                      );
                    },
                  )
                  .toList(),
        ),
        const SizedBox(height: 6),
        AdaptiveSectionTitle(
          s.secWifiDevices,
          settings: settings,
          trailing: _SectionActionChip(
            settings: settings,
            icon: AppIcons.wifiScan(settings),
            label: ctrl.isScanningWifi ? s.scanning : s.scanWifi,
            primary: true,
            loading: ctrl.isScanningWifi,
            onTap: ctrl.isScanningWifi ? null : ctrl.scanWifiDevices,
          ),
        ),
        AdaptiveGroupCard(
          settings: settings,
          children: ctrl.wifiDevices.isEmpty
              ? [
                  Padding(
                    padding: const EdgeInsets.symmetric(
                        horizontal: 18, vertical: 20),
                    child: Row(
                      children: [
                        AppIcon(AppIcons.wifi(settings),
                            settings: settings,
                            size: 20,
                            color: cs.onSurfaceVariant),
                        const SizedBox(width: 12),
                        Expanded(
                          child: Text(
                            s.noWifiDevices,
                            style: TextStyle(
                              fontSize: 13,
                              color: cs.onSurfaceVariant,
                            ),
                          ),
                        ),
                      ],
                    ),
                  ),
                ]
              : ctrl.wifiDevices
                  .map(
                    (dev) {
                      final isThisActive = (ctrl.isStreaming || ctrl.isConnecting) &&
                          (ctrl.activeDeviceKey == 'wifi:${dev.ip}:${dev.port}' ||
                              ctrl.hostIp == dev.ip);
                      final actionLabel = isThisActive
                          ? (ctrl.isConnecting
                              ? s.connecting
                              : (settings.isZh ? '已连接 · 断开' : 'Connected · Stop'))
                          : s.connect;
                      return AdaptiveArrowTile(
                        settings: settings,
                        leading: Container(
                          width: 36,
                          height: 36,
                          decoration: BoxDecoration(
                            color: isThisActive
                                ? const Color(0xFF10B981).withValues(alpha: 0.18)
                                : cs.secondaryContainer,
                            borderRadius: BorderRadius.circular(11),
                          ),
                          child: AppIcon(AppIcons.wifi(settings),
                              settings: settings,
                              color: isThisActive
                                  ? const Color(0xFF10B981)
                                  : cs.onSecondaryContainer,
                              size: 19),
                        ),
                        title: dev.name,
                        summary:
                            '${dev.ip}:${dev.port} · ${dev.protocol.toUpperCase()} · ${dev.source == 'screen' ? (settings.isZh ? '投屏' : 'Screen') : (settings.isZh ? '相机' : 'Camera')}',
                        trailingText: actionLabel,
                        onTap: () async {
                          if (isThisActive) {
                            await ctrl.stopStream();
                            return;
                          }
                          widget.onJumpPreview();
                          await ctrl.connectWifiDevice(dev);
                        },
                      );
                    },
                  )
                  .toList(),
        ),
      ],
    );

    final rightCol = Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        AdaptiveSectionTitle(s.secManualConnect, settings: settings),
        AdaptiveGroupCard(
          settings: settings,
          children: [
            AdaptiveDropdownTile(
              settings: settings,
              title: s.streamProtocol,
              items: [s.protocolRtsp, s.protocolMjpeg],
              selectedIndex: ctrl.protocol == 'rtsp' ? 0 : 1,
              onSelected: (idx) {
                ctrl.setProtocol(idx == 0 ? 'rtsp' : 'mjpeg');
                _portCtrl.text = ctrl.streamPort.toString();
              },
            ),
            Padding(
              padding: const EdgeInsets.fromLTRB(18, 16, 18, 18),
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.stretch,
                children: [
                  Row(
                    children: [
                      Expanded(
                        flex: 3,
                        child: _buildInputField(
                          context: context,
                          controller: _ipCtrl,
                          label: settings.isZh ? '手机 IP 地址' : 'Phone IP Address',
                          hint: '192.168.1.100',
                          onChanged: (v) => ctrl.hostIp = v.trim(),
                        ),
                      ),
                      const SizedBox(width: 12),
                      Expanded(
                        flex: 2,
                        child: _buildInputField(
                          context: context,
                          controller: _portCtrl,
                          label: settings.isZh ? '视频端口' : 'Video Port',
                          hint: '8554 / 8080',
                          onChanged: (v) {
                            final parsed = int.tryParse(v.trim());
                            if (parsed != null &&
                                parsed > 0 &&
                                parsed <= 65535) {
                              ctrl.streamPort = parsed;
                            }
                          },
                        ),
                      ),
                    ],
                  ),
                  const SizedBox(height: 14),
                  Row(
                    children: [
                      Expanded(
                        child: _buildInputField(
                          context: context,
                          controller: _userCtrl,
                          label: settings.isZh ? 'RTSP 用户名' : 'RTSP Username',
                          hint: settings.isZh ? '可选' : 'Optional',
                          onChanged: (v) => ctrl.rtspUsername = v.trim(),
                        ),
                      ),
                      const SizedBox(width: 12),
                      Expanded(
                        child: _buildInputField(
                          context: context,
                          controller: _passCtrl,
                          label: settings.isZh ? 'RTSP 密码' : 'RTSP Password',
                          hint: settings.isZh ? '可选' : 'Optional',
                          obscureText: true,
                          onChanged: (v) => ctrl.rtspPassword = v,
                        ),
                      ),
                    ],
                  ),
                  const SizedBox(height: 14),
                  _buildInputField(
                    context: context,
                    controller: _audioPortCtrl,
                    label: settings.isZh ? '伴随音频端口' : 'Companion Audio Port',
                    hint: settings.isZh ? '留空自动匹配' : 'Leave blank for auto',
                    onChanged: (v) {
                      final trimmed = v.trim();
                      if (trimmed.isEmpty) {
                        ctrl.companionAudioPort = null;
                      } else {
                        final parsed = int.tryParse(trimmed);
                        if (parsed != null && parsed > 0 && parsed <= 65535) {
                          ctrl.companionAudioPort = parsed;
                        }
                      }
                    },
                  ),
                  const SizedBox(height: 14),
                  Align(
                    alignment: Alignment.centerRight,
                    child: AdaptiveButton(
                      settings: settings,
                      loading: ctrl.isConnecting,
                      label: ctrl.isConnecting ? s.connecting : s.connect,
                      icon: AppIcons.link(settings),
                      onPressed: ctrl.isConnecting
                          ? null
                          : () async {
                              ctrl.hostIp = _ipCtrl.text.trim();
                              final p = int.tryParse(_portCtrl.text.trim());
                              if (p != null && p > 0 && p <= 65535) {
                                ctrl.streamPort = p;
                              }
                              final ap = int.tryParse(_audioPortCtrl.text.trim());
                              ctrl.companionAudioPort =
                                  (ap != null && ap > 0 && ap <= 65535) ? ap : null;
                              ctrl.rtspUsername = _userCtrl.text.trim();
                              ctrl.rtspPassword = _passCtrl.text;
                              ctrl.activeDeviceKey =
                                  'manual:${ctrl.hostIp}:${ctrl.streamPort}';
                              ctrl.activeDeviceLabel =
                                  '${ctrl.hostIp}:${ctrl.streamPort}';
                              widget.onJumpPreview();
                              await ctrl.startStream();
                            },
                    ),
                  ),
                ],
              ),
            ),
          ],
        ),
      ],
    );

    if (!wide) {
      return Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [leftCol, const SizedBox(height: 10), rightCol],
      );
    }
    return Row(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        Expanded(flex: 10, child: leftCol),
        const SizedBox(width: 18),
        Expanded(flex: 11, child: rightCol),
      ],
    );
  }

  Widget _buildReceiverBento({
    required BuildContext context,
    required AppSettings settings,
    required AwcController ctrl,
    required AppStrings s,
    required bool wide,
  }) {
    final cs = Theme.of(context).colorScheme;
    final protoIdx = _receiverProtocols
        .indexWhere((p) => p.$1 == ctrl.receiverProtocol)
        .clamp(0, _receiverProtocols.length - 1);
    final isTcpProto =
        ctrl.receiverProtocol == 'rtmp' || ctrl.receiverProtocol == 'rtsp';
    final isSrtProto = ctrl.receiverProtocol == 'srt';

    final configCol = Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        if (!ctrl.mediamtxAvailable) ...[
          Container(
            padding: const EdgeInsets.all(14),
            margin: const EdgeInsets.only(bottom: 10),
            decoration: BoxDecoration(
              color: cs.errorContainer.withValues(alpha: 0.45),
              borderRadius: BorderRadius.circular(16),
              border: Border.all(color: cs.error.withValues(alpha: 0.35)),
            ),
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Text(
                  s.mediamtxMissingTitle,
                  style: TextStyle(
                    fontSize: 13.5,
                    fontWeight: FontWeight.w700,
                    color: cs.onSurface,
                  ),
                ),
                const SizedBox(height: 4),
                Text(
                  s.mediamtxMissingDesc,
                  style: TextStyle(fontSize: 12, color: cs.onSurfaceVariant),
                ),
              ],
            ),
          ),
        ],
        AdaptiveSectionTitle(s.secReceiverConfig, settings: settings),
        AdaptiveGroupCard(
          settings: settings,
          children: [
            AdaptiveDropdownTile(
              settings: settings,
              title: s.receiverProtocol,
              items: _receiverProtocols.map((p) => p.$2).toList(),
              selectedIndex: protoIdx,
              enabled: !ctrl.receiverRunning &&
                  !ctrl.receiverStarting &&
                  !ctrl.receiverStopping,
              onSelected: (i) {
                ctrl.setReceiverProtocol(_receiverProtocols[i].$1);
                _recPortCtrl.text = ctrl.activeReceiverPort.toString();
              },
            ),
            Padding(
              padding: const EdgeInsets.fromLTRB(18, 16, 18, 18),
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.stretch,
                children: [
                  Row(
                    children: [
                      Expanded(
                        flex: 2,
                        child: _buildInputField(
                          context: context,
                          controller: _recPortCtrl,
                          label: s.receiverPort,
                          hint: '8890 / 1935 / 8554',
                          onChanged: (v) {
                            final p = int.tryParse(v.trim());
                            if (p != null) ctrl.setActiveReceiverPort(p);
                          },
                        ),
                      ),
                      const SizedBox(width: 12),
                      Expanded(
                        flex: 3,
                        child: _buildInputField(
                          context: context,
                          controller: _recPathCtrl,
                          label: s.receiverPath,
                          hint: 'awacast',
                          onChanged: (v) => ctrl.receiverPath = v.trim(),
                        ),
                      ),
                    ],
                  ),
                  if (isSrtProto) ...[
                    const SizedBox(height: 14),
                    _buildInputField(
                      context: context,
                      controller: _recSrtPassCtrl,
                      label: settings.isZh ? 'SRT 加密口令' : 'SRT Passphrase',
                      hint: settings.isZh ? '可选，10-79 位字符' : 'Optional (10-79 chars)',
                      obscureText: true,
                      onChanged: (v) => ctrl.receiverSrtPassphrase = v,
                    ),
                  ],
                  const SizedBox(height: 14),
                  Row(
                    children: [
                      Expanded(
                        child: _buildInputField(
                          context: context,
                          controller: _recUserCtrl,
                          label: settings.isZh ? '推流鉴权用户名' : 'Publish Username',
                          hint: settings.isZh ? '可选' : 'Optional',
                          onChanged: (v) => ctrl.receiverAuthUser = v.trim(),
                        ),
                      ),
                      const SizedBox(width: 12),
                      Expanded(
                        child: _buildInputField(
                          context: context,
                          controller: _recPassCtrl,
                          label: settings.isZh ? '推流鉴权密码' : 'Publish Password',
                          hint: settings.isZh ? '默认已随机生成，可清空关闭' : 'Random default; clear to disable',
                          obscureText: true,
                          onChanged: (v) => ctrl.receiverAuthPass = v,
                        ),
                      ),
                    ],
                  ),
                  const SizedBox(height: 10),
                  Row(
                    children: [
                      Expanded(
                        child: Text(
                          settings.isZh
                              ? (ctrl.receiverAuthUser.trim().isNotEmpty &&
                                      ctrl.receiverAuthPass.isNotEmpty
                                  ? '已启用局域网推流鉴权（内嵌于推流地址）'
                                  : '未启用鉴权：共享局域网存在越权推流风险')
                              : (ctrl.receiverAuthUser.trim().isNotEmpty &&
                                      ctrl.receiverAuthPass.isNotEmpty
                                  ? 'Publish auth enabled (embedded in push URL)'
                                  : 'Unauthenticated: open to devices on the same LAN'),
                          style: TextStyle(
                            fontSize: 12,
                            color: (ctrl.receiverAuthUser.trim().isNotEmpty &&
                                    ctrl.receiverAuthPass.isNotEmpty)
                                ? cs.onSurfaceVariant
                                : cs.error,
                          ),
                        ),
                      ),
                      TextButton(
                        onPressed: ctrl.receiverRunning
                            ? null
                            : () {
                                ctrl.regenerateReceiverCredentials();
                                _recUserCtrl.text = ctrl.receiverAuthUser;
                                _recPassCtrl.text = ctrl.receiverAuthPass;
                              },
                        child: Text(settings.isZh ? '重置密码' : 'Regenerate'),
                      ),
                      TextButton(
                        onPressed: ctrl.receiverRunning
                            ? null
                            : () {
                                ctrl.clearReceiverCredentials();
                                _recUserCtrl.clear();
                                _recPassCtrl.clear();
                              },
                        child: Text(settings.isZh ? '清空' : 'Clear'),
                      ),
                    ],
                  ),
                  const SizedBox(height: 6),
                  Row(
                    children: [
                      Expanded(
                        child: Text(
                          settings.isZh
                              ? '仅本机监听 (127.0.0.1 · 专供 USB adb reverse，屏蔽局域网)'
                              : 'Loopback-only (127.0.0.1 · USB adb reverse only, blocks LAN)',
                          style: TextStyle(fontSize: 12.5, color: cs.onSurfaceVariant),
                        ),
                      ),
                      Switch(
                        value: ctrl.receiverBindLoopbackOnly,
                        onChanged: ctrl.receiverRunning
                            ? null
                            : (v) => ctrl.setReceiverBindLoopbackOnly(v),
                      ),
                    ],
                  ),
                  const SizedBox(height: 16),
                  Row(
                    mainAxisAlignment: MainAxisAlignment.end,
                    children: [
                      if (ctrl.receiverPublisherConnected) ...[
                        AdaptiveButton(
                          settings: settings,
                          label: s.openPreview,
                          icon: AppIcons.preview(settings),
                          primary: false,
                          onPressed: widget.onJumpPreview,
                        ),
                        const SizedBox(width: 8),
                      ],
                      AdaptiveButton(
                        settings: settings,
                        loading: ctrl.receiverStarting || ctrl.receiverStopping,
                        label: ctrl.receiverStarting
                            ? (settings.isZh ? '启动中...' : 'Starting...')
                            : ctrl.receiverStopping
                                ? (settings.isZh ? '停止中...' : 'Stopping...')
                                : (ctrl.receiverRunning
                                    ? s.stopReceiver
                                    : s.startReceiver),
                        icon: ctrl.receiverRunning
                            ? AppIcons.stopCircle(settings)
                            : AppIcons.playCircle(settings),
                        primary: !ctrl.receiverRunning,
                        danger: ctrl.receiverRunning,
                        onPressed:
                            (!ctrl.receiverRunning && !ctrl.mediamtxAvailable)
                                ? null
                                : () async {
                                    if (ctrl.receiverRunning) {
                                      await ctrl.stopReceiver();
                                    } else {
                                      final p = int.tryParse(
                                          _recPortCtrl.text.trim());
                                      if (p != null) {
                                        ctrl.setActiveReceiverPort(p);
                                      }
                                      ctrl.receiverPath =
                                          _recPathCtrl.text.trim();
                                      ctrl.receiverSrtPassphrase =
                                          _recSrtPassCtrl.text;
                                      ctrl.receiverAuthUser =
                                          _recUserCtrl.text.trim();
                                      ctrl.receiverAuthPass =
                                          _recPassCtrl.text;
                                      await ctrl.startReceiver();
                                    }
                                  },
                      ),
                    ],
                  ),
                ],
              ),
            ),
          ],
        ),
      ],
    );

    final zh = settings.isZh;
    final statusCol = Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        AdaptiveSectionTitle(s.secReceiverStatus, settings: settings),
        AdaptiveGroupCard(
          settings: settings,
          showDividers: false,
          padding: const EdgeInsets.all(18),
          children: [
            // Section 1: Status badge + protocol/port pill
            Row(
              children: [
                Container(
                  width: 9,
                  height: 9,
                  decoration: BoxDecoration(
                    shape: BoxShape.circle,
                    color: ctrl.receiverPublisherConnected
                        ? const Color(0xFF10B981)
                        : (ctrl.receiverRunning
                            ? const Color(0xFFD97706)
                            : cs.outline),
                  ),
                ),
                const SizedBox(width: 9),
                Expanded(
                  child: Text(
                    ctrl.receiverStarting
                        ? (zh ? '正在启动收流服务...' : 'Starting receiver...')
                        : ctrl.receiverStopping
                            ? (zh ? '正在停止收流服务...' : 'Stopping receiver...')
                            : ctrl.receiverPublisherConnected
                                ? s.publisherConnected
                                : (ctrl.receiverRunning
                                    ? s.waitingPublisher
                                    : (zh
                                        ? '尚未启动收流服务'
                                        : 'Receiver Not Started')),
                    style: TextStyle(
                      fontSize: 14.5,
                      fontWeight: FontWeight.w700,
                      color: cs.onSurface,
                    ),
                  ),
                ),
                Container(
                  padding:
                      const EdgeInsets.symmetric(horizontal: 10, vertical: 4),
                  decoration: BoxDecoration(
                    color: ctrl.receiverRunning
                        ? cs.primaryContainer.withValues(alpha: 0.78)
                        : cs.surfaceContainerHighest,
                    borderRadius: BorderRadius.circular(999),
                  ),
                  child: Text(
                    '${ctrl.receiverProtocol.toUpperCase()} :${ctrl.activeReceiverPort}',
                    style: TextStyle(
                      fontSize: 11.5,
                      fontWeight: FontWeight.w700,
                      fontFamily: 'Consolas',
                      color: ctrl.receiverRunning
                          ? cs.onPrimaryContainer
                          : cs.onSurfaceVariant,
                    ),
                  ),
                ),
              ],
            ),

            if (ctrl.receiverError != null && !ctrl.receiverRunning) ...[
              const SizedBox(height: 12),
              Container(
                padding:
                    const EdgeInsets.symmetric(horizontal: 12, vertical: 9),
                decoration: BoxDecoration(
                  color: cs.errorContainer.withValues(alpha: 0.65),
                  borderRadius: BorderRadius.circular(12),
                ),
                child: Row(
                  children: [
                    AppIcon(AppIcons.error(settings),
                        settings: settings,
                        size: 16,
                        color: cs.onErrorContainer),
                    const SizedBox(width: 8),
                    Expanded(
                      child: Text(
                        ctrl.receiverError!,
                        style: TextStyle(
                          fontSize: 12,
                          fontWeight: FontWeight.w600,
                          color: cs.onErrorContainer,
                        ),
                      ),
                    ),
                  ],
                ),
              ),
            ],

            const SizedBox(height: 14),

            // Section 2: Wi-Fi LAN + USB push address boxes
            if (ctrl.receiverRunning && ctrl.receiverPushUrl.isNotEmpty) ...[
              Row(
                children: [
                  AppIcon(AppIcons.wifi(settings),
                      settings: settings, size: 14, color: cs.primary),
                  const SizedBox(width: 6),
                  Text(
                    zh
                        ? 'Wi-Fi 局域网地址 (${ctrl.receiverLocalIp})'
                        : 'Wi-Fi LAN URL (${ctrl.receiverLocalIp})',
                    style: TextStyle(
                      fontSize: 12,
                      fontWeight: FontWeight.w600,
                      color: cs.onSurfaceVariant,
                    ),
                  ),
                ],
              ),
              const SizedBox(height: 6),
              _UrlCopyBox(
                settings: settings,
                url: ctrl.receiverPushUrl,
                copied: _copiedTag == 'lan',
                copyLabel: s.copyUrl,
                copiedLabel: s.copied,
                onCopy: () => _copyText(ctrl.receiverPushUrl, 'lan'),
              ),
              const SizedBox(height: 12),
              if (isTcpProto) ...[
                if (ctrl.adbReverseActive &&
                    ctrl.receiverUsbPushUrl != null) ...[
                  Row(
                    children: [
                      AppIcon(AppIcons.usb(settings),
                          settings: settings,
                          size: 14,
                          color: const Color(0xFF10B981)),
                      const SizedBox(width: 6),
                      Expanded(
                        child: Text(
                          zh
                              ? 'USB 直连地址 (127.0.0.1 · ADB Reverse 已就绪)'
                              : 'USB Direct URL (127.0.0.1 · ADB Reverse)',
                          style: TextStyle(
                            fontSize: 12,
                            fontWeight: FontWeight.w600,
                            color: cs.onSurfaceVariant,
                          ),
                        ),
                      ),
                    ],
                  ),
                  const SizedBox(height: 6),
                  _UrlCopyBox(
                    settings: settings,
                    url: ctrl.receiverUsbPushUrl!,
                    copied: _copiedTag == 'usb',
                    copyLabel: s.copyUrl,
                    copiedLabel: s.copied,
                    onCopy: () => _copyText(ctrl.receiverUsbPushUrl!, 'usb'),
                  ),
                ] else ...[
                  Row(
                    children: [
                      Expanded(
                        child: Text(
                          zh
                              ? '插入 USB 调试手机后可一键启用 127.0.0.1 直连'
                              : 'Connect a USB debugging phone for 127.0.0.1 direct push',
                          style: TextStyle(
                            fontSize: 12,
                            color: cs.onSurfaceVariant,
                          ),
                        ),
                      ),
                      const SizedBox(width: 8),
                      AdaptiveButton(
                        settings: settings,
                        label: zh ? '启用 USB 转发' : 'USB Reverse',
                        icon: AppIcons.usb(settings),
                        primary: false,
                        onPressed: () async {
                          if (ctrl.adbDevices.isEmpty) {
                            await ctrl.refreshAdbDevices();
                          }
                          if (!mounted || ctrl.isDisposed) return;
                          if (ctrl.adbDevices.isNotEmpty) {
                            await ctrl.enableAdbReverse(ctrl.adbDevices.first);
                          }
                        },
                      ),
                    ],
                  ),
                ],
              ] else if (ctrl.receiverUsbTetherIp != null &&
                  ctrl.receiverUsbPushUrl != null) ...[
                Row(
                  children: [
                    AppIcon(AppIcons.usb(settings),
                        settings: settings,
                        size: 14,
                        color: const Color(0xFF10B981)),
                    const SizedBox(width: 6),
                    Text(
                      zh
                          ? 'USB 网络共享地址 (RNDIS · ${ctrl.receiverUsbTetherIp})'
                          : 'USB Tethering URL (RNDIS · ${ctrl.receiverUsbTetherIp})',
                      style: TextStyle(
                        fontSize: 12,
                        fontWeight: FontWeight.w600,
                        color: cs.onSurfaceVariant,
                      ),
                    ),
                  ],
                ),
                const SizedBox(height: 6),
                _UrlCopyBox(
                  settings: settings,
                  url: ctrl.receiverUsbPushUrl!,
                  copied: _copiedTag == 'usb',
                  copyLabel: s.copyUrl,
                  copiedLabel: s.copied,
                  onCopy: () => _copyText(ctrl.receiverUsbPushUrl!, 'usb'),
                ),
              ] else ...[
                // Section 3: Concise single-line UDP hint when no RNDIS interface is active
                Row(
                  children: [
                    AppIcon(AppIcons.info(settings),
                        settings: settings,
                        size: 15,
                        color: cs.onSurfaceVariant),
                    const SizedBox(width: 7),
                    Expanded(
                      child: Text(
                        zh
                            ? 'UDP 协议支持 Wi-Fi 直推，开启手机 USB 网络共享后将自动识别 USB 地址'
                            : 'UDP supports Wi-Fi push; enable USB tethering to auto-detect USB URL',
                        style: TextStyle(
                          fontSize: 12,
                          color: cs.onSurfaceVariant,
                        ),
                      ),
                    ),
                  ],
                ),
              ],
            ] else
              Text(
                zh
                    ? '点击左侧「启动收流」后，将自动生成 Wi-Fi 与 USB 推流地址。'
                    : 'Start the receiver on the left to generate Wi-Fi and USB push URLs.',
                style: TextStyle(fontSize: 12.5, color: cs.onSurfaceVariant),
              ),
          ],
        ),
      ],
    );

    if (!wide) {
      return Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [configCol, const SizedBox(height: 10), statusCol],
      );
    }
    return Row(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        Expanded(flex: 11, child: configCol),
        const SizedBox(width: 18),
        Expanded(flex: 10, child: statusCol),
      ],
    );
  }
}

class _UrlCopyBox extends StatelessWidget {
  const _UrlCopyBox({
    required this.settings,
    required this.url,
    required this.copied,
    required this.copyLabel,
    required this.copiedLabel,
    required this.onCopy,
  });

  final AppSettings settings;
  final String url;
  final bool copied;
  final String copyLabel;
  final String copiedLabel;
  final VoidCallback onCopy;

  @override
  Widget build(BuildContext context) {
    final cs = Theme.of(context).colorScheme;
    return Container(
      padding: const EdgeInsets.symmetric(horizontal: 12, vertical: 8),
      decoration: BoxDecoration(
        color: cs.surfaceContainerLowest,
        borderRadius: BorderRadius.circular(12),
        border: Border.all(color: cs.outlineVariant.withValues(alpha: 0.65)),
      ),
      child: Row(
        children: [
          Expanded(
            child: SelectableText(
              url,
              style: TextStyle(
                fontSize: 12.5,
                fontFamily: 'Consolas',
                fontWeight: FontWeight.w600,
                color: cs.onSurface,
              ),
            ),
          ),
          const SizedBox(width: 8),
          InteractiveSurface(
            onTap: onCopy,
            borderRadius: BorderRadius.circular(10),
            color: cs.primaryContainer.withValues(alpha: 0.65),
            padding: const EdgeInsets.symmetric(horizontal: 10, vertical: 6),
            child: Row(
              mainAxisSize: MainAxisSize.min,
              children: [
                AppIcon(
                  copied ? AppIcons.check(settings) : AppIcons.copy(settings),
                  settings: settings,
                  size: 14,
                  color: cs.onPrimaryContainer,
                ),
                const SizedBox(width: 4),
                Text(
                  copied ? copiedLabel : copyLabel,
                  style: TextStyle(
                    fontSize: 12,
                    fontWeight: FontWeight.w600,
                    color: cs.onPrimaryContainer,
                  ),
                ),
              ],
            ),
          ),
        ],
      ),
    );
  }
}

class _SectionActionChip extends StatelessWidget {
  const _SectionActionChip({
    required this.settings,
    required this.icon,
    required this.label,
    required this.onTap,
    this.primary = false,
    this.loading = false,
  });

  final AppSettings settings;
  final IconData icon;
  final String label;
  final VoidCallback? onTap;
  final bool primary;
  final bool loading;

  @override
  Widget build(BuildContext context) {
    final cs = Theme.of(context).colorScheme;
    final bg = primary ? cs.primaryContainer : cs.surfaceContainerHighest;
    final fg = primary ? cs.onPrimaryContainer : cs.onSurfaceVariant;
    return InteractiveSurface(
      onTap: loading ? null : onTap,
      borderRadius: BorderRadius.circular(10),
      color: bg,
      hoverColor: Color.lerp(bg, cs.primary, 0.12),
      padding: const EdgeInsets.symmetric(horizontal: 10, vertical: 4),
      child: Row(
        mainAxisSize: MainAxisSize.min,
        children: [
          if (loading)
            SizedBox(
              width: 12,
              height: 12,
              child: CircularProgressIndicator(strokeWidth: 1.8, color: fg),
            )
          else
            AppIcon(icon, settings: settings, size: 13.5, color: fg),
          const SizedBox(width: 5),
          Text(
            label,
            style: TextStyle(
              fontSize: 11.5,
              fontWeight: FontWeight.w600,
              color: fg,
            ),
          ),
        ],
      ),
    );
  }
}
