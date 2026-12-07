package nl.awa.cast.ui.theme

import android.content.Context
import androidx.compose.runtime.Immutable
import androidx.compose.ui.graphics.Color
import top.yukonga.miuix.kmp.material.isRuntimeShaderSupported
import top.yukonga.miuix.kmp.theme.ThemeColorSpec
import top.yukonga.miuix.kmp.theme.ThemePaletteStyle

enum class UiEngine(val storageValue: String) {
    MIUIX("miuix"),
    M3E("m3e");

    companion object {
        fun fromStorage(value: String?): UiEngine =
            entries.firstOrNull { it.storageValue == value } ?: MIUIX
    }
}

enum class MiuixVersion(val storageValue: String) {
    OS4("os4"),
    OS3("os3");

    companion object {
        fun fromStorage(value: String?): MiuixVersion =
            when (value) {
                "os3", "os2" -> OS3
                else -> OS4
            }
    }
}

enum class PredictiveBackStyle(val storageValue: String) {
    NONE("none"),
    AOSP("aosp"),
    MIUIX("miuix"),
    SCALE("scale"),
    CLASSIC("classic");

    companion object {
        fun fromStorage(value: String?): PredictiveBackStyle =
            entries.firstOrNull { it.storageValue == value } ?: AOSP
    }
}

enum class ColorMode(val storageValue: String) {
    SYSTEM("system"),
    LIGHT("light"),
    DARK("dark");

    companion object {
        fun fromStorage(value: String?): ColorMode =
            entries.firstOrNull { it.storageValue == value } ?: SYSTEM
    }
}

enum class BlurStyle(val storageValue: String) {
    GAUSSIAN("gaussian"),
    PROGRESSIVE("progressive");

    companion object {
        fun fromStorage(value: String?): BlurStyle =
            entries.firstOrNull { it.storageValue == value } ?: GAUSSIAN
    }
}

enum class AppLanguage(val storageValue: String) {
    SYSTEM("system"),
    EN("en"),
    ZH("zh");

    companion object {
        fun fromStorage(value: String?): AppLanguage =
            entries.firstOrNull { it.storageValue == value } ?: SYSTEM
    }
}

enum class ThemeAccentColor(
    val storageValue: String,
    val seedColor: Color,
) {
    Default("default", Color(0xFF3482FF)),
    Pink("pink", Color(0xFF8F4A4C)),
    Red("red", Color(0xFFBA1A1A)),
    Orange("orange", Color(0xFFE65100)),
    Amber("amber", Color(0xFFD97706)),
    Yellow("yellow", Color(0xFFC0A000)),
    Emerald("emerald", Color(0xFF10B981)),
    Teal("teal", Color(0xFF00796B)),
    Cyan("cyan", Color(0xFF00838F)),
    LightBlue("lightblue", Color(0xFF0288D1)),
    Indigo("indigo", Color(0xFF3949AB)),
    Purple("purple", Color(0xFF6750A4));

    companion object {
        fun fromStorage(value: String?): ThemeAccentColor =
            entries.firstOrNull { it.storageValue == value } ?: Pink
    }
}

@Immutable
data class AwaThemeConfig(
    val uiEngine: UiEngine = UiEngine.MIUIX,
    val miuixVersion: MiuixVersion = MiuixVersion.OS4,
    val colorMode: ColorMode = ColorMode.SYSTEM,
    val pureBlack: Boolean = false,
    val useMonet: Boolean = false,
    val useCustomColor: Boolean = true,
    val accentColor: ThemeAccentColor = ThemeAccentColor.Pink,
    val paletteStyle: ThemePaletteStyle = ThemePaletteStyle.TonalSpot,
    val colorSpec: ThemeColorSpec = ThemeColorSpec.Spec2025,
    val blurEnabled: Boolean = true,
    val blurStyle: BlurStyle = BlurStyle.GAUSSIAN,
    val floatingBottomBarEnabled: Boolean = false,
    val liquidGlassEnabled: Boolean = true,
    val floatingToolbarEnabled: Boolean = true,
    val uiScale: Float = 1.0f,
    val predictiveBackStyle: PredictiveBackStyle = PredictiveBackStyle.AOSP,
    val edgeSwipeBackEnabled: Boolean = true,
    val language: AppLanguage = AppLanguage.SYSTEM,
) {
    fun resolveIsDark(systemDark: Boolean): Boolean = when (colorMode) {
        ColorMode.LIGHT -> false
        ColorMode.DARK -> true
        ColorMode.SYSTEM -> systemDark
    }

    val effectiveBlur: Boolean
        get() = uiEngine == UiEngine.MIUIX &&
            blurEnabled &&
            isRuntimeShaderSupported()

    val effectiveLiquidGlass: Boolean
        get() = uiEngine == UiEngine.MIUIX &&
            miuixVersion == MiuixVersion.OS4 &&
            liquidGlassEnabled &&
            isRuntimeShaderSupported()
}

private const val PREFS_NAME = "awacast_settings"

fun readAwaThemeConfig(context: Context): AwaThemeConfig {
    val prefs = context.applicationContext.getSharedPreferences(PREFS_NAME, Context.MODE_PRIVATE)
    val paletteName = prefs.getString("ui_palette_style", ThemePaletteStyle.TonalSpot.name)
    val paletteStyle = ThemePaletteStyle.entries.firstOrNull { it.name == paletteName }
        ?: ThemePaletteStyle.TonalSpot
    val colorSpecName = prefs.getString("ui_color_spec", ThemeColorSpec.Spec2025.name)
    val colorSpec = ThemeColorSpec.entries.firstOrNull { it.name == colorSpecName }
        ?: ThemeColorSpec.Spec2025
    return AwaThemeConfig(
        uiEngine = UiEngine.fromStorage(prefs.getString("ui_engine", UiEngine.MIUIX.storageValue)),
        miuixVersion = MiuixVersion.fromStorage(prefs.getString("ui_miuix_version", MiuixVersion.OS4.storageValue)),
        colorMode = ColorMode.fromStorage(prefs.getString("ui_color_mode", ColorMode.SYSTEM.storageValue)),
        pureBlack = prefs.getBoolean("ui_pure_black", false),
        useMonet = prefs.getBoolean("ui_use_monet", false),
        useCustomColor = prefs.getBoolean("ui_use_custom_color", true),
        accentColor = ThemeAccentColor.fromStorage(prefs.getString("ui_accent_color", ThemeAccentColor.Pink.storageValue)),
        paletteStyle = paletteStyle,
        colorSpec = colorSpec,
        blurEnabled = prefs.getBoolean("ui_blur_enabled", true),
        blurStyle = BlurStyle.fromStorage(prefs.getString("ui_blur_style", BlurStyle.GAUSSIAN.storageValue)),
        floatingBottomBarEnabled = prefs.getBoolean("ui_floating_bottom_bar", false),
        liquidGlassEnabled = prefs.getBoolean("ui_liquid_glass", true),
        floatingToolbarEnabled = prefs.getBoolean("ui_floating_toolbar", true),
        uiScale = prefs.getFloat("ui_scale", 1.0f).coerceIn(0.85f, 1.20f),
        predictiveBackStyle = PredictiveBackStyle.fromStorage(prefs.getString("ui_predictive_back_style", PredictiveBackStyle.AOSP.storageValue)),
        edgeSwipeBackEnabled = prefs.getBoolean("ui_edge_swipe_back", true),
        language = AppLanguage.fromStorage(prefs.getString("ui_language", AppLanguage.SYSTEM.storageValue)),
    )
}

fun writeAwaThemeConfig(context: Context, config: AwaThemeConfig) {
    context.applicationContext.getSharedPreferences(PREFS_NAME, Context.MODE_PRIVATE)
        .edit()
        .putString("ui_engine", config.uiEngine.storageValue)
        .putString("ui_miuix_version", config.miuixVersion.storageValue)
        .putString("ui_color_mode", config.colorMode.storageValue)
        .putBoolean("ui_pure_black", config.pureBlack)
        .putBoolean("ui_use_monet", config.useMonet)
        .putBoolean("ui_use_custom_color", config.useCustomColor)
        .putString("ui_accent_color", config.accentColor.storageValue)
        .putString("ui_palette_style", config.paletteStyle.name)
        .putString("ui_color_spec", config.colorSpec.name)
        .putBoolean("ui_blur_enabled", config.blurEnabled)
        .putString("ui_blur_style", config.blurStyle.storageValue)
        .putBoolean("ui_floating_bottom_bar", config.floatingBottomBarEnabled)
        .putBoolean("ui_liquid_glass", config.liquidGlassEnabled)
        .putBoolean("ui_floating_toolbar", config.floatingToolbarEnabled)
        .putFloat("ui_scale", config.uiScale.coerceIn(0.85f, 1.20f))
        .putString("ui_predictive_back_style", config.predictiveBackStyle.storageValue)
        .putBoolean("ui_edge_swipe_back", config.edgeSwipeBackEnabled)
        .putString("ui_language", config.language.storageValue)
        .apply()
}
