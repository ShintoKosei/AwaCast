package nl.awa.cast.debug

import android.app.Activity
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.Paint
import android.hardware.camera2.CameraCharacteristics
import android.hardware.camera2.CameraManager
import android.media.projection.MediaProjectionManager
import android.util.Log
import android.util.Size
import android.view.Choreographer
import android.view.View
import android.view.ViewGroup
import android.widget.FrameLayout
import androidx.activity.ComponentActivity
import androidx.activity.result.ActivityResultLauncher
import androidx.activity.result.contract.ActivityResultContracts
import androidx.core.content.ContextCompat
import nl.awa.cast.viewModel.CameraViewModel
import nl.awa.cast.service.ScreenCaptureService
import nl.awa.cast.stream.AudioBitDepth
import nl.awa.cast.stream.AudioCodec
import nl.awa.cast.stream.HardwareCodecDetector
import nl.awa.cast.stream.RtspMode
import nl.awa.cast.stream.RtspTransport
import nl.awa.cast.stream.ScreenAudioSource
import nl.awa.cast.stream.StreamProtocol
import nl.awa.cast.stream.StreamSource
import nl.awa.cast.stream.VideoCodec
import org.json.JSONArray
import org.json.JSONObject
import java.io.File

/**
 * Debug-only in-process automation receiver + LTPO high-refresh stimulus overlay.
 * Instantiated strictly inside `if (BuildConfig.DEBUG)` from [nl.awa.cast.MainActivity].
 */
class DebugStreamAutomation(
    private val activity: ComponentActivity,
    private val camView: CameraViewModel,
) {
    companion object {
        const val ACTION = "nl.awa.cast.dev.DEBUG_APPLY_STREAM_CONFIG"
        private const val TAG = "AWA-DebugAuto"
        private const val PROBE_TAG = "AWA-DebugProbe"
    }

    private var registered = false
    private var stimulusView: LtpoHighRefreshStimulusView? = null
    private val projectionLauncher: ActivityResultLauncher<Intent> =
        activity.registerForActivityResult(ActivityResultContracts.StartActivityForResult()) { res ->
            if (res.resultCode == Activity.RESULT_OK && res.data != null) {
                Log.i(TAG, "Debug MediaProjection consent granted; caching projection")
                ScreenCaptureService.startForProjection(
                    context = activity,
                    resultCode = res.resultCode,
                    data = res.data!!,
                    withMicrophone = true,
                    onReady = {
                        Log.i(TAG, "Debug ScreenCaptureService projection READY (nonNull=${ScreenCaptureService.currentProjection != null})")
                    },
                    onFailed = { err: String ->
                        Log.e(TAG, "Debug ScreenCaptureService failed: $err")
                    }
                )
            } else {
                Log.w(TAG, "Debug MediaProjection consent denied/cancelled (code=${res.resultCode})")
            }
        }

    private val receiver = object : BroadcastReceiver() {
        override fun onReceive(context: Context?, intent: Intent?) {
            if (intent?.action != ACTION) return
            val action = intent.getStringExtra("action")?.lowercase()?.trim().orEmpty()
            Log.i(TAG, "Received debug broadcast action=$action extras=${intent.extras?.keySet()}")
            activity.runOnUiThread {
                when (action) {
                    "probe" -> handleProbe()
                    "request_screen_consent" -> handleRequestScreenConsent()
                    "stimulus_on" -> {
                        val fps = intent.getIntExtra("fps", 120).coerceIn(30, 240)
                        setStimulus(enabled = true, targetFps = fps)
                    }
                    "stimulus_off" -> setStimulus(enabled = false, targetFps = 0)
                    "stop" -> {
                        val keepProj = intent.getBooleanExtra("keepProjection", true)
                        if (!keepProj) setStimulus(enabled = false, targetFps = 0)
                        camView.debugStopStream(keepScreenProjection = keepProj)
                    }
                    "start" -> handleStart(intent)
                    else -> Log.w(TAG, "Unknown debug action: $action")
                }
            }
        }
    }

    fun register() {
        if (registered) return
        val filter = IntentFilter(ACTION)
        ContextCompat.registerReceiver(activity, receiver, filter, ContextCompat.RECEIVER_EXPORTED)
        registered = true
        Log.i(TAG, "DebugStreamAutomation receiver registered ($ACTION)")
    }

    fun unregister() {
        if (!registered) return
        setStimulus(enabled = false, targetFps = 0)
        runCatching { activity.unregisterReceiver(receiver) }
        registered = false
    }

    private fun handleRequestScreenConsent() {
        if (ScreenCaptureService.currentProjection != null) {
            Log.i(TAG, "ScreenCaptureService.currentProjection already active; skipping consent dialog")
            return
        }
        val mgr = activity.getSystemService(Context.MEDIA_PROJECTION_SERVICE) as MediaProjectionManager
        projectionLauncher.launch(mgr.createScreenCaptureIntent())
    }

    private fun handleProbe() {
        val json = buildProbeJson()
        val outFile = File(activity.cacheDir, "debug_probe.json")
        runCatching { outFile.writeText(json) }
            .onFailure { Log.e(TAG, "Failed writing debug_probe.json", it) }
        Log.i(PROBE_TAG, "PROBE_JSON_START")
        Log.i(PROBE_TAG, json)
        Log.i(PROBE_TAG, "PROBE_JSON_END file=${outFile.absolutePath}")
    }

    private fun handleStart(intent: Intent) {
        val current = camView.streamConfig.value
        val source = intent.getStringExtra("source")?.let {
            runCatching { StreamSource.valueOf(it.uppercase()) }.getOrNull()
        } ?: current.source
        val protocol = intent.getStringExtra("protocol")?.let {
            runCatching { StreamProtocol.valueOf(it.uppercase()) }.getOrNull()
        } ?: current.protocol
        val videoCodec = intent.getStringExtra("videoCodec")?.let {
            runCatching { VideoCodec.valueOf(it.uppercase()) }.getOrNull()
        } ?: current.videoCodec
        val audioCodec = intent.getStringExtra("audioCodec")?.let {
            runCatching { AudioCodec.valueOf(it.uppercase()) }.getOrNull()
        } ?: current.audioCodec
        val audioBitDepth = intent.getStringExtra("audioBitDepth")?.let {
            runCatching { AudioBitDepth.valueOf(it.uppercase()) }.getOrNull()
        } ?: current.audioBitDepth
        val rtspMode = intent.getStringExtra("rtspMode")?.let {
            runCatching { RtspMode.valueOf(it.uppercase()) }.getOrNull()
        } ?: current.rtspMode
        val rtspTransport = intent.getStringExtra("rtspTransport")?.let {
            runCatching { RtspTransport.valueOf(it.uppercase()) }.getOrNull()
        } ?: current.rtspTransport
        val screenAudioSource = intent.getStringExtra("screenAudioSource")?.let {
            runCatching { ScreenAudioSource.valueOf(it.uppercase()) }.getOrNull()
        } ?: current.screenAudioSource

        val audioEnabled = intent.getBooleanExtra("audioEnabled", true)
        val mjpegStandaloneAudio = intent.getBooleanExtra("mjpegStandaloneRtspAudio", protocol == StreamProtocol.HTTP_MJPEG)
        val enhancedRtmp = intent.getBooleanExtra("enhancedRtmp", true)
        val srtLatencyMs = intent.getIntExtra("srtLatencyMs", 50)
        val fps = intent.getIntExtra("fps", 0)
        val bitrateKbps = intent.getIntExtra("bitrateKbps", 0)
        val targetUrl = intent.getStringExtra("targetUrl") ?: ""
        val resolutionPreset = intent.getStringExtra("resolutionPreset")?.uppercase()?.trim()
        val reqW = intent.getIntExtra("width", 0)
        val reqH = intent.getIntExtra("height", 0)

        val (nativeLong, nativeShort) = HardwareCodecDetector.readNativeDisplayPixels16(activity)
        val (resolvedW, resolvedH) = when {
            reqW > 0 && reqH > 0 -> reqW to reqH
            resolutionPreset == "NATIVE" -> nativeLong to nativeShort
            resolutionPreset == "1440P" || resolutionPreset == "P1440" -> 2560 to 1440
            resolutionPreset == "1080P" || resolutionPreset == "P1080" -> 1920 to 1080
            resolutionPreset == "720P" || resolutionPreset == "P720" -> 1280 to 720
            resolutionPreset == "4K" || resolutionPreset == "2160P" -> 3840 to 2160
            else -> 0 to 0
        }

        val screenResKey = if (source == StreamSource.SCREEN && resolvedW > 0 && resolvedH > 0) {
            "${maxOf(resolvedW, resolvedH)}x${minOf(resolvedW, resolvedH)}"
        } else {
            current.screenResolutionKey
        }

        var nextCfg = current.copy(
            source = source,
            protocol = protocol,
            videoCodec = videoCodec,
            audioEnabled = audioEnabled,
            audioCodec = audioCodec,
            audioBitDepth = audioBitDepth,
            rtspMode = rtspMode,
            rtspTransport = rtspTransport,
            rtspPort = intent.getIntExtra("rtspPort", 8554),
            httpPort = intent.getIntExtra("httpPort", 8080),
            mjpegStandaloneRtspAudio = mjpegStandaloneAudio,
            enhancedRtmp = enhancedRtmp,
            srtLatencyMs = srtLatencyMs,
            screenAudioSource = screenAudioSource,
            screenResolutionKey = screenResKey,
            screenTargetFps = if (source == StreamSource.SCREEN) fps else current.screenTargetFps,
        )
        if (targetUrl.isNotBlank()) {
            nextCfg = when (protocol) {
                StreamProtocol.RTSP -> nextCfg.copy(rtspPushUrl = targetUrl)
                StreamProtocol.SRT -> nextCfg.copy(srtPushUrl = targetUrl)
                StreamProtocol.RTMP -> nextCfg.copy(rtmpUrl = targetUrl)
                StreamProtocol.WEBRTC_WHIP -> nextCfg.copy(whipUrl = targetUrl)
                else -> nextCfg
            }
        }

        if (intent.hasExtra("stimulus")) {
            val enableStim = intent.getBooleanExtra("stimulus", false)
            setStimulus(enabled = enableStim, targetFps = if (fps > 0) fps else 120)
        } else if (source == StreamSource.SCREEN && stimulusView != null && fps > 0) {
            setStimulus(enabled = true, targetFps = fps)
        }

        camView.debugHotSwitchStream(
            config = nextCfg,
            cameraWidth = if (source == StreamSource.CAMERA && resolvedW > 0) resolvedW else null,
            cameraHeight = if (source == StreamSource.CAMERA && resolvedH > 0) resolvedH else null,
            cameraFps = if (source == StreamSource.CAMERA && fps > 0) fps else null,
            bitrateKbps = bitrateKbps,
        )
    }

    private fun setStimulus(enabled: Boolean, targetFps: Int) {
        val root = activity.window.decorView as? FrameLayout ?: return
        val lp = activity.window.attributes
        if (enabled) {
            lp.preferredRefreshRate = targetFps.toFloat()
            activity.window.attributes = lp
            val existing = stimulusView
            if (existing != null) {
                existing.targetFps = targetFps
            } else {
                val view = LtpoHighRefreshStimulusView(activity, targetFps)
                stimulusView = view
                root.addView(
                    view,
                    FrameLayout.LayoutParams(
                        ViewGroup.LayoutParams.MATCH_PARENT,
                        ViewGroup.LayoutParams.MATCH_PARENT
                    )
                )
            }
            Log.i(TAG, "LTPO high-refresh stimulus ON (preferredRefreshRate=${targetFps}Hz)")
        } else {
            lp.preferredRefreshRate = 0f
            activity.window.attributes = lp
            stimulusView?.let { v ->
                v.stop()
                root.removeView(v)
            }
            stimulusView = null
            Log.i(TAG, "LTPO high-refresh stimulus OFF")
        }
    }

    private fun buildProbeJson(): String {
        val hwCaps = HardwareCodecDetector.detect()
        val (nativeLong, nativeShort) = HardwareCodecDetector.readNativeDisplayPixels16(activity)
        val displayRates = HardwareCodecDetector.readSupportedDisplayRefreshRates(activity).sorted()

        val root = JSONObject()
        root.put("hw_encoders", JSONObject().apply {
            put("H264", hwCaps.h264EncoderName ?: JSONObject.NULL)
            put("H265", hwCaps.h265EncoderName ?: JSONObject.NULL)
            put("AV1", hwCaps.av1EncoderName ?: JSONObject.NULL)
        })
        root.put("display", JSONObject().apply {
            put("native_16px_long", nativeLong)
            put("native_16px_short", nativeShort)
            put("native_key", "${nativeLong}x${nativeShort}")
            put("refresh_rates", JSONArray(displayRates))
            put("max_hz", displayRates.maxOrNull() ?: 60)
        })

        // Screen capabilities per codec x [720p, 1080p, 1440p, NATIVE]
        val screenPresets = linkedMapOf(
            "720p" to (1280 to 720),
            "1080p" to (1920 to 1080),
            "1440p" to (2560 to 1440),
            "NATIVE" to (nativeLong to nativeShort),
        )
        val screenMatrix = JSONObject()
        for (codec in listOf(VideoCodec.H264, VideoCodec.H265, VideoCodec.AV1)) {
            if (!hwCaps.isHardwareSupported(codec)) continue
            val codecObj = JSONObject()
            for ((presetName, dims) in screenPresets) {
                val (w, h) = dims
                val fpsList = HardwareCodecDetector.probeSupportedFpsForCodecAndSize(
                    context = activity,
                    codec = codec,
                    width = w,
                    height = h,
                ).filter { it > 0 }.sorted()
                codecObj.put(presetName, JSONObject().apply {
                    put("width", w)
                    put("height", h)
                    put("fps", JSONArray(fpsList))
                })
            }
            screenMatrix.put(codec.name, codecObj)
        }
        root.put("screen_matrix", screenMatrix)

        // Camera2 back-facing capabilities
        val camSizes = JSONArray()
        val camFpsRanges = JSONArray()
        val camStandardPresets = JSONArray()
        runCatching {
            val cm = activity.getSystemService(Context.CAMERA_SERVICE) as CameraManager
            val backId = cm.cameraIdList.firstOrNull { id ->
                cm.getCameraCharacteristics(id).get(CameraCharacteristics.LENS_FACING) ==
                    CameraCharacteristics.LENS_FACING_BACK
            } ?: cm.cameraIdList.firstOrNull()
            if (backId != null) {
                val chars = cm.getCameraCharacteristics(backId)
                val map = chars.get(CameraCharacteristics.SCALER_STREAM_CONFIGURATION_MAP)
                val sizes = map?.getOutputSizes(android.media.MediaRecorder::class.java).orEmpty()
                val sizeSet = sizes.map { maxOf(it.width, it.height) to minOf(it.width, it.height) }.toSet()
                for ((l, s) in sizeSet.sortedWith(compareBy({ it.first }, { it.second }))) {
                    camSizes.put("${l}x${s}")
                }
                val standardCam = listOf(
                    "720p" to Size(1280, 720),
                    "1080p" to Size(1920, 1080),
                    "1440p" to Size(2560, 1440),
                    "4K" to Size(3840, 2160),
                )
                for ((label, sz) in standardCam) {
                    if ((sz.width to sz.height) in sizeSet) {
                        camStandardPresets.put(JSONObject().apply {
                            put("preset", label)
                            put("width", sz.width)
                            put("height", sz.height)
                        })
                    }
                }
                val ranges = chars.get(CameraCharacteristics.CONTROL_AE_AVAILABLE_TARGET_FPS_RANGES).orEmpty()
                for (r in ranges) {
                    camFpsRanges.put(JSONArray(listOf(r.lower, r.upper)))
                }
            }
        }
        root.put("camera", JSONObject().apply {
            put("standard_presets", camStandardPresets)
            put("fps_ranges", camFpsRanges)
            put("all_sizes_count", camSizes.length())
        })
        return root.toString()
    }

    /**
     * Minimal fullscreen Choreographer-driven moving bar so LTPO displays lock at
     * `preferredRefreshRate` (e.g. 120/144/165Hz) during screen-mirroring benchmarks.
     */
    private class LtpoHighRefreshStimulusView(
        context: Context,
        @Volatile var targetFps: Int,
    ) : View(context), Choreographer.FrameCallback {

        private val bgPaint = Paint().apply { color = Color.rgb(16, 18, 24) }
        private val barPaint = Paint().apply { color = Color.rgb(0, 230, 118) }
        private val accentPaint = Paint().apply { color = Color.rgb(41, 121, 255) }
        private val textPaint = Paint(Paint.ANTI_ALIAS_FLAG).apply {
            color = Color.WHITE
            textSize = 54f
        }
        private var frameCount = 0L
        private var posX = 0f
        private var running = true

        init {
            Choreographer.getInstance().postFrameCallback(this)
        }

        fun stop() {
            running = false
            Choreographer.getInstance().removeFrameCallback(this)
        }

        override fun doFrame(frameTimeNanos: Long) {
            if (!running) return
            frameCount++
            posX = (posX + 29f) % (width.coerceAtLeast(1000).toFloat())
            invalidate()
            Choreographer.getInstance().postFrameCallback(this)
        }

        override fun onDraw(canvas: Canvas) {
            val w = width.toFloat()
            val h = height.toFloat()
            canvas.drawRect(0f, 0f, w, h, bgPaint)
            val barW = (w * 0.14f).coerceAtLeast(80f)
            canvas.drawRect(posX, 0f, posX + barW, h, barPaint)
            val y2 = ((frameCount * 17L) % height.coerceAtLeast(1000)).toFloat()
            canvas.drawRect(0f, y2, w, y2 + 48f, accentPaint)
            canvas.drawText("AWA LTPO ${targetFps}Hz | frame=$frameCount", 48f, h * 0.5f, textPaint)
        }
    }
}
