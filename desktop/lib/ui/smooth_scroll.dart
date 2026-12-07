import 'dart:math' as math;
import 'dart:ui';
import 'package:flutter/gestures.dart';
import 'package:flutter/material.dart';
import 'package:flutter/scheduler.dart';
import '../core/app_settings.dart';
import 'app_icons.dart';

/// Desktop-grade continuous physics-damped smooth scroll container:
/// - Accumulates discrete mouse-wheel deltas into `_targetOffset`
/// - Runs a `Ticker`-driven critically-damped exponential catch-up (`exp(-14 * dt)`)
///   that is frame-rate independent (60/120/144/165Hz) and stops completely at rest (0% idle CPU)
/// - Preserves native trackpad inertia & scrollbar dragging with zero conflict
/// - Optional top progressive blur veil when scrolled and Gaussian blur is enabled
class SmoothDesktopScrollView extends StatefulWidget {
  const SmoothDesktopScrollView({
    super.key,
    required this.child,
    this.maxWidth = 1000,
    this.padding = const EdgeInsets.fromLTRB(24, 14, 24, 156),
    this.blurEnabled = false,
  });

  final Widget child;
  final double maxWidth;
  final EdgeInsetsGeometry padding;
  final bool blurEnabled;

  @override
  State<SmoothDesktopScrollView> createState() =>
      _SmoothDesktopScrollViewState();
}

class _SmoothDesktopScrollViewState extends State<SmoothDesktopScrollView>
    with SingleTickerProviderStateMixin {
  final ScrollController _controller = ScrollController();
  final ValueNotifier<bool> _hasScrolled = ValueNotifier<bool>(false);
  late final Ticker _ticker;
  double _targetOffset = 0;
  Duration _lastTick = Duration.zero;
  bool _wheelActive = false;

  @override
  void initState() {
    super.initState();
    _ticker = createTicker(_onTick);
    _controller.addListener(_onScrollChanged);
  }

  void _onScrollChanged() {
    if (!_controller.hasClients) return;
    final scrolled = _controller.offset > 2.0;
    if (_hasScrolled.value != scrolled) {
      _hasScrolled.value = scrolled;
    }
  }

  void _onTick(Duration elapsed) {
    if (!_controller.hasClients || !_wheelActive) {
      _stopTicker();
      return;
    }
    final double dt;
    if (_lastTick == Duration.zero) {
      dt = 1.0 / 60.0;
    } else {
      dt = ((elapsed - _lastTick).inMicroseconds / 1000000.0).clamp(0.001, 0.05);
    }
    _lastTick = elapsed;

    final pos = _controller.position;
    _targetOffset = _targetOffset.clamp(pos.minScrollExtent, pos.maxScrollExtent);
    final current = _controller.offset;
    final diff = _targetOffset - current;

    if (diff.abs() < 0.35) {
      if (diff.abs() > 0.01) {
        _controller.jumpTo(_targetOffset);
      }
      _stopTicker();
      return;
    }

    // Frame-rate independent smooth exponential damping (snappy yet silky).
    final factor = 1.0 - math.exp(-14.5 * dt);
    final next = (current + diff * factor)
        .clamp(pos.minScrollExtent, pos.maxScrollExtent);
    _controller.jumpTo(next);
  }

  void _stopTicker() {
    _wheelActive = false;
    _lastTick = Duration.zero;
    if (_ticker.isActive) {
      _ticker.stop();
    }
  }

  @override
  void dispose() {
    _stopTicker();
    _ticker.dispose();
    _controller.removeListener(_onScrollChanged);
    _controller.dispose();
    _hasScrolled.dispose();
    super.dispose();
  }

  void _handlePointerSignal(PointerSignalEvent event) {
    if (event is! PointerScrollEvent) return;
    // Keep trackpad inertia native; apply physics smoothing to discrete mouse wheels.
    if (event.kind != PointerDeviceKind.mouse) return;
    if (!_controller.hasClients) return;
    final pos = _controller.position;
    if (pos.maxScrollExtent <= 0) return;

    // Claim the mouse-wheel event so Scrollable does not also jump synchronously.
    GestureBinding.instance.pointerSignalResolver.register(event, (_) {
      if (!mounted || !_controller.hasClients) return;
      final p = _controller.position;
      if (!_wheelActive) {
        _targetOffset = _controller.offset;
      }
      _targetOffset = (_targetOffset + event.scrollDelta.dy * 1.18)
          .clamp(p.minScrollExtent, p.maxScrollExtent);
      if ((_targetOffset - _controller.offset).abs() < 0.4) return;
      _wheelActive = true;
      if (!_ticker.isActive) {
        _lastTick = Duration.zero;
        _ticker.start();
      }
    });
  }

  @override
  Widget build(BuildContext context) {
    final cs = Theme.of(context).colorScheme;
    return Stack(
      children: [
        NotificationListener<ScrollNotification>(
          onNotification: (n) {
            // If the user drags the scrollbar or touches trackpad, yield immediately.
            if (n is ScrollStartNotification && n.dragDetails != null) {
              _stopTicker();
            }
            return false;
          },
          child: Scrollbar(
            controller: _controller,
            child: LayoutBuilder(
              builder: (context, viewport) {
                return SingleChildScrollView(
                  controller: _controller,
                  physics: const ClampingScrollPhysics(),
                  child: Listener(
                    behavior: HitTestBehavior.translucent,
                    onPointerSignal: _handlePointerSignal,
                    child: ConstrainedBox(
                      constraints: BoxConstraints(
                        minHeight: viewport.maxHeight,
                        minWidth: viewport.maxWidth,
                      ),
                      child: Padding(
                        padding: widget.padding,
                        child: Align(
                          alignment: Alignment.topCenter,
                          child: ConstrainedBox(
                            constraints:
                                BoxConstraints(maxWidth: widget.maxWidth),
                            child: widget.child,
                          ),
                        ),
                      ),
                    ),
                  ),
                );
              },
            ),
          ),
        ),
        if (widget.blurEnabled)
          Positioned(
            top: 0,
            left: 0,
            right: 0,
            height: 22,
            child: IgnorePointer(
              child: ValueListenableBuilder<bool>(
                valueListenable: _hasScrolled,
                builder: (_, scrolled, _) {
                  return AnimatedOpacity(
                    opacity: scrolled ? 1.0 : 0.0,
                    duration: const Duration(milliseconds: 180),
                    child: ClipRect(
                      child: BackdropFilter(
                        filter: ImageFilter.blur(sigmaX: 12, sigmaY: 12),
                        child: DecoratedBox(
                          decoration: BoxDecoration(
                            gradient: LinearGradient(
                              begin: Alignment.topCenter,
                              end: Alignment.bottomCenter,
                              colors: [
                                cs.surface.withValues(alpha: 0.78),
                                cs.surface.withValues(alpha: 0.0),
                              ],
                            ),
                          ),
                        ),
                      ),
                    ),
                  );
                },
              ),
            ),
          ),
      ],
    );
  }
}

/// Unified desktop hover + press micro-interaction wrapper inspired by 8526.nl:
/// - Hover (`160ms`, `easeOutCubic`): subtle surface tint + primary-mixed border
/// - Press (`120ms`, `easeOutCubic`): gentle `0.985` scale spring-back
class InteractiveSurface extends StatefulWidget {
  const InteractiveSurface({
    super.key,
    required this.child,
    this.onTap,
    this.borderRadius = const BorderRadius.all(Radius.circular(14)),
    this.color = Colors.transparent,
    this.hoverColor,
    this.borderColor,
    this.hoverBorderColor,
    this.padding = EdgeInsets.zero,
    this.pressedScale = 0.985,
  });

  final Widget child;
  final VoidCallback? onTap;
  final BorderRadius borderRadius;
  final Color color;
  final Color? hoverColor;
  final Color? borderColor;
  final Color? hoverBorderColor;
  final EdgeInsetsGeometry padding;
  final double pressedScale;

  @override
  State<InteractiveSurface> createState() => _InteractiveSurfaceState();
}

class _InteractiveSurfaceState extends State<InteractiveSurface> {
  bool _hovered = false;
  bool _pressed = false;

  @override
  Widget build(BuildContext context) {
    final enabled = widget.onTap != null;
    final cs = Theme.of(context).colorScheme;
    final effectiveBg = (_hovered && enabled)
        ? (widget.hoverColor ?? cs.primary.withValues(alpha: 0.08))
        : widget.color;
    final effectiveBorder = (_hovered && enabled)
        ? (widget.hoverBorderColor ??
            Color.lerp(cs.outlineVariant, cs.primary, 0.36)!)
        : (widget.borderColor ?? Colors.transparent);

    return MouseRegion(
      cursor: enabled ? SystemMouseCursors.click : SystemMouseCursors.basic,
      onEnter: (_) => setState(() => _hovered = true),
      onExit: (_) => setState(() {
        _hovered = false;
        _pressed = false;
      }),
      child: Listener(
        onPointerDown: enabled ? (_) => setState(() => _pressed = true) : null,
        onPointerUp: enabled ? (_) => setState(() => _pressed = false) : null,
        onPointerCancel:
            enabled ? (_) => setState(() => _pressed = false) : null,
        child: GestureDetector(
          behavior: HitTestBehavior.opaque,
          onTap: widget.onTap,
          child: AnimatedScale(
            scale: (_pressed && enabled) ? widget.pressedScale : 1.0,
            duration: const Duration(milliseconds: 120),
            curve: Curves.easeOutCubic,
            child: AnimatedContainer(
              duration: const Duration(milliseconds: 160),
              curve: Curves.easeOutCubic,
              padding: widget.padding,
              decoration: BoxDecoration(
                color: effectiveBg,
                borderRadius: widget.borderRadius,
                border: Border.all(color: effectiveBorder, width: 1),
              ),
              child: widget.child,
            ),
          ),
        ),
      ),
    );
  }
}

/// Zero-overlap FadeThrough switcher:
/// - Phase 1 (`0.0 -> 0.30`): old child fades out cleanly (`1 -> 0`, no slide/scale)
/// - At `0.30`: swaps to new child (never renders two overlapping pages simultaneously!)
/// - Phase 2 (`0.30 -> 1.0`): new child enters with `Cubic(0.16, 1.0, 0.3, 1.0)`
///   (`opacity: 0 -> 1` + `translateY: 8px -> 0`)
/// - Rapid clicks immediately interrupt any in-flight exit and enter the newest target.
class FadeThroughSwitcher extends StatefulWidget {
  const FadeThroughSwitcher({
    super.key,
    required this.child,
    this.duration = const Duration(milliseconds: 200),
    this.enterOffsetY = 8.0,
  });

  final Widget child;
  final Duration duration;
  final double enterOffsetY;

  @override
  State<FadeThroughSwitcher> createState() => _FadeThroughSwitcherState();
}

class _FadeThroughSwitcherState extends State<FadeThroughSwitcher>
    with SingleTickerProviderStateMixin {
  static const double _split = 0.30;
  static const Curve _enterCurve = Cubic(0.16, 1.0, 0.3, 1.0);

  late final AnimationController _controller;
  late Widget _displayedChild;
  Widget? _pendingChild;

  @override
  void initState() {
    super.initState();
    _displayedChild = widget.child;
    _controller = AnimationController(
      vsync: this,
      duration: widget.duration,
      value: 1.0,
    )..addListener(_onTick);
  }

  void _onTick() {
    if (_pendingChild != null && _controller.value >= _split) {
      setState(() {
        _displayedChild = _pendingChild!;
        _pendingChild = null;
      });
    }
  }

  @override
  void didUpdateWidget(FadeThroughSwitcher oldWidget) {
    super.didUpdateWidget(oldWidget);
    if (widget.duration != oldWidget.duration) {
      _controller.duration = widget.duration;
    }
    final newKey = widget.child.key;
    final currentKey = _pendingChild?.key ?? _displayedChild.key;
    if (newKey != currentKey) {
      if (_controller.isAnimating && _controller.value >= _split) {
        // Rapid click during enter phase: immediately swap & restart enter phase (zero overlap).
        _displayedChild = widget.child;
        _pendingChild = null;
        _controller.forward(from: _split);
      } else if (_controller.isAnimating && _controller.value < _split) {
        // Rapid click during exit phase: just retarget pending child.
        _pendingChild = widget.child;
      } else {
        _pendingChild = widget.child;
        _controller.forward(from: 0.0);
      }
    } else {
      // Same key: refresh widget instance in-place without retriggering transition.
      if (_pendingChild != null) {
        _pendingChild = widget.child;
      } else {
        _displayedChild = widget.child;
      }
    }
  }

  @override
  void dispose() {
    _controller.removeListener(_onTick);
    _controller.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    return AnimatedBuilder(
      animation: _controller,
      builder: (context, child) {
        final t = _controller.value;
        if (t >= 1.0 && _pendingChild == null) {
          return child!;
        }
        if (t < _split) {
          final exitT = (t / _split).clamp(0.0, 1.0);
          return Opacity(
            opacity: 1.0 - exitT,
            child: child,
          );
        }
        final enterRaw = ((t - _split) / (1.0 - _split)).clamp(0.0, 1.0);
        final enterT = _enterCurve.transform(enterRaw);
        return Opacity(
          opacity: enterT,
          child: Transform.translate(
            offset: Offset(0, widget.enterOffsetY * (1.0 - enterT)),
            child: child,
          ),
        );
      },
      child: _displayedChild,
    );
  }
}

/// Spacious Miuix / M3E segmented tab bar with spring-eased sliding selection capsule.
class SlidingSegmentedControl extends StatelessWidget {
  const SlidingSegmentedControl({
    super.key,
    required this.items,
    required this.selectedIndex,
    required this.onChanged,
    this.settings,
    this.height = 44,
  });

  final List<(IconData, String)> items;
  final int selectedIndex;
  final ValueChanged<int> onChanged;
  final AppSettings? settings;
  final double height;

  @override
  Widget build(BuildContext context) {
    final cs = Theme.of(context).colorScheme;
    final isDark = Theme.of(context).brightness == Brightness.dark;
    final isMiuix = settings?.isMiuix ?? true;
    final outerRadius = isMiuix ? 16.0 : 999.0;
    final innerRadius = isMiuix ? 12.0 : 999.0;
    final count = items.length;
    final alignX = count <= 1 ? 0.0 : -1.0 + (2.0 * selectedIndex / (count - 1));

    return Container(
      height: height,
      padding: const EdgeInsets.all(4),
      decoration: BoxDecoration(
        color: cs.surfaceContainerHigh,
        borderRadius: BorderRadius.circular(outerRadius),
        border: Border.all(
          color: cs.outlineVariant.withValues(alpha: isDark ? 0.42 : 0.62),
        ),
      ),
      child: LayoutBuilder(
        builder: (context, constraints) {
          final slotWidth = constraints.maxWidth / count;
          return Stack(
            children: [
              AnimatedAlign(
                alignment: Alignment(alignX, 0),
                duration: const Duration(milliseconds: 240),
                curve: const Cubic(0.16, 1.0, 0.3, 1.0),
                child: Container(
                  width: slotWidth,
                  height: double.infinity,
                  decoration: BoxDecoration(
                    color: isMiuix
                        ? cs.surfaceContainerLowest
                        : cs.primaryContainer,
                    borderRadius: BorderRadius.circular(innerRadius),
                    boxShadow: [
                      BoxShadow(
                        color: cs.primary.withValues(alpha: isDark ? 0.16 : 0.10),
                        blurRadius: 10,
                        offset: const Offset(0, 2),
                      ),
                    ],
                    border: Border.all(
                      color: cs.primary.withValues(alpha: isMiuix ? 0.22 : 0.14),
                    ),
                  ),
                ),
              ),
              Row(
                children: List.generate(count, (i) {
                  final sel = i == selectedIndex;
                  final activeColor =
                      isMiuix ? cs.primary : cs.onPrimaryContainer;
                  return Expanded(
                    child: MouseRegion(
                      cursor: SystemMouseCursors.click,
                      child: GestureDetector(
                        behavior: HitTestBehavior.opaque,
                        onTap: () => onChanged(i),
                        child: Padding(
                          padding: const EdgeInsets.symmetric(horizontal: 10),
                          child: Center(
                            child: Row(
                              mainAxisSize: MainAxisSize.min,
                              children: [
                                if (settings != null)
                                  AppIcon(
                                    items[i].$1,
                                    settings: settings!,
                                    size: 16,
                                    filled: sel,
                                    color: sel ? activeColor : cs.onSurfaceVariant,
                                  )
                                else
                                  Icon(
                                    items[i].$1,
                                    size: 16,
                                    color: sel ? activeColor : cs.onSurfaceVariant,
                                  ),
                                const SizedBox(width: 7),
                                Flexible(
                                  child: Text(
                                    items[i].$2,
                                    maxLines: 1,
                                    overflow: TextOverflow.ellipsis,
                                    style: TextStyle(
                                      fontSize: 13,
                                      fontWeight:
                                          sel ? FontWeight.w700 : FontWeight.w500,
                                      color: sel
                                          ? (isMiuix
                                              ? cs.onSurface
                                              : cs.onPrimaryContainer)
                                          : cs.onSurfaceVariant,
                                    ),
                                  ),
                                ),
                              ],
                            ),
                          ),
                        ),
                      ),
                    ),
                  );
                }),
              ),
            ],
          );
        },
      ),
    );
  }
}
