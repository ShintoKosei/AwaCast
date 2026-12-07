package nl.awa.cast.ui.screens

import android.Manifest
import android.annotation.SuppressLint
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.os.Build
import android.os.PowerManager
import android.provider.Settings
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.core.tween
import androidx.compose.animation.expandVertically
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.shrinkVertically
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.consumeWindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.ArrowBack
import androidx.compose.material.icons.filled.Check
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.LargeTopAppBar
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.RadioButton
import androidx.compose.material3.Scaffold as M3Scaffold
import androidx.compose.material3.Slider as M3Slider
import androidx.compose.material3.Surface
import androidx.compose.material3.Switch as M3Switch
import androidx.compose.material3.SwitchDefaults as M3SwitchDefaults
import androidx.compose.material3.Text as M3Text
import androidx.compose.material3.TopAppBarDefaults
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.RectangleShape
import androidx.compose.ui.graphics.Shape
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.input.nestedscroll.nestedScroll
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.DpOffset
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.core.net.toUri
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LifecycleEventEffect
import nl.awa.cast.getLocalIpAddress
import nl.awa.cast.stream.AudioChannel
import nl.awa.cast.stream.AudioCodec
import nl.awa.cast.stream.ScreenAudioSource
import nl.awa.cast.stream.ScreenCanvasResolution
import nl.awa.cast.stream.ScreenOrientationMode
import nl.awa.cast.stream.StreamConfigValidator
import nl.awa.cast.stream.StreamProtocol
import nl.awa.cast.stream.StreamSource
import nl.awa.cast.stream.VideoCodec
import nl.awa.cast.ui.components.AwaIcons
import nl.awa.cast.ui.theme.AppLanguage
import nl.awa.cast.ui.theme.AwaThemeConfig
import nl.awa.cast.ui.theme.ColorMode
import nl.awa.cast.ui.theme.LocalAppStrings
import nl.awa.cast.ui.theme.LocalAwaThemeConfig
import nl.awa.cast.ui.theme.MiuixVersion
import nl.awa.cast.ui.theme.PredictiveBackStyle
import nl.awa.cast.ui.theme.ThemeAccentColor
import nl.awa.cast.ui.theme.UiEngine
import nl.awa.cast.ui.theme.buildMaterialDynamicScheme
import nl.awa.cast.viewModel.CameraViewModel
import top.yukonga.miuix.kmp.basic.Card
import top.yukonga.miuix.kmp.basic.DropdownEntry
import top.yukonga.miuix.kmp.basic.DropdownItem
import top.yukonga.miuix.kmp.basic.Icon as MiuixIcon
import top.yukonga.miuix.kmp.basic.IconButton as MiuixIconButton
import top.yukonga.miuix.kmp.basic.MiuixScrollBehavior
import top.yukonga.miuix.kmp.basic.Scaffold as MiuixScaffold
import top.yukonga.miuix.kmp.basic.Slider as MiuixSlider
import top.yukonga.miuix.kmp.basic.SmallTitle
import top.yukonga.miuix.kmp.basic.Text as MiuixText
import top.yukonga.miuix.kmp.basic.TopAppBar as MiuixTopAppBar
import top.yukonga.miuix.kmp.blur.BlendColorEntry
import top.yukonga.miuix.kmp.blur.BlurColors
import top.yukonga.miuix.kmp.blur.LayerBackdrop
import top.yukonga.miuix.kmp.blur.layerBackdrop
import top.yukonga.miuix.kmp.blur.rememberLayerBackdrop
import top.yukonga.miuix.kmp.blur.textureBlur
import top.yukonga.miuix.kmp.glass.GlassDropdownPreference
import top.yukonga.miuix.kmp.glass.GlassIconButton
import top.yukonga.miuix.kmp.glass.GlassTopAppBar
import top.yukonga.miuix.kmp.icon.MiuixIcons
import top.yukonga.miuix.kmp.icon.symbol.Back
import top.yukonga.miuix.kmp.material.isRuntimeShaderSupported
import top.yukonga.miuix.kmp.preference.ArrowPreference
import top.yukonga.miuix.kmp.preference.OverlayDropdownPreference
import top.yukonga.miuix.kmp.preference.SwitchPreference
import top.yukonga.miuix.kmp.squircle.squircleBackground
import top.yukonga.miuix.kmp.symbol.SymbolWeights
import top.yukonga.miuix.kmp.symbol.rememberSymbolPainter
import top.yukonga.miuix.kmp.theme.MiuixTheme
import top.yukonga.miuix.kmp.theme.ThemeColorSpec
import top.yukonga.miuix.kmp.theme.ThemePaletteStyle
import top.yukonga.miuix.kmp.utils.overScrollVertical
import top.yukonga.miuix.kmp.utils.scrollEndHaptic
import kotlin.math.roundToInt

private val LocalSettingsBackdrop = staticCompositionLocalOf<LayerBackdrop?> { null }

internal enum class ItemPosition { SINGLE, TOP, MIDDLE, BOTTOM }

private fun expressiveItemShape(position: ItemPosition): Shape = when (position) {
    ItemPosition.SINGLE -> RoundedCornerShape(20.dp)
    ItemPosition.TOP -> RoundedCornerShape(topStart = 20.dp, topEnd = 20.dp, bottomStart = 4.dp, bottomEnd = 4.dp)
    ItemPosition.MIDDLE -> RoundedCornerShape(4.dp)
    ItemPosition.BOTTOM -> RoundedCornerShape(topStart = 4.dp, topEnd = 4.dp, bottomStart = 20.dp, bottomEnd = 20.dp)
}

/**
 * Shared Miuix 0.9.5-rc04 (OS4 Liquid Glass / OS3 Frosted) & Material 3 Expressive settings scaffold.
 * Aligns top-bar scroll progressive blur & floating circular back button with InstallerX-Revived.
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun AdaptiveSettingsScaffold(
    title: String,
    subtitle: String? = null,
    onBack: (() -> Unit)? = null,
    bottomExtraPadding: Dp = 28.dp,
    content: androidx.compose.foundation.lazy.LazyListScope.() -> Unit
) {
    val themeConfig = LocalAwaThemeConfig.current
    val strings = LocalAppStrings.current
    val isMiuix = themeConfig.uiEngine == UiEngine.MIUIX

    if (isMiuix) {
        val scrollBehavior = MiuixScrollBehavior()
        val surfaceColor = MiuixTheme.colorScheme.surface
        val backdrop = rememberLayerBackdrop(backgroundColor = surfaceColor)
        val useOs4Glass = themeConfig.miuixVersion == MiuixVersion.OS4 && themeConfig.effectiveBlur
        val useTopBlur = themeConfig.effectiveBlur
        val topBlurColors = remember(surfaceColor) {
            BlurColors(blendColors = listOf(BlendColorEntry(surfaceColor.copy(alpha = 0.74f))))
        }

        CompositionLocalProvider(LocalSettingsBackdrop provides backdrop) {
            MiuixScaffold(
                modifier = Modifier.fillMaxSize(),
                containerColor = surfaceColor,
                topBar = {
                    val navIcon: @Composable () -> Unit = {
                        if (onBack != null) {
                            if (useOs4Glass) {
                                GlassIconButton(onClick = onBack) {
                                    MiuixIcon(
                                        painter = rememberSymbolPainter(MiuixIcons.Symbol.Back, weight = SymbolWeights.Medium),
                                        contentDescription = strings.back,
                                        tint = MiuixTheme.colorScheme.onSurface,
                                        modifier = Modifier.size(28.dp)
                                    )
                                }
                            } else {
                                MiuixIconButton(onClick = onBack, modifier = Modifier.padding(start = 12.dp)) {
                                    MiuixIcon(
                                        painter = rememberSymbolPainter(MiuixIcons.Symbol.Back, weight = SymbolWeights.Medium),
                                        contentDescription = strings.back,
                                        tint = MiuixTheme.colorScheme.onSurface,
                                        modifier = Modifier.size(24.dp)
                                    )
                                }
                            }
                        }
                    }

                    if (useOs4Glass) {
                        GlassTopAppBar(
                            title = title,
                            largeTitle = title,
                            scrollBehavior = scrollBehavior,
                            backdrop = if (themeConfig.effectiveLiquidGlass || useTopBlur) backdrop else null,
                            navigationIcon = navIcon
                        )
                    } else {
                        MiuixTopAppBar(
                            title = title,
                            largeTitle = title,
                            color = if (useTopBlur) Color.Transparent else surfaceColor,
                            modifier = if (useTopBlur) {
                                Modifier.textureBlur(
                                    backdrop = backdrop,
                                    shape = RectangleShape,
                                    blurRadius = 22f,
                                    colors = topBlurColors
                                )
                            } else Modifier,
                            scrollBehavior = scrollBehavior,
                            navigationIcon = navIcon
                        )
                    }
                }
            ) { innerPadding ->
                Box(
                    modifier = Modifier
                        .fillMaxSize()
                        .background(surfaceColor)
                        .then(if (useTopBlur || themeConfig.effectiveLiquidGlass) Modifier.layerBackdrop(backdrop) else Modifier)
                ) {
                    LazyColumn(
                        modifier = Modifier
                            .fillMaxSize()
                            .scrollEndHaptic()
                            .overScrollVertical(onOffsetChanged = { scrollBehavior.state.overscrollOffset = it })
                            .nestedScroll(scrollBehavior.nestedScrollConnection)
                            .consumeWindowInsets(innerPadding),
                        overscrollEffect = null,
                        contentPadding = PaddingValues(
                            top = innerPadding.calculateTopPadding() + 4.dp,
                            bottom = innerPadding.calculateBottomPadding() + bottomExtraPadding
                        )
                    ) {
                        if (subtitle != null) {
                            item(key = "header_subtitle") {
                                MiuixText(
                                    text = subtitle,
                                    style = MiuixTheme.textStyles.footnote1,
                                    color = MiuixTheme.colorScheme.onSurfaceVariantSummary,
                                    modifier = Modifier.padding(start = 28.dp, bottom = 8.dp)
                                )
                            }
                        }
                        content()
                    }
                }
            }
        }
    } else {
        // Material 3 Expressive: strictly solid opaque surfaces (NO blur!)
        val m3Scroll = TopAppBarDefaults.exitUntilCollapsedScrollBehavior()
        val bgColor = MaterialTheme.colorScheme.surfaceContainerLowest

        M3Scaffold(
            modifier = Modifier
                .fillMaxSize()
                .nestedScroll(m3Scroll.nestedScrollConnection),
            containerColor = bgColor,
            topBar = {
                LargeTopAppBar(
                    title = {
                        Column {
                            M3Text(title, fontWeight = FontWeight.Bold)
                            if (subtitle != null) {
                                M3Text(
                                    text = subtitle,
                                    style = MaterialTheme.typography.labelMedium,
                                    color = MaterialTheme.colorScheme.onSurfaceVariant
                                )
                            }
                        }
                    },
                    scrollBehavior = m3Scroll,
                    colors = TopAppBarDefaults.topAppBarColors(
                        containerColor = bgColor,
                        scrolledContainerColor = MaterialTheme.colorScheme.surfaceContainer
                    ),
                    navigationIcon = {
                        if (onBack != null) {
                            // InstallerX-Revived circular tinted back button
                            Surface(
                                modifier = Modifier
                                    .padding(start = 12.dp, end = 6.dp)
                                    .size(40.dp)
                                    .clip(CircleShape)
                                    .clickable(onClick = onBack),
                                shape = CircleShape,
                                color = MaterialTheme.colorScheme.surfaceContainerHigh
                            ) {
                                Box(contentAlignment = Alignment.Center) {
                                    Icon(
                                        imageVector = Icons.AutoMirrored.Filled.ArrowBack,
                                        contentDescription = strings.back,
                                        tint = MaterialTheme.colorScheme.onSurface,
                                        modifier = Modifier.size(20.dp)
                                    )
                                }
                            }
                        }
                    }
                )
            }
        ) { innerPadding ->
            LazyColumn(
                modifier = Modifier
                    .fillMaxSize()
                    .background(bgColor)
                    .consumeWindowInsets(innerPadding),
                contentPadding = PaddingValues(
                    top = innerPadding.calculateTopPadding() + 6.dp,
                    bottom = innerPadding.calculateBottomPadding() + bottomExtraPadding
                ),
                content = content
            )
        }
    }
}

@SuppressLint("BatteryLife")
@Composable
fun SettingsPage(
    camView: CameraViewModel,
    onThemeConfigChange: (AwaThemeConfig) -> Unit,
    onBack: () -> Unit,
    onOpenAppearance: () -> Unit,
    onOpenApiHelp: () -> Unit,
) {
    val strings = LocalAppStrings.current
    val themeConfig = LocalAwaThemeConfig.current
    val isMiuix = themeConfig.uiEngine == UiEngine.MIUIX
    val context = LocalContext.current

    val settings by camView.settings
    val streamConfig by camView.streamConfig
    val hwCaps by camView.hardwareCodecCapabilities
    val screenCaps by camView.screenHardwareCapabilities
    val isServerRunning by camView.isServerRunning
    val isCameraActive by camView.isCameraActive
    val isPreviewActive by camView.isPreviewActive
    val activeClientCount by camView.activeClientCount
    val isStreamLocked = isServerRunning || isCameraActive || isPreviewActive || activeClientCount > 0
    val rtspBitrateKbps by camView.rtspBitrateKbps
    val discoveryEnabled by camView.wirelessDiscoveryEnabled
    val statisticsEnabled by camView.statisticsEnabled
    val lowLatencyMode by camView.lowLatencyMode
    val backgroundStreaming by camView.backgroundStreamingEnabled
    val audioEnabled by camView.audioEnabled
    val supportedSampleRates by camView.supportedAudioSampleRates
    val hasAudioPermission by camView.hasAudioPermission
    var micPermissionDenied by remember { mutableStateOf(false) }
    var showCustomBitrateDialog by remember { mutableStateOf(false) }
    val localIp = remember { getLocalIpAddress() ?: "127.0.0.1" }

    val micPermissionLauncher = rememberLauncherForActivityResult(
        ActivityResultContracts.RequestPermission()
    ) { granted ->
        micPermissionDenied = !granted
        camView.refreshAudioPermission(enableIfGranted = granted)
    }
    val pm = remember(context) { context.getSystemService(Context.POWER_SERVICE) as PowerManager }
    var batteryUnrestricted by remember {
        mutableStateOf(pm.isIgnoringBatteryOptimizations(context.packageName))
    }
    LifecycleEventEffect(Lifecycle.Event.ON_RESUME) {
        batteryUnrestricted = pm.isIgnoringBatteryOptimizations(context.packageName)
    }

    val appVersionLabel = remember(context) {
        runCatching {
            val info = context.packageManager.getPackageInfo(context.packageName, 0)
            val code = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.P) info.longVersionCode else @Suppress("DEPRECATION") info.versionCode.toLong()
            "v${info.versionName ?: nl.awa.cast.BuildConfig.VERSION_NAME} ($code)"
        }.getOrDefault("v${nl.awa.cast.BuildConfig.VERSION_NAME} (${nl.awa.cast.BuildConfig.VERSION_CODE})")
    }

    AdaptiveSettingsScaffold(
        title = strings.settings,
        onBack = onBack
    ) {
        item(key = "banner_stream_locked") {
            StreamLockedBanner(
                visible = isStreamLocked,
                isMiuix = isMiuix,
                onStopStream = { camView.toggleServer() }
            )
        }

        item(key = "sec_stream") { PageSectionTitle(strings.sectionStream, isMiuix) }
        item(key = "card_stream") {
            val isScreenMode = streamConfig.source == StreamSource.SCREEN
            val isMjpeg = streamConfig.protocol == StreamProtocol.HTTP_MJPEG
            val allowedProtocols = remember(streamConfig.source) {
                StreamConfigValidator.allowedProtocols(streamConfig.source)
            }
            val displayedVideoCodecs = remember(streamConfig.protocol, streamConfig.enhancedRtmp) {
                StreamConfigValidator.displayedVideoCodecs(streamConfig)
            }
            val videoCodecLabels = remember(displayedVideoCodecs, hwCaps, strings) {
                displayedVideoCodecs.map { codec ->
                    val selectable = StreamConfigValidator.isVideoCodecSelectable(codec, streamConfig, hwCaps)
                    if (selectable) codec.label else "${codec.label} (${strings.hwEncoderUnsupportedTag})"
                }
            }
            val videoCodecDisabledIndices = remember(displayedVideoCodecs, hwCaps, streamConfig) {
                displayedVideoCodecs.mapIndexedNotNull { index, codec ->
                    if (!StreamConfigValidator.isVideoCodecSelectable(codec, streamConfig, hwCaps)) index else null
                }.toSet()
            }
            val selectableVideoCount = displayedVideoCodecs.size - videoCodecDisabledIndices.size
            // Keep Video Codec row clean without HW/AV1 support summary; disabled state is shown inside dropdown options
            val videoCodecSummary: String? = remember(streamConfig.protocol, streamConfig.enhancedRtmp) {
                when {
                    isMjpeg -> "HTTP-MJPEG"
                    streamConfig.protocol == StreamProtocol.RTMP && !streamConfig.enhancedRtmp -> "Enhanced RTMP OFF → H.264"
                    else -> null
                }
            }

            PageGroupCard(isMiuix) {
                val sourceOptions = remember { StreamSource.entries.map { it.label } }
                val sourceIdx = StreamSource.entries.indexOf(streamConfig.source).coerceAtLeast(0)
                PageDropdownRow(
                    title = strings.streamSourceTitle,
                    options = sourceOptions,
                    selectedIndex = sourceIdx,
                    onSelect = { camView.setStreamSource(StreamSource.entries[it]) },
                    isMiuix = isMiuix,
                    enabled = !isStreamLocked,
                    icon = AwaIcons.Dashboard,
                    position = ItemPosition.TOP
                )

                val protocolOptions = remember(allowedProtocols) { allowedProtocols.map { it.label } }
                val protocolIdx = allowedProtocols.indexOf(streamConfig.protocol).coerceAtLeast(0)
                PageDropdownRow(
                    title = strings.streamType,
                    options = protocolOptions,
                    selectedIndex = protocolIdx,
                    onSelect = { idx -> allowedProtocols.getOrNull(idx)?.let(camView::setStreamProtocol) },
                    isMiuix = isMiuix,
                    enabled = !isStreamLocked,
                    icon = AwaIcons.Videocam,
                    position = ItemPosition.MIDDLE
                )

                val videoCodecIdx = displayedVideoCodecs.indexOf(streamConfig.videoCodec).coerceAtLeast(0)
                PageDropdownRow(
                    title = strings.videoCodecTitle,
                    summary = videoCodecSummary,
                    options = videoCodecLabels,
                    selectedIndex = videoCodecIdx,
                    onSelect = { idx ->
                        displayedVideoCodecs.getOrNull(idx)?.let(camView::setVideoCodec)
                    },
                    isMiuix = isMiuix,
                    enabled = !isStreamLocked && selectableVideoCount > 1,
                    disabledIndices = videoCodecDisabledIndices,
                    icon = AwaIcons.Tune,
                    position = ItemPosition.MIDDLE
                )

                AnimatedVisibility(
                    visible = !isScreenMode,
                    enter = expandVertically(tween(240)) + fadeIn(tween(200)),
                    exit = shrinkVertically(tween(200)) + fadeOut(tween(150))
                ) {
                    val resOptions = remember(settings.supportedResolutions) { settings.supportedResolutions.map { it.label } }
                    val resIdx = settings.supportedResolutions.indexOf(settings.resolution).coerceAtLeast(0)
                    PageDropdownRow(
                        title = strings.resolution,
                        options = resOptions,
                        selectedIndex = resIdx,
                        onSelect = { camView.setResolution(settings.supportedResolutions[it]) },
                        isMiuix = isMiuix,
                        icon = AwaIcons.Tune,
                        position = ItemPosition.MIDDLE
                    )
                }

                if (isScreenMode) {
                    val screenFpsValues = screenCaps.supportedFpsOptions
                    val screenFpsLabels = remember(screenFpsValues, strings) {
                        screenFpsValues.map { hz ->
                            if (hz <= 0) strings.screenFrameRateAuto else "$hz Hz"
                        }
                    }
                    val screenFpsIdx = screenFpsValues.indexOf(streamConfig.screenTargetFps).coerceAtLeast(0)
                    PageDropdownRow(
                        title = strings.frameRate,
                        summary = strings.frameRateHint,
                        options = screenFpsLabels,
                        selectedIndex = screenFpsIdx,
                        onSelect = { idx -> screenFpsValues.getOrNull(idx)?.let(camView::setScreenTargetFps) },
                        isMiuix = isMiuix,
                        enabled = !isStreamLocked,
                        icon = AwaIcons.Speed,
                        position = ItemPosition.MIDDLE
                    )
                } else {
                    val fpsValues = remember { listOf(0, 60, 30, 25, 20, 15, 10, 5) }
                    val fpsLabels = remember(strings) { fpsValues.map { if (it <= 0) strings.frameRateAuto else "$it fps" } }
                    val fpsIdx = fpsValues.indexOf(settings.targetFps).coerceAtLeast(0)
                    PageDropdownRow(
                        title = strings.frameRate,
                        summary = strings.frameRateHint,
                        options = fpsLabels,
                        selectedIndex = fpsIdx,
                        onSelect = { camView.setTargetFps(fpsValues[it]) },
                        isMiuix = isMiuix,
                        icon = AwaIcons.Speed,
                        position = if (isMjpeg) ItemPosition.BOTTOM else ItemPosition.MIDDLE
                    )
                }

                AnimatedVisibility(
                    visible = !isMjpeg,
                    enter = expandVertically(tween(240)) + fadeIn(tween(200)),
                    exit = shrinkVertically(tween(200)) + fadeOut(tween(150))
                ) {
                    val presetBitrates = remember {
                        listOf(0, 2_000, 4_000, 6_000, 8_000, 12_000, 16_000, 20_000, 30_000, 40_000, 50_000, 60_000)
                    }
                    val isCustomValue = rtspBitrateKbps > 0 && rtspBitrateKbps !in presetBitrates
                    val bitrateValues = remember(presetBitrates, rtspBitrateKbps, isCustomValue) {
                        buildList {
                            addAll(presetBitrates)
                            if (isCustomValue) add(rtspBitrateKbps)
                            add(-1) // Sentinel for "Custom Bitrate..." dialog
                        }
                    }
                    val bitrateLabels = remember(bitrateValues, strings) {
                        bitrateValues.map { kbps ->
                            when {
                                kbps == 0 -> strings.videoBitrateAuto
                                kbps == -1 -> strings.videoBitrateCustomOption
                                kbps % 1000 == 0 && kbps in presetBitrates -> "${kbps / 1000} Mbps"
                                else -> "$kbps kbps (${"%.1f".format(kbps / 1000.0)} Mbps)"
                            }
                        }
                    }
                    val bitrateIdx = bitrateValues.indexOf(rtspBitrateKbps).coerceAtLeast(0)
                    PageDropdownRow(
                        title = strings.videoBitrate,
                        summary = strings.videoBitrateHint,
                        options = bitrateLabels,
                        selectedIndex = bitrateIdx,
                        onSelect = { idx ->
                            val picked = bitrateValues.getOrNull(idx) ?: return@PageDropdownRow
                            if (picked == -1) {
                                showCustomBitrateDialog = true
                            } else {
                                camView.setRtspBitrateKbps(picked)
                            }
                        },
                        isMiuix = isMiuix,
                        icon = AwaIcons.Tune,
                        position = ItemPosition.BOTTOM
                    )
                }
            }
            CustomBitrateDialog(
                show = showCustomBitrateDialog,
                currentKbps = rtspBitrateKbps,
                isMiuix = isMiuix,
                onDismiss = { showCustomBitrateDialog = false },
                onSaveKbps = camView::setRtspBitrateKbps
            )
        }

        item(key = "section_screen_mirror") {
            AnimatedVisibility(
                visible = streamConfig.source == StreamSource.SCREEN,
                enter = expandVertically(tween(260)) + fadeIn(tween(220)),
                exit = shrinkVertically(tween(220)) + fadeOut(tween(160))
            ) {
                Column {
                    PageSectionTitle(strings.sectionScreenMirror, isMiuix)
                    val allowedScreenAudio = remember(streamConfig.protocol) {
                        StreamConfigValidator.allowedScreenAudioSources(streamConfig.protocol, Build.VERSION.SDK_INT)
                    }
                    val screenResolutions = screenCaps.supportedResolutions
                    PageGroupCard(isMiuix) {
                        val resLabels = remember(screenResolutions) { screenResolutions.map { it.label } }
                        val resIdx = screenResolutions.indexOfFirst { it.key == streamConfig.screenResolutionKey }
                            .coerceAtLeast(0)
                        PageDropdownRow(
                            title = strings.screenResolutionTitle,
                            options = resLabels,
                            selectedIndex = resIdx,
                            onSelect = { idx ->
                                screenResolutions.getOrNull(idx)?.let { camView.setScreenResolutionKey(it.key) }
                            },
                            isMiuix = isMiuix,
                            enabled = !isStreamLocked,
                            icon = AwaIcons.Tune,
                            position = ItemPosition.TOP
                        )

                        val orientLabels = remember { ScreenOrientationMode.entries.map { it.label } }
                        val orientIdx = ScreenOrientationMode.entries.indexOf(streamConfig.screenOrientationMode).coerceAtLeast(0)
                        PageDropdownRow(
                            title = strings.screenOrientationTitle,
                            options = orientLabels,
                            selectedIndex = orientIdx,
                            onSelect = { camView.setScreenOrientationMode(ScreenOrientationMode.entries[it]) },
                            isMiuix = isMiuix,
                            enabled = !isStreamLocked,
                            icon = AwaIcons.Dashboard,
                            position = ItemPosition.MIDDLE
                        )

                        val audioSrcLabels = remember(allowedScreenAudio) { allowedScreenAudio.map { it.label } }
                        val audioSrcIdx = allowedScreenAudio.indexOf(streamConfig.screenAudioSource).coerceAtLeast(0)
                        PageDropdownRow(
                            title = strings.screenAudioSourceTitle,
                            summary = if (streamConfig.protocol == StreamProtocol.WEBRTC_WHIP) {
                                strings.screenWhipAudioNotice
                            } else {
                                strings.screenInternalAudioNotice
                            },
                            options = audioSrcLabels,
                            selectedIndex = audioSrcIdx,
                            onSelect = { idx ->
                                val chosen = allowedScreenAudio.getOrNull(idx) ?: return@PageDropdownRow
                                if ((chosen == ScreenAudioSource.MICROPHONE || chosen == ScreenAudioSource.MIX) && !hasAudioPermission) {
                                    micPermissionLauncher.launch(Manifest.permission.RECORD_AUDIO)
                                }
                                camView.setScreenAudioSource(chosen)
                            },
                            isMiuix = isMiuix,
                            enabled = !isStreamLocked,
                            icon = AwaIcons.Mic,
                            position = ItemPosition.BOTTOM
                        )
                    }
                }
            }
        }

        item(key = "sec_protocol_adv") {
            PageSectionTitle("${strings.protocolAdvancedTitle} · ${streamConfig.shortProtocolBadge}", isMiuix)
        }
        item(key = "card_protocol_adv") {
            ProtocolAdvancedCard(
                streamConfig = streamConfig,
                localIp = localIp,
                isStreamLocked = isStreamLocked,
                isMiuix = isMiuix,
                camView = camView
            )
        }

        item(key = "section_audio") {
            AnimatedVisibility(
                visible = streamConfig.isAudioSectionVisible,
                enter = expandVertically(tween(260)) + fadeIn(tween(220)),
                exit = shrinkVertically(tween(220)) + fadeOut(tween(160))
            ) {
                Column {
                    PageSectionTitle(strings.sectionAudio, isMiuix)
                    val isScreenMode = streamConfig.source == StreamSource.SCREEN
                    val audioParamsExpanded = if (isScreenMode) true else audioEnabled
                    val allowedAudioCodecs = remember(streamConfig.source, streamConfig.protocol, streamConfig.enhancedRtmp) {
                        StreamConfigValidator.allowedAudioCodecs(streamConfig)
                    }
                    val allowedSampleRates = remember(streamConfig.audioCodec, supportedSampleRates) {
                        StreamConfigValidator.allowedSampleRates(streamConfig.audioCodec, supportedSampleRates.toSet())
                    }
                    val allowedBitDepths = remember(streamConfig.audioCodec) {
                        StreamConfigValidator.allowedBitDepths(streamConfig.audioCodec, Build.VERSION.SDK_INT)
                    }
                    val showBitDepth = StreamConfigValidator.isBitDepthVisible(streamConfig.audioCodec)
                    val allowedBitrates = remember(streamConfig.audioCodec) {
                        StreamConfigValidator.allowedAudioBitrates(streamConfig.audioCodec)
                    }

                    PageGroupCard(isMiuix) {
                        if (!isScreenMode) {
                            val audioSubtitle = when {
                                micPermissionDenied && !hasAudioPermission -> strings.audioDeniedHint
                                streamConfig.protocol == StreamProtocol.HTTP_MJPEG -> strings.mjpegStandaloneAudioSub
                                streamConfig.audioCodec == AudioCodec.PCM ->
                                    "${streamConfig.audioCodec.label} · ${streamConfig.pcmBitrateKbps} kbps"
                                else ->
                                    "${streamConfig.audioCodec.label} · ${streamConfig.audioSampleRate.label} · ${streamConfig.audioBitrateBps / 1000} kbps"
                            }
                            PageToggleRow(
                                title = strings.enableMicAudio,
                                summary = audioSubtitle,
                                checked = audioEnabled,
                                enabled = !isStreamLocked,
                                onCheckedChange = { enable ->
                                    if (enable && !hasAudioPermission) {
                                        micPermissionLauncher.launch(Manifest.permission.RECORD_AUDIO)
                                    } else {
                                        micPermissionDenied = false
                                        camView.setAudioEnabled(enable)
                                    }
                                },
                                isMiuix = isMiuix,
                                icon = AwaIcons.Mic,
                                position = if (audioEnabled) ItemPosition.TOP else ItemPosition.SINGLE
                            )
                        }
                        AnimatedVisibility(
                            visible = audioParamsExpanded,
                            enter = expandVertically(tween(240)) + fadeIn(tween(200)),
                            exit = shrinkVertically(tween(200)) + fadeOut(tween(150))
                        ) {
                            Column {
                                val codecLabels = remember(allowedAudioCodecs) { allowedAudioCodecs.map { it.label } }
                                val codecIdx = allowedAudioCodecs.indexOf(streamConfig.audioCodec).coerceAtLeast(0)
                                PageDropdownRow(
                                    title = strings.audioCodecTitle,
                                    options = codecLabels,
                                    selectedIndex = codecIdx,
                                    onSelect = { idx -> allowedAudioCodecs.getOrNull(idx)?.let(camView::setAudioCodec) },
                                    isMiuix = isMiuix,
                                    enabled = !isStreamLocked && allowedAudioCodecs.size > 1,
                                    icon = AwaIcons.Tune,
                                    position = if (isScreenMode) ItemPosition.TOP else ItemPosition.MIDDLE
                                )

                                val channelOptions = remember { AudioChannel.entries.map { it.label } }
                                val channelIdx = AudioChannel.entries.indexOf(streamConfig.audioChannel).coerceAtLeast(0)
                                PageDropdownRow(
                                    title = strings.audioChannelTitle,
                                    options = channelOptions,
                                    selectedIndex = channelIdx,
                                    onSelect = { idx -> camView.setAudioChannel(AudioChannel.entries[idx]) },
                                    isMiuix = isMiuix,
                                    enabled = !isStreamLocked,
                                    icon = AwaIcons.Mic,
                                    position = ItemPosition.MIDDLE
                                )

                                val rateLabels = remember(allowedSampleRates) { allowedSampleRates.map { it.label } }
                                val rateIdx = allowedSampleRates.indexOf(streamConfig.audioSampleRate).coerceAtLeast(0)
                                PageDropdownRow(
                                    title = strings.audioSampleRate,
                                    summary = strings.audioSampleRateSub,
                                    options = rateLabels,
                                    selectedIndex = rateIdx,
                                    onSelect = { idx -> allowedSampleRates.getOrNull(idx)?.let(camView::setAudioSampleRateEnum) },
                                    isMiuix = isMiuix,
                                    enabled = !isStreamLocked && allowedSampleRates.size > 1,
                                    icon = AwaIcons.Tune,
                                    position = ItemPosition.MIDDLE
                                )

                                AnimatedVisibility(
                                    visible = showBitDepth,
                                    enter = expandVertically(tween(200)) + fadeIn(tween(180)),
                                    exit = shrinkVertically(tween(180)) + fadeOut(tween(140))
                                ) {
                                    val depthLabels = remember(allowedBitDepths) { allowedBitDepths.map { it.label } }
                                    val depthIdx = allowedBitDepths.indexOf(streamConfig.audioBitDepth).coerceAtLeast(0)
                                    PageDropdownRow(
                                        title = strings.audioBitDepthTitle,
                                        options = depthLabels,
                                        selectedIndex = depthIdx,
                                        onSelect = { idx -> allowedBitDepths.getOrNull(idx)?.let(camView::setAudioBitDepth) },
                                        isMiuix = isMiuix,
                                        enabled = !isStreamLocked && allowedBitDepths.size > 1,
                                        icon = AwaIcons.Tune,
                                        position = ItemPosition.MIDDLE
                                    )
                                }

                                if (streamConfig.audioCodec == AudioCodec.PCM) {
                                    PageReadOnlyRow(
                                        title = strings.audioBitrateTitle,
                                        summary = strings.audioPcmLiveBitrateSub,
                                        value = "${streamConfig.pcmBitrateKbps} kbps",
                                        isMiuix = isMiuix,
                                        monospace = true,
                                        icon = AwaIcons.Speed,
                                        position = if (streamConfig.usesCompanionPcmAudioServer) ItemPosition.MIDDLE else ItemPosition.BOTTOM
                                    )
                                    if (streamConfig.usesCompanionPcmAudioServer) {
                                        PageReadOnlyRow(
                                            title = strings.pcmRtspEndpointTitle,
                                            summary = strings.pcmRtspEndpointSub,
                                            value = "rtsp://$localIp:${streamConfig.standaloneRtspAudioPort}/audio",
                                            isMiuix = isMiuix,
                                            monospace = true,
                                            icon = AwaIcons.Wifi,
                                            position = ItemPosition.BOTTOM
                                        )
                                    }
                                } else {
                                    PageSteppedBitrateSliderRow(
                                        title = strings.audioBitrateTitle,
                                        bitratesBps = allowedBitrates,
                                        selectedBps = streamConfig.audioBitrateBps,
                                        onSelectBps = camView::setAudioBitrateBps,
                                        isMiuix = isMiuix,
                                        enabled = !isStreamLocked,
                                        position = ItemPosition.BOTTOM
                                    )
                                }
                            }
                        }
                    }
                }
            }
        }

        item(key = "sec_perf") { PageSectionTitle(strings.sectionPerformance, isMiuix) }
        item(key = "card_perf") {
            PageGroupCard(isMiuix) {
                PageToggleRow(
                    title = strings.lowLatencyMode,
                    summary = strings.lowLatencySub,
                    checked = lowLatencyMode,
                    onCheckedChange = camView::setLowLatencyMode,
                    isMiuix = isMiuix,
                    icon = AwaIcons.Speed,
                    position = ItemPosition.TOP
                )
                PageToggleRow(
                    title = strings.backgroundStreaming,
                    summary = strings.backgroundStreamingSub,
                    checked = backgroundStreaming,
                    onCheckedChange = camView::setBackgroundStreamingEnabled,
                    isMiuix = isMiuix,
                    icon = AwaIcons.Power,
                    position = ItemPosition.MIDDLE
                )
                PageToggleRow(
                    title = strings.unrestrictedBattery,
                    summary = if (batteryUnrestricted) strings.unrestrictedBatteryGrantedSub else strings.unrestrictedBatterySub,
                    checked = batteryUnrestricted,
                    enabled = !batteryUnrestricted,
                    onCheckedChange = { wantIgnore ->
                        if (wantIgnore && !batteryUnrestricted) {
                            runCatching {
                                val intent = Intent(Settings.ACTION_REQUEST_IGNORE_BATTERY_OPTIMIZATIONS).apply {
                                    data = Uri.parse("package:${context.packageName}")
                                }
                                context.startActivity(intent)
                            }
                            batteryUnrestricted = pm.isIgnoringBatteryOptimizations(context.packageName)
                        }
                    },
                    isMiuix = isMiuix,
                    icon = AwaIcons.Battery,
                    position = ItemPosition.BOTTOM
                )
            }
        }

        item(key = "sec_lang") { PageSectionTitle(strings.sectionLanguage, isMiuix) }
        item(key = "card_lang") {
            PageGroupCard(isMiuix) {
                val langOptions = remember(strings) { listOf(strings.langSystem, strings.langEnglish, strings.langChinese) }
                val langIdx = AppLanguage.entries.indexOf(themeConfig.language).coerceAtLeast(0)
                PageDropdownRow(
                    title = strings.languageTitle,
                    options = langOptions,
                    selectedIndex = langIdx,
                    onSelect = { onThemeConfigChange(themeConfig.copy(language = AppLanguage.entries[it])) },
                    isMiuix = isMiuix,
                    icon = AwaIcons.Language,
                    position = ItemPosition.SINGLE
                )
            }
        }

        item(key = "sec_appearance") { PageSectionTitle(strings.tabAppearance, isMiuix) }
        item(key = "card_appearance") {
            PageGroupCard(isMiuix) {
                val engineOptions = remember(strings) { listOf(strings.engineMiuix, strings.engineM3e) }
                val engineIdx = UiEngine.entries.indexOf(themeConfig.uiEngine).coerceAtLeast(0)
                PageDropdownRow(
                    title = strings.uiEngineTitle,
                    options = engineOptions,
                    selectedIndex = engineIdx,
                    onSelect = { onThemeConfigChange(themeConfig.copy(uiEngine = UiEngine.entries[it])) },
                    isMiuix = isMiuix,
                    icon = AwaIcons.Dashboard,
                    position = ItemPosition.TOP
                )

                if (themeConfig.uiEngine == UiEngine.MIUIX) {
                    val verOptions = remember(strings) { listOf(strings.miuixOs4, strings.miuixOs3) }
                    val verIdx = MiuixVersion.entries.indexOf(themeConfig.miuixVersion).coerceAtLeast(0)
                    PageDropdownRow(
                        title = strings.miuixVersionTitle,
                        options = verOptions,
                        selectedIndex = verIdx,
                        onSelect = { onThemeConfigChange(themeConfig.copy(miuixVersion = MiuixVersion.entries[it])) },
                        isMiuix = isMiuix,
                        icon = AwaIcons.Tune,
                        position = ItemPosition.MIDDLE
                    )
                }

                PageArrowRow(
                    title = strings.tabAppearance,
                    summary = strings.themeSettingsSub,
                    onClick = onOpenAppearance,
                    isMiuix = isMiuix,
                    icon = AwaIcons.Palette,
                    position = ItemPosition.BOTTOM
                )
            }
        }

        item(key = "sec_system") { PageSectionTitle(strings.sectionSystem, isMiuix) }
        item(key = "card_system") {
            PageGroupCard(isMiuix) {
                PageToggleRow(
                    title = strings.enableStatistics,
                    summary = strings.enableStatisticsSub,
                    checked = statisticsEnabled,
                    onCheckedChange = camView::setStatisticsEnabled,
                    isMiuix = isMiuix,
                    icon = AwaIcons.Speed,
                    position = ItemPosition.TOP
                )
                PageToggleRow(
                    title = strings.wirelessDiscovery,
                    summary = strings.wirelessDiscoverySub,
                    checked = discoveryEnabled,
                    onCheckedChange = camView::setWirelessDiscoveryEnabled,
                    isMiuix = isMiuix,
                    icon = AwaIcons.Wifi,
                    position = ItemPosition.MIDDLE
                )
                PageArrowRow(
                    title = strings.apiHelpInfo,
                    summary = "GET /video · /features · /settings · /control",
                    onClick = onOpenApiHelp,
                    isMiuix = isMiuix,
                    icon = AwaIcons.Help,
                    position = ItemPosition.BOTTOM
                )
            }
        }

        // Dedicated standalone AWA Version row at the bottom of Settings
        item(key = "card_version") {
            PageGroupCard(isMiuix) {
                ExpressiveRowContainer(isMiuix = isMiuix, position = ItemPosition.SINGLE) {
                    Row(
                        modifier = Modifier
                            .fillMaxWidth()
                            .padding(horizontal = 16.dp, vertical = 15.dp),
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.SpaceBetween
                    ) {
                        if (isMiuix) {
                            MiuixText(
                                text = strings.appVersionTitle,
                                style = MiuixTheme.textStyles.headline2,
                                fontWeight = FontWeight.Medium
                            )
                            MiuixText(
                                text = appVersionLabel,
                                style = MiuixTheme.textStyles.body2,
                                color = MiuixTheme.colorScheme.onSurfaceVariantSummary,
                                fontFamily = FontFamily.Monospace
                            )
                        } else {
                            M3Text(
                                text = strings.appVersionTitle,
                                style = MaterialTheme.typography.bodyLarge,
                                fontWeight = FontWeight.Medium
                            )
                            M3Text(
                                text = appVersionLabel,
                                style = MaterialTheme.typography.bodyMedium,
                                color = MaterialTheme.colorScheme.onSurfaceVariant,
                                fontFamily = FontFamily.Monospace
                            )
                        }
                    }
                }
            }
        }
    }
}

@Composable
fun AppearancePage(
    onThemeConfigChange: (AwaThemeConfig) -> Unit,
    onBack: () -> Unit,
) {
    val strings = LocalAppStrings.current
    val themeConfig = LocalAwaThemeConfig.current
    val isMiuix = themeConfig.uiEngine == UiEngine.MIUIX
    val isZh = strings.settings == "设置"
    var scaleDraft by remember(themeConfig.uiScale) { mutableFloatStateOf(themeConfig.uiScale) }

    val accentLabels = remember(isZh) {
        if (isZh) {
            listOf("默认", "粉红色", "红色", "橙色", "琥珀色", "黄色", "绿色", "蓝绿色", "青色", "浅蓝色", "靛蓝色", "紫色")
        } else {
            listOf("Default", "Pink", "Red", "Orange", "Amber", "Yellow", "Emerald", "Teal", "Cyan", "Light Blue", "Indigo", "Purple")
        }
    }

    AdaptiveSettingsScaffold(title = strings.tabAppearance, onBack = onBack) {
        // 1. Theme Style section:
        //    - Material 3: 2 Expressive Radio Cards (Google Material 3 / Miuix) matching Image 1!
        //    - Miuix: UI Engine dropdown + Miuix UI Version (OS4 / OS3) matching Image 2!
        item(key = "sec_theme_style") { PageSectionTitle(strings.sectionUiEngine, isMiuix) }
        item(key = "card_theme_style") {
            if (isMiuix) {
                PageGroupCard(isMiuix = true) {
                    val engineOptions = remember(strings) { listOf(strings.engineMiuix, strings.engineM3e) }
                    val engineIdx = UiEngine.entries.indexOf(themeConfig.uiEngine).coerceAtLeast(0)
                    PageDropdownRow(
                        title = strings.uiEngineTitle,
                        options = engineOptions,
                        selectedIndex = engineIdx,
                        onSelect = { onThemeConfigChange(themeConfig.copy(uiEngine = UiEngine.entries[it])) },
                        isMiuix = true
                    )
                    val verOptions = remember(strings) { listOf(strings.miuixOs4, strings.miuixOs3) }
                    val verIdx = MiuixVersion.entries.indexOf(themeConfig.miuixVersion).coerceAtLeast(0)
                    PageDropdownRow(
                        title = strings.miuixVersionTitle,
                        options = verOptions,
                        selectedIndex = verIdx,
                        onSelect = { onThemeConfigChange(themeConfig.copy(miuixVersion = MiuixVersion.entries[it])) },
                        isMiuix = true
                    )
                }
            } else {
                // InstallerX-Revived Image 1: Two Expressive Radio Option Cards
                PageGroupCard(isMiuix = false) {
                    ExpressiveRadioStyleCard(
                        title = "Google Material 3",
                        subtitle = if (isZh) "标准 Material Design 界面" else "Standard Material Design UI",
                        selected = themeConfig.uiEngine == UiEngine.M3E,
                        position = ItemPosition.TOP,
                        onClick = { onThemeConfigChange(themeConfig.copy(uiEngine = UiEngine.M3E)) }
                    )
                    ExpressiveRadioStyleCard(
                        title = "Miuix",
                        subtitle = if (isZh) "类 HyperOS 风格界面" else "HyperOS-inspired Miuix UI",
                        selected = themeConfig.uiEngine == UiEngine.MIUIX,
                        position = ItemPosition.BOTTOM,
                        onClick = { onThemeConfigChange(themeConfig.copy(uiEngine = UiEngine.MIUIX)) }
                    )
                }
            }
        }

        // 2. Main Theme & Color Controls (InstallerX-Revived Images 1, 2, 4, 5)
        item(key = "sec_theme_colors") {
            PageSectionTitle(if (isMiuix) "Miuix" else "Google Material 3", isMiuix)
        }
        item(key = "card_theme_main") {
            PageGroupCard(isMiuix) {
                if (isMiuix) {
                    PageToggleRow(
                        title = strings.gaussianBlurTitle,
                        summary = strings.gaussianBlurSub,
                        checked = themeConfig.blurEnabled,
                        onCheckedChange = { onThemeConfigChange(themeConfig.copy(blurEnabled = it)) },
                        isMiuix = true,
                        icon = AwaIcons.BlurOn,
                        position = ItemPosition.TOP
                    )

                    if (themeConfig.miuixVersion == MiuixVersion.OS4) {
                        PageToggleRow(
                            title = strings.liquidGlassTitle,
                            summary = strings.liquidGlassSub,
                            checked = themeConfig.liquidGlassEnabled,
                            onCheckedChange = { onThemeConfigChange(themeConfig.copy(liquidGlassEnabled = it)) },
                            isMiuix = true,
                            position = ItemPosition.MIDDLE
                        )
                    }
                }

                val modeOptions = remember(strings) { listOf(strings.colorSystem, strings.colorLight, strings.colorDark) }
                val modeIdx = ColorMode.entries.indexOf(themeConfig.colorMode).coerceAtLeast(0)
                PageDropdownRow(
                    title = strings.colorModeTitle,
                    options = modeOptions,
                    selectedIndex = modeIdx,
                    onSelect = { onThemeConfigChange(themeConfig.copy(colorMode = ColorMode.entries[it])) },
                    isMiuix = isMiuix,
                    icon = AwaIcons.DarkMode,
                    position = if (isMiuix) ItemPosition.MIDDLE else ItemPosition.TOP
                )

                PageToggleRow(
                    title = strings.pureBlackTitle,
                    summary = strings.pureBlackSub,
                    checked = themeConfig.pureBlack,
                    onCheckedChange = { onThemeConfigChange(themeConfig.copy(pureBlack = it)) },
                    isMiuix = isMiuix,
                    icon = AwaIcons.Contrast,
                    position = ItemPosition.MIDDLE
                )

                // Master switch: Custom Color (OFF = default colors; ON = smoothly animates open dynamic & custom color options!)
                PageToggleRow(
                    title = strings.customColorTitle,
                    summary = strings.customColorSub,
                    checked = themeConfig.useCustomColor,
                    onCheckedChange = { onThemeConfigChange(themeConfig.copy(useCustomColor = it)) },
                    isMiuix = isMiuix,
                    icon = AwaIcons.Palette,
                    position = if (themeConfig.useCustomColor) ItemPosition.MIDDLE else ItemPosition.BOTTOM
                )

                AnimatedVisibility(
                    visible = themeConfig.useCustomColor,
                    enter = expandVertically() + fadeIn(),
                    exit = shrinkVertically() + fadeOut()
                ) {
                    Column(verticalArrangement = Arrangement.spacedBy(if (isMiuix) 0.dp else 2.dp)) {
                        PageToggleRow(
                            title = strings.monetTitle,
                            summary = strings.monetSub,
                            checked = themeConfig.useMonet,
                            onCheckedChange = { onThemeConfigChange(themeConfig.copy(useMonet = it)) },
                            isMiuix = isMiuix,
                            icon = AwaIcons.WaterDrop,
                            position = ItemPosition.MIDDLE
                        )

                        // Miuix uses dropdown for Accent Color when Dynamic Color is OFF;
                        // Material 3 shows the 3-column Color Swatch Card Grid below!
                        if (isMiuix) {
                            AnimatedVisibility(
                                visible = !themeConfig.useMonet,
                                enter = expandVertically() + fadeIn(),
                                exit = shrinkVertically() + fadeOut()
                            ) {
                                val accentIdx = ThemeAccentColor.entries.indexOf(themeConfig.accentColor).coerceAtLeast(0)
                                PageDropdownRow(
                                    title = strings.accentColorTitle,
                                    options = accentLabels,
                                    selectedIndex = accentIdx,
                                    onSelect = { onThemeConfigChange(themeConfig.copy(accentColor = ThemeAccentColor.entries[it])) },
                                    isMiuix = true
                                )
                            }
                        }

                        val paletteNames = remember { ThemePaletteStyle.entries.map { it.name } }
                        val paletteIdx = ThemePaletteStyle.entries.indexOf(themeConfig.paletteStyle).coerceAtLeast(0)
                        PageDropdownRow(
                            title = strings.paletteStyleTitle,
                            options = paletteNames,
                            selectedIndex = paletteIdx,
                            onSelect = { onThemeConfigChange(themeConfig.copy(paletteStyle = ThemePaletteStyle.entries[it])) },
                            isMiuix = isMiuix,
                            icon = AwaIcons.Palette,
                            position = ItemPosition.MIDDLE
                        )

                        val specValues = remember { listOf(ThemeColorSpec.Spec2021, ThemeColorSpec.Spec2025) }
                        val specLabels = remember(strings) { listOf(strings.spec2021, strings.spec2025) }
                        val specIdx = specValues.indexOf(themeConfig.colorSpec).coerceAtLeast(0)
                        PageDropdownRow(
                            title = strings.colorSpecTitle,
                            summary = strings.colorSpecSub,
                            options = specLabels,
                            selectedIndex = specIdx,
                            onSelect = { onThemeConfigChange(themeConfig.copy(colorSpec = specValues[it])) },
                            isMiuix = isMiuix,
                            icon = AwaIcons.DesignServices,
                            position = ItemPosition.BOTTOM
                        )
                    }
                }
            }
        }

        // 3. Material 3 Color Swatch Card Grid (Image 3!) — animated when Custom Color ON & Dynamic Color OFF
        if (!isMiuix) {
            item(key = "md3_color_swatches") {
                AnimatedVisibility(
                    visible = themeConfig.useCustomColor && !themeConfig.useMonet,
                    enter = expandVertically() + fadeIn(),
                    exit = shrinkVertically() + fadeOut()
                ) {
                    Column {
                        PageSectionTitle(if (isZh) "主题颜色" else "Theme Color", isMiuix = false)
                        MaterialColorSwatchCard(
                            selected = themeConfig.accentColor,
                            labels = accentLabels,
                            onSelect = { onThemeConfigChange(themeConfig.copy(accentColor = it)) }
                        )
                    }
                }
            }
        }

        // 4. Display Scale & Predictive Back (Image 5!)
        item(key = "sec_interaction") {
            PageSectionTitle(if (isZh) "缩放与预测性返回" else "Scale & Predictive Back", isMiuix)
        }
        item(key = "card_interaction") {
            PageGroupCard(isMiuix) {
                ExpressiveRowContainer(isMiuix = isMiuix, position = ItemPosition.TOP) {
                    Column(modifier = Modifier.padding(horizontal = 16.dp, vertical = 12.dp)) {
                        val pct = (scaleDraft * 100f).roundToInt()
                        Row(
                            modifier = Modifier.fillMaxWidth(),
                            horizontalArrangement = Arrangement.SpaceBetween,
                            verticalAlignment = Alignment.CenterVertically
                        ) {
                            Row(
                                modifier = Modifier.weight(1f),
                                verticalAlignment = Alignment.CenterVertically,
                                horizontalArrangement = Arrangement.spacedBy(12.dp)
                            ) {
                                if (!isMiuix) {
                                    Icon(
                                        imageVector = AwaIcons.Tune,
                                        contentDescription = null,
                                        tint = MaterialTheme.colorScheme.onSurfaceVariant,
                                        modifier = Modifier.size(22.dp)
                                    )
                                }
                                Column {
                                    if (isMiuix) {
                                        MiuixText(strings.uiScaleTitle, style = MiuixTheme.textStyles.headline2, fontWeight = FontWeight.Medium)
                                        MiuixText(strings.uiScaleSub, style = MiuixTheme.textStyles.footnote1, color = MiuixTheme.colorScheme.onSurfaceVariantSummary)
                                    } else {
                                        M3Text(strings.uiScaleTitle, style = MaterialTheme.typography.bodyLarge, fontWeight = FontWeight.Medium)
                                        M3Text(strings.uiScaleSub, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                                    }
                                }
                            }
                            Box(
                                modifier = Modifier
                                    .squircleBackground(
                                        color = if (isMiuix) MiuixTheme.colorScheme.primary.copy(alpha = 0.14f)
                                        else MaterialTheme.colorScheme.primaryContainer,
                                        cornerRadius = 10.dp
                                    )
                                    .clickable {
                                        scaleDraft = 1.0f
                                        onThemeConfigChange(themeConfig.copy(uiScale = 1.0f))
                                    }
                                    .padding(horizontal = 10.dp, vertical = 4.dp)
                            ) {
                                MiuixText(
                                    text = "$pct%",
                                    style = MiuixTheme.textStyles.footnote1,
                                    color = if (isMiuix) MiuixTheme.colorScheme.primary else MaterialTheme.colorScheme.onPrimaryContainer,
                                    fontWeight = FontWeight.SemiBold
                                )
                            }
                        }
                        Spacer(Modifier.height(8.dp))
                        if (isMiuix) {
                            MiuixSlider(
                                value = scaleDraft,
                                onValueChange = { scaleDraft = (it * 20f).roundToInt() / 20f },
                                onValueChangeFinished = {
                                    val snapped = (scaleDraft * 20f).roundToInt() / 20f
                                    onThemeConfigChange(themeConfig.copy(uiScale = snapped.coerceIn(0.85f, 1.20f)))
                                },
                                valueRange = 0.85f..1.20f,
                                modifier = Modifier.fillMaxWidth()
                            )
                        } else {
                            M3Slider(
                                value = scaleDraft,
                                onValueChange = { scaleDraft = (it * 20f).roundToInt() / 20f },
                                onValueChangeFinished = {
                                    val snapped = (scaleDraft * 20f).roundToInt() / 20f
                                    onThemeConfigChange(themeConfig.copy(uiScale = snapped.coerceIn(0.85f, 1.20f)))
                                },
                                valueRange = 0.85f..1.20f,
                                modifier = Modifier.fillMaxWidth()
                            )
                        }
                    }
                }

                val pbOptions = remember(strings) {
                    listOf(strings.pbNone, strings.pbAosp, strings.pbMiuix, strings.pbScale, strings.pbClassic)
                }
                val pbIdx = PredictiveBackStyle.entries.indexOf(themeConfig.predictiveBackStyle).coerceAtLeast(0)
                PageDropdownRow(
                    title = strings.predictiveBackTitle,
                    summary = strings.predictiveBackSub,
                    options = pbOptions,
                    selectedIndex = pbIdx,
                    onSelect = { onThemeConfigChange(themeConfig.copy(predictiveBackStyle = PredictiveBackStyle.entries[it])) },
                    isMiuix = isMiuix,
                    icon = AwaIcons.Animation,
                    position = ItemPosition.MIDDLE
                )

                PageToggleRow(
                    title = strings.edgeSwipeBackTitle,
                    summary = strings.edgeSwipeBackSub,
                    checked = themeConfig.edgeSwipeBackEnabled,
                    onCheckedChange = { onThemeConfigChange(themeConfig.copy(edgeSwipeBackEnabled = it)) },
                    isMiuix = isMiuix,
                    icon = Icons.AutoMirrored.Filled.ArrowBack,
                    position = ItemPosition.BOTTOM
                )
            }
        }
    }
}

@Composable
private fun ExpressiveRadioStyleCard(
    title: String,
    subtitle: String,
    selected: Boolean,
    position: ItemPosition,
    onClick: () -> Unit,
) {
    val shape = expressiveItemShape(position)
    Surface(
        modifier = Modifier
            .fillMaxWidth()
            .clip(shape)
            .clickable(onClick = onClick),
        shape = shape,
        color = if (selected) MaterialTheme.colorScheme.primaryContainer
        else MaterialTheme.colorScheme.surfaceContainerLow
    ) {
        Row(
            modifier = Modifier
                .fillMaxWidth()
                .padding(horizontal = 18.dp, vertical = 15.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.SpaceBetween
        ) {
            Column(modifier = Modifier.weight(1f).padding(end = 12.dp)) {
                M3Text(
                    text = title,
                    style = MaterialTheme.typography.titleSmall,
                    fontWeight = FontWeight.SemiBold,
                    color = if (selected) MaterialTheme.colorScheme.onPrimaryContainer
                    else MaterialTheme.colorScheme.onSurface
                )
                Spacer(Modifier.height(2.dp))
                M3Text(
                    text = subtitle,
                    style = MaterialTheme.typography.bodySmall,
                    color = if (selected) MaterialTheme.colorScheme.onPrimaryContainer.copy(alpha = 0.80f)
                    else MaterialTheme.colorScheme.onSurfaceVariant
                )
            }
            RadioButton(selected = selected, onClick = null)
        }
    }
}

/**
 * Material 3 Expressive 3-column tonal color swatch card grid (InstallerX-Revived Image 3 style).
 */
@Composable
private fun MaterialColorSwatchCard(
    selected: ThemeAccentColor,
    labels: List<String>,
    onSelect: (ThemeAccentColor) -> Unit,
) {
    val themeConfig = LocalAwaThemeConfig.current
    val entries = ThemeAccentColor.entries
    Surface(
        modifier = Modifier
            .fillMaxWidth()
            .padding(horizontal = 12.dp)
            .padding(bottom = 12.dp),
        shape = RoundedCornerShape(24.dp),
        color = MaterialTheme.colorScheme.surfaceContainerLow
    ) {
        Column(
            modifier = Modifier
                .fillMaxWidth()
                .padding(horizontal = 12.dp, vertical = 18.dp),
            verticalArrangement = Arrangement.spacedBy(18.dp)
        ) {
            entries.chunked(3).forEachIndexed { rowIdx, rowItems ->
                Row(
                    modifier = Modifier.fillMaxWidth(),
                    horizontalArrangement = Arrangement.SpaceEvenly
                ) {
                    rowItems.forEachIndexed { colIdx, preset ->
                        val globalIdx = rowIdx * 3 + colIdx
                        val label = labels.getOrElse(globalIdx) { preset.name }
                        val isSelected = preset == selected
                        val swatchScheme = remember(preset, themeConfig.paletteStyle, themeConfig.colorSpec) {
                            buildMaterialDynamicScheme(
                                seedColor = preset.seedColor,
                                isDark = false,
                                paletteStyle = themeConfig.paletteStyle,
                                colorSpec = themeConfig.colorSpec
                            )
                        }
                        val tileBg = Color(swatchScheme.surfaceContainerHigh)
                        val topArc = Color(swatchScheme.primaryContainer)
                        val leftArc = Color(swatchScheme.tertiaryContainer)
                        val rightArc = Color(swatchScheme.secondaryContainer)
                        val coreDot = Color(swatchScheme.primary)
                        val coreOnColor = Color(swatchScheme.onPrimary)

                        Column(
                            horizontalAlignment = Alignment.CenterHorizontally,
                            modifier = Modifier
                                .weight(1f)
                                .clip(RoundedCornerShape(16.dp))
                                .clickable { onSelect(preset) }
                                .padding(vertical = 4.dp)
                        ) {
                            Box(
                                modifier = Modifier
                                    .size(62.dp)
                                    .clip(RoundedCornerShape(18.dp))
                                    .background(tileBg),
                                contentAlignment = Alignment.Center
                            ) {
                                Canvas(modifier = Modifier.size(44.dp)) {
                                    val arcSize = Size(size.width, size.height)
                                    drawArc(topArc, startAngle = 180f, sweepAngle = 180f, useCenter = true, size = arcSize)
                                    drawArc(leftArc, startAngle = 90f, sweepAngle = 90f, useCenter = true, size = arcSize)
                                    drawArc(rightArc, startAngle = 0f, sweepAngle = 90f, useCenter = true, size = arcSize)
                                    drawCircle(color = coreDot, radius = size.minDimension * 0.28f, center = Offset(size.width / 2f, size.height / 2f))
                                }
                                if (isSelected) {
                                    Icon(
                                        imageVector = Icons.Default.Check,
                                        contentDescription = null,
                                        tint = coreOnColor,
                                        modifier = Modifier.size(16.dp)
                                    )
                                }
                            }
                            Spacer(Modifier.height(6.dp))
                            M3Text(
                                text = label,
                                style = MaterialTheme.typography.labelMedium,
                                color = if (isSelected) MaterialTheme.colorScheme.primary else MaterialTheme.colorScheme.onSurface,
                                fontWeight = if (isSelected) FontWeight.SemiBold else FontWeight.Normal,
                                textAlign = TextAlign.Center
                            )
                        }
                    }
                }
            }
        }
    }
}

@Composable
fun ApiHelpPage(onBack: () -> Unit) {
    val strings = LocalAppStrings.current
    val themeConfig = LocalAwaThemeConfig.current
    val isMiuix = themeConfig.uiEngine == UiEngine.MIUIX
    val context = LocalContext.current

    val endpoints = remember {
        listOf(
            Triple("GET", "/video", "MJPEG video stream"),
            Triple("GET", "/features", "Query camera resolutions, zoom, exposure & stream protocol"),
            Triple("GET", "/settings", "Read active camera & encoding settings"),
            Triple("POST", "/settings", "Update camera & encoding settings with JSON body"),
            Triple("GET", "/control", "Apply query parameters (zoom, flash, focus_mode, exposure_index, fps)"),
            Triple("GET", "/audio", "Query microphone stream state"),
            Triple("POST", "/audio", "Toggle microphone audio enabled / muted state"),
            Triple("GET", "/stats", "Read live phone CPU, battery temperature, FPS & bitrate")
        )
    }

    AdaptiveSettingsScaffold(title = strings.apiDocsTitle, onBack = onBack) {
        item(key = "sec_ep") { PageSectionTitle(strings.availableEndpoints, isMiuix) }
        item(key = "card_ep") {
            PageGroupCard(isMiuix) {
                endpoints.forEachIndexed { idx, (method, path, desc) ->
                    val pos = when {
                        endpoints.size == 1 -> ItemPosition.SINGLE
                        idx == 0 -> ItemPosition.TOP
                        idx == endpoints.lastIndex -> ItemPosition.BOTTOM
                        else -> ItemPosition.MIDDLE
                    }
                    ExpressiveRowContainer(isMiuix = isMiuix, position = pos) {
                        Row(
                            modifier = Modifier
                                .fillMaxWidth()
                                .padding(horizontal = 16.dp, vertical = 12.dp),
                            verticalAlignment = Alignment.CenterVertically,
                            horizontalArrangement = Arrangement.spacedBy(10.dp)
                        ) {
                            Box(
                                modifier = Modifier
                                    .squircleBackground(
                                        color = if (method == "GET") Color(0xFF10B981).copy(alpha = 0.18f)
                                        else Color(0xFF3482FF).copy(alpha = 0.18f),
                                        cornerRadius = 6.dp
                                    )
                                    .padding(horizontal = 8.dp, vertical = 4.dp)
                            ) {
                                M3Text(
                                    text = method,
                                    color = if (method == "GET") Color(0xFF10B981) else Color(0xFF3482FF),
                                    fontWeight = FontWeight.Bold,
                                    fontSize = 11.sp,
                                    fontFamily = FontFamily.Monospace
                                )
                            }
                            Column(modifier = Modifier.weight(1f)) {
                                MiuixText(
                                    text = path,
                                    style = MiuixTheme.textStyles.body2,
                                    fontWeight = FontWeight.SemiBold,
                                    fontFamily = FontFamily.Monospace
                                )
                                MiuixText(
                                    text = desc,
                                    style = MiuixTheme.textStyles.footnote1,
                                    color = MiuixTheme.colorScheme.onSurfaceVariantSummary
                                )
                            }
                        }
                    }
                }
            }
        }

        item(key = "sec_links") { PageSectionTitle(strings.acknowledgments, isMiuix) }
        item(key = "card_links") {
            PageGroupCard(isMiuix) {
                PageArrowRow(
                    title = "GitHub · Android-Webcam-Project",
                    summary = "GPL-3.0",
                    onClick = { context.startActivity(Intent(Intent.ACTION_VIEW, "https://github.com/ShintoKosei/Android-Webcam-Project".toUri())) },
                    isMiuix = isMiuix,
                    icon = AwaIcons.Help,
                    position = ItemPosition.TOP
                )
                PageArrowRow(
                    title = "softcam driver by tshino",
                    summary = "Windows virtual camera driver",
                    onClick = { context.startActivity(Intent(Intent.ACTION_VIEW, "https://github.com/tshino/softcam".toUri())) },
                    isMiuix = isMiuix,
                    icon = AwaIcons.Help,
                    position = ItemPosition.MIDDLE
                )
                PageArrowRow(
                    title = "RootEncoder & RTSP-Server",
                    summary = "by pedroSG94",
                    onClick = { context.startActivity(Intent(Intent.ACTION_VIEW, "https://github.com/pedroSG94".toUri())) },
                    isMiuix = isMiuix,
                    icon = AwaIcons.Help,
                    position = ItemPosition.BOTTOM
                )
            }
        }
    }
}

@Composable
internal fun PageSectionTitle(text: String, isMiuix: Boolean) {
    if (isMiuix) {
        SmallTitle(text = text)
    } else {
        M3Text(
            text = text,
            style = MaterialTheme.typography.labelLarge,
            color = MaterialTheme.colorScheme.primary,
            fontWeight = FontWeight.SemiBold,
            modifier = Modifier.padding(start = 24.dp, end = 24.dp, top = 14.dp, bottom = 6.dp)
        )
    }
}

@Composable
internal fun PageGroupCard(
    isMiuix: Boolean,
    content: @Composable () -> Unit
) {
    if (isMiuix) {
        Card(
            modifier = Modifier
                .fillMaxWidth()
                .padding(horizontal = 12.dp)
                .padding(bottom = 12.dp)
        ) {
            content()
        }
    } else {
        Column(
            modifier = Modifier
                .fillMaxWidth()
                .padding(horizontal = 12.dp)
                .padding(bottom = 12.dp),
            verticalArrangement = Arrangement.spacedBy(2.dp)
        ) {
            content()
        }
    }
}

@Composable
internal fun ExpressiveRowContainer(
    isMiuix: Boolean,
    position: ItemPosition,
    enabled: Boolean = true,
    onClick: (() -> Unit)? = null,
    modifier: Modifier = Modifier,
    content: @Composable () -> Unit
) {
    if (isMiuix) {
        content()
    } else {
        val shape = expressiveItemShape(position)
        Surface(
            modifier = modifier
                .fillMaxWidth()
                .clip(shape)
                .then(if (onClick != null) Modifier.clickable(enabled = enabled, onClick = onClick) else Modifier),
            shape = shape,
            color = MaterialTheme.colorScheme.surfaceContainerLow
        ) {
            content()
        }
    }
}

@Composable
internal fun PageToggleRow(
    title: String,
    summary: String,
    checked: Boolean,
    onCheckedChange: (Boolean) -> Unit,
    isMiuix: Boolean,
    enabled: Boolean = true,
    icon: ImageVector? = null,
    position: ItemPosition = ItemPosition.MIDDLE,
) {
    if (isMiuix) {
        SwitchPreference(
            checked = checked,
            onCheckedChange = onCheckedChange,
            title = title,
            summary = summary,
            enabled = enabled
        )
    } else {
        ExpressiveRowContainer(
            isMiuix = false,
            position = position,
            enabled = enabled,
            onClick = { if (enabled) onCheckedChange(!checked) }
        ) {
            Row(
                modifier = Modifier
                    .fillMaxWidth()
                    .alpha(if (enabled) 1f else 0.62f)
                    .padding(horizontal = 16.dp, vertical = 14.dp),
                horizontalArrangement = Arrangement.spacedBy(14.dp),
                verticalAlignment = Alignment.CenterVertically
            ) {
                if (icon != null) {
                    Icon(
                        imageVector = icon,
                        contentDescription = null,
                        tint = MaterialTheme.colorScheme.onSurfaceVariant,
                        modifier = Modifier.size(22.dp)
                    )
                }
                Column(modifier = Modifier.weight(1f)) {
                    M3Text(title, style = MaterialTheme.typography.bodyLarge, fontWeight = FontWeight.Medium)
                    M3Text(summary, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                }
                // InstallerX-Revived MD3 Switch: ✓ when ON, × when OFF; grayed ON when disabled
                M3Switch(
                    checked = checked,
                    enabled = enabled,
                    onCheckedChange = onCheckedChange,
                    thumbContent = {
                        Icon(
                            imageVector = if (checked) Icons.Default.Check else AwaIcons.Close,
                            contentDescription = null,
                            modifier = Modifier.size(M3SwitchDefaults.IconSize)
                        )
                    }
                )
            }
        }
    }
}

@Composable
internal fun PageDropdownRow(
    title: String,
    summary: String? = null,
    options: List<String>,
    selectedIndex: Int,
    onSelect: (Int) -> Unit,
    isMiuix: Boolean,
    enabled: Boolean = true,
    disabledIndices: Set<Int> = emptySet(),
    icon: ImageVector? = null,
    position: ItemPosition = ItemPosition.MIDDLE,
) {
    if (options.isEmpty()) return
    val safeIdx = selectedIndex.coerceIn(0, options.lastIndex)
    val themeConfig = LocalAwaThemeConfig.current

    if (isMiuix) {
        if (disabledIndices.isNotEmpty()) {
            // Native Miuix OverlayDropdownPreference with DropdownEntry/DropdownItem(enabled = ...)
            // preserves 100% identical row chrome (trailing chevron, typography, spacing) while graying out disabled items.
            val entry = remember(options, safeIdx, disabledIndices, enabled) {
                DropdownEntry(
                    items = options.mapIndexed { idx, label ->
                        val itemEnabled = idx !in disabledIndices
                        DropdownItem(
                            text = label,
                            enabled = itemEnabled,
                            selected = idx == safeIdx,
                            onClick = { if (enabled && itemEnabled) onSelect(idx) }
                        )
                    }
                )
            }
            OverlayDropdownPreference(
                entry = entry,
                title = title,
                summary = summary,
                enabled = enabled
            )
        } else {
            val backdrop = LocalSettingsBackdrop.current
            val useOs4GlassDropdown = themeConfig.miuixVersion == MiuixVersion.OS4 && themeConfig.effectiveLiquidGlass && backdrop != null
            if (useOs4GlassDropdown) {
                GlassDropdownPreference(
                    items = options,
                    selectedIndex = safeIdx,
                    title = title,
                    summary = summary,
                    enabled = enabled,
                    backdrop = backdrop,
                    onSelectedIndexChange = { if (enabled) onSelect(it) }
                )
            } else {
                OverlayDropdownPreference(
                    items = options,
                    selectedIndex = safeIdx,
                    title = title,
                    summary = summary,
                    enabled = enabled,
                    onSelectedIndexChange = { if (enabled) onSelect(it) }
                )
            }
        }
    } else {
        var expanded by remember { mutableStateOf(false) }
        var rowSize by remember { mutableStateOf(IntSize.Zero) }
        var tapPosition by remember { mutableStateOf(Offset.Zero) }
        val density = LocalDensity.current

        Box(
            modifier = Modifier
                .fillMaxWidth()
                .onSizeChanged { rowSize = it }
                .pointerInput(Unit) {
                    awaitEachGesture {
                        val down = awaitFirstDown(requireUnconsumed = false)
                        tapPosition = down.position
                    }
                }
        ) {
            ExpressiveRowContainer(
                isMiuix = false,
                position = position,
                enabled = enabled,
                onClick = { if (enabled) expanded = true }
            ) {
                Row(
                    modifier = Modifier
                        .fillMaxWidth()
                        .alpha(if (enabled) 1f else 0.55f)
                        .padding(horizontal = 16.dp, vertical = 15.dp),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(14.dp)
                ) {
                    if (icon != null) {
                        Icon(
                            imageVector = icon,
                            contentDescription = null,
                            tint = MaterialTheme.colorScheme.onSurfaceVariant,
                            modifier = Modifier.size(22.dp)
                        )
                    }
                    Column(modifier = Modifier.weight(1f)) {
                        M3Text(title, style = MaterialTheme.typography.bodyLarge, fontWeight = FontWeight.Medium)
                        M3Text(
                            text = summary ?: options[safeIdx],
                            style = MaterialTheme.typography.bodySmall,
                            color = MaterialTheme.colorScheme.onSurfaceVariant
                        )
                    }
                    if (summary != null) {
                        M3Text(
                            text = options[safeIdx],
                            style = MaterialTheme.typography.labelLarge,
                            color = MaterialTheme.colorScheme.primary
                        )
                    }
                }
            }

            val popupOffset = remember(tapPosition, rowSize, density) {
                with(density) {
                    val maxX = (rowSize.width.toDp() - 180.dp).coerceAtLeast(12.dp)
                    val targetX = (tapPosition.x.toDp() - 48.dp).coerceIn(12.dp, maxX)
                    val targetY = (tapPosition.y.toDp() - rowSize.height.toDp()).coerceIn(-rowSize.height.toDp(), 0.dp)
                    DpOffset(x = targetX, y = targetY)
                }
            }

            DropdownMenu(
                expanded = expanded && enabled,
                onDismissRequest = { expanded = false },
                offset = popupOffset,
                shape = RoundedCornerShape(18.dp),
                containerColor = MaterialTheme.colorScheme.surfaceContainerHigh
            ) {
                options.forEachIndexed { idx, label ->
                    val isSelected = idx == safeIdx
                    val itemDisabled = idx in disabledIndices
                    Box(
                        modifier = Modifier
                            .padding(horizontal = 6.dp, vertical = 2.dp)
                            .clip(RoundedCornerShape(12.dp))
                            .background(
                                if (isSelected && !itemDisabled) MaterialTheme.colorScheme.secondaryContainer
                                else Color.Transparent
                            )
                    ) {
                        DropdownMenuItem(
                            enabled = !itemDisabled,
                            text = {
                                M3Text(
                                    text = label,
                                    fontWeight = if (isSelected) FontWeight.SemiBold else FontWeight.Normal,
                                    color = when {
                                        itemDisabled -> MaterialTheme.colorScheme.onSurface.copy(alpha = 0.38f)
                                        isSelected -> MaterialTheme.colorScheme.onSecondaryContainer
                                        else -> MaterialTheme.colorScheme.onSurface
                                    }
                                )
                            },
                            leadingIcon = if (isSelected) {
                                {
                                    Icon(
                                        imageVector = Icons.Default.Check,
                                        contentDescription = null,
                                        tint = MaterialTheme.colorScheme.onSecondaryContainer,
                                        modifier = Modifier.size(18.dp)
                                    )
                                }
                            } else null,
                            onClick = {
                                if (!itemDisabled) {
                                    onSelect(idx)
                                    expanded = false
                                }
                            }
                        )
                    }
                }
            }
        }
    }
}

@Composable
internal fun PageArrowRow(
    title: String,
    summary: String? = null,
    onClick: () -> Unit,
    isMiuix: Boolean,
    enabled: Boolean = true,
    icon: ImageVector? = null,
    position: ItemPosition = ItemPosition.MIDDLE,
) {
    if (isMiuix) {
        ArrowPreference(title = title, summary = summary, enabled = enabled, onClick = onClick)
    } else {
        ExpressiveRowContainer(
            isMiuix = false,
            position = position,
            enabled = enabled,
            onClick = onClick
        ) {
            Row(
                modifier = Modifier
                    .fillMaxWidth()
                    .alpha(if (enabled) 1f else 0.55f)
                    .padding(horizontal = 16.dp, vertical = 15.dp),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(14.dp)
            ) {
                if (icon != null) {
                    Icon(
                        imageVector = icon,
                        contentDescription = null,
                        tint = MaterialTheme.colorScheme.onSurfaceVariant,
                        modifier = Modifier.size(22.dp)
                    )
                }
                Column(modifier = Modifier.weight(1f)) {
                    M3Text(title, style = MaterialTheme.typography.bodyLarge, fontWeight = FontWeight.Medium)
                    if (summary != null) {
                        M3Text(summary, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                    }
                }
                Icon(
                    imageVector = AwaIcons.ChevronRight,
                    contentDescription = null,
                    tint = MaterialTheme.colorScheme.onSurfaceVariant,
                    modifier = Modifier.size(20.dp)
                )
            }
        }
    }
}
