import 'dart:async';
import 'package:flutter/material.dart';
import 'package:flutter_miuix/miuix.dart';
import 'core/app_settings.dart';
import 'core/awc_controller.dart';
import 'ui/desktop_shell.dart';

const String kAppFontFamily = 'Microsoft YaHei UI';
const List<String> kAppFontFallback = ['Segoe UI', 'Microsoft YaHei', 'sans-serif'];

MiuixTextStyles _unifiedMiuixTextStyles() {
  final base = defaultTextStyles();
  TextStyle applyFont(TextStyle s) => s.copyWith(
        fontFamily: kAppFontFamily,
        fontFamilyFallback: kAppFontFallback,
      );
  return MiuixTextStyles(
    main: applyFont(base.main),
    paragraph: applyFont(base.paragraph),
    body1: applyFont(base.body1),
    body2: applyFont(base.body2),
    button: applyFont(base.button),
    footnote1: applyFont(base.footnote1),
    footnote2: applyFont(base.footnote2),
    headline1: applyFont(base.headline1),
    headline2: applyFont(base.headline2),
    subtitle: applyFont(base.subtitle),
    title1: applyFont(base.title1),
    title2: applyFont(base.title2),
    title3: applyFont(base.title3),
    title4: applyFont(base.title4),
  );
}

void main(List<String> args) {
  final bootWatch = Stopwatch()..start();
  WidgetsFlutterBinding.ensureInitialized();
  int initialTab = 0;
  bool? initialReceiverMode;
  String? screenshotPath;
  for (int i = 0; i < args.length; i++) {
    if (args[i] == '--tab' && i + 1 < args.length) {
      initialTab = (int.tryParse(args[i + 1]) ?? 0).clamp(0, 4);
    } else if (args[i] == '--mode' && i + 1 < args.length) {
      if (args[i + 1] == 'push') initialReceiverMode = true;
      if (args[i + 1] == 'pull') initialReceiverMode = false;
    } else if (args[i] == '--screenshot' && i + 1 < args.length) {
      screenshotPath = args[i + 1];
    }
  }
  final settings = AppSettings();
  final controller = AwcController();
  if (initialReceiverMode != null) {
    controller.receiverMode = initialReceiverMode;
  }
  // Frame 0 zero-blocking paint; defer settings load & awacast-core spawn until after first frame.
  runApp(AwcDesktopApp(
    settings: settings,
    controller: controller,
    initialTab: initialTab,
    screenshotPath: screenshotPath,
  ));
  WidgetsBinding.instance.addPostFrameCallback((_) {
    debugPrint('[startup] first_frame=+${bootWatch.elapsedMilliseconds}ms');
    unawaited(settings.load());
    unawaited(controller.start(bootWatch: bootWatch));
  });
}

// Exact Material Theme Builder tokens extracted from 8526.nl (seed #290F10).
const ColorScheme _k8526LightScheme = ColorScheme(
  brightness: Brightness.light,
  primary: Color(0xFF8F4A4C),
  onPrimary: Color(0xFFFFFFFF),
  primaryContainer: Color(0xFFFFDAD9),
  onPrimaryContainer: Color(0xFF733336),
  secondary: Color(0xFF775656),
  onSecondary: Color(0xFFFFFFFF),
  secondaryContainer: Color(0xFFFFDAD9),
  onSecondaryContainer: Color(0xFF5D3F3F),
  tertiary: Color(0xFF755A2F),
  onTertiary: Color(0xFFFFFFFF),
  tertiaryContainer: Color(0xFFFFDDAF),
  onTertiaryContainer: Color(0xFF5B421A),
  error: Color(0xFFBA1A1A),
  onError: Color(0xFFFFFFFF),
  errorContainer: Color(0xFFFFDAD6),
  onErrorContainer: Color(0xFF93000A),
  surface: Color(0xFFFFF8F7),
  onSurface: Color(0xFF221919),
  surfaceDim: Color(0xFFE8D6D5),
  surfaceBright: Color(0xFFFFF8F7),
  surfaceContainerLowest: Color(0xFFFFFFFF),
  surfaceContainerLow: Color(0xFFFFF0F0),
  surfaceContainer: Color(0xFFFCEAE9),
  surfaceContainerHigh: Color(0xFFF6E4E3),
  surfaceContainerHighest: Color(0xFFF0DEDE),
  onSurfaceVariant: Color(0xFF524343),
  outline: Color(0xFF857372),
  outlineVariant: Color(0xFFD7C1C1),
  shadow: Color(0x26000000),
  scrim: Color(0x66000000),
  inverseSurface: Color(0xFF382E2E),
  onInverseSurface: Color(0xFFFFEDEC),
  inversePrimary: Color(0xFFFFB3B3),
);

const ColorScheme _k8526DarkScheme = ColorScheme(
  brightness: Brightness.dark,
  primary: Color(0xFFFFB3B3),
  onPrimary: Color(0xFF561D21),
  primaryContainer: Color(0xFF733336),
  onPrimaryContainer: Color(0xFFFFDAD9),
  secondary: Color(0xFFE6BDBC),
  onSecondary: Color(0xFF44292A),
  secondaryContainer: Color(0xFF5D3F3F),
  onSecondaryContainer: Color(0xFFFFDAD9),
  tertiary: Color(0xFFE5C18D),
  onTertiary: Color(0xFF422C05),
  tertiaryContainer: Color(0xFF5B421A),
  onTertiaryContainer: Color(0xFFFFDDAF),
  error: Color(0xFFFFB4AB),
  onError: Color(0xFF690005),
  errorContainer: Color(0xFF93000A),
  onErrorContainer: Color(0xFFFFDAD6),
  surface: Color(0xFF1A1111),
  onSurface: Color(0xFFF0DEDE),
  surfaceDim: Color(0xFF1A1111),
  surfaceBright: Color(0xFF423736),
  surfaceContainerLowest: Color(0xFF140C0C),
  surfaceContainerLow: Color(0xFF221919),
  surfaceContainer: Color(0xFF271D1D),
  surfaceContainerHigh: Color(0xFF322827),
  surfaceContainerHighest: Color(0xFF3D3232),
  onSurfaceVariant: Color(0xFFD7C1C1),
  outline: Color(0xFFA08C8C),
  outlineVariant: Color(0xFF524343),
  shadow: Color(0x4D000000),
  scrim: Color(0x99000000),
  inverseSurface: Color(0xFFF0DEDE),
  onInverseSurface: Color(0xFF382E2E),
  inversePrimary: Color(0xFF8F4A4C),
);

DynamicSchemeVariant _toDynamicSchemeVariant(MiuixThemePaletteStyle style) {
  switch (style) {
    case MiuixThemePaletteStyle.neutral:
      return DynamicSchemeVariant.neutral;
    case MiuixThemePaletteStyle.vibrant:
      return DynamicSchemeVariant.vibrant;
    case MiuixThemePaletteStyle.expressive:
      return DynamicSchemeVariant.expressive;
    case MiuixThemePaletteStyle.monochrome:
      return DynamicSchemeVariant.monochrome;
    case MiuixThemePaletteStyle.fidelity:
      return DynamicSchemeVariant.fidelity;
    case MiuixThemePaletteStyle.content:
      return DynamicSchemeVariant.content;
    case MiuixThemePaletteStyle.rainbow:
      return DynamicSchemeVariant.rainbow;
    case MiuixThemePaletteStyle.fruitSalad:
      return DynamicSchemeVariant.fruitSalad;
    case MiuixThemePaletteStyle.tonalSpot:
      return DynamicSchemeVariant.tonalSpot;
  }
}

ColorScheme _miuixColorsToMaterialScheme(
  MiuixColors m,
  ColorScheme base,
  bool isDark,
  bool pureBlack,
) {
  final synced = base.copyWith(
    primary: m.primary,
    onPrimary: m.onPrimary,
    primaryContainer: m.primaryContainer,
    onPrimaryContainer: m.onPrimaryContainer,
    secondary: m.secondary,
    onSecondary: m.onSecondary,
    secondaryContainer: m.secondaryContainer,
    onSecondaryContainer: m.onSecondaryContainer,
    tertiaryContainer: m.tertiaryContainer,
    onTertiaryContainer: m.onTertiaryContainer,
    error: m.error,
    onError: m.onError,
    errorContainer: m.errorContainer,
    onErrorContainer: m.onErrorContainer,
    surface: m.background,
    onSurface: m.onBackground,
    onSurfaceVariant: m.onSurfaceVariantSummary,
    surfaceContainerLowest: isDark ? m.surfaceContainer : Colors.white,
    surfaceContainerLow: m.surfaceContainer,
    surfaceContainer: m.surfaceContainer,
    surfaceContainerHigh: m.surfaceContainerHigh,
    surfaceContainerHighest: m.surfaceContainerHighest,
    outline: m.outline,
    outlineVariant: m.dividerLine,
  );
  if (pureBlack && isDark) {
    return synced.copyWith(
      surface: Colors.black,
      surfaceContainerLowest: Colors.black,
      surfaceContainerLow: const Color(0xFF141414),
      surfaceContainer: const Color(0xFF141414),
      surfaceContainerHigh: const Color(0xFF1E1E1E),
    );
  }
  return synced;
}

class AwcDesktopApp extends StatelessWidget {
  const AwcDesktopApp({
    super.key,
    required this.settings,
    required this.controller,
    this.initialTab = 0,
    this.screenshotPath,
  });

  final AppSettings settings;
  final AwcController controller;
  final int initialTab;
  final String? screenshotPath;

  @override
  Widget build(BuildContext context) {
    // Listen ONLY to `settings` at the root — never `controller`!
    // 650ms telemetry polls update leaf ValueListenableBuilders without
    // rebuilding MaterialApp, scroll views, or form inputs.
    return ListenableBuilder(
      listenable: settings,
      builder: (context, _) {
        final seed = settings.effectiveSeed;
        final effectiveStyle = settings.useCustomColor
            ? settings.paletteStyle
            : MiuixThemePaletteStyle.tonalSpot;
        final schemeVariant = _toDynamicSchemeVariant(effectiveStyle);
        final use8526Pink = settings.isDefaultM3ePink &&
            effectiveStyle == MiuixThemePaletteStyle.tonalSpot;

        // 1:1 aligned with Android `Theme.kt`:
        // - useCustomColor == false -> authentic Miuix baseline light/darkColorScheme()
        // - useCustomColor == true -> HCT dynamic palette from seed + paletteStyle
        final lightMiuix = settings.useCustomColor
            ? miuixColorsFromSeed(
                seed: seed,
                paletteStyle: effectiveStyle,
                dark: false,
              )
            : lightColorScheme();
        final baseDarkMiuix = settings.useCustomColor
            ? miuixColorsFromSeed(
                seed: seed,
                paletteStyle: effectiveStyle,
                dark: true,
              )
            : darkColorScheme();
        final darkMiuix = settings.pureBlack
            ? baseDarkMiuix.copy(
                background: Colors.black,
                surface: Colors.black,
                surfaceContainer: const Color(0xFF141414),
                surfaceContainerHigh: const Color(0xFF1E1E1E),
              )
            : baseDarkMiuix;

        final m3LightScheme = use8526Pink
            ? _k8526LightScheme
            : ColorScheme.fromSeed(
                seedColor: seed,
                brightness: Brightness.light,
                dynamicSchemeVariant: schemeVariant,
              );
        final baseM3DarkScheme = use8526Pink
            ? _k8526DarkScheme
            : ColorScheme.fromSeed(
                seedColor: seed,
                brightness: Brightness.dark,
                dynamicSchemeVariant: schemeVariant,
              );
        final m3DarkScheme = settings.pureBlack
            ? baseM3DarkScheme.copyWith(
                surface: Colors.black,
                surfaceContainerLowest: Colors.black,
                surfaceContainerLow: const Color(0xFF0E0E10),
                surfaceContainer: const Color(0xFF161619),
                surfaceContainerHigh: const Color(0xFF1F1F23),
              )
            : baseM3DarkScheme;

        final resolvedLightScheme = settings.isMiuix
            ? _miuixColorsToMaterialScheme(lightMiuix, m3LightScheme, false, false)
            : m3LightScheme;
        final resolvedDarkScheme = settings.isMiuix
            ? _miuixColorsToMaterialScheme(
                darkMiuix, m3DarkScheme, true, settings.pureBlack)
            : m3DarkScheme;

        final lightM3 = ThemeData(
          useMaterial3: true,
          colorScheme: resolvedLightScheme,
          fontFamily: kAppFontFamily,
          fontFamilyFallback: kAppFontFallback,
        );
        final darkM3 = ThemeData(
          useMaterial3: true,
          colorScheme: resolvedDarkScheme,
          fontFamily: kAppFontFamily,
          fontFamilyFallback: kAppFontFallback,
        );
        final unifiedMiuixText = _unifiedMiuixTextStyles();

        return MaterialApp(
          title: 'AwaCast',
          debugShowCheckedModeBanner: false,
          themeMode: settings.themeMode,
          theme: lightM3,
          darkTheme: darkM3,
          builder: (context, child) {
            final brightness = Theme.of(context).brightness;
            final mq = MediaQuery.of(context);
            return MediaQuery(
              data: mq.copyWith(
                textScaler: TextScaler.linear(settings.uiScale),
              ),
              child: DefaultTextStyle.merge(
                style: const TextStyle(
                  fontFamily: kAppFontFamily,
                  fontFamilyFallback: kAppFontFallback,
                ),
                child: MiuixTheme(
                  data: MiuixThemeData.of(
                    brightness,
                    lightColors: lightMiuix,
                    darkColors: darkMiuix,
                    textStyles: unifiedMiuixText,
                  ),
                  child: child ?? const SizedBox.shrink(),
                ),
              ),
            );
          },
          home: DesktopShell(
            settings: settings,
            controller: controller,
            initialTab: initialTab,
            screenshotPath: screenshotPath,
          ),
        );
      },
    );
  }
}
