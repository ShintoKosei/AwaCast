import 'dart:ui';
import 'package:flutter/material.dart';
import 'package:flutter_miuix/miuix.dart';
import '../core/app_settings.dart';
import 'app_icons.dart';
import 'smooth_scroll.dart';

/// True dual-engine widget abstraction: renders authentic flutter_miuix / HyperOS 4
/// widgets in Miuix mode, and authentic Material 3 Expressive (M3e) widgets with
/// Material Symbols Rounded icons in M3e mode.
class AdaptiveSectionTitle extends StatelessWidget {
  const AdaptiveSectionTitle(
    this.title, {
    super.key,
    required this.settings,
    this.trailing,
  });
  final String title;
  final AppSettings settings;
  final Widget? trailing;

  @override
  Widget build(BuildContext context) {
    final cs = Theme.of(context).colorScheme;
    final label = Text(
      title,
      style: TextStyle(
        fontSize: 12.5,
        fontWeight: FontWeight.w700,
        letterSpacing: settings.isMiuix ? 0.3 : 0.4,
        color: settings.isMiuix ? cs.onSurfaceVariant : cs.primary,
      ),
    );
    return Padding(
      padding: settings.isMiuix
          ? const EdgeInsets.fromLTRB(4, 12, 4, 6)
          : const EdgeInsets.fromLTRB(4, 14, 4, 8),
      child: ConstrainedBox(
        constraints: const BoxConstraints(minHeight: 26),
        child: Row(
          crossAxisAlignment: CrossAxisAlignment.center,
          children: [
            Expanded(child: label),
            if (trailing != null) trailing!,
          ],
        ),
      ),
    );
  }
}

class AdaptiveGroupCard extends StatelessWidget {
  const AdaptiveGroupCard({
    super.key,
    required this.settings,
    required this.children,
    this.padding = EdgeInsets.zero,
    this.showDividers = true,
  });

  final AppSettings settings;
  final List<Widget> children;
  final EdgeInsetsGeometry padding;
  final bool showDividers;

  @override
  Widget build(BuildContext context) {
    final cs = Theme.of(context).colorScheme;
    final isDark = Theme.of(context).brightness == Brightness.dark;
    final radius = settings.isMiuix ? 18.0 : 22.0;
    return Container(
      margin: const EdgeInsets.symmetric(vertical: 4),
      decoration: BoxDecoration(
        color: cs.surfaceContainerLow,
        borderRadius: BorderRadius.circular(radius),
        border: Border.all(
          color: cs.outlineVariant.withValues(alpha: isDark ? 0.42 : 0.65),
          width: 1,
        ),
      ),
      clipBehavior: Clip.antiAlias,
      child: Padding(
        padding: padding,
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: showDividers
              ? _intersperseDividers(context, children, settings.isMiuix)
              : children,
        ),
      ),
    );
  }

  List<Widget> _intersperseDividers(
    BuildContext context,
    List<Widget> items,
    bool isMiuix,
  ) {
    if (items.length <= 1) return items;
    final out = <Widget>[];
    final divColor = isMiuix
        ? MiuixTheme.of(context).colors.dividerLine
        : Theme.of(context).colorScheme.outlineVariant.withValues(alpha: 0.4);
    for (int i = 0; i < items.length; i++) {
      out.add(items[i]);
      if (i != items.length - 1) {
        out.add(Divider(
            height: 1, thickness: 0.6, indent: 18, endIndent: 18, color: divColor));
      }
    }
    return out;
  }
}

class AdaptiveSwitchTile extends StatelessWidget {
  const AdaptiveSwitchTile({
    super.key,
    required this.settings,
    required this.title,
    this.summary,
    required this.value,
    required this.onChanged,
    this.enabled = true,
  });

  final AppSettings settings;
  final String title;
  final String? summary;
  final bool value;
  final ValueChanged<bool> onChanged;
  final bool enabled;

  @override
  Widget build(BuildContext context) {
    if (settings.isMiuix) {
      return MiuixSwitchPreference(
        title: title,
        summary: summary,
        value: value,
        enabled: enabled,
        onChanged: onChanged,
      );
    }
    final cs = Theme.of(context).colorScheme;
    return SwitchListTile(
      contentPadding: const EdgeInsets.symmetric(horizontal: 16, vertical: 4),
      title: Text(title, style: const TextStyle(fontWeight: FontWeight.w500, fontSize: 15)),
      subtitle: summary != null
          ? Text(summary!, style: TextStyle(fontSize: 12.5, color: cs.onSurfaceVariant))
          : null,
      value: value,
      onChanged: enabled ? onChanged : null,
      thumbIcon: WidgetStateProperty.resolveWith<Icon?>((states) {
        if (states.contains(WidgetState.selected)) {
          return Icon(AppIcons.check(settings), size: 16);
        }
        return Icon(AppIcons.close(settings), size: 14);
      }),
    );
  }
}

class AdaptiveDropdownTile extends StatelessWidget {
  const AdaptiveDropdownTile({
    super.key,
    required this.settings,
    required this.title,
    this.summary,
    required this.items,
    required this.selectedIndex,
    required this.onSelected,
    this.enabled = true,
  });

  final AppSettings settings;
  final String title;
  final String? summary;
  final List<String> items;
  final int selectedIndex;
  final ValueChanged<int> onSelected;
  final bool enabled;

  @override
  Widget build(BuildContext context) {
    final safeIdx = selectedIndex.clamp(0, items.isEmpty ? 0 : items.length - 1);
    if (settings.isMiuix) {
      return _HyperOsDropdownTile(
        settings: settings,
        title: title,
        summary: summary,
        items: items,
        selectedIndex: safeIdx,
        enabled: enabled,
        onSelected: onSelected,
      );
    }
    final cs = Theme.of(context).colorScheme;
    return ListTile(
      enabled: enabled,
      contentPadding: const EdgeInsets.symmetric(horizontal: 16, vertical: 4),
      title: Text(title, style: const TextStyle(fontWeight: FontWeight.w500, fontSize: 15)),
      subtitle: summary != null
          ? Text(summary!, style: TextStyle(fontSize: 12.5, color: cs.onSurfaceVariant))
          : null,
      trailing: PopupMenuButton<int>(
        enabled: enabled,
        initialValue: safeIdx,
        shape: RoundedRectangleBorder(borderRadius: BorderRadius.circular(18)),
        color: cs.surfaceContainerHigh,
        onSelected: onSelected,
        itemBuilder: (ctx) => List.generate(items.length, (i) {
          final isSel = i == safeIdx;
          return PopupMenuItem<int>(
            value: i,
            child: Row(
              children: [
                if (isSel)
                  AppIcon(
                    AppIcons.check(settings),
                    settings: settings,
                    size: 18,
                    filled: true,
                    color: cs.primary,
                  )
                else
                  const SizedBox(width: 18),
                const SizedBox(width: 10),
                Text(
                  items[i],
                  style: TextStyle(
                    fontWeight: isSel ? FontWeight.w600 : FontWeight.w400,
                    color: isSel ? cs.primary : cs.onSurface,
                  ),
                ),
              ],
            ),
          );
        }),
        child: Container(
          padding: const EdgeInsets.symmetric(horizontal: 14, vertical: 8),
          decoration: BoxDecoration(
            color: cs.secondaryContainer,
            borderRadius: BorderRadius.circular(999),
          ),
          child: Row(
            mainAxisSize: MainAxisSize.min,
            children: [
              Text(
                items.isEmpty ? '' : items[safeIdx],
                style: TextStyle(
                  fontSize: 13,
                  fontWeight: FontWeight.w600,
                  color: cs.onSecondaryContainer,
                ),
              ),
              const SizedBox(width: 4),
              AppIcon(
                AppIcons.unfoldMore(settings),
                settings: settings,
                size: 16,
                color: cs.onSecondaryContainer,
              ),
            ],
          ),
        ),
      ),
    );
  }
}

/// HyperOS 4 desktop-refined dropdown preference:
/// - Light anchored floating popup (no heavy dark full-screen barrier)
/// - Spring scale + fade entrance (`Cubic(0.16, 1.0, 0.3, 1.0)`)
/// - Real `BackdropFilter` blur when Gaussian blur is ON
/// - Full desktop `MouseRegion` hover highlight + pointer cursor on every item
class _HyperOsDropdownTile extends StatefulWidget {
  const _HyperOsDropdownTile({
    required this.settings,
    required this.title,
    this.summary,
    required this.items,
    required this.selectedIndex,
    required this.enabled,
    required this.onSelected,
  });

  final AppSettings settings;
  final String title;
  final String? summary;
  final List<String> items;
  final int selectedIndex;
  final bool enabled;
  final ValueChanged<int> onSelected;

  @override
  State<_HyperOsDropdownTile> createState() => _HyperOsDropdownTileState();
}

class _HyperOsDropdownTileState extends State<_HyperOsDropdownTile> {
  final GlobalKey _rowKey = GlobalKey();
  bool _hovered = false;

  Future<void> _openPopup() async {
    if (!widget.enabled || widget.items.isEmpty) return;
    final box = _rowKey.currentContext?.findRenderObject() as RenderBox?;
    final overlayBox =
        Overlay.of(context).context.findRenderObject() as RenderBox?;
    if (box == null || overlayBox == null) return;

    final offset = box.localToGlobal(Offset.zero, ancestor: overlayBox);
    final rowRect = offset & box.size;
    final screen = overlayBox.size;

    final isOs4 = widget.settings.miuixVersion == MiuixVersion.os4;
    final double popupWidth = isOs4 ? 256.0 : 236.0;
    final double itemHeight = isOs4 ? 44.0 : 40.0;
    final popupHeight =
        (widget.items.length * itemHeight + (isOs4 ? 18 : 12)).clamp(64.0, 360.0);

    // Align popup right edge flush with trigger row's inner right edge (rowRect.right - 16).
    final double left = (rowRect.right - 16 - popupWidth)
        .clamp(12.0, (screen.width - popupWidth - 12).clamp(12.0, screen.width));
    final bool showAbove =
        rowRect.bottom + popupHeight + 16 > screen.height &&
            rowRect.top - popupHeight - 16 > 12;
    final double top = showAbove
        ? (rowRect.top - popupHeight - 4)
            .clamp(12.0, screen.height - popupHeight - 12)
        : (rowRect.bottom + 4)
            .clamp(12.0, screen.height - popupHeight - 12);

    final picked = await Navigator.of(context, rootNavigator: true).push<int>(
      _AnchoredDropdownRoute<int>(
        isOs4: isOs4,
        showAbove: showAbove,
        left: left,
        top: top,
        width: popupWidth,
        builder: (dialogCtx) => _HyperOsPopupMenuSurface(
          settings: widget.settings,
          items: widget.items,
          selectedIndex: widget.selectedIndex,
          maxHeight: popupHeight,
          onPick: (i) => Navigator.of(dialogCtx).pop(i),
        ),
      ),
    );

    if (picked != null && picked != widget.selectedIndex) {
      widget.onSelected(picked);
    }
  }

  @override
  Widget build(BuildContext context) {
    final cs = Theme.of(context).colorScheme;
    final currentText =
        widget.items.isEmpty ? '' : widget.items[widget.selectedIndex];

    return MouseRegion(
      key: _rowKey,
      cursor: widget.enabled
          ? SystemMouseCursors.click
          : SystemMouseCursors.basic,
      onEnter: (_) => setState(() => _hovered = true),
      onExit: (_) => setState(() => _hovered = false),
      child: GestureDetector(
        behavior: HitTestBehavior.opaque,
        onTap: widget.enabled ? _openPopup : null,
        child: AnimatedContainer(
          duration: const Duration(milliseconds: 140),
          // 16px horizontal padding matches MiuixSwitchPreference & AdaptiveSliderTile right edge 1:1.
          padding: const EdgeInsets.symmetric(horizontal: 16, vertical: 13),
          color: (_hovered && widget.enabled)
              ? cs.primary.withValues(alpha: 0.05)
              : Colors.transparent,
          child: Opacity(
            opacity: widget.enabled ? 1.0 : 0.45,
            child: Row(
              children: [
                Expanded(
                  child: Column(
                    crossAxisAlignment: CrossAxisAlignment.start,
                    children: [
                      Text(
                        widget.title,
                        style: TextStyle(
                          fontSize: 14.5,
                          fontWeight: FontWeight.w500,
                          color: cs.onSurface,
                        ),
                      ),
                      if (widget.summary != null) ...[
                        const SizedBox(height: 2),
                        Text(
                          widget.summary!,
                          style: TextStyle(
                            fontSize: 12,
                            color: cs.onSurfaceVariant,
                          ),
                        ),
                      ],
                    ],
                  ),
                ),
                const SizedBox(width: 12),
                // Forced flush-right value + chevron (no outer Flexible stealing Expanded width)
                ConstrainedBox(
                  constraints: const BoxConstraints(maxWidth: 220),
                  child: Row(
                    mainAxisSize: MainAxisSize.min,
                    mainAxisAlignment: MainAxisAlignment.end,
                    children: [
                      Flexible(
                        child: Text(
                          currentText,
                          textAlign: TextAlign.end,
                          maxLines: 1,
                          overflow: TextOverflow.ellipsis,
                          style: TextStyle(
                            fontSize: 13,
                            fontWeight: FontWeight.w500,
                            color: cs.onSurfaceVariant,
                          ),
                        ),
                      ),
                      const SizedBox(width: 4),
                      Icon(
                        Icons.unfold_more_rounded,
                        size: 16,
                        color: cs.onSurfaceVariant,
                      ),
                    ],
                  ),
                ),
              ],
            ),
          ),
        ),
      ),
    );
  }
}

/// Asymmetric open/close PopupRoute for crisp HyperOS 4 & HyperOS 3 dropdown motion:
/// - OS4: 210ms spring-damped enter (`0.90 -> 1.0`), 140ms crisp exit (`1.0 -> 0.94`)
/// - OS3: 175ms easeOutQuart enter (`0.94 -> 1.0` + `-4px -> 0`), 115ms easeInQuad exit (zero ghosting)
class _AnchoredDropdownRoute<T> extends PopupRoute<T> {
  _AnchoredDropdownRoute({
    required this.isOs4,
    required this.showAbove,
    required this.left,
    required this.top,
    required this.width,
    required this.builder,
  });

  final bool isOs4;
  final bool showAbove;
  final double left;
  final double top;
  final double width;
  final WidgetBuilder builder;

  @override
  Color? get barrierColor => Colors.black.withValues(alpha: isOs4 ? 0.03 : 0.09);

  @override
  bool get barrierDismissible => true;

  @override
  String? get barrierLabel => 'Dismiss';

  @override
  Duration get transitionDuration =>
      Duration(milliseconds: isOs4 ? 210 : 175);

  @override
  Duration get reverseTransitionDuration =>
      Duration(milliseconds: isOs4 ? 140 : 115);

  @override
  Widget buildPage(
    BuildContext context,
    Animation<double> animation,
    Animation<double> secondaryAnimation,
  ) {
    return Stack(
      children: [
        Positioned(
          left: left,
          top: top,
          width: width,
          child: builder(context),
        ),
      ],
    );
  }

  @override
  Widget buildTransitions(
    BuildContext context,
    Animation<double> animation,
    Animation<double> secondaryAnimation,
    Widget child,
  ) {
    final isReversing = animation.status == AnimationStatus.reverse;
    final align = showAbove ? Alignment.bottomRight : Alignment.topRight;

    if (isOs4) {
      final curved = CurvedAnimation(
        parent: animation,
        curve: const Cubic(0.18, 0.95, 0.28, 1.0),
        reverseCurve: Curves.easeInCubic,
      );
      final scale = Tween<double>(
        begin: isReversing ? 0.94 : 0.90,
        end: 1.0,
      ).animate(curved);
      return FadeTransition(
        opacity: curved,
        child: ScaleTransition(
          alignment: align,
          scale: scale,
          child: child,
        ),
      );
    }

    // HyperOS 3: crisp solid unfold + rapid clean close (zero lingering ghost)
    final curved = CurvedAnimation(
      parent: animation,
      curve: Curves.easeOutQuart,
      reverseCurve: Curves.easeInQuad,
    );
    final scale = Tween<double>(
      begin: isReversing ? 0.96 : 0.94,
      end: 1.0,
    ).animate(curved);
    final offsetY = Tween<double>(
      begin: isReversing ? 0.0 : (showAbove ? 4.0 : -4.0),
      end: 0.0,
    ).animate(curved);

    return AnimatedBuilder(
      animation: curved,
      builder: (ctx, c) => Opacity(
        opacity: curved.value,
        child: Transform.translate(
          offset: Offset(0, offsetY.value),
          child: Transform.scale(
            alignment: align,
            scale: scale.value,
            child: c,
          ),
        ),
      ),
      child: child,
    );
  }
}

class _HyperOsPopupMenuSurface extends StatefulWidget {
  const _HyperOsPopupMenuSurface({
    required this.settings,
    required this.items,
    required this.selectedIndex,
    required this.maxHeight,
    required this.onPick,
  });

  final AppSettings settings;
  final List<String> items;
  final int selectedIndex;
  final double maxHeight;
  final ValueChanged<int> onPick;

  @override
  State<_HyperOsPopupMenuSurface> createState() =>
      _HyperOsPopupMenuSurfaceState();
}

class _HyperOsPopupMenuSurfaceState extends State<_HyperOsPopupMenuSurface> {
  int? _hoveredIndex;

  @override
  Widget build(BuildContext context) {
    final cs = Theme.of(context).colorScheme;
    final isDark = Theme.of(context).brightness == Brightness.dark;
    // Align 1:1 with Android `SettingsScreens.kt` (OS4 GlassDropdownPreference vs OS3 OverlayDropdownPreference):
    // - OS4: 24px radius, translucent liquid glass / frosted backdrop + specular rim + inset 15px pill items
    // - OS3: 16px radius, classic opaque solid card + crisp elevation + full-width row highlight
    final isOs4 = widget.settings.miuixVersion == MiuixVersion.os4;
    final useGlass = isOs4 &&
        (widget.settings.effectiveGlass || widget.settings.effectiveBlur);
    final double outerRadius = isOs4 ? 24.0 : 16.0;
    final double itemRadius = isOs4 ? 15.0 : 0.0;
    final double itemHeight = isOs4 ? 44.0 : 40.0;

    final Color bgColor = useGlass
        ? cs.surfaceContainerLowest.withValues(alpha: isDark ? 0.78 : 0.84)
        : (isDark ? cs.surfaceContainerHigh : cs.surfaceContainerLowest);

    final listContent = Material(
      type: MaterialType.transparency,
      child: ConstrainedBox(
        constraints: BoxConstraints(maxHeight: widget.maxHeight),
        child: SingleChildScrollView(
          padding: EdgeInsets.symmetric(
            horizontal: isOs4 ? 7 : 0,
            vertical: isOs4 ? 8 : 6,
          ),
          child: Column(
            mainAxisSize: MainAxisSize.min,
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: List.generate(widget.items.length, (i) {
              final sel = i == widget.selectedIndex;
              final hov = _hoveredIndex == i;
              final Color itemBg = isOs4
                  ? (sel
                      ? cs.primaryContainer.withValues(alpha: hov ? 0.96 : 0.85)
                      : (hov
                          ? cs.primary.withValues(alpha: 0.11)
                          : Colors.transparent))
                  : (sel
                      ? cs.primaryContainer.withValues(alpha: hov ? 0.62 : 0.45)
                      : (hov
                          ? cs.onSurface.withValues(alpha: 0.06)
                          : Colors.transparent));
              return MouseRegion(
                cursor: SystemMouseCursors.click,
                onEnter: (_) => setState(() => _hoveredIndex = i),
                onExit: (_) => setState(() {
                  if (_hoveredIndex == i) _hoveredIndex = null;
                }),
                child: GestureDetector(
                  behavior: HitTestBehavior.opaque,
                  onTap: () => widget.onPick(i),
                  child: AnimatedContainer(
                    duration: const Duration(milliseconds: 120),
                    height: itemHeight,
                    padding: EdgeInsets.symmetric(horizontal: isOs4 ? 14 : 18),
                    decoration: BoxDecoration(
                      color: itemBg,
                      borderRadius: BorderRadius.circular(itemRadius),
                    ),
                    child: Row(
                      children: [
                        Expanded(
                          child: Text(
                            widget.items[i],
                            maxLines: 1,
                            overflow: TextOverflow.ellipsis,
                            style: TextStyle(
                              fontSize: isOs4 ? 13.5 : 13.0,
                              fontWeight:
                                  sel ? FontWeight.w700 : FontWeight.w500,
                              color: sel ? cs.primary : cs.onSurface,
                            ),
                          ),
                        ),
                        if (sel) ...[
                          const SizedBox(width: 8),
                          Icon(
                            Icons.check_rounded,
                            size: 16,
                            color: cs.primary,
                          ),
                        ],
                      ],
                    ),
                  ),
                ),
              );
            }),
          ),
        ),
      ),
    );

    if (useGlass) {
      // HyperOS 4 Liquid Glass popup: fixed lightweight sigma=15 + RepaintBoundary
      // prevents per-frame offscreen blur rebuild jank on Windows ANGLE while keeping
      // high-opacity theme tint (0.84 light / 0.78 dark) so dark controls never bleed muddily.
      final rimColor = isDark
          ? Colors.white.withValues(alpha: 0.20)
          : Colors.white.withValues(alpha: 0.85);
      return RepaintBoundary(
        child: Container(
          decoration: BoxDecoration(
            borderRadius: BorderRadius.circular(outerRadius),
            boxShadow: [
              BoxShadow(
                color: Colors.black.withValues(alpha: isDark ? 0.36 : 0.12),
                blurRadius: 24,
                offset: const Offset(0, 10),
              ),
            ],
          ),
          child: ClipRRect(
            borderRadius: BorderRadius.circular(outerRadius),
            child: BackdropFilter(
              filter: ImageFilter.blur(sigmaX: 15, sigmaY: 15),
              child: Container(
                decoration: BoxDecoration(
                  color: bgColor,
                  borderRadius: BorderRadius.circular(outerRadius),
                  border: Border.all(color: rimColor, width: 1.0),
                ),
                child: listContent,
              ),
            ),
          ),
        ),
      );
    }

    // HyperOS 3 classic solid popup card (or OS4 with blur+glass disabled)
    return Container(
      decoration: BoxDecoration(
        color: bgColor,
        borderRadius: BorderRadius.circular(outerRadius),
        border: Border.all(
          color: cs.outlineVariant.withValues(alpha: isDark ? 0.50 : 0.72),
          width: 1,
        ),
        boxShadow: [
          BoxShadow(
            color: Colors.black.withValues(alpha: isDark ? 0.48 : 0.18),
            blurRadius: 20,
            offset: const Offset(0, 8),
          ),
        ],
      ),
      clipBehavior: Clip.antiAlias,
      child: listContent,
    );
  }
}

/// Dual-engine slider tile:
/// - Miuix mode: genuine `MiuixSlider` (HyperOS 28dp thick rounded capsule track with spring physics)
/// - M3e mode: Material 3 slider with primaryContainer pill badge
class AdaptiveSliderTile extends StatelessWidget {
  const AdaptiveSliderTile({
    super.key,
    required this.settings,
    required this.title,
    this.summary,
    required this.value,
    required this.min,
    required this.max,
    required this.valueText,
    required this.onChanged,
    this.onChangeEnd,
    this.onValueTap,
    this.divisions,
  });

  final AppSettings settings;
  final String title;
  final String? summary;
  final double value;
  final double min;
  final double max;
  final String valueText;
  final ValueChanged<double> onChanged;
  final VoidCallback? onChangeEnd;
  final VoidCallback? onValueTap;
  final int? divisions;

  @override
  Widget build(BuildContext context) {
    final clamped = value.clamp(min, max);
    final cs = Theme.of(context).colorScheme;

    final Widget valueBadge = onValueTap != null
        ? InteractiveSurface(
            onTap: onValueTap,
            borderRadius: BorderRadius.circular(settings.isMiuix ? 10 : 999),
            color: cs.primaryContainer,
            padding: const EdgeInsets.symmetric(horizontal: 10, vertical: 4),
            child: Text(
              valueText,
              style: TextStyle(
                fontSize: 12.5,
                fontWeight: FontWeight.w700,
                color: cs.onPrimaryContainer,
              ),
            ),
          )
        : Container(
            padding: const EdgeInsets.symmetric(horizontal: 10, vertical: 4),
            decoration: BoxDecoration(
              color: cs.primaryContainer,
              borderRadius: BorderRadius.circular(settings.isMiuix ? 10 : 999),
            ),
            child: Text(
              valueText,
              style: TextStyle(
                fontSize: 12.5,
                fontWeight: FontWeight.w600,
                color: cs.onPrimaryContainer,
              ),
            ),
          );

    if (settings.isMiuix) {
      final isDark = Theme.of(context).brightness == Brightness.dark;
      final sliderColors = MiuixSliderColors(
        foregroundColor: cs.primary,
        disabledForegroundColor: cs.primary.withValues(alpha: 0.35),
        backgroundColor: isDark
            ? cs.surfaceContainerHighest.withValues(alpha: 0.92)
            : Color.lerp(cs.surfaceContainerHighest, cs.outlineVariant, 0.28)!,
        disabledBackgroundColor: cs.surfaceContainerHigh.withValues(alpha: 0.5),
        thumbColor: cs.onPrimary,
        disabledThumbColor: cs.onPrimary.withValues(alpha: 0.5),
        keyPointColor: cs.onSurfaceVariant.withValues(alpha: 0.35),
        keyPointForegroundColor: cs.onPrimary.withValues(alpha: 0.55),
      );
      return Padding(
        padding: const EdgeInsets.fromLTRB(16, 13, 16, 14),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            Row(
              children: [
                Expanded(
                  child: Column(
                    crossAxisAlignment: CrossAxisAlignment.start,
                    children: [
                      Text(
                        title,
                        style: TextStyle(
                          fontWeight: FontWeight.w500,
                          fontSize: 14.5,
                          color: cs.onSurface,
                        ),
                      ),
                      if (summary != null) ...[
                        const SizedBox(height: 2),
                        Text(
                          summary!,
                          style: TextStyle(
                            fontSize: 12,
                            color: cs.onSurfaceVariant,
                          ),
                        ),
                      ],
                    ],
                  ),
                ),
                const SizedBox(width: 10),
                valueBadge,
              ],
            ),
            const SizedBox(height: 10),
            // Explicit tight width is required because flutter_miuix's MiuixSlider wraps
            // an unsized CustomPaint in SizedBox(height:) without width: double.infinity.
            SizedBox(
              width: double.infinity,
              height: 26,
              child: MiuixSlider(
                value: clamped,
                min: min,
                max: max,
                steps: divisions ?? 0,
                height: 26,
                colors: sliderColors,
                onValueChanged: onChanged,
                onValueChangeFinished: onChangeEnd,
              ),
            ),
          ],
        ),
      );
    }

    return Padding(
      padding: const EdgeInsets.fromLTRB(16, 12, 16, 8),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Row(
            children: [
              Expanded(
                child: Column(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: [
                    Text(title,
                        style: const TextStyle(
                            fontWeight: FontWeight.w500, fontSize: 15)),
                    if (summary != null)
                      Text(summary!,
                          style: TextStyle(
                              fontSize: 12.5, color: cs.onSurfaceVariant)),
                  ],
                ),
              ),
              const SizedBox(width: 10),
              valueBadge,
            ],
          ),
          Slider(
            value: clamped,
            min: min,
            max: max,
            divisions: divisions,
            onChanged: onChanged,
            onChangeEnd: onChangeEnd != null ? (_) => onChangeEnd!() : null,
          ),
        ],
      ),
    );
  }
}

class AdaptiveArrowTile extends StatelessWidget {
  const AdaptiveArrowTile({
    super.key,
    required this.settings,
    required this.title,
    this.summary,
    this.leading,
    this.trailingText,
    this.onTap,
  });

  final AppSettings settings;
  final String title;
  final String? summary;
  final Widget? leading;
  final String? trailingText;
  final VoidCallback? onTap;

  @override
  Widget build(BuildContext context) {
    if (settings.isMiuix) {
      return MiuixArrowPreference(
        title: title,
        summary: summary,
        startAction: leading,
        endActions: trailingText != null
            ? [
                Text(
                  trailingText!,
                  style: TextStyle(
                    fontSize: 13,
                    color: MiuixTheme.of(context).colors.onSurfaceVariantSummary,
                  ),
                ),
              ]
            : null,
        onClick: onTap,
      );
    }
    final cs = Theme.of(context).colorScheme;
    return ListTile(
      contentPadding: const EdgeInsets.symmetric(horizontal: 20, vertical: 4),
      leading: leading,
      title: Text(title,
          style: const TextStyle(fontWeight: FontWeight.w500, fontSize: 15)),
      subtitle: summary != null
          ? Text(summary!,
              style: TextStyle(fontSize: 12.5, color: cs.onSurfaceVariant))
          : null,
      trailing: Row(
        mainAxisSize: MainAxisSize.min,
        children: [
          if (trailingText != null)
            Text(trailingText!,
                style: TextStyle(fontSize: 13, color: cs.onSurfaceVariant)),
          if (onTap != null) ...[
            const SizedBox(width: 4),
            AppIcon(
              AppIcons.chevronRight(settings),
              settings: settings,
              size: 20,
              color: cs.onSurfaceVariant,
            ),
          ],
        ],
      ),
      onTap: onTap,
    );
  }
}

class AdaptiveButton extends StatelessWidget {
  const AdaptiveButton({
    super.key,
    required this.settings,
    required this.label,
    required this.onPressed,
    this.icon,
    this.primary = true,
    this.danger = false,
    this.loading = false,
  });

  final AppSettings settings;
  final String label;
  final VoidCallback? onPressed;
  final IconData? icon;
  final bool primary;
  final bool danger;
  final bool loading;

  @override
  Widget build(BuildContext context) {
    final cs = Theme.of(context).colorScheme;
    final isMiuix = settings.isMiuix;
    final effectiveTap = loading ? null : onPressed;
    final bg = danger
        ? cs.error
        : (primary ? cs.primary : cs.surfaceContainerHighest);
    final fg = danger
        ? cs.onError
        : (primary ? cs.onPrimary : cs.onSurface);
    final hoverBg = danger
        ? Color.lerp(cs.error, Colors.black, 0.08)
        : (primary
            ? Color.lerp(cs.primary, Colors.white, 0.10)
            : Color.lerp(cs.surfaceContainerHighest, cs.primary, 0.10));

    return Opacity(
      opacity: (effectiveTap == null && !loading) ? 0.45 : 1.0,
      child: InteractiveSurface(
        onTap: effectiveTap,
        borderRadius: BorderRadius.circular(isMiuix ? 14 : 999),
        color: bg,
        hoverColor: hoverBg,
        borderColor: primary || danger
            ? Colors.transparent
            : cs.outlineVariant.withValues(alpha: 0.55),
        hoverBorderColor: primary || danger
            ? Colors.transparent
            : cs.primary.withValues(alpha: 0.45),
        padding: const EdgeInsets.symmetric(horizontal: 16, vertical: 10),
        child: Row(
          mainAxisSize: MainAxisSize.min,
          mainAxisAlignment: MainAxisAlignment.center,
          children: [
            if (loading) ...[
              SizedBox(
                width: 15,
                height: 15,
                child: CircularProgressIndicator(
                  strokeWidth: 2,
                  color: fg,
                ),
              ),
              const SizedBox(width: 7),
            ] else if (icon != null) ...[
              AppIcon(
                icon!,
                settings: settings,
                size: 17,
                filled: primary || danger,
                color: fg,
              ),
              const SizedBox(width: 6),
            ],
            Text(
              label,
              style: TextStyle(
                fontWeight: FontWeight.w600,
                fontSize: 13.5,
                color: fg,
              ),
            ),
          ],
        ),
      ),
    );
  }
}

/// Floating glass/blur/tonal container used for bottom dock & preview HUD.
/// - Blur OFF & Glass OFF -> crisp opaque surface
/// - Blur ON -> real visible `BackdropFilter(sigma: 24)` frosted glass
/// - Liquid Glass ON (HyperOS 4) -> specular top-edge sheen + inner refraction rim (0% idle CPU loop)
class AdaptiveFloatingSurface extends StatelessWidget {
  const AdaptiveFloatingSurface({
    super.key,
    required this.settings,
    required this.child,
    this.backdrop,
    this.cornerRadius = 28,
    this.padding = const EdgeInsets.symmetric(horizontal: 16, vertical: 10),
  });

  final AppSettings settings;
  final Widget child;
  final MiuixBackdrop? backdrop;
  final double cornerRadius;
  final EdgeInsetsGeometry padding;

  @override
  Widget build(BuildContext context) {
    final isDark = Theme.of(context).brightness == Brightness.dark;
    final cs = Theme.of(context).colorScheme;
    final blurOn = settings.effectiveBlur;
    final glassOn = settings.effectiveGlass;

    final Widget inner;
    if (blurOn || glassOn) {
      final double sigma = blurOn ? (glassOn ? 26.0 : 22.0) : 12.0;
      final Color glassBg = glassOn
          ? cs.surfaceContainerLowest.withValues(alpha: isDark ? 0.56 : 0.62)
          : cs.surfaceContainer.withValues(alpha: isDark ? 0.66 : 0.72);
      final Color rimColor = glassOn
          ? (isDark
              ? Colors.white.withValues(alpha: 0.24)
              : Colors.white.withValues(alpha: 0.85))
          : cs.outlineVariant.withValues(alpha: isDark ? 0.45 : 0.65);

      inner = Container(
        decoration: BoxDecoration(
          borderRadius: BorderRadius.circular(cornerRadius),
          boxShadow: [
            BoxShadow(
              color: Colors.black.withValues(alpha: isDark ? 0.40 : 0.11),
              blurRadius: glassOn ? 30 : 22,
              offset: const Offset(0, 8),
            ),
            if (glassOn)
              BoxShadow(
                color: cs.primary.withValues(alpha: isDark ? 0.14 : 0.10),
                blurRadius: 16,
                spreadRadius: -2,
                offset: const Offset(0, 2),
              ),
          ],
        ),
        child: ClipRRect(
          borderRadius: BorderRadius.circular(cornerRadius),
          child: BackdropFilter(
            filter: ImageFilter.blur(sigmaX: sigma, sigmaY: sigma),
            child: Container(
              padding: padding,
              decoration: BoxDecoration(
                color: glassBg,
                borderRadius: BorderRadius.circular(cornerRadius),
                gradient: glassOn
                    ? LinearGradient(
                        begin: Alignment.topLeft,
                        end: Alignment.bottomRight,
                        colors: [
                          Colors.white.withValues(alpha: isDark ? 0.14 : 0.45),
                          glassBg,
                          cs.primaryContainer
                              .withValues(alpha: isDark ? 0.14 : 0.22),
                        ],
                      )
                    : null,
                border: Border.all(
                  color: rimColor,
                  width: glassOn ? 1.25 : 1.0,
                ),
              ),
              child: child,
            ),
          ),
        ),
      );
    } else {
      // Crisp solid surface when both Gaussian blur and Liquid Glass are OFF.
      inner = Material(
        color: cs.surfaceContainerHigh,
        elevation: 5,
        shadowColor: Colors.black.withValues(alpha: isDark ? 0.40 : 0.14),
        shape: RoundedRectangleBorder(
          borderRadius: BorderRadius.circular(cornerRadius),
          side: BorderSide(color: cs.outlineVariant.withValues(alpha: 0.65)),
        ),
        child: Padding(padding: padding, child: child),
      );
    }
    return RepaintBoundary(child: inner);
  }
}
