package nl.awa.cast

import android.Manifest
import android.app.Activity
import android.content.Context
import android.content.pm.PackageManager
import android.content.res.Configuration
import android.media.projection.MediaProjectionManager
import android.os.Build
import android.os.Bundle
import android.util.Log
import android.view.HapticFeedbackConstants
import android.view.WindowManager
import android.widget.Toast
import androidx.activity.ComponentActivity
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.activity.result.contract.ActivityResultContracts
import androidx.activity.viewModels
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.animateColorAsState
import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.FastOutSlowInEasing
import androidx.compose.animation.core.Spring
import androidx.compose.animation.core.animateDpAsState
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.spring
import androidx.compose.animation.core.tween
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.slideInHorizontally
import androidx.compose.animation.slideInVertically
import androidx.compose.animation.slideOutHorizontally
import androidx.compose.animation.slideOutVertically
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.detectDragGesturesAfterLongPress
import androidx.compose.foundation.gestures.detectHorizontalDragGestures
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.gestures.detectTransformGestures
import androidx.compose.foundation.gestures.detectVerticalDragGestures
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.WindowInsetsSides
import androidx.compose.foundation.layout.displayCutout
import androidx.compose.foundation.layout.displayCutoutPadding
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.navigationBars
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.only
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBars
import androidx.compose.foundation.layout.union
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.Dp
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Settings
import androidx.compose.material3.Button
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Slider
import androidx.compose.material3.SliderDefaults
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.State
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.runtime.withFrameNanos
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.draw.drawWithContent
import androidx.compose.ui.draw.rotate
import androidx.compose.ui.draw.scale
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.BlendMode
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.CompositingStrategy
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.compositeOver
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.input.pointer.util.VelocityTracker
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.layout.positionInParent
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalInspectionMode
import androidx.compose.ui.platform.LocalLayoutDirection
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.LayoutDirection
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import kotlin.math.PI
import kotlin.math.cos
import kotlin.math.sin
import androidx.core.content.ContextCompat
import androidx.core.view.WindowCompat
import androidx.core.view.WindowInsetsCompat
import androidx.core.view.WindowInsetsControllerCompat
import androidx.lifecycle.viewmodel.compose.viewModel
import nl.awa.cast.stream.RootEncoderConfigMapper
import nl.awa.cast.stream.ScreenAudioSource
import nl.awa.cast.stream.StreamConfig
import nl.awa.cast.stream.StreamEngineState
import nl.awa.cast.stream.StreamSource
import nl.awa.cast.stream.StreamStats
import nl.awa.cast.ui.components.AwaIcons
import nl.awa.cast.ui.components.Preview
import nl.awa.cast.ui.navigation.AwaRoute
import nl.awa.cast.ui.navigation.awaNavTransition
import nl.awa.cast.ui.navigation.rememberDeviceCornerRadius
import nl.awa.cast.ui.screens.ApiHelpPage
import nl.awa.cast.ui.screens.AppearancePage
import nl.awa.cast.ui.screens.SettingsPage
import nl.awa.cast.ui.theme.AWATheme
import nl.awa.cast.ui.theme.AwaThemeConfig
import nl.awa.cast.ui.theme.LocalAppStrings
import nl.awa.cast.ui.theme.LocalAwaThemeConfig
import nl.awa.cast.ui.theme.PredictiveBackStyle
import nl.awa.cast.ui.theme.UiEngine
import nl.awa.cast.ui.theme.readAwaThemeConfig
import nl.awa.cast.ui.theme.writeAwaThemeConfig
import nl.awa.cast.viewModel.CameraViewModel
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import top.yukonga.miuix.kmp.basic.Text as MiuixText
import top.yukonga.miuix.kmp.blur.BlendColorEntry
import top.yukonga.miuix.kmp.blur.BlurColors
import top.yukonga.miuix.kmp.blur.LayerBackdrop
import top.yukonga.miuix.kmp.blur.layerBackdrop
import top.yukonga.miuix.kmp.blur.rememberLayerBackdrop
import top.yukonga.miuix.kmp.blur.textureBlur
import top.yukonga.miuix.kmp.nav.core.NavCornerClipMode
import top.yukonga.miuix.kmp.nav.core.NavDisplay
import top.yukonga.miuix.kmp.nav.core.NavDisplayEffects
import top.yukonga.miuix.kmp.nav.core.rememberNavBackStack
import top.yukonga.miuix.kmp.nav.transition.NavSwipeDirection
import top.yukonga.miuix.kmp.theme.MiuixTheme
import java.net.Inet4Address
import java.net.NetworkInterface
import kotlin.math.abs
import kotlin.math.exp
import kotlin.math.ln
import kotlin.math.roundToInt

private val AccentEmerald = Color(0xFF10B981)
private val AccentRed = Color(0xFFFF3B30)
private val CameraGold = Color(0xFFFFD60A)
private val CameraTopSheetBg = Color(0xEB101114)
private val CameraBorderStroke = Color.White.copy(alpha = 0.14f)

class MainActivity : ComponentActivity() {
    private val camView: CameraViewModel by viewModels()
    private var debugAutomation: nl.awa.cast.debug.DebugStreamAutomation? = null

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        window.addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
        WindowCompat.setDecorFitsSystemWindows(window, false)
        enableEdgeToEdge()

        if (BuildConfig.DEBUG) {
            debugAutomation = nl.awa.cast.debug.DebugStreamAutomation(this, camView).also {
                it.register()
            }
        }

        setContent {
            var themeConfig by remember { mutableStateOf(readAwaThemeConfig(this)) }
            AWATheme(config = themeConfig) {
                CameraScreen(
                    camView = camView,
                    onThemeConfigChange = { updated ->
                        themeConfig = updated
                        writeAwaThemeConfig(this, updated)
                    }
                )
            }
        }
    }

    override fun onConfigurationChanged(newConfig: Configuration) {
        super.onConfigurationChanged(newConfig)
        window.decorView.post {
            camView.onDisplayRotationChanged()
        }
    }

    override fun onStart() {
        super.onStart()
        camView.setAppForeground(true)
    }

    override fun onStop() {
        super.onStop()
        camView.setAppForeground(false)
    }

    override fun onDestroy() {
        debugAutomation?.unregister()
        debugAutomation = null
        super.onDestroy()
    }
}

@Composable
fun CameraScreen(
    camView: CameraViewModel = viewModel(),
    onThemeConfigChange: (AwaThemeConfig) -> Unit = {}
) {
    val strings = LocalAppStrings.current
    val themeConfig = LocalAwaThemeConfig.current
    val hasPermission by checkPermissions(*requiredPermissions())

    if (!hasPermission) {
        val launcher = rememberLauncherForActivityResult(
            ActivityResultContracts.RequestMultiplePermissions()
        ) { }
        Box(
            Modifier
                .fillMaxSize()
                .background(MiuixTheme.colorScheme.background),
            contentAlignment = Alignment.Center
        ) {
            Column(
                horizontalAlignment = Alignment.CenterHorizontally,
                modifier = Modifier.padding(24.dp)
            ) {
                Icon(
                    AwaIcons.Videocam,
                    contentDescription = null,
                    tint = MiuixTheme.colorScheme.primary,
                    modifier = Modifier.size(52.dp)
                )
                Spacer(Modifier.height(14.dp))
                MiuixText(
                    text = strings.permissionPrompt,
                    style = MiuixTheme.textStyles.body1,
                    fontWeight = FontWeight.Medium
                )
                Spacer(Modifier.height(16.dp))
                Button(onClick = { launcher.launch(requiredPermissions()) }) {
                    Text(strings.grantPermission)
                }
            }
        }
        return
    }

    val context = LocalContext.current
    val configuration = LocalConfiguration.current
    val view = LocalView.current
    LaunchedEffect(Unit) {
        camView.initialize(context)
    }
    LaunchedEffect(configuration.orientation) {
        camView.onDisplayRotationChanged()
    }

    val backStack = rememberNavBackStack<AwaRoute>(AwaRoute.Camera)
    val onCameraHome = backStack.lastOrNull() == AwaRoute.Camera
    // Hide status bar on Camera Home (both Portrait & Landscape); show status bar in Settings & subpages!
    LaunchedEffect(onCameraHome, configuration.orientation) {
        val window = (context as? Activity)?.window ?: return@LaunchedEffect
        val controller = WindowInsetsControllerCompat(window, view)
        controller.systemBarsBehavior = WindowInsetsControllerCompat.BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE
        if (onCameraHome) {
            controller.hide(WindowInsetsCompat.Type.statusBars())
        } else {
            controller.show(WindowInsetsCompat.Type.statusBars())
        }
    }
    val pushRoute: (AwaRoute) -> Unit = { route ->
        if (backStack.lastOrNull() != route) backStack.add(route)
    }
    val popRoute: () -> Unit = {
        if (backStack.size > 1) backStack.removeLastOrNull()
    }
    val layoutDirection = LocalLayoutDirection.current
    val swipeDir = if (themeConfig.edgeSwipeBackEnabled) {
        if (layoutDirection == LayoutDirection.Rtl) NavSwipeDirection.RightToLeft else NavSwipeDirection.LeftToRight
    } else {
        NavSwipeDirection.None
    }
    val navCornerRadius = rememberDeviceCornerRadius(defaultRadius = 32.dp)
    val roundAllCorners = themeConfig.predictiveBackStyle == PredictiveBackStyle.AOSP ||
        themeConfig.predictiveBackStyle == PredictiveBackStyle.SCALE ||
        themeConfig.predictiveBackStyle == PredictiveBackStyle.CLASSIC
    val navBackdropColor = if (themeConfig.uiEngine == UiEngine.MIUIX) {
        MiuixTheme.colorScheme.surface
    } else {
        MaterialTheme.colorScheme.surfaceContainer
    }
    val navEffects = remember(navCornerRadius, roundAllCorners, navBackdropColor) {
        NavDisplayEffects(
            enableCornerClip = true,
            cornerClipRadius = if (roundAllCorners && navCornerRadius <= 0.dp) 32.dp else navCornerRadius,
            cornerClipMode = if (roundAllCorners) NavCornerClipMode.All else NavCornerClipMode.Leading,
            dimAmount = 0.5f,
            backdropColor = navBackdropColor,
            blockInputDuringTransition = false
        )
    }
    val activeTransition = remember(themeConfig.predictiveBackStyle) {
        awaNavTransition(themeConfig.predictiveBackStyle)
    }

    NavDisplay(
        backStack = backStack,
        modifier = Modifier.fillMaxSize(),
        transition = activeTransition,
        effects = navEffects,
        onBack = popRoute
    ) {
        entry<AwaRoute.Camera> {
            CameraHomeStage(
                camView = camView,
                onOpenSettings = { pushRoute(AwaRoute.Settings) }
            )
        }
        entry<AwaRoute.Settings>(swipeDismiss = swipeDir) {
            SettingsPage(
                camView = camView,
                onThemeConfigChange = onThemeConfigChange,
                onBack = popRoute,
                onOpenAppearance = { pushRoute(AwaRoute.Appearance) },
                onOpenApiHelp = { pushRoute(AwaRoute.ApiHelp) }
            )
        }
        entry<AwaRoute.Appearance>(swipeDismiss = swipeDir) {
            AppearancePage(
                onThemeConfigChange = onThemeConfigChange,
                onBack = popRoute
            )
        }
        entry<AwaRoute.ApiHelp>(swipeDismiss = swipeDir) {
            ApiHelpPage(onBack = popRoute)
        }
    }
}

@Composable
private fun CameraHomeStage(
    camView: CameraViewModel,
    onOpenSettings: () -> Unit,
) {
    val isServerRunning by camView.isServerRunning
    val isPreviewActive by camView.isPreviewActive
    val isCameraActive by camView.isCameraActive
    val liveFps by camView.liveFps
    val activeClientCount by camView.activeClientCount
    val showLocalPreview by camView.showLocalPreview
    val streamMode by camView.streamMode
    val streamConfig by camView.streamConfig
    val streamStats by camView.streamStats
    val streamEngineState by camView.streamEngineState
    val activeScreenSize by camView.activeScreenSize
    val previewAspectRatio by camView.previewAspectRatio
    val audioEnabled by camView.audioEnabled
    val audioMuted by camView.audioMuted
    val settings by camView.settings
    val isScreenMode = streamConfig.source == StreamSource.SCREEN

    val context = LocalContext.current
    val configuration = LocalConfiguration.current
    val isLandscape = configuration.orientation == Configuration.ORIENTATION_LANDSCAPE
    val themeConfig = LocalAwaThemeConfig.current
    val strings = LocalAppStrings.current
    val isMiuix = themeConfig.uiEngine == UiEngine.MIUIX

    // Authentic Xiaomi HyperOS Camera Top-Down Control Panel
    var showTopControlSheet by remember { mutableStateOf(false) }
    var focusPoint by remember { mutableStateOf<Offset?>(null) }
    var focusTick by remember { mutableLongStateOf(0L) }
    var viewportSize by remember { mutableStateOf(IntSize.Zero) }
    var zoomWheelExpanded by remember { mutableStateOf(false) }
    var zoomWheelTick by remember { mutableLongStateOf(0L) }
    var ipAddress by remember { mutableStateOf(getLocalIpAddress() ?: "USB / Local") }
    var isScreenBlanked by remember { mutableStateOf(false) }

    LaunchedEffect(isServerRunning) {
        while (true) {
            ipAddress = getLocalIpAddress() ?: "USB / Local"
            delay(4_000L)
        }
    }

    LaunchedEffect(focusTick) {
        if (focusPoint != null) {
            delay(2_600L)
            focusPoint = null
        }
    }

    LaunchedEffect(zoomWheelTick, zoomWheelExpanded) {
        if (zoomWheelExpanded) {
            delay(1_500L)
            zoomWheelExpanded = false
        }
    }

    LaunchedEffect(isScreenBlanked) {
        (context as? Activity)?.window?.let { win ->
            win.attributes = win.attributes.apply {
                screenBrightness = if (isScreenBlanked) {
                    0.0f
                } else {
                    WindowManager.LayoutParams.BRIGHTNESS_OVERRIDE_NONE
                }
            }
        }
    }

    val isRtsp = streamMode == CameraViewModel.StreamMode.H264_RTSP
    val activePort = streamConfig.activeServerPort
    val port = activePort ?: streamConfig.httpPort
    val isClientStreaming = isPreviewActive || activeClientCount > 0
    // Localized HyperOS backdrop blur ONLY for the top control sheet (M3E stays solid opaque!)
    val useSheetBackdropBlur = isMiuix && themeConfig.effectiveBlur
    val cameraBackdrop = rememberLayerBackdrop(backgroundColor = Color.Black)

    val screenCaptureLauncher = rememberLauncherForActivityResult(
        ActivityResultContracts.StartActivityForResult()
    ) { result ->
        val data = result.data
        if (result.resultCode == Activity.RESULT_OK && data != null) {
            camView.startScreenMirroring(result.resultCode, data)
        } else {
            Toast.makeText(context, strings.screenPermissionDenied, Toast.LENGTH_SHORT).show()
        }
    }

    val launchScreenMirroringConsent = {
        val mgr = context.getSystemService(Context.MEDIA_PROJECTION_SERVICE) as? MediaProjectionManager
        if (mgr != null) {
            screenCaptureLauncher.launch(mgr.createScreenCaptureIntent())
        }
    }

    val canToggleAudio = if (isScreenMode) {
        streamConfig.screenAudioSource != ScreenAudioSource.NONE
    } else {
        audioEnabled && isRtsp
    }
    val displayResText = if (isScreenMode) {
        activeScreenSize?.let { "${it.width}×${it.height}" }
            ?: streamConfig.screenResolutionKey.replace("x", "×")
    } else {
        settings.activeSize?.let { "${it.width}×${it.height}" }
            ?: settings.resolution.key.replace("x", "×")
    }
    val displayFpsText = if (isScreenMode) {
        when {
            streamConfig.screenTargetFps > 0 -> "${streamConfig.screenTargetFps}Hz"
            liveFps > 0 -> "$liveFps"
            else -> "60Hz"
        }
    } else {
        when {
            settings.targetFps > 0 -> "${settings.targetFps}"
            liveFps > 0 -> "$liveFps"
            else -> "30"
        }
    }
    val showTelemetryHud = isServerRunning &&
        (isClientStreaming || isCameraActive || streamEngineState == StreamEngineState.STREAMING)
    val onShutterClick = {
        if (isScreenMode) {
            if (isServerRunning) {
                camView.stopScreenMirroring()
            } else {
                launchScreenMirroringConsent()
            }
        } else {
            camView.toggleServer()
        }
    }

    BoxWithConstraints(
        modifier = Modifier
            .fillMaxSize()
            .background(Color.Black)
    ) {
        val isLandscapeLayout = maxWidth > maxHeight

        // Immediately clear stale orientation-bound overlays on rotation (prevents reticle/wheel/sheet drift)
        LaunchedEffect(isLandscapeLayout) {
            focusPoint = null
            zoomWheelExpanded = false
            showTopControlSheet = false
            viewportSize = IntSize.Zero
        }

        // key(isLandscapeLayout) isolates animateDpAsState so rotation snaps instantly with 0 tween drift
        key(isLandscapeLayout) {
        if (isLandscapeLayout) {
            LandscapeCameraLayout(
                camView = camView,
                isServerRunning = isServerRunning,
                isClientStreaming = isClientStreaming,
                isCameraActive = isCameraActive,
                showLocalPreview = showLocalPreview,
                isScreenMode = isScreenMode,
                isRtsp = isRtsp,
                isMiuix = isMiuix,
                canToggleAudio = canToggleAudio,
                audioMuted = audioMuted,
                settings = settings,
                streamConfig = streamConfig,
                streamStats = streamStats,
                streamEngineState = streamEngineState,
                activeScreenSize = activeScreenSize,
                previewAspectRatio = previewAspectRatio,
                liveFps = liveFps,
                ipAddress = ipAddress,
                port = port,
                activePort = activePort,
                displayResText = displayResText,
                displayFpsText = displayFpsText,
                showTelemetryHud = showTelemetryHud,
                showTopControlSheet = showTopControlSheet,
                useSheetBackdropBlur = useSheetBackdropBlur,
                cameraBackdrop = cameraBackdrop,
                focusPoint = focusPoint,
                focusTick = focusTick,
                viewportSize = viewportSize,
                zoomWheelExpanded = zoomWheelExpanded,
                onViewportSizeChanged = { viewportSize = it },
                onTapStage = { offset, size ->
                    if (showTopControlSheet) {
                        showTopControlSheet = false
                    } else {
                        focusPoint = offset
                        focusTick = System.nanoTime()
                        camView.notifyScreenTapped()
                        camView.tapToFocus(
                            x = offset.x,
                            y = offset.y,
                            width = size.width.toFloat(),
                            height = size.height.toFloat()
                        )
                    }
                },
                onPinchZoom = { zoomChange ->
                    camView.pinchZoom(zoomChange)
                    zoomWheelExpanded = true
                    zoomWheelTick = System.nanoTime()
                },
                onExposureChange = { newEv ->
                    focusTick = System.nanoTime()
                    camView.setExposure(newEv)
                },
                onZoomExpandChanged = { expand ->
                    zoomWheelExpanded = expand
                    if (expand) zoomWheelTick = System.nanoTime()
                },
                onZoomChange = { newZoom ->
                    camView.setZoom(newZoom)
                    zoomWheelTick = System.nanoTime()
                },
                onOpenSettings = onOpenSettings,
                onToggleTopSheet = { showTopControlSheet = !showTopControlSheet },
                onDimScreen = { isScreenBlanked = true },
                onSelectSource = { target ->
                    showTopControlSheet = false
                    camView.setStreamSource(target)
                },
                onShutterClick = onShutterClick,
            )
        } else {
            PortraitCameraLayout(
                camView = camView,
                isServerRunning = isServerRunning,
                isClientStreaming = isClientStreaming,
                isCameraActive = isCameraActive,
                showLocalPreview = showLocalPreview,
                isScreenMode = isScreenMode,
                isRtsp = isRtsp,
                isMiuix = isMiuix,
                canToggleAudio = canToggleAudio,
                audioMuted = audioMuted,
                settings = settings,
                streamConfig = streamConfig,
                streamStats = streamStats,
                streamEngineState = streamEngineState,
                activeScreenSize = activeScreenSize,
                previewAspectRatio = previewAspectRatio,
                liveFps = liveFps,
                ipAddress = ipAddress,
                port = port,
                activePort = activePort,
                displayResText = displayResText,
                displayFpsText = displayFpsText,
                showTelemetryHud = showTelemetryHud,
                showTopControlSheet = showTopControlSheet,
                useSheetBackdropBlur = useSheetBackdropBlur,
                cameraBackdrop = cameraBackdrop,
                focusPoint = focusPoint,
                focusTick = focusTick,
                viewportSize = viewportSize,
                zoomWheelExpanded = zoomWheelExpanded,
                onViewportSizeChanged = { viewportSize = it },
                onTapStage = { offset, size ->
                    if (showTopControlSheet) {
                        showTopControlSheet = false
                    } else {
                        focusPoint = offset
                        focusTick = System.nanoTime()
                        camView.notifyScreenTapped()
                        camView.tapToFocus(
                            x = offset.x,
                            y = offset.y,
                            width = size.width.toFloat(),
                            height = size.height.toFloat()
                        )
                    }
                },
                onPinchZoom = { zoomChange ->
                    camView.pinchZoom(zoomChange)
                    zoomWheelExpanded = true
                    zoomWheelTick = System.nanoTime()
                },
                onExposureChange = { newEv ->
                    focusTick = System.nanoTime()
                    camView.setExposure(newEv)
                },
                onZoomExpandChanged = { expand ->
                    zoomWheelExpanded = expand
                    if (expand) zoomWheelTick = System.nanoTime()
                },
                onZoomChange = { newZoom ->
                    camView.setZoom(newZoom)
                    zoomWheelTick = System.nanoTime()
                },
                onOpenSettings = onOpenSettings,
                onToggleTopSheet = { showTopControlSheet = !showTopControlSheet },
                onDimScreen = { isScreenBlanked = true },
                onSelectSource = { target ->
                    showTopControlSheet = false
                    camView.setStreamSource(target)
                },
                onShutterClick = onShutterClick,
            )
        }
        }

        // 4. Authentic Xiaomi HyperOS Camera Top-Down Control Sheet
        AnimatedVisibility(
            visible = showTopControlSheet,
            enter = fadeIn(),
            exit = fadeOut()
        ) {
            Box(
                modifier = Modifier
                    .fillMaxSize()
                    .background(Color.Black.copy(alpha = 0.48f))
                    .clickable { showTopControlSheet = false }
            )
        }
        AnimatedVisibility(
            visible = showTopControlSheet,
            enter = slideInVertically(initialOffsetY = { -it }) + fadeIn(),
            exit = slideOutVertically(targetOffsetY = { -it }) + fadeOut(),
            modifier = Modifier.align(Alignment.TopCenter)
        ) {
            XiaomiCameraTopControlSheet(
                camView = camView,
                ipAddress = ipAddress,
                port = port,
                isServerRunning = isServerRunning,
                liveFps = liveFps,
                isLandscape = isLandscapeLayout || isLandscape,
                backdrop = if (useSheetBackdropBlur) cameraBackdrop else null,
                onDismiss = { showTopControlSheet = false }
            )
        }

        if (isScreenBlanked) {
            Box(
                modifier = Modifier
                    .fillMaxSize()
                    .background(Color.Black)
                    .pointerInput(Unit) {
                        detectTapGestures { isScreenBlanked = false }
                    },
                contentAlignment = Alignment.BottomCenter
            ) {
                Text(
                    text = strings.tapToWakeScreen,
                    color = Color(0xFF475569),
                    fontSize = 12.sp,
                    modifier = Modifier.navigationBarsPadding().padding(bottom = 24.dp)
                )
            }
        }
    }
}

/**
 * HyperOS Camera 6.7 Full-Screen Overlay Landscape Layout:
 * - Bottom layer: full-bleed `Box(fillMaxSize())` preview stage with animated exact aspect ratio viewport
 *   (`FULL` fills screen edge-to-edge via `AspectRatioMode.Fill`; `16:9`/`4:3`/`1:1`/`WIDE` smoothly shrink to exact ratio).
 * - Tap-to-focus gesture & `XiaomiFocusReticle` share the exact active preview viewport `Box` (Alignment.TopStart) -> 0px offset!
 * - Top floating layer (inside `WindowInsets.safeDrawing`, fades out cleanly when top control sheet expands):
 *   - Left translucent tool rail (Settings / Mic / Flash / Night-Dim)
 *   - Top single-line status pill
 *   - Right dual-column rail (Source icon pill + Xiaomi nonlinear damped zoom wheel | Switch Camera + 66dp Shutter + Protocol:Port)
 */
@Composable
private fun LandscapeCameraLayout(
    camView: CameraViewModel,
    isServerRunning: Boolean,
    isClientStreaming: Boolean,
    isCameraActive: Boolean,
    showLocalPreview: Boolean,
    isScreenMode: Boolean,
    isRtsp: Boolean,
    isMiuix: Boolean,
    canToggleAudio: Boolean,
    audioMuted: Boolean,
    settings: CameraViewModel.CameraSettings,
    streamConfig: StreamConfig,
    streamStats: StreamStats,
    streamEngineState: StreamEngineState,
    activeScreenSize: android.util.Size?,
    previewAspectRatio: CameraViewModel.PreviewAspectRatio,
    liveFps: Int,
    ipAddress: String,
    port: Int,
    activePort: Int?,
    displayResText: String,
    displayFpsText: String,
    showTelemetryHud: Boolean,
    showTopControlSheet: Boolean,
    useSheetBackdropBlur: Boolean,
    cameraBackdrop: top.yukonga.miuix.kmp.blur.LayerBackdrop,
    focusPoint: Offset?,
    focusTick: Long,
    viewportSize: IntSize,
    zoomWheelExpanded: Boolean,
    onViewportSizeChanged: (IntSize) -> Unit,
    onTapStage: (Offset, IntSize) -> Unit,
    onPinchZoom: (Float) -> Unit,
    onExposureChange: (Int) -> Unit,
    onZoomExpandChanged: (Boolean) -> Unit,
    onZoomChange: (Float) -> Unit,
    onOpenSettings: () -> Unit,
    onToggleTopSheet: () -> Unit,
    onDimScreen: () -> Unit,
    onSelectSource: (StreamSource) -> Unit,
    onShutterClick: () -> Unit,
) {
    val strings = LocalAppStrings.current

    Box(
        modifier = Modifier
            .fillMaxSize()
            .background(Color.Black)
    ) {
        // LAYER 1: Full-screen underlying preview stage (never compressed by sidebars!)
        if (isScreenMode) {
            ScreenMirrorStandbyScene(
                isMirroring = isServerRunning,
                isClientStreaming = isClientStreaming,
                streamConfig = streamConfig,
                ipAddress = ipAddress,
                activeScreenSize = activeScreenSize,
                compact = true
            )
        } else {
            BoxWithConstraints(
                modifier = Modifier.fillMaxSize(),
                contentAlignment = Alignment.Center
            ) {
                val ratio = previewAspectRatio.ratio
                val targetW: Dp
                val targetH: Dp
                if (ratio == null) {
                    targetW = maxWidth
                    targetH = maxHeight
                } else {
                    val containerRatio = if (maxHeight.value > 0f) maxWidth.value / maxHeight.value else 1f
                    if (containerRatio > ratio) {
                        targetW = maxHeight * ratio
                        targetH = maxHeight
                    } else {
                        targetW = maxWidth
                        targetH = maxWidth / ratio
                    }
                }
                val animW by animateDpAsState(
                    targetValue = targetW,
                    animationSpec = spring(stiffness = Spring.StiffnessMediumLow, dampingRatio = 0.86f),
                    label = "landViewportW"
                )
                val animH by animateDpAsState(
                    targetValue = targetH,
                    animationSpec = spring(stiffness = Spring.StiffnessMediumLow, dampingRatio = 0.86f),
                    label = "landViewportH"
                )

                // Active viewfinder viewport: tap gesture + focus reticle share the exact same TopStart coordinate space!
                Box(
                    modifier = Modifier
                        .size(width = animW, height = animH)
                        .semantics { contentDescription = "camera_preview_viewport" }
                        .clipToBounds()
                        .onSizeChanged(onViewportSizeChanged)
                        .pointerInput(Unit) {
                            detectTapGestures { offset -> onTapStage(offset, size) }
                        }
                        .pointerInput(Unit) {
                            detectTransformGestures { _, _, zoomChange, _ ->
                                if (abs(zoomChange - 1f) > 0.005f) {
                                    onPinchZoom(zoomChange)
                                }
                            }
                        }
                ) {
                    Preview(viewModel = camView, modifier = Modifier.fillMaxSize())

                    if (!showLocalPreview) {
                        AmbientStandbyScene(
                            isServerRunning = isServerRunning,
                            isPreviewActive = isClientStreaming,
                            isRtsp = isRtsp,
                            ipAddress = ipAddress,
                            port = port,
                            resKey = settings.resolution.key,
                            compact = true
                        )
                    }

                    focusPoint?.let { pt ->
                        XiaomiFocusReticle(
                            point = pt,
                            viewportSize = viewportSize,
                            focusTick = focusTick,
                            exposureIndex = settings.exposureIndex,
                            exposureRange = settings.exposureRange,
                            onExposureChange = onExposureChange,
                            modifier = Modifier.align(Alignment.TopStart)
                        )
                    }
                }
            }
        }

        // LAYER 2: Floating HyperOS controls (safeDrawing only pads controls; fades out when top control sheet opens!)
        AnimatedVisibility(
            visible = !showTopControlSheet,
            enter = fadeIn(tween(180)),
            exit = fadeOut(tween(130)),
            modifier = Modifier.fillMaxSize()
        ) {
            Box(
                modifier = Modifier
                    .fillMaxSize()
                    .windowInsetsPadding(WindowInsets.safeDrawing)
                    .padding(horizontal = 10.dp, vertical = 6.dp)
            ) {
                // Left floating tool rail (translucent dark circles stay readable on bright scenes)
                Column(
                    modifier = Modifier
                        .align(Alignment.CenterStart)
                        .width(56.dp)
                        .fillMaxHeight()
                        .padding(vertical = 8.dp),
                    horizontalAlignment = Alignment.CenterHorizontally,
                    verticalArrangement = Arrangement.spacedBy(12.dp, Alignment.CenterVertically)
                ) {
                    LandscapeRailIconButton(
                        icon = Icons.Default.Settings,
                        contentDescription = strings.settings,
                        tint = Color.White,
                        onClick = onOpenSettings
                    )
                    LandscapeRailIconButton(
                        icon = if (!canToggleAudio || audioMuted) AwaIcons.MicOff else AwaIcons.Mic,
                        contentDescription = if (audioMuted) strings.unmuteMic else strings.muteMic,
                        tint = when {
                            !canToggleAudio -> Color(0xFFB4BCC8)
                            audioMuted -> AccentRed
                            else -> Color.White
                        },
                        enabled = canToggleAudio,
                        onClick = { camView.toggleAudioMuted() }
                    )
                    if (!isScreenMode) {
                        LandscapeRailIconButton(
                            icon = if (settings.isFlashEnabled) AwaIcons.FlashOn else AwaIcons.FlashOff,
                            contentDescription = strings.flash,
                            tint = if (settings.isFlashEnabled) CameraGold else Color.White,
                            onClick = { camView.toggleFlash() }
                        )
                    }
                    LandscapeRailIconButton(
                        icon = AwaIcons.DarkMode,
                        contentDescription = strings.dimScreen,
                        tint = Color.White,
                        onClick = onDimScreen
                    )
                }

                // Top floating single-line status pill (hides zero bitrate)
                val shownFps = if (streamStats.fps > 0) streamStats.fps else liveFps
                val nonZeroRate = if (streamStats.videoBitrateKbps > 0) {
                    if (streamStats.videoBitrateKbps >= 1000) {
                        " · ${"%.1f".format(streamStats.videoBitrateKbps / 1000.0)}M"
                    } else {
                        " · ${streamStats.videoBitrateKbps}k"
                    }
                } else ""
                val mergedPillText = if (showTelemetryHud) {
                    val fpsLabel = if (shownFps > 0) "${shownFps}fps" else displayFpsText
                    "$displayResText · $fpsLabel · ${streamConfig.videoCodec.name}$nonZeroRate"
                } else {
                    "$displayResText · $displayFpsText"
                }

                Row(
                    modifier = Modifier
                        .align(Alignment.TopCenter)
                        .padding(top = 6.dp, start = 12.dp, end = 12.dp)
                        .heightIn(max = 32.dp)
                        .clip(RoundedCornerShape(16.dp))
                        .background(Color.Black.copy(alpha = 0.56f))
                        .border(0.75.dp, Color.White.copy(alpha = 0.16f), RoundedCornerShape(16.dp))
                        .clickable(enabled = !isScreenMode, onClick = onToggleTopSheet)
                        .padding(horizontal = 12.dp, vertical = 5.dp),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(5.dp)
                ) {
                    Box(
                        modifier = Modifier
                            .size(7.dp)
                            .clip(CircleShape)
                            .background(
                                when {
                                    !isServerRunning -> AccentRed
                                    isClientStreaming -> AccentEmerald
                                    else -> CameraGold
                                }
                            )
                    )
                    Text(
                        text = mergedPillText,
                        color = Color.White,
                        fontSize = 11.5.sp,
                        fontWeight = FontWeight.SemiBold,
                        maxLines = 1,
                        softWrap = false,
                        overflow = TextOverflow.Ellipsis
                    )
                    if (!isScreenMode) {
                        val chevronRot by animateFloatAsState(
                            targetValue = if (showTopControlSheet) 180f else 0f,
                            label = "landChevronRot"
                        )
                        Icon(
                            imageVector = AwaIcons.ExpandMore,
                            contentDescription = null,
                            tint = Color.White.copy(alpha = 0.85f),
                            modifier = Modifier
                                .size(15.dp)
                                .rotate(chevronRot)
                        )
                    }
                }

                // Right floating dual-column control rail (expands inward when zoom wheel opens!)
                Row(
                    modifier = Modifier
                        .align(Alignment.CenterEnd)
                        .fillMaxHeight(),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(8.dp)
                ) {
                    // Inner Auxiliary Column: Source mode icon pill + Xiaomi nonlinear damped zoom wheel
                    // Keep LandscapeXiaomiZoomControl at a stable tree position so vertical drag continues seamlessly on expand!
                    Column(
                        modifier = Modifier
                            .fillMaxHeight()
                            .padding(vertical = 8.dp),
                        horizontalAlignment = Alignment.End,
                        verticalArrangement = Arrangement.spacedBy(18.dp, Alignment.CenterVertically)
                    ) {
                        AnimatedVisibility(
                            visible = isScreenMode || !zoomWheelExpanded,
                            enter = fadeIn(tween(150)),
                            exit = fadeOut(tween(110))
                        ) {
                            Box(
                                modifier = Modifier.width(54.dp),
                                contentAlignment = Alignment.Center
                            ) {
                                VerticalSourceModeSwitcherPill(
                                    selectedSource = streamConfig.source,
                                    cameraDesc = strings.sourceCameraShort,
                                    screenDesc = strings.sourceScreenShort,
                                    onSelect = onSelectSource
                                )
                            }
                        }

                        if (!isScreenMode) {
                            LandscapeXiaomiZoomControl(
                                zoom = settings.zoom,
                                zoomMin = settings.zoomMin,
                                zoomMax = settings.zoomMax,
                                zoomStops = settings.zoomStops,
                                expanded = zoomWheelExpanded && settings.zoomMax > settings.zoomMin + 0.05f,
                                onExpandChanged = onZoomExpandChanged,
                                onZoomChange = onZoomChange
                            )
                        }
                    }

                    // Outer Primary Action Column (80dp): Switch Camera + 66dp Red Shutter + Protocol:Port badge
                    Column(
                        modifier = Modifier
                            .width(80.dp)
                            .fillMaxHeight()
                            .padding(vertical = 8.dp),
                        horizontalAlignment = Alignment.CenterHorizontally,
                        verticalArrangement = Arrangement.spacedBy(18.dp, Alignment.CenterVertically)
                    ) {
                        if (!isScreenMode) {
                            Box(
                                modifier = Modifier
                                    .size(46.dp)
                                    .clip(CircleShape)
                                    .background(Color.Black.copy(alpha = 0.48f))
                                    .border(0.8.dp, Color.White.copy(alpha = 0.20f), CircleShape)
                                    .clickable { camView.switchCamera() },
                                contentAlignment = Alignment.Center
                            ) {
                                Icon(
                                    imageVector = AwaIcons.CameraSwitch,
                                    contentDescription = strings.backCamera,
                                    tint = Color.White,
                                    modifier = Modifier.size(21.dp)
                                )
                            }
                        } else {
                            Spacer(Modifier.size(46.dp))
                        }

                        CameraShutterButton(
                            isServerRunning = isServerRunning,
                            isCameraInvoked = isCameraActive || isClientStreaming,
                            diameter = 66.dp,
                            onClick = onShutterClick
                        )

                        // Bottom Protocol & Port Status Capsule
                        Box(
                            modifier = Modifier
                                .width(80.dp)
                                .height(44.dp)
                                .clip(RoundedCornerShape(13.dp))
                                .background(Color.Black.copy(alpha = 0.56f))
                                .border(
                                    width = 0.85.dp,
                                    color = Color.White.copy(alpha = 0.18f),
                                    shape = RoundedCornerShape(13.dp)
                                )
                                .clickable(onClick = onToggleTopSheet)
                                .padding(horizontal = 8.dp, vertical = 4.dp),
                            contentAlignment = Alignment.Center
                        ) {
                            Column(
                                horizontalAlignment = Alignment.CenterHorizontally,
                                verticalArrangement = Arrangement.spacedBy(1.dp)
                            ) {
                                Row(
                                    verticalAlignment = Alignment.CenterVertically,
                                    horizontalArrangement = Arrangement.spacedBy(4.dp)
                                ) {
                                    Box(
                                        modifier = Modifier
                                            .size(6.dp)
                                            .clip(CircleShape)
                                            .background(
                                                when {
                                                    !isServerRunning -> AccentRed
                                                    isClientStreaming -> AccentEmerald
                                                    isCameraActive -> CameraGold
                                                    else -> Color.White.copy(alpha = 0.72f)
                                                }
                                            )
                                    )
                                    Text(
                                        text = when {
                                            !isServerRunning -> "OFF"
                                            isClientStreaming -> "LIVE"
                                            else -> streamConfig.shortProtocolBadge
                                        },
                                        color = Color.White,
                                        fontSize = 10.sp,
                                        lineHeight = 11.sp,
                                        fontWeight = FontWeight.SemiBold,
                                        maxLines = 1,
                                        softWrap = false
                                    )
                                }
                                Text(
                                    text = when {
                                        !isServerRunning -> "--"
                                        activePort != null -> ":$activePort"
                                        else -> "PUSH"
                                    },
                                    color = Color.White.copy(alpha = 0.78f),
                                    fontSize = 9.5.sp,
                                    lineHeight = 11.sp,
                                    fontFamily = FontFamily.Monospace,
                                    maxLines = 1,
                                    softWrap = false
                                )
                            }
                        }
                    }
                }
            }
        }
    }
}

@Composable
private fun LandscapeRailIconButton(
    icon: ImageVector,
    contentDescription: String,
    tint: Color,
    enabled: Boolean = true,
    onClick: () -> Unit,
) {
    Box(
        modifier = Modifier
            .size(42.dp)
            .clip(CircleShape)
            .background(Color.Black.copy(alpha = if (enabled) 0.46f else 0.34f))
            .border(
                width = 0.7.dp,
                color = Color.White.copy(alpha = if (enabled) 0.20f else 0.12f),
                shape = CircleShape
            )
            .clickable(enabled = enabled, onClick = onClick),
        contentAlignment = Alignment.Center
    ) {
        Icon(
            imageVector = icon,
            contentDescription = contentDescription,
            tint = tint,
            modifier = Modifier.size(20.dp)
        )
    }
}

@Composable
private fun VerticalSourceModeSwitcherPill(
    selectedSource: StreamSource,
    cameraDesc: String,
    screenDesc: String,
    onSelect: (StreamSource) -> Unit,
) {
    Column(
        modifier = Modifier
            .clip(RoundedCornerShape(22.dp))
            .background(Color.Black.copy(alpha = 0.52f))
            .border(0.8.dp, Color.White.copy(alpha = 0.18f), RoundedCornerShape(22.dp))
            .padding(3.dp),
        verticalArrangement = Arrangement.spacedBy(4.dp),
        horizontalAlignment = Alignment.CenterHorizontally
    ) {
        listOf(
            Triple(StreamSource.CAMERA, AwaIcons.Videocam, cameraDesc),
            Triple(StreamSource.SCREEN, AwaIcons.ScreenShare, screenDesc),
        ).forEach { (source, icon, desc) ->
            val selected = source == selectedSource
            Box(
                modifier = Modifier
                    .size(width = 42.dp, height = 36.dp)
                    .clip(RoundedCornerShape(18.dp))
                    .background(if (selected) CameraGold else Color.Transparent)
                    .clickable { if (!selected) onSelect(source) },
                contentAlignment = Alignment.Center
            ) {
                Icon(
                    imageVector = icon,
                    contentDescription = desc,
                    tint = if (selected) Color.Black else Color.White.copy(alpha = 0.85f),
                    modifier = Modifier.size(19.dp)
                )
            }
        }
    }
}

/**
 * Shared HyperOS Camera 6.7 Zoom Physics Engine (used by both Landscape vertical wheel & Portrait horizontal wheel):
 * - Piecewise-log curve anchored at physical optical stops (`0.6x / 1x / 2x / 5x`)
 * - `0.48×` magnetic detent damping near optical anchors + dual-tier haptics (`CLOCK_TICK` / `CONTEXT_CLICK`)
 * - Exponential inertial coasting on release (`withFrameNanos`) + `220ms` smooth stop jump
 */
private class XiaomiZoomWheelState(
    val safeMin: Float,
    val safeMax: Float,
    val stops: List<Float>,
    val anchors: List<Float>,
    val stopFracs: List<Float>,
    private val view: android.view.View,
    private val scope: kotlinx.coroutines.CoroutineScope,
    private val currentZoomProvider: () -> Float,
    private val onExpandChanged: (Boolean) -> Unit,
    private val onZoomChange: (Float) -> Unit,
) {
    var dragZoom by mutableStateOf<Float?>(null)
        private set
    var dragFrac by mutableFloatStateOf(0f)
        private set
    private var lastTickIndex = -1
    private var lastSnappedStopIdx = -1
    private var coastJob: Job? = null

    val displayZoom: Float
        get() = dragZoom ?: currentZoomProvider()

    val currentFrac: Float
        get() = if (dragZoom != null) dragFrac else zoomToFrac(displayZoom)

    fun zoomToFrac(z: Float): Float {
        val clamped = z.coerceIn(safeMin, safeMax)
        if (anchors.size <= 1) return 0f
        val segCount = anchors.size - 1
        for (i in 0 until segCount) {
            val a = anchors[i]
            val b = anchors[i + 1]
            if (clamped <= b || i == segCount - 1) {
                val local = if (b > a + 1e-4f) {
                    ((ln(clamped.toDouble()) - ln(a.toDouble())) / (ln(b.toDouble()) - ln(a.toDouble()))).toFloat()
                        .coerceIn(0f, 1f)
                } else 0f
                return ((i + local) / segCount.toFloat()).coerceIn(0f, 1f)
            }
        }
        return 1f
    }

    fun fracToZoom(f: Float): Float {
        val clamped = f.coerceIn(0f, 1f)
        if (anchors.size <= 1) return safeMin
        val segCount = anchors.size - 1
        val scaled = clamped * segCount
        val idx = scaled.toInt().coerceIn(0, segCount - 1)
        val local = (scaled - idx).coerceIn(0f, 1f)
        val a = anchors[idx]
        val b = anchors[idx + 1]
        return exp(ln(a.toDouble()) + local * (ln(b.toDouble()) - ln(a.toDouble()))).toFloat()
            .coerceIn(safeMin, safeMax)
    }

    private fun emitZoomFromFrac(nextFrac: Float, allowHaptics: Boolean) {
        val clampedFrac = nextFrac.coerceIn(0f, 1f)
        dragFrac = clampedFrac
        var snappedStopIdx = -1
        for (i in stopFracs.indices) {
            if (abs(clampedFrac - stopFracs[i]) <= 0.014f) {
                snappedStopIdx = i
                break
            }
        }
        val raw = if (snappedStopIdx >= 0) stops[snappedStopIdx] else fracToZoom(clampedFrac)
        val quantized = ((raw * 10f).roundToInt() / 10f).coerceIn(safeMin, safeMax)
        if (allowHaptics) {
            if (snappedStopIdx >= 0 && snappedStopIdx != lastSnappedStopIdx) {
                view.performHapticFeedback(HapticFeedbackConstants.CONTEXT_CLICK)
                lastSnappedStopIdx = snappedStopIdx
            } else if (snappedStopIdx < 0) {
                lastSnappedStopIdx = -1
                val totalTicks = (anchors.size - 1).coerceAtLeast(1) * 10
                val tickIdx = (clampedFrac * totalTicks).roundToInt()
                if (tickIdx != lastTickIndex) {
                    lastTickIndex = tickIdx
                    view.performHapticFeedback(HapticFeedbackConstants.CLOCK_TICK)
                }
            }
        }
        if (dragZoom != quantized) {
            dragZoom = quantized
            onZoomChange(quantized)
        }
    }

    fun startDrag(expandNow: Boolean) {
        coastJob?.cancel()
        if (expandNow) onExpandChanged(true)
        val base = currentZoomProvider().coerceIn(safeMin, safeMax)
        dragFrac = zoomToFrac(base)
        dragZoom = base
        lastSnappedStopIdx = stopFracs.indexOfFirst { abs(dragFrac - it) <= 0.015f }
    }

    fun stepDrag(signedDeltaPx: Float, trackSpanPx: Float) {
        val baseDelta = signedDeltaPx / (trackSpanPx * 1.15f).coerceAtLeast(180f)
        val nearStop = stopFracs.any { abs(dragFrac - it) < 0.032f }
        val dampedDelta = if (nearStop) baseDelta * 0.48f else baseDelta
        emitZoomFromFrac(dragFrac + dampedDelta, allowHaptics = true)
    }

    fun finishDragWithInertia(signedVelocityPxPerSec: Float, trackSpanPx: Float) {
        val initFracVel = (signedVelocityPxPerSec / (trackSpanPx * 1.15f).coerceAtLeast(180f)).coerceIn(-2.2f, 2.2f)
        if (abs(initFracVel) < 0.12f) {
            val nearIdx = stopFracs.indexOfFirst { abs(dragFrac - it) <= 0.025f }
            if (nearIdx >= 0) {
                emitZoomFromFrac(stopFracs[nearIdx], allowHaptics = false)
            }
            dragZoom = null
            return
        }
        coastJob?.cancel()
        coastJob = scope.launch {
            var vel = initFracVel
            var prevNanos = 0L
            while (abs(vel) > 0.035f) {
                withFrameNanos { now ->
                    if (prevNanos != 0L) {
                        val dt = ((now - prevNanos) / 1_000_000_000f).coerceIn(0.001f, 0.05f)
                        val nearStop = stopFracs.any { abs(dragFrac - it) < 0.028f }
                        val decayRate = if (nearStop) 14.0f else 8.8f
                        val nextF = (dragFrac + vel * dt).coerceIn(0f, 1f)
                        emitZoomFromFrac(nextF, allowHaptics = true)
                        vel *= exp((-decayRate * dt).toDouble()).toFloat()
                        if (nextF <= 0f || nextF >= 1f) vel = 0f
                    }
                    prevNanos = now
                }
            }
            val nearIdx = stopFracs.indexOfFirst { abs(dragFrac - it) <= 0.025f }
            if (nearIdx >= 0) {
                emitZoomFromFrac(stopFracs[nearIdx], allowHaptics = false)
            }
            dragZoom = null
        }
    }

    fun cancelDrag() {
        coastJob?.cancel()
        dragZoom = null
    }

    fun animateToStop(targetStop: Float) {
        coastJob?.cancel()
        view.performHapticFeedback(HapticFeedbackConstants.CONTEXT_CLICK)
        val clampedTarget = targetStop.coerceIn(safeMin, safeMax)
        val startZ = currentZoomProvider().coerceIn(safeMin, safeMax)
        coastJob = scope.launch {
            val anim = Animatable(startZ)
            anim.animateTo(
                targetValue = clampedTarget,
                animationSpec = tween(durationMillis = 220, easing = FastOutSlowInEasing)
            ) {
                val q = ((value * 10f).roundToInt() / 10f).coerceIn(safeMin, safeMax)
                dragZoom = q
                onZoomChange(q)
            }
            dragZoom = null
        }
    }
}

@Composable
private fun rememberXiaomiZoomWheelState(
    zoom: Float,
    zoomMin: Float,
    zoomMax: Float,
    zoomStops: List<Float>,
    onExpandChanged: (Boolean) -> Unit,
    onZoomChange: (Float) -> Unit,
): XiaomiZoomWheelState {
    val safeMin = zoomMin.coerceAtLeast(0.4f)
    val safeMax = maxOf(zoomMax, safeMin + 0.1f)
    val view = LocalView.current
    val scope = rememberCoroutineScope()
    val latestZoom by rememberUpdatedState(zoom)
    val latestExpand by rememberUpdatedState(onExpandChanged)
    val latestZoomChange by rememberUpdatedState(onZoomChange)

    val stops = remember(zoomStops, safeMin, safeMax) {
        zoomStops.filter { it in safeMin..safeMax }
            .ifEmpty { listOf(1.0f.coerceIn(safeMin, safeMax)) }
            .distinct()
            .sorted()
            .take(4)
    }
    val anchors = remember(stops, safeMin, safeMax) {
        buildList {
            add(safeMin)
            stops.forEach { s -> if (none { abs(it - s) < 0.05f }) add(s) }
            if (none { abs(it - safeMax) < 0.05f }) add(safeMax)
        }.sorted()
    }
    val stopFracs = remember(stops, anchors) {
        val segCount = (anchors.size - 1).coerceAtLeast(1)
        stops.map { z ->
            var res = 1f
            for (i in 0 until segCount) {
                val a = anchors[i]
                val b = anchors[i + 1]
                if (z <= b || i == segCount - 1) {
                    val local = if (b > a + 1e-4f) {
                        ((ln(z.toDouble()) - ln(a.toDouble())) / (ln(b.toDouble()) - ln(a.toDouble()))).toFloat()
                            .coerceIn(0f, 1f)
                    } else 0f
                    res = ((i + local) / segCount.toFloat()).coerceIn(0f, 1f)
                    break
                }
            }
            res
        }
    }

    return remember(safeMin, safeMax, stops, anchors) {
        XiaomiZoomWheelState(
            safeMin = safeMin,
            safeMax = safeMax,
            stops = stops,
            anchors = anchors,
            stopFracs = stopFracs,
            view = view,
            scope = scope,
            currentZoomProvider = { latestZoom },
            onExpandChanged = { latestExpand(it) },
            onZoomChange = { latestZoomChange(it) }
        )
    }
}

/**
 * HyperOS Camera 6.7 Landscape Vertical Zoom Control backed by shared [XiaomiZoomWheelState].
 */
@Composable
private fun LandscapeXiaomiZoomControl(
    zoom: Float,
    zoomMin: Float,
    zoomMax: Float,
    zoomStops: List<Float>,
    expanded: Boolean,
    onExpandChanged: (Boolean) -> Unit,
    onZoomChange: (Float) -> Unit,
) {
    val view = LocalView.current
    val wheelState = rememberXiaomiZoomWheelState(
        zoom = zoom,
        zoomMin = zoomMin,
        zoomMax = zoomMax,
        zoomStops = zoomStops,
        onExpandChanged = onExpandChanged,
        onZoomChange = onZoomChange
    )
    val displayZoom = wheelState.displayZoom
    val stops = wheelState.stops
    val safeMin = wheelState.safeMin
    val safeMax = wheelState.safeMax

    // Single stable gesture container so vertical drag from collapsed pill continues smoothly after wheel expands!
    Box(
        modifier = Modifier
            .pointerInput(safeMin, safeMax, stops) {
                val tracker = VelocityTracker()
                detectVerticalDragGestures(
                    onDragStart = {
                        tracker.resetTracking()
                        wheelState.startDrag(expandNow = true)
                    },
                    onDragEnd = {
                        val vy = tracker.calculateVelocity().y
                        wheelState.finishDragWithInertia(-vy, 232.dp.toPx())
                    },
                    onDragCancel = { wheelState.cancelDrag() }
                ) { change, dragAmount ->
                    change.consume()
                    tracker.addPosition(change.uptimeMillis, change.position)
                    wheelState.stepDrag(-dragAmount, 232.dp.toPx())
                }
            },
        contentAlignment = Alignment.CenterEnd
    ) {
        if (expanded) {
            // Expanded Xiaomi Vertical Arc Zoom Wheel
            Row(
                modifier = Modifier
                    .semantics { contentDescription = "landscape_zoom_wheel" }
                    .height(232.dp),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(6.dp)
            ) {
                Box(
                    modifier = Modifier
                        .clip(RoundedCornerShape(12.dp))
                        .background(Color.Black.copy(alpha = 0.68f))
                        .border(0.9.dp, CameraGold.copy(alpha = 0.72f), RoundedCornerShape(12.dp))
                        .padding(horizontal = 8.dp, vertical = 4.dp),
                    contentAlignment = Alignment.Center
                ) {
                    Text(
                        text = "${"%.1f".format(displayZoom)}×",
                        color = CameraGold,
                        fontSize = 12.sp,
                        fontWeight = FontWeight.Bold,
                        fontFamily = FontFamily.Monospace,
                        maxLines = 1,
                        softWrap = false
                    )
                }

                Box(
                    modifier = Modifier
                        .width(62.dp)
                        .fillMaxHeight()
                        .clip(RoundedCornerShape(24.dp))
                ) {
                    Canvas(modifier = Modifier.fillMaxSize()) {
                        val curFrac = wheelState.currentFrac
                        val cy = size.height / 2f
                        val radius = 250.dp.toPx()
                        val cx = radius + 12.dp.toPx()

                        drawCircle(
                            color = Color.Black.copy(alpha = 0.54f),
                            radius = radius,
                            center = Offset(cx, cy)
                        )
                        drawCircle(
                            color = Color.White.copy(alpha = 0.16f),
                            radius = radius,
                            center = Offset(cx, cy),
                            style = Stroke(width = 0.9.dp.toPx())
                        )

                        val segCount = (wheelState.anchors.size - 1).coerceAtLeast(1)
                        val totalTicks = segCount * 10
                        val spanDeg = 58.0
                        for (i in 0..totalTicks) {
                            val f = i.toFloat() / totalTicks
                            val angleDeg = (curFrac - f) * spanDeg
                            if (abs(angleDeg) > 26.0) continue
                            val rad = (180.0 + angleDeg) * PI / 180.0
                            val cosA = cos(rad).toFloat()
                            val sinA = sin(rad).toFloat()
                            val isMajor = i % 10 == 0
                            val isMid = i % 5 == 0 && !isMajor
                            val tickLen = when {
                                isMajor -> 16.dp.toPx()
                                isMid -> 11.dp.toPx()
                                else -> 7.dp.toPx()
                            }
                            val outerR = radius - 6.dp.toPx()
                            val innerR = outerR - tickLen
                            val fade = (1f - (abs(angleDeg) / 26.0).toFloat()).coerceIn(0.14f, 1f)
                            drawLine(
                                color = (if (isMajor) CameraGold else Color.White)
                                    .copy(alpha = (if (isMajor) 0.95f else if (isMid) 0.72f else 0.44f) * fade),
                                start = Offset(cx + cosA * outerR, cy + sinA * outerR),
                                end = Offset(cx + cosA * innerR, cy + sinA * innerR),
                                strokeWidth = if (isMajor) 2.0.dp.toPx() else 1.1.dp.toPx(),
                                cap = StrokeCap.Round
                            )
                        }

                        drawLine(
                            color = CameraGold,
                            start = Offset(6.dp.toPx(), cy),
                            end = Offset(28.dp.toPx(), cy),
                            strokeWidth = 2.4.dp.toPx(),
                            cap = StrokeCap.Round
                        )
                    }
                }
            }
        } else {
            val closestStop = stops.minByOrNull { abs(it - displayZoom) } ?: stops.first()
            Box(
                modifier = Modifier.width(54.dp),
                contentAlignment = Alignment.Center
            ) {
                Column(
                    modifier = Modifier
                        .semantics { contentDescription = "landscape_zoom_pill" }
                        .clip(RoundedCornerShape(22.dp))
                        .background(Color.Black.copy(alpha = 0.52f))
                        .border(0.8.dp, Color.White.copy(alpha = 0.16f), RoundedCornerShape(22.dp))
                        .padding(horizontal = 4.dp, vertical = 5.dp),
                    horizontalAlignment = Alignment.CenterHorizontally,
                    verticalArrangement = Arrangement.spacedBy(5.dp)
                ) {
                    stops.forEach { preset ->
                        val isSelected = preset == closestStop
                        val dotSize by animateDpAsState(
                            targetValue = if (isSelected) 32.dp else 24.dp,
                            animationSpec = spring(stiffness = Spring.StiffnessMediumLow, dampingRatio = 0.78f),
                            label = "vertZoomDot"
                        )
                        val label = when {
                            isSelected && abs(displayZoom - preset) >= 0.08f -> "${"%.1f".format(displayZoom)}×"
                            preset == 1.0f -> if (isSelected) "1×" else "1"
                            else -> "${"%.1f".format(preset).removeSuffix(".0")}${if (isSelected) "×" else ""}"
                        }
                        Box(
                            modifier = Modifier
                                .size(dotSize)
                                .clip(CircleShape)
                                .background(if (isSelected) Color(0xCC000000) else Color(0x4D000000))
                                .then(
                                    if (isSelected) Modifier.border(1.2.dp, CameraGold, CircleShape)
                                    else Modifier
                                )
                                .pointerInput(preset, isSelected, safeMin, safeMax) {
                                    detectTapGestures(
                                        onTap = {
                                            if (isSelected && safeMax > safeMin + 0.05f) {
                                                onExpandChanged(true)
                                            } else {
                                                wheelState.animateToStop(preset)
                                            }
                                        },
                                        onLongPress = {
                                            if (safeMax > safeMin + 0.05f) {
                                                view.performHapticFeedback(HapticFeedbackConstants.LONG_PRESS)
                                                wheelState.startDrag(expandNow = true)
                                            }
                                        }
                                    )
                                },
                            contentAlignment = Alignment.Center
                        ) {
                            Text(
                                text = label,
                                color = if (isSelected) CameraGold else Color(0xFFE6EAF0),
                                fontSize = if (isSelected) 9.5.sp else 9.sp,
                                fontWeight = if (isSelected) FontWeight.Bold else FontWeight.Medium,
                                maxLines = 1,
                                softWrap = false
                            )
                        }
                    }
                }
            }
        }
    }
}

@Composable
private fun PortraitCameraLayout(
    camView: CameraViewModel,
    isServerRunning: Boolean,
    isClientStreaming: Boolean,
    isCameraActive: Boolean,
    showLocalPreview: Boolean,
    isScreenMode: Boolean,
    isRtsp: Boolean,
    isMiuix: Boolean,
    canToggleAudio: Boolean,
    audioMuted: Boolean,
    settings: CameraViewModel.CameraSettings,
    streamConfig: StreamConfig,
    streamStats: StreamStats,
    streamEngineState: StreamEngineState,
    activeScreenSize: android.util.Size?,
    previewAspectRatio: CameraViewModel.PreviewAspectRatio,
    liveFps: Int,
    ipAddress: String,
    port: Int,
    activePort: Int?,
    displayResText: String,
    displayFpsText: String,
    showTelemetryHud: Boolean,
    showTopControlSheet: Boolean,
    useSheetBackdropBlur: Boolean,
    cameraBackdrop: top.yukonga.miuix.kmp.blur.LayerBackdrop,
    focusPoint: Offset?,
    focusTick: Long,
    viewportSize: IntSize,
    zoomWheelExpanded: Boolean,
    onViewportSizeChanged: (IntSize) -> Unit,
    onTapStage: (Offset, IntSize) -> Unit,
    onPinchZoom: (Float) -> Unit,
    onExposureChange: (Int) -> Unit,
    onZoomExpandChanged: (Boolean) -> Unit,
    onZoomChange: (Float) -> Unit,
    onOpenSettings: () -> Unit,
    onToggleTopSheet: () -> Unit,
    onDimScreen: () -> Unit,
    onSelectSource: (StreamSource) -> Unit,
    onShutterClick: () -> Unit,
) {
    val strings = LocalAppStrings.current

    Box(modifier = Modifier.fillMaxSize().background(Color.Black)) {
        // 1. Full-bleed live camera viewfinder or Screen Mirroring stage
        if (isScreenMode) {
            ScreenMirrorStandbyScene(
                isMirroring = isServerRunning,
                isClientStreaming = isClientStreaming,
                streamConfig = streamConfig,
                ipAddress = ipAddress,
                activeScreenSize = activeScreenSize
            )
        } else {
            BoxWithConstraints(
                modifier = Modifier.fillMaxSize(),
                contentAlignment = Alignment.Center
            ) {
                val ratio = previewAspectRatio.ratio
                val targetW: Dp
                val targetH: Dp
                if (ratio == null) {
                    targetW = maxWidth
                    targetH = maxHeight
                } else {
                    val targetRatio = 1f / ratio
                    val containerRatio = if (maxHeight.value > 0f) maxWidth.value / maxHeight.value else 1f
                    if (containerRatio > targetRatio) {
                        targetW = maxHeight * targetRatio
                        targetH = maxHeight
                    } else {
                        targetW = maxWidth
                        targetH = maxWidth / targetRatio
                    }
                }
                val animW by animateDpAsState(
                    targetValue = targetW,
                    animationSpec = spring(stiffness = Spring.StiffnessMediumLow, dampingRatio = 0.86f),
                    label = "portViewportW"
                )
                val animH by animateDpAsState(
                    targetValue = targetH,
                    animationSpec = spring(stiffness = Spring.StiffnessMediumLow, dampingRatio = 0.86f),
                    label = "portViewportH"
                )

                Box(
                    modifier = Modifier
                        .size(width = animW, height = animH)
                        .semantics { contentDescription = "camera_preview_viewport" }
                        .clipToBounds()
                        .onSizeChanged(onViewportSizeChanged)
                        .pointerInput(Unit) {
                            detectTapGestures { offset -> onTapStage(offset, size) }
                        }
                        .pointerInput(Unit) {
                            detectTransformGestures { _, _, zoomChange, _ ->
                                if (abs(zoomChange - 1f) > 0.005f) {
                                    onPinchZoom(zoomChange)
                                }
                            }
                        }
                ) {
                    Preview(viewModel = camView, modifier = Modifier.fillMaxSize())

                    if (!showLocalPreview) {
                        AmbientStandbyScene(
                            isServerRunning = isServerRunning,
                            isPreviewActive = isClientStreaming,
                            isRtsp = isRtsp,
                            ipAddress = ipAddress,
                            port = port,
                            resKey = settings.resolution.key
                        )
                    }

                    focusPoint?.let { pt ->
                        XiaomiFocusReticle(
                            point = pt,
                            viewportSize = viewportSize,
                            focusTick = focusTick,
                            exposureIndex = settings.exposureIndex,
                            exposureRange = settings.exposureRange,
                            onExposureChange = onExposureChange,
                            modifier = Modifier.align(Alignment.TopStart)
                        )
                    }
                }
            }
        }

        // Subtle top & bottom vignettes + Portrait controls (fade out cleanly when top sheet opens!)
        AnimatedVisibility(
            visible = !showTopControlSheet,
            enter = fadeIn(tween(180)),
            exit = fadeOut(tween(130)),
            modifier = Modifier.fillMaxSize()
        ) {
            Box(modifier = Modifier.fillMaxSize()) {
                Box(
                    modifier = Modifier
                        .fillMaxWidth()
                        .height(92.dp)
                        .align(Alignment.TopCenter)
                        .background(
                            Brush.verticalGradient(
                                colors = listOf(Color.Black.copy(alpha = 0.62f), Color.Transparent)
                            )
                        )
                )
                Box(
                    modifier = Modifier
                        .fillMaxWidth()
                        .height(196.dp)
                        .align(Alignment.BottomCenter)
                        .background(
                            Brush.verticalGradient(
                                colors = listOf(Color.Transparent, Color.Black.copy(alpha = 0.85f))
                            )
                        )
                )

        // 2. Portrait Top Bar: strictly symmetric 3-slot layout, consumes statusBars + top displayCutout ONLY
        // (avoids punch-hole even in immersive mode while blocking horizontal cutout shift!)
        val portraitTopInsets = WindowInsets.statusBars.union(WindowInsets.displayCutout).only(WindowInsetsSides.Top)
        val portraitBottomInsets = WindowInsets.navigationBars.union(WindowInsets.displayCutout).only(WindowInsetsSides.Bottom)

        Row(
            modifier = Modifier
                .fillMaxWidth()
                .align(Alignment.TopCenter)
                .windowInsetsPadding(portraitTopInsets)
                .padding(horizontal = 14.dp, vertical = 10.dp),
            verticalAlignment = Alignment.CenterVertically
        ) {
            // Left equal-width slot (84dp): Settings + Mic
            Row(
                modifier = Modifier.width(84.dp),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(4.dp, Alignment.Start)
            ) {
                BareCameraTopIcon(
                    icon = Icons.Default.Settings,
                    contentDescription = strings.settings,
                    tint = Color.White,
                    onClick = onOpenSettings
                )
                BareCameraTopIcon(
                    icon = if (!canToggleAudio || audioMuted) AwaIcons.MicOff else AwaIcons.Mic,
                    contentDescription = if (audioMuted) strings.unmuteMic else strings.muteMic,
                    tint = when {
                        !canToggleAudio -> Color(0xFFB4BCC8)
                        audioMuted -> AccentRed
                        else -> Color.White
                    },
                    enabled = canToggleAudio,
                    onClick = { camView.toggleAudioMuted() }
                )
            }

            // Center flexible slot: strictly centered Resolution · FPS pill
            Box(
                modifier = Modifier.weight(1f),
                contentAlignment = Alignment.Center
            ) {
                Row(
                    modifier = Modifier
                        .semantics { contentDescription = "portrait_top_pill" }
                        .clip(RoundedCornerShape(18.dp))
                        .background(Color.Black.copy(alpha = 0.44f))
                        .border(0.7.dp, Color.White.copy(alpha = 0.16f), RoundedCornerShape(18.dp))
                        .clickable(enabled = !isScreenMode, onClick = onToggleTopSheet)
                        .padding(horizontal = 12.dp, vertical = 6.dp),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(5.dp)
                ) {
                    Box(
                        modifier = Modifier
                            .size(7.dp)
                            .clip(CircleShape)
                            .background(
                                when {
                                    !isServerRunning -> AccentRed
                                    isClientStreaming -> AccentEmerald
                                    else -> CameraGold
                                }
                            )
                    )
                    Text(
                        text = "$displayResText · $displayFpsText",
                        color = Color.White,
                        fontSize = 12.sp,
                        fontWeight = FontWeight.SemiBold,
                        maxLines = 1,
                        softWrap = false,
                        overflow = TextOverflow.Ellipsis
                    )
                    if (!isScreenMode) {
                        val chevronRot by animateFloatAsState(
                            targetValue = if (showTopControlSheet) 180f else 0f,
                            label = "chevronRot"
                        )
                        Icon(
                            imageVector = AwaIcons.ExpandMore,
                            contentDescription = null,
                            tint = Color.White.copy(alpha = 0.85f),
                            modifier = Modifier
                                .size(16.dp)
                                .rotate(chevronRot)
                        )
                    }
                }
            }

            // Right equal-width slot (84dp): Flash + Night-Dim (mirrored edge alignment)
            Row(
                modifier = Modifier.width(84.dp),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(4.dp, Alignment.End)
            ) {
                if (!isScreenMode) {
                    BareCameraTopIcon(
                        icon = if (settings.isFlashEnabled) AwaIcons.FlashOn else AwaIcons.FlashOff,
                        contentDescription = strings.flash,
                        tint = if (settings.isFlashEnabled) CameraGold else Color.White,
                        onClick = { camView.toggleFlash() }
                    )
                }
                BareCameraTopIcon(
                    icon = AwaIcons.DarkMode,
                    contentDescription = strings.dimScreen,
                    tint = Color.White,
                    onClick = onDimScreen
                )
            }
        }

        AnimatedVisibility(
            visible = showTelemetryHud,
            enter = fadeIn(),
            exit = fadeOut(),
            modifier = Modifier
                .align(Alignment.TopCenter)
                .windowInsetsPadding(portraitTopInsets)
                .padding(top = 56.dp, start = 14.dp, end = 14.dp)
        ) {
            StreamTelemetryHud(
                config = streamConfig,
                stats = streamStats,
                liveFps = liveFps,
                engineState = streamEngineState,
                isMiuix = isMiuix
            )
        }

        // 3. Portrait Bottom Deck (consumes navigationBars + bottom displayCutout ONLY)
        Column(
            modifier = Modifier
                .fillMaxWidth()
                .align(Alignment.BottomCenter)
                .windowInsetsPadding(portraitBottomInsets)
                .padding(start = 18.dp, end = 18.dp, bottom = 22.dp),
            horizontalAlignment = Alignment.CenterHorizontally,
            verticalArrangement = Arrangement.spacedBy(16.dp)
        ) {
            SourceModeSwitcherPill(
                selectedSource = streamConfig.source,
                cameraLabel = strings.sourceCameraShort,
                screenLabel = strings.sourceScreenShort,
                onSelect = onSelectSource
            )

            if (!isScreenMode) {
                PortraitXiaomiZoomControl(
                    zoom = settings.zoom,
                    zoomMin = settings.zoomMin,
                    zoomMax = settings.zoomMax,
                    zoomStops = settings.zoomStops,
                    expanded = zoomWheelExpanded && settings.zoomMax > settings.zoomMin + 0.05f,
                    onExpandChanged = onZoomExpandChanged,
                    onZoomChange = onZoomChange
                )
            }

            Box(
                modifier = Modifier
                    .fillMaxWidth()
                    .padding(horizontal = 12.dp)
            ) {
                Box(
                    modifier = Modifier
                        .align(Alignment.CenterStart)
                        .widthIn(min = 74.dp)
                        .height(48.dp)
                        .clip(RoundedCornerShape(14.dp))
                        .background(Color.Black.copy(alpha = 0.50f))
                        .border(
                            width = 0.85.dp,
                            color = Color.White.copy(alpha = 0.18f),
                            shape = RoundedCornerShape(14.dp)
                        )
                        .clickable(onClick = onToggleTopSheet)
                        .padding(horizontal = 12.dp, vertical = 6.dp),
                    contentAlignment = Alignment.Center
                ) {
                    Column(
                        horizontalAlignment = Alignment.CenterHorizontally,
                        verticalArrangement = Arrangement.spacedBy(2.dp)
                    ) {
                        Row(
                            verticalAlignment = Alignment.CenterVertically,
                            horizontalArrangement = Arrangement.spacedBy(5.dp)
                        ) {
                            Box(
                                modifier = Modifier
                                    .size(6.5.dp)
                                    .clip(CircleShape)
                                    .background(
                                        when {
                                            !isServerRunning -> AccentRed
                                            isClientStreaming -> AccentEmerald
                                            isCameraActive -> CameraGold
                                            else -> Color.White.copy(alpha = 0.72f)
                                        }
                                    )
                            )
                            Text(
                                text = when {
                                    !isServerRunning -> "OFF"
                                    isClientStreaming -> "LIVE"
                                    else -> streamConfig.shortProtocolBadge
                                },
                                color = Color.White,
                                fontSize = 10.5.sp,
                                lineHeight = 12.sp,
                                fontWeight = FontWeight.SemiBold,
                                maxLines = 1,
                                softWrap = false,
                                overflow = TextOverflow.Visible
                            )
                        }
                        Text(
                            text = when {
                                !isServerRunning -> "--"
                                activePort != null -> ":$activePort"
                                else -> "PUSH"
                            },
                            color = Color.White.copy(alpha = 0.75f),
                            fontSize = 10.sp,
                            lineHeight = 11.sp,
                            fontFamily = FontFamily.Monospace,
                            maxLines = 1,
                            softWrap = false,
                            overflow = TextOverflow.Visible
                        )
                    }
                }

                Box(modifier = Modifier.align(Alignment.Center)) {
                    CameraShutterButton(
                        isServerRunning = isServerRunning,
                        isCameraInvoked = isCameraActive || isClientStreaming,
                        onClick = onShutterClick
                    )
                }

                if (!isScreenMode) {
                    Box(
                        modifier = Modifier
                            .align(Alignment.CenterEnd)
                            .size(48.dp)
                            .clip(CircleShape)
                            .background(Color.Black.copy(alpha = 0.46f))
                            .border(0.8.dp, Color.White.copy(alpha = 0.18f), CircleShape)
                            .clickable { camView.switchCamera() },
                        contentAlignment = Alignment.Center
                    ) {
                        Icon(
                            imageVector = AwaIcons.CameraSwitch,
                            contentDescription = strings.backCamera,
                            tint = Color.White,
                            modifier = Modifier.size(22.dp)
                        )
                    }
                }
            }
        }
            }
        }
    }
}

private fun shortResolutionLabel(size: android.util.Size): String {
    val shortSide = minOf(size.width, size.height)
    return when {
        shortSide >= 2160 -> "4K"
        shortSide >= 1440 -> "2K"
        shortSide >= 1080 -> "1080P"
        shortSide >= 720 -> "720P"
        shortSide >= 480 -> "480P"
        else -> "${shortSide}P"
    }
}

/**
 * Authentic Xiaomi HyperOS Camera 6.7 Portrait Horizontal Zoom Control (`HorizontalScaleZoomView` style):
 * - Single stable gesture container so horizontal drag from the collapsed pill continues seamlessly on expand!
 * - Collapsed: centered high-contrast translucent pill (`Color(0x661C1C20)` + border + `#E6EAF0` labels).
 * - Expanded: `140°` horizontal curved arc dial (`10` minor ticks per major optical stop, centered golden needle
 *   + live readout), shared piecewise-log curve, `0.48×` optical detent damping, dual-tier haptics, and inertia.
 */
@Composable
private fun PortraitXiaomiZoomControl(
    zoom: Float,
    zoomMin: Float,
    zoomMax: Float,
    zoomStops: List<Float>,
    expanded: Boolean,
    onExpandChanged: (Boolean) -> Unit,
    onZoomChange: (Float) -> Unit,
) {
    val view = LocalView.current
    val wheelState = rememberXiaomiZoomWheelState(
        zoom = zoom,
        zoomMin = zoomMin,
        zoomMax = zoomMax,
        zoomStops = zoomStops,
        onExpandChanged = onExpandChanged,
        onZoomChange = onZoomChange
    )
    val displayZoom = wheelState.displayZoom
    val stops = wheelState.stops
    val safeMin = wheelState.safeMin
    val safeMax = wheelState.safeMax

    // Single stable gesture container so horizontal drag never cancels when wheel expands!
    Box(
        modifier = Modifier
            .pointerInput(safeMin, safeMax, stops) {
                val tracker = VelocityTracker()
                detectHorizontalDragGestures(
                    onDragStart = {
                        tracker.resetTracking()
                        wheelState.startDrag(expandNow = true)
                    },
                    onDragEnd = {
                        val vx = tracker.calculateVelocity().x
                        wheelState.finishDragWithInertia(-vx, 300.dp.toPx())
                    },
                    onDragCancel = { wheelState.cancelDrag() }
                ) { change, dragAmount ->
                    change.consume()
                    tracker.addPosition(change.uptimeMillis, change.position)
                    // Dragging LEFT (negative dx) rotates arc left -> increases zoom (stock Xiaomi feel)
                    wheelState.stepDrag(-dragAmount, 300.dp.toPx())
                }
            },
        contentAlignment = Alignment.Center
    ) {
        if (expanded) {
            Column(
                modifier = Modifier.semantics { contentDescription = "portrait_zoom_wheel" },
                horizontalAlignment = Alignment.CenterHorizontally,
                verticalArrangement = Arrangement.spacedBy(4.dp)
            ) {
                Box(
                    modifier = Modifier
                        .clip(RoundedCornerShape(12.dp))
                        .background(Color.Black.copy(alpha = 0.68f))
                        .border(0.9.dp, CameraGold.copy(alpha = 0.72f), RoundedCornerShape(12.dp))
                        .padding(horizontal = 9.dp, vertical = 3.dp),
                    contentAlignment = Alignment.Center
                ) {
                    Text(
                        text = "${"%.1f".format(displayZoom)}×",
                        color = CameraGold,
                        fontSize = 13.sp,
                        fontWeight = FontWeight.Bold,
                        fontFamily = FontFamily.Monospace,
                        maxLines = 1,
                        softWrap = false
                    )
                }

                Box(
                    modifier = Modifier
                        .width(308.dp)
                        .height(74.dp)
                        .clip(RoundedCornerShape(24.dp))
                ) {
                    Canvas(modifier = Modifier.fillMaxSize()) {
                        val curFrac = wheelState.currentFrac
                        val cx = size.width / 2f
                        val radius = 340.dp.toPx()
                        val cy = radius + 12.dp.toPx()

                        drawCircle(
                            color = Color.Black.copy(alpha = 0.56f),
                            radius = radius,
                            center = Offset(cx, cy)
                        )
                        drawCircle(
                            color = Color.White.copy(alpha = 0.18f),
                            radius = radius,
                            center = Offset(cx, cy),
                            style = Stroke(width = 0.9.dp.toPx())
                        )

                        // HyperOS 6.7 `HorizontalScaleZoomView`: 140° full span, 10 subdivisions per major stop
                        val segCount = (wheelState.anchors.size - 1).coerceAtLeast(1)
                        val totalTicks = segCount * 10
                        val totalSpanDeg = 140.0
                        val visibleHalfDeg = 25.0
                        for (i in 0..totalTicks) {
                            val f = i.toFloat() / totalTicks
                            val angleDeg = (f - curFrac) * totalSpanDeg
                            if (abs(angleDeg) > visibleHalfDeg) continue
                            val rad = (angleDeg - 90.0) * PI / 180.0
                            val cosA = cos(rad).toFloat()
                            val sinA = sin(rad).toFloat()
                            val isMajor = i % 10 == 0
                            val isMid = i % 5 == 0 && !isMajor
                            val tickLen = when {
                                isMajor -> 16.dp.toPx()
                                isMid -> 11.dp.toPx()
                                else -> 7.dp.toPx()
                            }
                            val outerR = radius - 6.dp.toPx()
                            val innerR = outerR - tickLen
                            val fade = (1f - (abs(angleDeg) / visibleHalfDeg).toFloat()).coerceIn(0.14f, 1f)
                            drawLine(
                                color = (if (isMajor) CameraGold else Color.White)
                                    .copy(alpha = (if (isMajor) 0.95f else if (isMid) 0.72f else 0.46f) * fade),
                                start = Offset(cx + cosA * outerR, cy + sinA * outerR),
                                end = Offset(cx + cosA * innerR, cy + sinA * innerR),
                                strokeWidth = if (isMajor) 2.0.dp.toPx() else 1.1.dp.toPx(),
                                cap = StrokeCap.Round
                            )
                        }

                        // Fixed top center golden needle
                        drawLine(
                            color = CameraGold,
                            start = Offset(cx, 6.dp.toPx()),
                            end = Offset(cx, 28.dp.toPx()),
                            strokeWidth = 2.4.dp.toPx(),
                            cap = StrokeCap.Round
                        )
                    }
                }
            }
        } else {
            val closestStop = stops.minByOrNull { abs(it - displayZoom) } ?: stops.first()
            Row(
                modifier = Modifier
                    .semantics { contentDescription = "portrait_zoom_pill" }
                    .clip(CircleShape)
                    .background(Color(0x661C1C20))
                    .border(0.85.dp, Color.White.copy(alpha = 0.22f), CircleShape)
                    .padding(horizontal = 6.dp, vertical = 4.dp),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(6.dp)
            ) {
                stops.forEach { preset ->
                    val isSelected = preset == closestStop
                    val dotSize by animateDpAsState(
                        targetValue = if (isSelected) 35.dp else 26.dp,
                        animationSpec = spring(stiffness = Spring.StiffnessMediumLow, dampingRatio = 0.78f),
                        label = "zoomDotSize"
                    )
                    val displayText = when {
                        isSelected && abs(displayZoom - preset) >= 0.08f -> "${"%.1f".format(displayZoom)}×"
                        preset == 1.0f -> if (isSelected) "1×" else "1"
                        else -> "${"%.1f".format(preset).removeSuffix(".0")}${if (isSelected) "×" else ""}"
                    }
                    Box(
                        modifier = Modifier
                            .size(dotSize)
                            .clip(CircleShape)
                            .background(if (isSelected) Color(0xCC000000) else Color(0x59000000))
                            .then(
                                if (isSelected) Modifier.border(1.2.dp, CameraGold, CircleShape)
                                else Modifier
                            )
                            .pointerInput(preset, isSelected, safeMin, safeMax) {
                                detectTapGestures(
                                    onTap = {
                                        if (isSelected && safeMax > safeMin + 0.05f) {
                                            onExpandChanged(true)
                                        } else {
                                            wheelState.animateToStop(preset)
                                        }
                                    },
                                    onLongPress = {
                                        if (safeMax > safeMin + 0.05f) {
                                            view.performHapticFeedback(HapticFeedbackConstants.LONG_PRESS)
                                            wheelState.startDrag(expandNow = true)
                                        }
                                    }
                                )
                            },
                        contentAlignment = Alignment.Center
                    ) {
                        Text(
                            text = displayText,
                            color = if (isSelected) CameraGold else Color(0xFFE6EAF0),
                            fontSize = if (isSelected) 11.5.sp else 10.sp,
                            fontWeight = if (isSelected) FontWeight.Bold else FontWeight.Medium,
                            maxLines = 1,
                            softWrap = false
                        )
                    }
                }
            }
        }
    }
}

/**
 * HyperOS-style animated sliding segmented selector bar (white indicator pill glides smoothly!).
 * When [scrollable] is true, automatically scrolls so the selected item sits centered on open and tap.
 */
@Composable
private fun HyperOsSegmentedBar(
    labels: List<String>,
    selectedIndex: Int,
    onSelect: (Int) -> Unit,
    scrollable: Boolean = false,
    minItemWidthDp: Int = 0,
) {
    if (labels.isEmpty()) return
    val safeIdx = selectedIndex.coerceIn(0, labels.lastIndex)
    val density = LocalDensity.current
    val scrollState = rememberScrollState()
    var viewportWidthPx by remember { mutableIntStateOf(0) }
    var hasCenteredInitial by remember { mutableStateOf(false) }
    val itemBounds = remember(labels.size) { mutableStateMapOf<Int, Pair<Float, Float>>() }
    val targetBounds = itemBounds[safeIdx]
    val indicatorX by animateDpAsState(
        targetValue = with(density) { (targetBounds?.first ?: 0f).toDp() },
        animationSpec = spring(stiffness = Spring.StiffnessMediumLow, dampingRatio = 0.82f),
        label = "segX"
    )
    val indicatorW by animateDpAsState(
        targetValue = with(density) { (targetBounds?.second ?: 0f).toDp() },
        animationSpec = spring(stiffness = Spring.StiffnessMediumLow, dampingRatio = 0.82f),
        label = "segW"
    )

    if (scrollable) {
        LaunchedEffect(safeIdx, targetBounds, viewportWidthPx, scrollState.maxValue) {
            val bounds = targetBounds ?: return@LaunchedEffect
            if (viewportWidthPx <= 0 || scrollState.maxValue <= 0) return@LaunchedEffect
            val itemCenterPx = bounds.first + bounds.second / 2f
            val targetScroll = (itemCenterPx - viewportWidthPx / 2f).roundToInt().coerceIn(0, scrollState.maxValue)
            if (!hasCenteredInitial) {
                hasCenteredInitial = true
                scrollState.scrollTo(targetScroll)
            } else {
                scrollState.animateScrollTo(targetScroll)
            }
        }
    }

    Box(
        modifier = Modifier
            .fillMaxWidth()
            .onSizeChanged { viewportWidthPx = it.width }
            .clip(RoundedCornerShape(14.dp))
            .background(Color(0x5C000000))
            .then(
                if (scrollable) {
                    Modifier
                        .graphicsLayer(compositingStrategy = CompositingStrategy.Offscreen)
                        .drawWithContent {
                            drawContent()
                            val fadeW = 24.dp.toPx().coerceAtMost(size.width * 0.18f)
                            if (scrollState.canScrollForward && fadeW > 1f) {
                                drawRect(
                                    brush = Brush.horizontalGradient(
                                        colors = listOf(Color.Black, Color.Transparent),
                                        startX = size.width - fadeW,
                                        endX = size.width
                                    ),
                                    blendMode = BlendMode.DstIn
                                )
                            }
                            if (scrollState.canScrollBackward && fadeW > 1f) {
                                drawRect(
                                    brush = Brush.horizontalGradient(
                                        colors = listOf(Color.Transparent, Color.Black),
                                        startX = 0f,
                                        endX = fadeW
                                    ),
                                    blendMode = BlendMode.DstIn
                                )
                            }
                        }
                        .horizontalScroll(scrollState)
                } else Modifier
            )
            .padding(4.dp)
    ) {
        if (targetBounds != null && indicatorW > 0.dp) {
            Box(
                modifier = Modifier
                    .offset(x = indicatorX)
                    .width(indicatorW)
                    .height(32.dp)
                    .clip(RoundedCornerShape(10.dp))
                    .background(Color.White)
            )
        }
        Row(
            modifier = if (scrollable) Modifier else Modifier.fillMaxWidth(),
            horizontalArrangement = Arrangement.spacedBy(4.dp),
            verticalAlignment = Alignment.CenterVertically
        ) {
            labels.forEachIndexed { idx, label ->
                val isSelected = idx == safeIdx
                val textColor by animateColorAsState(
                    targetValue = if (isSelected) Color.Black else Color.White.copy(alpha = 0.85f),
                    label = "segText"
                )
                Box(
                    modifier = Modifier
                        .then(if (scrollable) Modifier else Modifier.weight(1f))
                        .then(if (scrollable && minItemWidthDp > 0) Modifier.widthIn(min = minItemWidthDp.dp) else Modifier)
                        .height(32.dp)
                        .onGloballyPositioned { coords ->
                            itemBounds[idx] = coords.positionInParent().x to coords.size.width.toFloat()
                        }
                        .clip(RoundedCornerShape(10.dp))
                        .clickable { onSelect(idx) }
                        .padding(horizontal = if (scrollable) 16.dp else 4.dp),
                    contentAlignment = Alignment.Center
                ) {
                    Text(
                        text = label,
                        color = textColor,
                        fontSize = 12.sp,
                        fontWeight = if (isSelected) FontWeight.Bold else FontWeight.Medium,
                        maxLines = 1,
                        softWrap = false
                    )
                }
            }
            if (scrollable) {
                Spacer(Modifier.width(8.dp))
            }
        }
    }
}

/**
 * Authentic Xiaomi HyperOS Camera 6.7 top-down expanding control sheet:
 * - Animated sliding Resolution & FPS HyperOS segmented controls
 * - Horizontal sliders for manual Exposure (EV) and Focus (AF/MF)
 * - Miuix + Gaussian Blur / OS4 Liquid Glass: localized real-time backdrop blur
 * - Material 3 Expressive: solid opaque dark camera surface (NO blur!)
 */
@Composable
private fun XiaomiCameraTopControlSheet(
    camView: CameraViewModel,
    ipAddress: String,
    port: Int,
    isServerRunning: Boolean,
    liveFps: Int,
    isLandscape: Boolean,
    backdrop: LayerBackdrop?,
    onDismiss: () -> Unit,
) {
    val strings = LocalAppStrings.current
    val themeConfig = LocalAwaThemeConfig.current
    val isMiuix = themeConfig.uiEngine == UiEngine.MIUIX
    val settings by camView.settings
    val aspectRatio by camView.previewAspectRatio
    val sheetShape = RoundedCornerShape(bottomStart = 28.dp, bottomEnd = 28.dp)

    val themePrimary = if (isMiuix) MiuixTheme.colorScheme.primary else MaterialTheme.colorScheme.primary
    val useLiquidGlass = isMiuix && themeConfig.effectiveLiquidGlass
    val useHyperFrost = isMiuix && themeConfig.effectiveBlur

    // Clean, artifact-free HyperOS dark frosted surface (avoids muddy LayerBackdrop bleed over TextureView/SurfaceView)
    val sheetSurfaceModifier = when {
        useHyperFrost -> Modifier
            .clip(sheetShape)
            .background(
                Brush.verticalGradient(
                    colors = if (useLiquidGlass) {
                        listOf(
                            Color(0xF015171E),
                            Color(0xEB111218),
                            themePrimary.copy(alpha = 0.10f).compositeOver(Color(0xEB111217))
                        )
                    } else {
                        listOf(Color(0xF214151A), Color(0xEB101115))
                    }
                )
            )
            .border(
                width = if (useLiquidGlass) 1.dp else 0.75.dp,
                brush = if (useLiquidGlass) {
                    Brush.linearGradient(
                        listOf(
                            Color.White.copy(alpha = 0.28f),
                            themePrimary.copy(alpha = 0.18f),
                            Color.White.copy(alpha = 0.12f)
                        )
                    )
                } else {
                    Brush.linearGradient(listOf(Color(0x26FFFFFF), Color(0x14FFFFFF)))
                },
                shape = sheetShape
            )
        else -> Modifier
            // M3E (strictly solid opaque) or Miuix blur OFF: Xiaomi Camera 6.7 solid #141416
            .clip(sheetShape)
            .background(Color(0xFF141416))
            .border(0.75.dp, Color(0x1AFFFFFF), sheetShape)
    }

    val primaryControls: @Composable () -> Unit = {
        Column(verticalArrangement = Arrangement.spacedBy(if (isLandscape) 10.dp else 13.dp)) {
            // Row 1: Actual Resolution selector (e.g. 1280x720, 1920x1080)
            Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
                Text(
                    text = strings.resolution,
                    color = Color.White.copy(alpha = 0.65f),
                    fontSize = 11.5.sp,
                    fontWeight = FontWeight.Medium
                )
                val resLabels = remember(settings.supportedResolutions) {
                    settings.supportedResolutions.map { it.key }
                }
                val resIdx = settings.supportedResolutions.indexOf(settings.resolution).coerceAtLeast(0)
                HyperOsSegmentedBar(
                    labels = resLabels,
                    selectedIndex = resIdx,
                    onSelect = { idx -> settings.supportedResolutions.getOrNull(idx)?.let(camView::setResolution) },
                    scrollable = true,
                    minItemWidthDp = 96
                )
            }

            // Row 2: FPS selector (AUTO displays live adaptive FPS; scrollable so selected FPS centers on open!)
            Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
                Text(
                    text = strings.frameRate,
                    color = Color.White.copy(alpha = 0.65f),
                    fontSize = 11.5.sp,
                    fontWeight = FontWeight.Medium
                )
                val fpsChoices = remember { listOf(0, 60, 30, 25, 20, 15) }
                val fpsLabels = remember(liveFps) {
                    fpsChoices.map { fps ->
                        if (fps == 0) {
                            if (liveFps > 0) "A($liveFps)" else "AUTO"
                        } else "$fps"
                    }
                }
                val fpsIdx = fpsChoices.indexOf(settings.targetFps).coerceAtLeast(0)
                HyperOsSegmentedBar(
                    labels = fpsLabels,
                    selectedIndex = fpsIdx,
                    onSelect = { idx -> camView.setTargetFps(fpsChoices[idx]) },
                    scrollable = true,
                    minItemWidthDp = 70
                )
            }

            // Row 3: Aspect Ratio selector (1:1 / 4:3 / 16:9 / Wide / Full; default Full)
            Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
                Text(
                    text = strings.aspectRatioTitle,
                    color = Color.White.copy(alpha = 0.65f),
                    fontSize = 11.5.sp,
                    fontWeight = FontWeight.Medium
                )
                val ratioChoices = remember { CameraViewModel.PreviewAspectRatio.entries }
                val ratioLabels = remember(strings) {
                    listOf("1:1", "4:3", "16:9", strings.aspectWide, strings.aspectFull)
                }
                val ratioIdx = ratioChoices.indexOf(aspectRatio).coerceAtLeast(0)
                HyperOsSegmentedBar(
                    labels = ratioLabels,
                    selectedIndex = ratioIdx,
                    onSelect = { idx -> camView.setPreviewAspectRatio(ratioChoices[idx]) },
                    scrollable = false
                )
            }
        }
    }

    val manualSliders: @Composable () -> Unit = {
        Column(verticalArrangement = Arrangement.spacedBy(if (isLandscape) 10.dp else 12.dp)) {
            if (settings.exposureRange.last > settings.exposureRange.first) {
                Column(verticalArrangement = Arrangement.spacedBy(2.dp)) {
                    Row(
                        modifier = Modifier.fillMaxWidth(),
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.SpaceBetween
                    ) {
                        Text(
                            text = strings.exposure,
                            color = Color.White.copy(alpha = 0.68f),
                            fontSize = 11.5.sp,
                            fontWeight = FontWeight.Medium
                        )
                        val evLabel = if (settings.exposureIndex > 0) "+${settings.exposureIndex}" else "${settings.exposureIndex}"
                        Box(
                            modifier = Modifier
                                .clip(RoundedCornerShape(8.dp))
                                .background(Color.White.copy(alpha = 0.10f))
                                .clickable { camView.setExposure(0) }
                                .padding(horizontal = 8.dp, vertical = 2.dp)
                        ) {
                            Text(
                                text = "$evLabel EV",
                                color = if (settings.exposureIndex != 0) CameraGold else Color.White.copy(alpha = 0.85f),
                                fontSize = 11.sp,
                                fontFamily = FontFamily.Monospace,
                                fontWeight = FontWeight.SemiBold
                            )
                        }
                    }
                    Slider(
                        value = settings.exposureIndex.toFloat(),
                        onValueChange = { camView.setExposure(it.roundToInt()) },
                        valueRange = settings.exposureRange.first.toFloat()..settings.exposureRange.last.toFloat(),
                        colors = SliderDefaults.colors(
                            thumbColor = CameraGold,
                            activeTrackColor = CameraGold,
                            inactiveTrackColor = Color.White.copy(alpha = 0.22f)
                        ),
                        modifier = Modifier.fillMaxWidth().height(28.dp)
                    )
                }
            }

            Column(verticalArrangement = Arrangement.spacedBy(2.dp)) {
                Row(
                    modifier = Modifier.fillMaxWidth(),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.SpaceBetween
                ) {
                    Text(
                        text = if (settings.focusMode == CameraViewModel.FocusMode.MANUAL) strings.manualFocus else strings.autoFocus,
                        color = Color.White.copy(alpha = 0.68f),
                        fontSize = 11.5.sp,
                        fontWeight = FontWeight.Medium
                    )
                    Row(
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.spacedBy(6.dp)
                    ) {
                        val isManual = settings.focusMode == CameraViewModel.FocusMode.MANUAL
                        Box(
                            modifier = Modifier
                                .clip(RoundedCornerShape(8.dp))
                                .background(if (!isManual) CameraGold else Color.White.copy(alpha = 0.10f))
                                .clickable { camView.setAutoFocus() }
                                .padding(horizontal = 9.dp, vertical = 2.dp)
                        ) {
                            Text(
                                text = "AF",
                                color = if (!isManual) Color.Black else Color.White.copy(alpha = 0.85f),
                                fontSize = 11.sp,
                                fontWeight = FontWeight.Bold
                            )
                        }
                        if (isManual) {
                            Text(
                                text = "${(settings.focusDistance * 100f).roundToInt()}%",
                                color = CameraGold,
                                fontSize = 11.sp,
                                fontFamily = FontFamily.Monospace,
                                fontWeight = FontWeight.SemiBold
                            )
                        }
                    }
                }
                Slider(
                    value = settings.focusDistance,
                    onValueChange = { camView.setFocusDistance(it) },
                    valueRange = 0f..1f,
                    colors = SliderDefaults.colors(
                        thumbColor = if (settings.focusMode == CameraViewModel.FocusMode.MANUAL) CameraGold else Color.White.copy(alpha = 0.7f),
                        activeTrackColor = if (settings.focusMode == CameraViewModel.FocusMode.MANUAL) CameraGold else Color.White.copy(alpha = 0.45f),
                        inactiveTrackColor = Color.White.copy(alpha = 0.22f)
                    ),
                    modifier = Modifier.fillMaxWidth().height(28.dp)
                )
            }
        }
    }

    Column(
        modifier = Modifier
            .fillMaxWidth()
            .then(sheetSurfaceModifier)
            .pointerInput(Unit) {
                detectVerticalDragGestures { _, dragAmount ->
                    if (dragAmount < -18f) onDismiss()
                }
            }
            .displayCutoutPadding()
            .verticalScroll(rememberScrollState())
            .padding(horizontal = 20.dp, vertical = if (isLandscape) 10.dp else 14.dp),
        verticalArrangement = Arrangement.spacedBy(if (isLandscape) 10.dp else 13.dp)
    ) {
        // Header row: live address + close button
        Row(
            modifier = Modifier.fillMaxWidth(),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.SpaceBetween
        ) {
            Text(
                text = if (isServerRunning) "$ipAddress:$port" else strings.stopped,
                color = Color.White.copy(alpha = 0.72f),
                fontSize = 12.sp,
                fontFamily = FontFamily.Monospace
            )
            Box(
                modifier = Modifier
                    .size(30.dp)
                    .clip(CircleShape)
                    .background(Color.White.copy(alpha = 0.12f))
                    .clickable(onClick = onDismiss),
                contentAlignment = Alignment.Center
            ) {
                Icon(
                    imageVector = AwaIcons.Close,
                    contentDescription = strings.close,
                    tint = Color.White,
                    modifier = Modifier.size(16.dp)
                )
            }
        }

        // Adaptive layout: compact 2-column grid in Landscape; sleek vertical stack in Portrait
        if (isLandscape) {
            Row(
                modifier = Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.spacedBy(18.dp),
                verticalAlignment = Alignment.Top
            ) {
                Box(modifier = Modifier.weight(1.15f)) { primaryControls() }
                Box(modifier = Modifier.weight(0.85f)) { manualSliders() }
            }
        } else {
            primaryControls()
            manualSliders()
        }

        // Bottom drag handle pill (stock Xiaomi Camera sheet affordance)
        Box(
            modifier = Modifier
                .align(Alignment.CenterHorizontally)
                .width(36.dp)
                .height(4.dp)
                .clip(CircleShape)
                .background(Color.White.copy(alpha = 0.28f))
                .clickable(onClick = onDismiss)
        )
    }
}

/**
 * Authentic Xiaomi HyperOS Camera circular focus reticle with 4 inner crosshair ticks
 * and an inline vertical exposure drag bar (with live drag accumulator so EV responds smoothly!).
 */
@Composable
private fun XiaomiFocusReticle(
    point: Offset,
    viewportSize: IntSize,
    focusTick: Long,
    exposureIndex: Int,
    exposureRange: IntRange,
    onExposureChange: (Int) -> Unit,
    modifier: Modifier = Modifier,
) {
    val density = LocalDensity.current
    var appeared by remember(focusTick) { mutableStateOf(false) }
    LaunchedEffect(focusTick) { appeared = true }
    val scale by animateFloatAsState(
        targetValue = if (appeared) 1f else 1.28f,
        animationSpec = spring(stiffness = Spring.StiffnessMediumLow, dampingRatio = Spring.DampingRatioMediumBouncy),
        label = "focusScale"
    )

    val currentEv by rememberUpdatedState(exposureIndex)
    val ringSizeDp = 72.dp
    val ringPx = with(density) { ringSizeDp.roundToPx() }
    val halfRingPx = ringPx / 2
    val hasEvSlider = exposureRange.last > exposureRange.first
    val evBarWidthPx = if (hasEvSlider) with(density) { 42.dp.roundToPx() } else 0
    val totalWidthPx = ringPx + evBarWidthPx
    val totalHeightPx = if (hasEvSlider) with(density) { 94.dp.roundToPx() } else ringPx
    val halfHeightPx = totalHeightPx / 2
    val minEv = exposureRange.first
    val maxEv = maxOf(exposureRange.last, minEv + 1)
    val evFraction = ((exposureIndex - minEv).toFloat() / (maxEv - minEv).toFloat()).coerceIn(0f, 1f)
    val evOnLeft = hasEvSlider && viewportSize.width > 0 && (point.x + halfRingPx + evBarWidthPx + 8 > viewportSize.width)
    val maxX = (viewportSize.width - totalWidthPx - 8).coerceAtLeast(8)
    val maxY = (viewportSize.height - totalHeightPx - 8).coerceAtLeast(8)
    val rawX = if (evOnLeft) {
        point.x.roundToInt() - halfRingPx - evBarWidthPx
    } else {
        point.x.roundToInt() - halfRingPx
    }
    val xOffset = if (viewportSize.width > 0) rawX.coerceIn(8, maxX) else rawX.coerceAtLeast(8)
    val rawY = point.y.roundToInt() - halfHeightPx
    val yOffset = if (viewportSize.height > 0) rawY.coerceIn(8, maxY) else rawY.coerceAtLeast(8)

    val reticleRing: @Composable () -> Unit = {
        Canvas(modifier = Modifier.size(ringSizeDp)) {
            val strokePx = 1.6.dp.toPx()
            val tickLen = 6.dp.toPx()
            val radius = size.minDimension / 2f - strokePx
            drawCircle(
                color = CameraGold,
                radius = radius,
                style = Stroke(width = strokePx)
            )
            drawLine(CameraGold, Offset(center.x, strokePx), Offset(center.x, strokePx + tickLen), strokePx)
            drawLine(CameraGold, Offset(center.x, size.height - strokePx), Offset(center.x, size.height - strokePx - tickLen), strokePx)
            drawLine(CameraGold, Offset(strokePx, center.y), Offset(strokePx + tickLen, center.y), strokePx)
            drawLine(CameraGold, Offset(size.width - strokePx, center.y), Offset(size.width - strokePx - tickLen, center.y), strokePx)
        }
    }

    val evSlider: @Composable () -> Unit = {
        if (exposureRange.last > exposureRange.first) {
            Box(
                modifier = Modifier
                    .width(34.dp)
                    .height(94.dp)
                    .pointerInput(exposureRange) {
                        var accumPx = 0f
                        val pxPerStep = (94.dp.toPx() / (maxEv - minEv).coerceAtLeast(1).toFloat()).coerceIn(4f, 18f)
                        detectVerticalDragGestures(
                            onDragEnd = { accumPx = 0f },
                            onDragCancel = { accumPx = 0f }
                        ) { change, dragAmount ->
                            change.consume()
                            accumPx -= dragAmount
                            val steps = (accumPx / pxPerStep).toInt()
                            if (steps != 0) {
                                accumPx -= steps * pxPerStep
                                onExposureChange((currentEv + steps).coerceIn(minEv, maxEv))
                            }
                        }
                    },
                contentAlignment = Alignment.Center
            ) {
                Canvas(modifier = Modifier.fillMaxSize()) {
                    val lineX = size.width / 2f
                    val topY = 10.dp.toPx()
                    val botY = size.height - 10.dp.toPx()
                    val knobY = botY - (botY - topY) * evFraction
                    drawLine(
                        color = CameraGold.copy(alpha = 0.55f),
                        start = Offset(lineX, topY),
                        end = Offset(lineX, botY),
                        strokeWidth = 1.6.dp.toPx()
                    )
                    // Xiaomi sun knob
                    drawCircle(
                        color = CameraGold,
                        radius = 5.dp.toPx(),
                        center = Offset(lineX, knobY)
                    )
                }
            }
        }
    }

    Row(
        modifier = modifier
            .offset { IntOffset(xOffset, yOffset) }
            .semantics { contentDescription = "focus_reticle" }
            .scale(scale),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(8.dp)
    ) {
        if (evOnLeft) {
            evSlider()
            reticleRing()
        } else {
            reticleRing()
            evSlider()
        }
    }
}

@Composable
private fun BareCameraTopIcon(
    icon: ImageVector,
    contentDescription: String,
    tint: Color = Color.White,
    enabled: Boolean = true,
    onClick: () -> Unit,
) {
    Box(
        modifier = Modifier
            .size(40.dp)
            .clip(CircleShape)
            .clickable(enabled = enabled, onClick = onClick),
        contentAlignment = Alignment.Center
    ) {
        Icon(
            imageVector = icon,
            contentDescription = contentDescription,
            tint = tint,
            modifier = Modifier.size(22.dp)
        )
    }
}

@Composable
private fun CameraShutterButton(
    isServerRunning: Boolean,
    isCameraInvoked: Boolean,
    diameter: Dp = 76.dp,
    onClick: () -> Unit,
) {
    val scale = diameter.value / 76f
    val innerSize by animateDpAsState(
        targetValue = if (isCameraInvoked) (26f * scale).dp else (56f * scale).dp,
        animationSpec = spring(stiffness = Spring.StiffnessMediumLow, dampingRatio = 0.78f),
        label = "shutterSize"
    )
    val innerRadius by animateDpAsState(
        targetValue = if (isCameraInvoked) (7f * scale).dp else (28f * scale).dp,
        animationSpec = spring(stiffness = Spring.StiffnessMediumLow, dampingRatio = 0.78f),
        label = "shutterRadius"
    )
    val innerColor by animateColorAsState(
        targetValue = if (isServerRunning) AccentRed else AccentRed.copy(alpha = 0.45f),
        label = "shutterColor"
    )

    Box(
        modifier = Modifier
            .size(diameter)
            .semantics { contentDescription = "shutter_button" }
            .clip(CircleShape)
            .border(3.2.dp, Color.White.copy(alpha = if (isServerRunning) 0.96f else 0.55f), CircleShape)
            .background(Color.Black.copy(alpha = 0.22f))
            .clickable(onClick = onClick),
        contentAlignment = Alignment.Center
    ) {
        Box(
            modifier = Modifier
                .size(innerSize)
                .clip(RoundedCornerShape(innerRadius))
                .background(innerColor)
        )
    }
}

@Composable
private fun StreamTelemetryHud(
    config: StreamConfig,
    stats: StreamStats,
    liveFps: Int,
    engineState: StreamEngineState,
    isMiuix: Boolean,
) {
    val shownFps = if (stats.fps > 0) stats.fps else liveFps
    val videoRateText = if (stats.videoBitrateKbps >= 1000) {
        "${"%.1f".format(stats.videoBitrateKbps / 1000.0)}M"
    } else {
        "${stats.videoBitrateKbps}k"
    }
    val audioRateText = if (stats.audioBitrateKbps > 0) " · A ${stats.audioBitrateKbps}k" else ""
    val latencyText = when {
        stats.rttMs != null -> " · RTT ${stats.rttMs}ms"
        stats.avSyncOffsetMs != null -> " · Sync -${stats.avSyncOffsetMs}ms"
        else -> ""
    }
    val statusDotColor = when (engineState) {
        StreamEngineState.STREAMING -> AccentEmerald
        StreamEngineState.PREPARING, StreamEngineState.LISTENING -> CameraGold
        StreamEngineState.ERROR -> AccentRed
        StreamEngineState.IDLE -> Color.White.copy(alpha = 0.6f)
    }
    val containerColor = if (isMiuix) Color.Black.copy(alpha = 0.56f) else Color(0xD916181D)

    Row(
        modifier = Modifier
            .clip(RoundedCornerShape(14.dp))
            .background(containerColor)
            .border(0.75.dp, Color.White.copy(alpha = 0.16f), RoundedCornerShape(14.dp))
            .padding(horizontal = 10.dp, vertical = 5.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(6.dp)
    ) {
        Box(
            modifier = Modifier
                .size(6.dp)
                .clip(CircleShape)
                .background(statusDotColor)
        )
        Text(
            text = "${config.shortProtocolBadge} ${config.videoCodec.name} · ${shownFps}fps · V $videoRateText$audioRateText$latencyText",
            color = Color.White.copy(alpha = 0.92f),
            fontSize = 10.5.sp,
            lineHeight = 13.sp,
            fontFamily = FontFamily.Monospace,
            fontWeight = FontWeight.Medium,
            maxLines = 1,
            softWrap = false,
            overflow = TextOverflow.Ellipsis
        )
    }
}

@Composable
private fun SourceModeSwitcherPill(
    selectedSource: StreamSource,
    cameraLabel: String,
    screenLabel: String,
    onSelect: (StreamSource) -> Unit,
) {
    Row(
        modifier = Modifier
            .clip(RoundedCornerShape(22.dp))
            .background(Color.Black.copy(alpha = 0.54f))
            .border(0.8.dp, Color.White.copy(alpha = 0.18f), RoundedCornerShape(22.dp))
            .padding(3.dp),
        horizontalArrangement = Arrangement.spacedBy(4.dp),
        verticalAlignment = Alignment.CenterVertically
    ) {
        listOf(
            Triple(StreamSource.CAMERA, AwaIcons.Videocam, cameraLabel),
            Triple(StreamSource.SCREEN, AwaIcons.ScreenShare, screenLabel)
        ).forEach { (source, icon, desc) ->
            val selected = source == selectedSource
            Box(
                modifier = Modifier
                    .size(width = 44.dp, height = 34.dp)
                    .clip(RoundedCornerShape(17.dp))
                    .background(if (selected) CameraGold else Color.Transparent)
                    .clickable { if (!selected) onSelect(source) },
                contentAlignment = Alignment.Center
            ) {
                Icon(
                    imageVector = icon,
                    contentDescription = desc,
                    tint = if (selected) Color.Black else Color.White.copy(alpha = 0.85f),
                    modifier = Modifier.size(19.dp)
                )
            }
        }
    }
}

@Composable
private fun ScreenMirrorStandbyScene(
    isMirroring: Boolean,
    isClientStreaming: Boolean,
    streamConfig: StreamConfig,
    ipAddress: String,
    activeScreenSize: android.util.Size?,
    compact: Boolean = false,
) {
    val strings = LocalAppStrings.current
    val endpointText = streamConfig.serverEndpointPreview(ipAddress)
        ?: RootEncoderConfigMapper.resolveTargetPushUrl(streamConfig)?.ifBlank { null }
        ?: "${streamConfig.shortProtocolBadge} · --"
    val canvasText = activeScreenSize?.let { "${it.width}×${it.height}" }
        ?: streamConfig.screenResolutionKey.replace("x", "×")

    Box(
        modifier = Modifier
            .fillMaxSize()
            .background(Color(0xFF0A0A0D)),
        contentAlignment = Alignment.Center
    ) {
        Column(
            modifier = Modifier
                .then(if (compact) Modifier.verticalScroll(rememberScrollState()) else Modifier)
                .semantics { contentDescription = "standby_status_card" }
                .padding(horizontal = if (compact) 18.dp else 28.dp, vertical = if (compact) 12.dp else 0.dp),
            horizontalAlignment = Alignment.CenterHorizontally,
            verticalArrangement = Arrangement.spacedBy(if (compact) 6.dp else 10.dp)
        ) {
            val badgeAccent = when {
                isClientStreaming -> AccentEmerald
                isMirroring -> CameraGold
                else -> Color.White.copy(alpha = 0.88f)
            }
            Box(
                modifier = Modifier
                    .size(if (compact) 42.dp else 48.dp)
                    .clip(CircleShape)
                    .background(badgeAccent.copy(alpha = 0.14f))
                    .border(1.dp, badgeAccent.copy(alpha = 0.36f), CircleShape),
                contentAlignment = Alignment.Center
            ) {
                Icon(
                    imageVector = AwaIcons.ScreenShare,
                    contentDescription = strings.screenReadyTitle,
                    tint = badgeAccent,
                    modifier = Modifier.size(if (compact) 22.dp else 26.dp)
                )
            }
            Text(
                text = if (isMirroring) strings.screenLiveTitle else strings.screenReadyTitle,
                color = Color.White,
                fontSize = if (compact) 16.sp else 20.sp,
                fontWeight = FontWeight.SemiBold,
                textAlign = TextAlign.Center
            )
            Text(
                text = "$endpointText · ${streamConfig.videoCodec.label} · $canvasText",
                color = CameraGold.copy(alpha = 0.92f),
                fontSize = if (compact) 11.5.sp else 12.5.sp,
                fontFamily = FontFamily.Monospace,
                textAlign = TextAlign.Center
            )
            Text(
                text = "${streamConfig.screenOrientationMode.label} · ${streamConfig.screenAudioSource.label}",
                color = Color.White.copy(alpha = 0.72f),
                fontSize = if (compact) 11.sp else 12.sp,
                textAlign = TextAlign.Center
            )
            Text(
                text = if (isMirroring) strings.screenLiveHint else strings.screenStartHint,
                color = Color.White.copy(alpha = 0.54f),
                fontSize = if (compact) 11.sp else 12.sp,
                textAlign = TextAlign.Center
            )
            if (streamConfig.screenAudioSource == ScreenAudioSource.INTERNAL ||
                streamConfig.screenAudioSource == ScreenAudioSource.MIX
            ) {
                Text(
                    text = strings.screenInternalAudioNotice,
                    color = Color.White.copy(alpha = 0.42f),
                    fontSize = 10.5.sp,
                    textAlign = TextAlign.Center
                )
            }
        }
    }
}

@Composable
private fun AmbientStandbyScene(
    isServerRunning: Boolean,
    isPreviewActive: Boolean,
    isRtsp: Boolean,
    ipAddress: String,
    port: Int,
    resKey: String,
    compact: Boolean = false,
) {
    val strings = LocalAppStrings.current
    Box(
        Modifier
            .fillMaxSize()
            .background(Color(0xFF08090B)),
        contentAlignment = Alignment.Center
    ) {
        Column(
            modifier = Modifier
                .semantics { contentDescription = "standby_status_card" }
                .clip(RoundedCornerShape(if (compact) 18.dp else 22.dp))
                .background(Color(0xFF141518))
                .border(0.75.dp, Color(0x1AFFFFFF), RoundedCornerShape(if (compact) 18.dp else 22.dp))
                .padding(
                    horizontal = if (compact) 18.dp else 24.dp,
                    vertical = if (compact) 14.dp else 18.dp
                ),
            horizontalAlignment = Alignment.CenterHorizontally
        ) {
            Row(
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(8.dp)
            ) {
                Box(
                    modifier = Modifier
                        .size(9.dp)
                        .clip(CircleShape)
                        .background(
                            when {
                                !isServerRunning -> AccentRed
                                isPreviewActive -> AccentEmerald
                                else -> CameraGold
                            }
                        )
                )
                Text(
                    text = when {
                        !isServerRunning -> strings.serverStopped
                        isPreviewActive -> strings.streamingLive
                        else -> strings.readyWaiting
                    },
                    color = Color.White,
                    fontSize = if (compact) 14.sp else 15.sp,
                    fontWeight = FontWeight.SemiBold,
                    maxLines = 1
                )
            }
            Spacer(Modifier.height(5.dp))
            Text(
                text = "${if (isRtsp) "RTSP" else "MJPEG"} · $resKey · $ipAddress:$port",
                color = Color.White.copy(alpha = 0.78f),
                fontSize = if (compact) 11.sp else 12.sp,
                fontFamily = FontFamily.Monospace,
                maxLines = 1
            )
            Spacer(Modifier.height(6.dp))
            Text(
                text = if (isRtsp) strings.tapToPreviewRtsp else strings.tapToPreviewMjpeg,
                color = Color.White.copy(alpha = 0.56f),
                fontSize = if (compact) 10.5.sp else 11.5.sp,
                textAlign = TextAlign.Center
            )
        }
    }
}

private fun requiredPermissions(): Array<String> =
    if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
        arrayOf(Manifest.permission.CAMERA, Manifest.permission.POST_NOTIFICATIONS)
    } else {
        arrayOf(Manifest.permission.CAMERA)
    }

@Composable
private fun checkPermissions(vararg permissions: String): State<Boolean> {
    val context = LocalContext.current
    val isPreview = LocalInspectionMode.current
    val state = remember { mutableStateOf(isPreview) }
    LaunchedEffect(Unit) {
        if (!isPreview) {
            while (true) {
                val granted = permissions.all {
                    ContextCompat.checkSelfPermission(context, it) == PackageManager.PERMISSION_GRANTED
                }
                if (state.value != granted) state.value = granted
                if (granted) break
                delay(500L)
            }
        }
    }
    return state
}

internal fun getLocalIpAddress(): String? {
    return try {
        val interfaces = NetworkInterface.getNetworkInterfaces()
        for (intf in interfaces) {
            val addresses = intf.inetAddresses
            for (addr in addresses) {
                if (!addr.isLoopbackAddress && addr is Inet4Address) {
                    val ip = addr.hostAddress
                    if (ip != null && !ip.startsWith("169.254.")) return ip
                }
            }
        }
        null
    } catch (e: Exception) {
        Log.e("AWA", "Error getting IP address", e)
        null
    }
}
