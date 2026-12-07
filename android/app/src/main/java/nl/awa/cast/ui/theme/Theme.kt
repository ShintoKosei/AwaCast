package nl.awa.cast.ui.theme

import android.app.Activity
import android.app.WallpaperManager
import android.content.Context
import android.os.Build
import androidx.compose.animation.animateColorAsState
import androidx.compose.animation.core.FastOutSlowInEasing
import androidx.compose.animation.core.tween
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.ColorScheme
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Shapes
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.remember
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.toArgb
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.dp
import androidx.core.view.WindowInsetsControllerCompat
import com.materialkolor.dynamiccolor.ColorSpec
import com.materialkolor.dynamiccolor.DynamicScheme
import com.materialkolor.hct.Hct
import com.materialkolor.scheme.SchemeCmf
import com.materialkolor.scheme.SchemeContent
import com.materialkolor.scheme.SchemeExpressive
import com.materialkolor.scheme.SchemeFidelity
import com.materialkolor.scheme.SchemeFruitSalad
import com.materialkolor.scheme.SchemeMonochrome
import com.materialkolor.scheme.SchemeNeutral
import com.materialkolor.scheme.SchemeRainbow
import com.materialkolor.scheme.SchemeTonalSpot
import com.materialkolor.scheme.SchemeVibrant
import top.yukonga.miuix.kmp.blur.LayerBackdrop
import top.yukonga.miuix.kmp.theme.ColorSchemeMode
import top.yukonga.miuix.kmp.theme.Colors
import top.yukonga.miuix.kmp.theme.MiuixTheme
import top.yukonga.miuix.kmp.theme.ThemeColorSpec
import top.yukonga.miuix.kmp.theme.ThemeController
import top.yukonga.miuix.kmp.theme.ThemePaletteStyle
import top.yukonga.miuix.kmp.theme.darkColorScheme as miuixDarkColorScheme
import top.yukonga.miuix.kmp.theme.lightColorScheme as miuixLightColorScheme

val LocalAwaThemeConfig = staticCompositionLocalOf { AwaThemeConfig() }
val LocalAppDarkMode = staticCompositionLocalOf { true }
val LocalPageBackdrop = staticCompositionLocalOf<LayerBackdrop?> { null }

private val M3eShapes = Shapes(
    extraSmall = RoundedCornerShape(8.dp),
    small = RoundedCornerShape(14.dp),
    medium = RoundedCornerShape(20.dp),
    large = RoundedCornerShape(28.dp),
    extraLarge = RoundedCornerShape(32.dp),
)

internal fun resolveWallpaperSeedColor(context: Context): Color {
    if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O_MR1) {
        runCatching {
            val wm = WallpaperManager.getInstance(context)
            wm.getWallpaperColors(WallpaperManager.FLAG_SYSTEM)?.primaryColor?.toArgb()?.let {
                return Color(it)
            }
        }
    }
    if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
        runCatching {
            return Color(context.getColor(android.R.color.system_accent1_500))
        }
    }
    return ThemeAccentColor.Default.seedColor
}

internal fun buildMaterialDynamicScheme(
    seedColor: Color,
    isDark: Boolean,
    paletteStyle: ThemePaletteStyle,
    colorSpec: ThemeColorSpec,
): DynamicScheme {
    val hct = Hct.fromInt(seedColor.toArgb())
    val supports2025 = paletteStyle == ThemePaletteStyle.TonalSpot ||
        paletteStyle == ThemePaletteStyle.Neutral ||
        paletteStyle == ThemePaletteStyle.Vibrant ||
        paletteStyle == ThemePaletteStyle.Expressive
    val specVersion = when {
        paletteStyle == ThemePaletteStyle.Cmf -> ColorSpec.SpecVersion.SPEC_2026
        colorSpec == ThemeColorSpec.Spec2025 && supports2025 -> ColorSpec.SpecVersion.SPEC_2025
        else -> ColorSpec.SpecVersion.SPEC_2021
    }
    return when (paletteStyle) {
        ThemePaletteStyle.TonalSpot -> SchemeTonalSpot(hct, isDark, 0.0, specVersion)
        ThemePaletteStyle.Neutral -> SchemeNeutral(hct, isDark, 0.0, specVersion)
        ThemePaletteStyle.Vibrant -> SchemeVibrant(hct, isDark, 0.0, specVersion)
        ThemePaletteStyle.Expressive -> SchemeExpressive(hct, isDark, 0.0, specVersion)
        ThemePaletteStyle.Rainbow -> SchemeRainbow(hct, isDark, 0.0, specVersion)
        ThemePaletteStyle.FruitSalad -> SchemeFruitSalad(hct, isDark, 0.0, specVersion)
        ThemePaletteStyle.Monochrome -> SchemeMonochrome(hct, isDark, 0.0, specVersion)
        ThemePaletteStyle.Fidelity -> SchemeFidelity(hct, isDark, 0.0, specVersion)
        ThemePaletteStyle.Content -> SchemeContent(hct, isDark, 0.0, specVersion)
        ThemePaletteStyle.Cmf -> SchemeCmf(hct, isDark, 0.0, specVersion)
    }
}

private fun DynamicScheme.toMaterial3ColorScheme(pureBlack: Boolean): ColorScheme {
    val base = ColorScheme(
        primary = Color(primary),
        onPrimary = Color(onPrimary),
        primaryContainer = Color(primaryContainer),
        onPrimaryContainer = Color(onPrimaryContainer),
        inversePrimary = Color(inversePrimary),
        secondary = Color(secondary),
        onSecondary = Color(onSecondary),
        secondaryContainer = Color(secondaryContainer),
        onSecondaryContainer = Color(onSecondaryContainer),
        tertiary = Color(tertiary),
        onTertiary = Color(onTertiary),
        tertiaryContainer = Color(tertiaryContainer),
        onTertiaryContainer = Color(onTertiaryContainer),
        background = Color(background),
        onBackground = Color(onBackground),
        surface = Color(surface),
        onSurface = Color(onSurface),
        surfaceVariant = Color(surfaceVariant),
        onSurfaceVariant = Color(onSurfaceVariant),
        surfaceTint = Color(surfaceTint),
        inverseSurface = Color(inverseSurface),
        inverseOnSurface = Color(inverseOnSurface),
        error = Color(error),
        onError = Color(onError),
        errorContainer = Color(errorContainer),
        onErrorContainer = Color(onErrorContainer),
        outline = Color(outline),
        outlineVariant = Color(outlineVariant),
        scrim = Color(scrim),
        surfaceBright = Color(surfaceBright),
        surfaceDim = Color(surfaceDim),
        surfaceContainer = Color(surfaceContainer),
        surfaceContainerHigh = Color(surfaceContainerHigh),
        surfaceContainerHighest = Color(surfaceContainerHighest),
        surfaceContainerLow = Color(surfaceContainerLow),
        surfaceContainerLowest = Color(surfaceContainerLowest),
    )
    return if (pureBlack && isDark) {
        base.copy(
            background = Color.Black,
            surface = Color.Black,
            surfaceContainerLowest = Color.Black,
            surfaceContainerLow = Color(0xFF0E0E10),
            surfaceContainer = Color(0xFF161619),
            surfaceContainerHigh = Color(0xFF1F1F23),
        )
    } else {
        base
    }
}

@Composable
fun AWATheme(
    config: AwaThemeConfig = AwaThemeConfig(),
    content: @Composable () -> Unit
) {
    val context = LocalContext.current
    val view = LocalView.current
    val systemDark = isSystemInDarkTheme()
    val isDark = config.resolveIsDark(systemDark)
    val strings = remember(config.language, context) {
        resolveAppStrings(config.language, context)
    }

    // Derive status & navigation bar icon contrast from resolved app theme (miuix-guidelines)
    if (!view.isInEditMode) {
        SideEffect {
            val window = (context as? Activity)?.window ?: return@SideEffect
            WindowInsetsControllerCompat(window, view).apply {
                isAppearanceLightStatusBars = !isDark
                isAppearanceLightNavigationBars = !isDark
            }
        }
    }

    // Master switch = config.useCustomColor:
    // - OFF -> Default Miuix / authentic MD3 baseline palette
    // - ON + useMonet=true -> Wallpaper seed color fed through paletteStyle + colorSpec
    // - ON + useMonet=false -> Selected accent seed color fed through paletteStyle + colorSpec
    val wallpaperSeed = remember(context, config.useCustomColor, config.useMonet) {
        if (config.useCustomColor && config.useMonet) {
            resolveWallpaperSeedColor(context)
        } else {
            ThemeAccentColor.Default.seedColor
        }
    }

    val effectiveSeed = when {
        !config.useCustomColor -> ThemeAccentColor.Default.seedColor
        config.useMonet -> wallpaperSeed
        else -> config.accentColor.seedColor
    }
    val effectivePaletteStyle = if (config.useCustomColor) config.paletteStyle else ThemePaletteStyle.TonalSpot
    val effectiveColorSpec = if (config.useCustomColor) config.colorSpec else ThemeColorSpec.Spec2025

    val miuixController = remember(
        config.useCustomColor,
        effectiveSeed,
        effectivePaletteStyle,
        effectiveColorSpec,
        isDark
    ) {
        ThemeController(
            colorSchemeMode = if (config.useCustomColor) {
                if (isDark) ColorSchemeMode.MonetDark else ColorSchemeMode.MonetLight
            } else {
                if (isDark) ColorSchemeMode.Dark else ColorSchemeMode.Light
            },
            lightColors = miuixLightColorScheme(),
            darkColors = miuixDarkColorScheme(),
            keyColor = if (config.useCustomColor) effectiveSeed else null,
            colorSpec = effectiveColorSpec,
            paletteStyle = effectivePaletteStyle,
            isDark = isDark
        )
    }
    val generatedMiuixColors = miuixController.currentColors()
    val miuixColors = animateMiuixColors(
        remember(generatedMiuixColors, config.pureBlack, isDark) {
            if (config.pureBlack && isDark) {
                generatedMiuixColors.copy(
                    background = Color.Black,
                    surface = Color.Black,
                    surfaceContainer = Color(0xFF141414),
                    surfaceContainerHigh = Color(0xFF1E1E1E),
                )
            } else {
                generatedMiuixColors
            }
        }
    )

    val m3ColorScheme = animateMaterial3ColorScheme(
        remember(
            effectiveSeed,
            effectivePaletteStyle,
            effectiveColorSpec,
            config.pureBlack,
            isDark
        ) {
            buildMaterialDynamicScheme(
                seedColor = effectiveSeed,
                isDark = isDark,
                paletteStyle = effectivePaletteStyle,
                colorSpec = effectiveColorSpec
            ).toMaterial3ColorScheme(pureBlack = config.pureBlack)
        }
    )

    val baseDensity = LocalDensity.current
    val effectiveScale = config.uiScale.coerceIn(0.85f, 1.20f)
    val scaledDensity = remember(baseDensity, effectiveScale) {
        Density(
            density = baseDensity.density * effectiveScale,
            fontScale = baseDensity.fontScale
        )
    }

    CompositionLocalProvider(
        LocalDensity provides scaledDensity,
        LocalAwaThemeConfig provides config,
        LocalAppDarkMode provides isDark,
        LocalAppStrings provides strings,
    ) {
        MiuixTheme(colors = miuixColors) {
            MaterialTheme(
                colorScheme = m3ColorScheme,
                shapes = M3eShapes,
                typography = Typography,
                content = content
            )
        }
    }
}

private val ThemeColorAnimSpec = tween<Color>(durationMillis = 320, easing = FastOutSlowInEasing)

@Composable
private fun animColor(target: Color): Color =
    animateColorAsState(targetValue = target, animationSpec = ThemeColorAnimSpec, label = "themeColor").value

@Composable
private fun animateMiuixColors(target: Colors): Colors = target.copy(
    primary = animColor(target.primary),
    onPrimary = animColor(target.onPrimary),
    primaryVariant = animColor(target.primaryVariant),
    onPrimaryVariant = animColor(target.onPrimaryVariant),
    secondary = animColor(target.secondary),
    onSecondary = animColor(target.onSecondary),
    secondaryVariant = animColor(target.secondaryVariant),
    onSecondaryVariant = animColor(target.onSecondaryVariant),
    background = animColor(target.background),
    onBackground = animColor(target.onBackground),
    onBackgroundVariant = animColor(target.onBackgroundVariant),
    surface = animColor(target.surface),
    onSurface = animColor(target.onSurface),
    surfaceVariant = animColor(target.surfaceVariant),
    onSurfaceSecondary = animColor(target.onSurfaceSecondary),
    onSurfaceVariantSummary = animColor(target.onSurfaceVariantSummary),
    onSurfaceVariantActions = animColor(target.onSurfaceVariantActions),
    surfaceContainer = animColor(target.surfaceContainer),
    onSurfaceContainer = animColor(target.onSurfaceContainer),
    onSurfaceContainerVariant = animColor(target.onSurfaceContainerVariant),
    surfaceContainerHigh = animColor(target.surfaceContainerHigh),
    onSurfaceContainerHigh = animColor(target.onSurfaceContainerHigh),
    surfaceContainerHighest = animColor(target.surfaceContainerHighest),
    onSurfaceContainerHighest = animColor(target.onSurfaceContainerHighest),
    outline = animColor(target.outline),
    dividerLine = animColor(target.dividerLine),
)

@Composable
private fun animateMaterial3ColorScheme(target: ColorScheme): ColorScheme = target.copy(
    primary = animColor(target.primary),
    onPrimary = animColor(target.onPrimary),
    primaryContainer = animColor(target.primaryContainer),
    onPrimaryContainer = animColor(target.onPrimaryContainer),
    inversePrimary = animColor(target.inversePrimary),
    secondary = animColor(target.secondary),
    onSecondary = animColor(target.onSecondary),
    secondaryContainer = animColor(target.secondaryContainer),
    onSecondaryContainer = animColor(target.onSecondaryContainer),
    tertiary = animColor(target.tertiary),
    onTertiary = animColor(target.onTertiary),
    tertiaryContainer = animColor(target.tertiaryContainer),
    onTertiaryContainer = animColor(target.onTertiaryContainer),
    background = animColor(target.background),
    onBackground = animColor(target.onBackground),
    surface = animColor(target.surface),
    onSurface = animColor(target.onSurface),
    surfaceVariant = animColor(target.surfaceVariant),
    onSurfaceVariant = animColor(target.onSurfaceVariant),
    surfaceTint = animColor(target.surfaceTint),
    inverseSurface = animColor(target.inverseSurface),
    inverseOnSurface = animColor(target.inverseOnSurface),
    error = animColor(target.error),
    onError = animColor(target.onError),
    errorContainer = animColor(target.errorContainer),
    onErrorContainer = animColor(target.onErrorContainer),
    outline = animColor(target.outline),
    outlineVariant = animColor(target.outlineVariant),
    surfaceBright = animColor(target.surfaceBright),
    surfaceDim = animColor(target.surfaceDim),
    surfaceContainer = animColor(target.surfaceContainer),
    surfaceContainerHigh = animColor(target.surfaceContainerHigh),
    surfaceContainerHighest = animColor(target.surfaceContainerHighest),
    surfaceContainerLow = animColor(target.surfaceContainerLow),
    surfaceContainerLowest = animColor(target.surfaceContainerLowest),
)
