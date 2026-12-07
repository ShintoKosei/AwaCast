package nl.awa.cast.stream

import android.content.Context
import android.hardware.display.DisplayManager
import android.hardware.display.VirtualDisplay
import android.media.projection.MediaProjection
import android.os.Handler
import android.os.Looper
import android.util.Log
import android.view.Display
import android.view.Surface
import com.pedro.library.base.Camera2Base
import org.webrtc.AudioSource
import org.webrtc.AudioTrack
import org.webrtc.Camera2Enumerator
import org.webrtc.CameraVideoCapturer
import org.webrtc.CapturerObserver
import org.webrtc.DataChannel
import org.webrtc.DefaultVideoDecoderFactory
import org.webrtc.DefaultVideoEncoderFactory
import org.webrtc.EglBase
import org.webrtc.EglRenderer
import org.webrtc.GlRectDrawer
import org.webrtc.IceCandidate
import org.webrtc.MediaConstraints
import org.webrtc.MediaStream
import org.webrtc.MediaStreamTrack
import org.webrtc.PeerConnection
import org.webrtc.PeerConnectionFactory
import org.webrtc.RTCStatsReport
import org.webrtc.RtpParameters
import org.webrtc.RtpTransceiver
import org.webrtc.SdpObserver
import org.webrtc.SessionDescription
import org.webrtc.SurfaceTextureHelper
import org.webrtc.VideoCapturer
import org.webrtc.VideoFrame
import org.webrtc.VideoSink
import org.webrtc.VideoSource
import org.webrtc.VideoTrack
import org.webrtc.audio.JavaAudioDeviceModule
import java.util.concurrent.CountDownLatch
import java.util.concurrent.ExecutorService
import java.util.concurrent.Executors
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicBoolean
import java.util.concurrent.atomic.AtomicReference

/**
 * Dual-source WebRTC WHIP (RFC 9725) streaming engine implementing [StreamEngine].
 *
 * Supports both:
 * - [StreamSource.CAMERA] via [Camera2Enumerator] (with local `TextureView` preview via [EglRenderer])
 * - [StreamSource.SCREEN] via Android 14+ compliant [MediaProjectionVideoCapturer] reusing
 *   [nl.awa.cast.service.ScreenCaptureService.currentProjection] + 300ms debounced
 *   [ScreenOrientationMode.ADAPTIVE] format updates.
 *
 * Features:
 * - Opus audio via [JavaAudioDeviceModule] (with hardware AEC/NS & low-latency mode)
 * - Video codec preference ordering via `RtpTransceiver.setCodecPreferences()` + [SdpCodecPrioritizer]
 * - Non-trickle ICE gathering with 1500 ms timeout for instant LAN direct connections
 * - RFC 9725 `POST` SDP Offer / `201 Created` SDP Answer / `DELETE` Location teardown
 * - 1 Hz `PeerConnection.getStats()` polling emitting [StreamStats] (video/audio kbps, FPS, RTT)
 */
class WebRtcWhipStreamEngine(
    private val context: Context,
    private val listener: StreamEngineListener,
    private val isBackCameraProvider: () -> Boolean = { true },
    private val mediaProjectionProvider: () -> MediaProjection? = { null },
    private val onCanvasSizeChanged: (width: Int, height: Int) -> Unit = { _, _ -> },
    override val avSyncClock: AvSyncClock = AvSyncClock(),
) : StreamEngine {

    companion object {
        private const val TAG = "AWA-WhipEngine"
        private const val ICE_GATHER_TIMEOUT_MS = 1_500L
        private const val STATS_POLL_INTERVAL_MS = 1_000L
        private const val ADAPTIVE_ROTATION_DEBOUNCE_MS = 300L

        private val factoryInitialized = AtomicBoolean(false)

        fun ensureWebRtcInitialized(context: Context) {
            if (factoryInitialized.compareAndSet(false, true)) {
                val options = PeerConnectionFactory.InitializationOptions.builder(context.applicationContext)
                    .setEnableInternalTracer(false)
                    .createInitializationOptions()
                PeerConnectionFactory.initialize(options)
            }
        }
    }

    @Volatile
    override var state: StreamEngineState = StreamEngineState.IDLE
        private set

    @Volatile
    override var activeAudioPrepared: Boolean = false
        private set

    private val mainHandler = Handler(Looper.getMainLooper())
    private val signalingExecutor: ExecutorService = Executors.newSingleThreadExecutor { r ->
        Thread(r, "AWA-WHIP-Signaling").apply { isDaemon = true }
    }
    private val statsCalculator = WebRtcStatsCalculator()

    private var eglBase: EglBase? = null
    private var factory: PeerConnectionFactory? = null
    private var audioDeviceModule: JavaAudioDeviceModule? = null
    private var peerConnection: PeerConnection? = null
    private var surfaceTextureHelper: SurfaceTextureHelper? = null
    private var videoCapturer: VideoCapturer? = null
    private var videoSource: VideoSource? = null
    private var videoTrack: VideoTrack? = null
    private var audioSource: AudioSource? = null
    private var audioTrack: AudioTrack? = null
    private var previewRenderer: EglRenderer? = null

    @Volatile
    private var attachedSurface: Surface? = null
    @Volatile
    private var activeResourceUrl: String? = null
    @Volatile
    private var activeBearerToken: String = ""
    @Volatile
    private var activeRequest: StreamStartRequest? = null
    @Volatile
    private var isStopped = AtomicBoolean(true)

    private var statsRunnable: Runnable? = null
    private var rotationDebounceRunnable: Runnable? = null
    private var displayListenerRegistered = false
    private var lastDisplayLandscape = true

    private val displayListener = object : DisplayManager.DisplayListener {
        override fun onDisplayAdded(displayId: Int) = Unit
        override fun onDisplayRemoved(displayId: Int) = Unit
        override fun onDisplayChanged(displayId: Int) {
            if (displayId != Display.DEFAULT_DISPLAY) return
            val req = activeRequest ?: return
            if (req.config.source != StreamSource.SCREEN ||
                req.config.screenOrientationMode != ScreenOrientationMode.ADAPTIVE
            ) return
            val nowLandscape = isCurrentDisplayLandscape()
            if (nowLandscape == lastDisplayLandscape) return

            rotationDebounceRunnable?.let { mainHandler.removeCallbacks(it) }
            val task = Runnable {
                rotationDebounceRunnable = null
                val latest = isCurrentDisplayLandscape()
                if (latest == lastDisplayLandscape) return@Runnable
                val currentReq = activeRequest ?: return@Runnable
                val capturer = videoCapturer as? MediaProjectionVideoCapturer ?: return@Runnable
                lastDisplayLandscape = latest
                val (newW, newH) = currentReq.config.resolveScreenCanvasDimensions(latest)
                Log.i(TAG, "WHIP adaptive screen rotation -> ${newW}x${newH}")
                onCanvasSizeChanged(newW, newH)
                capturer.changeCaptureFormat(newW, newH, currentReq.video.fps)
            }
            rotationDebounceRunnable = task
            mainHandler.postDelayed(task, ADAPTIVE_ROTATION_DEBOUNCE_MS)
        }
    }

    override fun start(request: StreamStartRequest): Boolean {
        stop()

        val config = request.config
        val whipUrl = config.whipUrl.trim()
        if (whipUrl.isEmpty()) {
            Log.w(TAG, "WHIP endpoint URL is empty")
            updateState(StreamEngineState.ERROR)
            listener.onConnectionFailed("请先在设置中填写 WHIP Endpoint URL")
            return false
        }

        if (config.source == StreamSource.SCREEN && mediaProjectionProvider() == null) {
            Log.e(TAG, "MediaProjection is null; ScreenCaptureService must be active first")
            updateState(StreamEngineState.ERROR)
            listener.onConnectionFailed("MediaProjection 不可用")
            return false
        }

        isStopped.set(false)
        activeRequest = request
        activeBearerToken = config.whipBearerToken
        activeResourceUrl = null
        statsCalculator.reset()
        lastDisplayLandscape = isCurrentDisplayLandscape()
        updateState(StreamEngineState.PREPARING)

        return try {
            ensureWebRtcInitialized(context)
            val egl = EglBase.create()
            eglBase = egl

            val wantAudio = request.enableAudio &&
                (config.source == StreamSource.CAMERA || config.screenAudioSource == ScreenAudioSource.MICROPHONE)

            val adm = JavaAudioDeviceModule.builder(context.applicationContext)
                .setSampleRate(config.audioSampleRate.hz)
                .setUseStereoInput(config.audioChannel == AudioChannel.STEREO)
                .setUseHardwareAcousticEchoCanceler(JavaAudioDeviceModule.isBuiltInAcousticEchoCancelerSupported())
                .setUseHardwareNoiseSuppressor(JavaAudioDeviceModule.isBuiltInNoiseSuppressorSupported())
                .setUseLowLatency(true)
                .createAudioDeviceModule()
            audioDeviceModule = adm

            val encoderFactory = DefaultVideoEncoderFactory(egl.eglBaseContext, true, true)
            val decoderFactory = DefaultVideoDecoderFactory(egl.eglBaseContext)
            val pcf = PeerConnectionFactory.builder()
                .setAudioDeviceModule(adm)
                .setVideoEncoderFactory(encoderFactory)
                .setVideoDecoderFactory(decoderFactory)
                .createPeerConnectionFactory()
            factory = pcf

            val isScreencast = config.source == StreamSource.SCREEN
            val (captureW, captureH) = if (isScreencast) {
                config.resolveScreenCanvasDimensions(lastDisplayLandscape)
            } else {
                request.video.width to request.video.height
            }
            if (isScreencast) {
                onCanvasSizeChanged(captureW, captureH)
            }

            val capturer = if (isScreencast) {
                val projection = mediaProjectionProvider()
                    ?: throw IllegalStateException("MediaProjection unavailable")
                MediaProjectionVideoCapturer(context.applicationContext, projection)
            } else {
                createCameraCapturer(isBack = isBackCameraProvider())
                    ?: throw IllegalStateException("No Camera2 device available for WebRTC")
            }
            videoCapturer = capturer

            val helper = SurfaceTextureHelper.create("AWA-WHIP-Capture", egl.eglBaseContext)
            surfaceTextureHelper = helper

            val vSource = pcf.createVideoSource(isScreencast)
            videoSource = vSource
            capturer.initialize(helper, context.applicationContext, vSource.capturerObserver)
            capturer.startCapture(captureW, captureH, request.video.fps)

            val vTrack = pcf.createVideoTrack("awa-video-0", vSource)
            vTrack.setEnabled(true)
            videoTrack = vTrack

            // Attach local preview renderer if a TextureView surface is already available (Camera mode)
            if (!isScreencast) {
                val renderer = EglRenderer("AWA-WHIP-Preview").apply {
                    init(egl.eglBaseContext, EglBase.CONFIG_PLAIN, GlRectDrawer())
                }
                previewRenderer = renderer
                vTrack.addSink(renderer)
                attachedSurface?.takeIf { it.isValid }?.let { surface ->
                    renderer.createEglSurface(surface)
                }
            }

            var aTrack: AudioTrack? = null
            if (wantAudio) {
                val audioConstraints = MediaConstraints().apply {
                    mandatory.add(MediaConstraints.KeyValuePair("googEchoCancellation", "true"))
                    mandatory.add(MediaConstraints.KeyValuePair("googNoiseSuppression", "true"))
                    mandatory.add(MediaConstraints.KeyValuePair("googAutoGainControl", "true"))
                }
                val aSource = pcf.createAudioSource(audioConstraints)
                audioSource = aSource
                aTrack = pcf.createAudioTrack("awa-audio-0", aSource).apply {
                    setEnabled(!request.startMuted)
                }
                audioTrack = aTrack
                adm.setMicrophoneMute(request.startMuted)
                activeAudioPrepared = true
            } else {
                activeAudioPrepared = false
            }

            // Build ICE servers (empty for fast LAN direct Host Candidates when user leaves field empty)
            val iceServers = SdpCodecPrioritizer.parseIceServerUrls(config.whipIceServer).map { url ->
                PeerConnection.IceServer.builder(url).createIceServer()
            }
            val rtcConfig = PeerConnection.RTCConfiguration(iceServers).apply {
                sdpSemantics = PeerConnection.SdpSemantics.UNIFIED_PLAN
                bundlePolicy = PeerConnection.BundlePolicy.MAXBUNDLE
                rtcpMuxPolicy = PeerConnection.RtcpMuxPolicy.REQUIRE
                continualGatheringPolicy = PeerConnection.ContinualGatheringPolicy.GATHER_ONCE
            }

            val iceCompleteLatch = CountDownLatch(1)
            val pc = pcf.createPeerConnection(rtcConfig, object : PeerConnection.Observer {
                override fun onSignalingChange(newState: PeerConnection.SignalingState?) = Unit
                override fun onIceConnectionChange(newState: PeerConnection.IceConnectionState?) {
                    Log.d(TAG, "ICE state -> $newState")
                    when (newState) {
                        PeerConnection.IceConnectionState.CONNECTED,
                        PeerConnection.IceConnectionState.COMPLETED -> {
                            if (!isStopped.get()) {
                                updateState(StreamEngineState.STREAMING)
                                listener.onConnected()
                                startStatsPolling()
                            }
                        }
                        PeerConnection.IceConnectionState.FAILED -> {
                            if (!isStopped.get()) {
                                updateState(StreamEngineState.ERROR)
                                listener.onConnectionFailed("WebRTC ICE connection failed")
                            }
                        }
                        PeerConnection.IceConnectionState.DISCONNECTED,
                        PeerConnection.IceConnectionState.CLOSED -> {
                            if (!isStopped.get()) {
                                listener.onDisconnected()
                            }
                        }
                        else -> Unit
                    }
                }

                override fun onIceConnectionReceivingChange(receiving: Boolean) = Unit
                override fun onIceGatheringChange(newState: PeerConnection.IceGatheringState?) {
                    Log.d(TAG, "ICE gathering -> $newState")
                    if (newState == PeerConnection.IceGatheringState.COMPLETE) {
                        iceCompleteLatch.countDown()
                    }
                }

                override fun onIceCandidate(candidate: IceCandidate?) = Unit
                override fun onIceCandidatesRemoved(candidates: Array<out IceCandidate>?) = Unit
                override fun onAddStream(stream: MediaStream?) = Unit
                override fun onRemoveStream(stream: MediaStream?) = Unit
                override fun onDataChannel(dc: DataChannel?) = Unit
                override fun onRenegotiationNeeded() = Unit
                override fun onAddTrack(receiver: org.webrtc.RtpReceiver?, streams: Array<out MediaStream>?) = Unit
            }) ?: throw IllegalStateException("Failed to create PeerConnection")
            peerConnection = pc

            // Add send-only video transceiver & apply user-selected codec preference (H.264 / H.265 / AV1)
            val videoInit = RtpTransceiver.RtpTransceiverInit(
                RtpTransceiver.RtpTransceiverDirection.SEND_ONLY,
                listOf("awa-stream")
            )
            val videoTransceiver = pc.addTransceiver(vTrack, videoInit)
            applyVideoCodecPreferences(pcf, videoTransceiver, config.videoCodec)
            configureVideoSenderBitrate(videoTransceiver, request.video.bitrateBps, request.video.fps)

            if (aTrack != null) {
                val audioInit = RtpTransceiver.RtpTransceiverInit(
                    RtpTransceiver.RtpTransceiverDirection.SEND_ONLY,
                    listOf("awa-stream")
                )
                val audioTransceiver = pc.addTransceiver(aTrack, audioInit)
                applyOpusAudioPreferences(pcf, audioTransceiver)
                configureAudioSenderBitrate(audioTransceiver, config.audioBitrateBps)
            }

            if (isScreencast && config.screenOrientationMode == ScreenOrientationMode.ADAPTIVE) {
                registerDisplayListener()
            }

            // Perform non-trickle Offer -> ICE gather (<= 1500ms) -> WHIP HTTP POST -> SetRemoteDescription off main thread
            signalingExecutor.execute {
                performWhipHandshake(pc, config, videoTransceiver, request.video, iceCompleteLatch)
            }
            true
        } catch (e: Exception) {
            Log.e(TAG, "WebRTC WHIP start failed", e)
            stop()
            updateState(StreamEngineState.ERROR)
            listener.onConnectionFailed(e.message ?: "WebRTC WHIP start failed")
            false
        }
    }

    private fun performWhipHandshake(
        pc: PeerConnection,
        config: StreamConfig,
        videoTransceiver: RtpTransceiver,
        videoParams: StreamVideoParams,
        iceCompleteLatch: CountDownLatch
    ) {
        try {
            if (isStopped.get()) return
            val constraints = MediaConstraints().apply {
                mandatory.add(MediaConstraints.KeyValuePair("OfferToReceiveAudio", "false"))
                mandatory.add(MediaConstraints.KeyValuePair("OfferToReceiveVideo", "false"))
            }

            val rawOffer = createOfferSync(pc, constraints)
            if (isStopped.get()) return

            val prioritizedSdp = SdpCodecPrioritizer.preferVideoCodec(rawOffer.description, config.videoCodec)
            val localOffer = SessionDescription(SessionDescription.Type.OFFER, prioritizedSdp)
            setLocalDescriptionSync(pc, localOffer)
            if (isStopped.get()) return

            // Wait for ICE gathering to finish (or 1500ms LAN timeout fallback)
            val completed = iceCompleteLatch.await(ICE_GATHER_TIMEOUT_MS, TimeUnit.MILLISECONDS)
            if (!completed) {
                Log.i(TAG, "ICE gathering reached ${ICE_GATHER_TIMEOUT_MS}ms timeout; proceeding with gathered candidates")
            }
            if (isStopped.get()) return

            val gatheredOffer = pc.localDescription?.description ?: prioritizedSdp
            val finalOfferSdp = SdpCodecPrioritizer.preferVideoCodec(gatheredOffer, config.videoCodec)

            Log.i(TAG, "POST WHIP offer to ${config.whipUrl} (codec=${config.videoCodec}, audio=${activeAudioPrepared})")
            val answer = WhipSignalingClient.postOffer(
                whipUrl = config.whipUrl,
                offerSdp = finalOfferSdp,
                bearerToken = config.whipBearerToken
            )
            if (isStopped.get()) {
                answer.resourceUrl?.let { url ->
                    runCatching { WhipSignalingClient.deleteSession(url, config.whipBearerToken) }
                }
                return
            }

            activeResourceUrl = answer.resourceUrl
            Log.i(TAG, "WHIP HTTP ${answer.statusCode} Answer received; location=${answer.resourceUrl}")
            setRemoteDescriptionSync(
                pc,
                SessionDescription(SessionDescription.Type.ANSWER, answer.answerSdp)
            )
            // Re-apply sender encodings & initial LAN BWE after SDP negotiation so WebRTC
            // does not downscale resolution or start at 300 kbps.
            configureVideoSenderBitrate(videoTransceiver, videoParams.bitrateBps, videoParams.fps)
            applyPeerConnectionBitrate(pc, videoParams.bitrateBps)
        } catch (e: WhipSignalingException) {
            if (isStopped.get()) return
            Log.e(TAG, "WHIP signaling error (${e.statusCode}): ${e.message}")
            if (e.statusCode == 401 || e.statusCode == 403) {
                listener.onAuthError()
            }
            updateState(StreamEngineState.ERROR)
            listener.onConnectionFailed(e.message ?: "WHIP HTTP ${e.statusCode}")
        } catch (e: Exception) {
            if (isStopped.get()) return
            Log.e(TAG, "WHIP handshake failed", e)
            updateState(StreamEngineState.ERROR)
            listener.onConnectionFailed(e.message ?: "WHIP handshake failed")
        }
    }

    override fun stop() {
        isStopped.set(true)
        stopStatsPolling()
        rotationDebounceRunnable?.let { mainHandler.removeCallbacks(it) }
        rotationDebounceRunnable = null
        unregisterDisplayListener()

        val resourceToDelete = activeResourceUrl
        val token = activeBearerToken
        activeResourceUrl = null
        activeBearerToken = ""
        activeRequest = null
        activeAudioPrepared = false

        if (!resourceToDelete.isNullOrBlank()) {
            signalingExecutor.execute {
                runCatching {
                    val code = WhipSignalingClient.deleteSession(resourceToDelete, token)
                    Log.i(TAG, "WHIP DELETE $resourceToDelete -> HTTP $code")
                }.onFailure {
                    Log.w(TAG, "WHIP DELETE failed for $resourceToDelete", it)
                }
            }
        }

        val renderer = previewRenderer
        previewRenderer = null
        val vTrack = videoTrack
        videoTrack = null
        if (renderer != null) {
            runCatching { vTrack?.removeSink(renderer) }
            runCatching { renderer.releaseEglSurface {} }
            runCatching { renderer.release() }
        }

        val capturer = videoCapturer
        videoCapturer = null
        if (capturer != null) {
            runCatching { capturer.stopCapture() }
            runCatching { capturer.dispose() }
        }

        val pc = peerConnection
        peerConnection = null
        runCatching { pc?.close() }
        runCatching { pc?.dispose() }

        runCatching { vTrack?.dispose() }
        runCatching { videoSource?.dispose() }
        videoSource = null

        runCatching { audioTrack?.dispose() }
        audioTrack = null
        runCatching { audioSource?.dispose() }
        audioSource = null

        runCatching { surfaceTextureHelper?.dispose() }
        surfaceTextureHelper = null

        runCatching { factory?.dispose() }
        factory = null

        runCatching { audioDeviceModule?.release() }
        audioDeviceModule = null

        runCatching { eglBase?.release() }
        eglBase = null

        statsCalculator.reset()
        avSyncClock.reset()
        updateState(StreamEngineState.IDLE)
    }

    override fun isStreaming(): Boolean = !isStopped.get() && state == StreamEngineState.STREAMING

    override fun setAudioMuted(muted: Boolean) {
        runCatching { audioTrack?.setEnabled(!muted) }
        runCatching { audioDeviceModule?.setMicrophoneMute(muted) }
    }

    fun switchCamera() {
        val camCapturer = videoCapturer as? CameraVideoCapturer ?: return
        runCatching { camCapturer.switchCamera(null) }
            .onFailure { Log.w(TAG, "WebRTC switchCamera failed", it) }
    }

    override fun attachPreviewSurface(surface: Surface, width: Int, height: Int) {
        attachedSurface = surface
        val renderer = previewRenderer ?: return
        if (!surface.isValid) return
        runCatching {
            if (width > 0 && height > 0) {
                renderer.setLayoutAspectRatio(width.toFloat() / height.toFloat())
            }
            renderer.createEglSurface(surface)
        }.onFailure { Log.w(TAG, "WHIP attachPreviewSurface failed", it) }
    }

    override fun updatePreviewSurfaceSize(width: Int, height: Int) {
        if (width <= 0 || height <= 0) return
        runCatching {
            previewRenderer?.setLayoutAspectRatio(width.toFloat() / height.toFloat())
        }
    }

    override fun detachPreviewSurface() {
        attachedSurface = null
        runCatching { previewRenderer?.releaseEglSurface {} }
    }

    override fun getCamera2Base(): Camera2Base? = null

    private fun startStatsPolling() {
        stopStatsPolling()
        val poll = object : Runnable {
            override fun run() {
                val pc = peerConnection
                if (isStopped.get() || pc == null) return
                pc.getStats { report ->
                    if (!isStopped.get()) handleStatsReport(report)
                }
                mainHandler.postDelayed(this, STATS_POLL_INTERVAL_MS)
            }
        }
        statsRunnable = poll
        mainHandler.postDelayed(poll, STATS_POLL_INTERVAL_MS)
    }

    private fun stopStatsPolling() {
        statsRunnable?.let { mainHandler.removeCallbacks(it) }
        statsRunnable = null
    }

    private fun handleStatsReport(report: RTCStatsReport) {
        var videoBytes: Long? = null
        var videoTsUs: Double? = null
        var videoFps = 0
        var audioBytes: Long? = null
        var audioTsUs: Double? = null
        var rttSec: Double? = null

        for (stat in report.statsMap.values) {
            val members = stat.members
            when (stat.type) {
                "outbound-rtp" -> {
                    val kind = (members["kind"] ?: members["mediaType"])?.toString().orEmpty()
                    val bytes = (members["bytesSent"] as? Number)?.toLong()
                    if (kind == "video") {
                        videoBytes = bytes
                        videoTsUs = stat.timestampUs
                        videoFps = (members["framesPerSecond"] as? Number)?.toInt() ?: 0
                    } else if (kind == "audio") {
                        audioBytes = bytes
                        audioTsUs = stat.timestampUs
                    }
                }
                "candidate-pair" -> {
                    val pairState = members["state"]?.toString()
                    val nominated = members["nominated"] as? Boolean ?: false
                    val rtt = (members["currentRoundTripTime"] as? Number)?.toDouble()
                    if (rtt != null && (pairState == "succeeded" || nominated || rttSec == null)) {
                        rttSec = rtt
                    }
                }
            }
        }

        val stats = statsCalculator.compute(
            videoBytesSent = videoBytes,
            videoTimestampUs = videoTsUs,
            videoFps = videoFps,
            audioBytesSent = audioBytes,
            audioTimestampUs = audioTsUs,
            rttSeconds = rttSec,
        )
        listener.onFpsMeasured(stats.fps)
        listener.onBitrateChanged((stats.videoBitrateKbps + stats.audioBitrateKbps) * 1000L)
        listener.onStatsUpdated(stats)
    }

    private fun createCameraCapturer(isBack: Boolean): CameraVideoCapturer? {
        val enumerator = Camera2Enumerator(context.applicationContext)
        val devices = enumerator.deviceNames
        val preferred = devices.firstOrNull { name ->
            if (isBack) enumerator.isBackFacing(name) else enumerator.isFrontFacing(name)
        } ?: devices.firstOrNull()
        return preferred?.let { enumerator.createCapturer(it, null) }
    }

    private fun applyVideoCodecPreferences(
        pcf: PeerConnectionFactory,
        transceiver: RtpTransceiver,
        preferredCodec: VideoCodec
    ) {
        runCatching {
            val caps = pcf.getRtpSenderCapabilities(MediaStreamTrack.MediaType.MEDIA_TYPE_VIDEO)
            val allCodecs = caps?.codecs.orEmpty()
            if (allCodecs.isEmpty()) return
            val targetName = SdpCodecPrioritizer.sdpCodecName(preferredCodec)
            val preferred = allCodecs.filter { cap ->
                val mime = cap.mimeType.orEmpty()
                mime.endsWith("/$targetName", ignoreCase = true) ||
                    (targetName == "H265" && mime.endsWith("/HEVC", ignoreCase = true))
            }
            if (preferred.isNotEmpty()) {
                val ordered = preferred + allCodecs.filterNot { it in preferred }
                transceiver.setCodecPreferences(ordered)
            }
        }.onFailure {
            Log.w(TAG, "setCodecPreferences(video=$preferredCodec) skipped; SDP ordering fallback active", it)
        }
    }

    private fun applyOpusAudioPreferences(
        pcf: PeerConnectionFactory,
        transceiver: RtpTransceiver
    ) {
        runCatching {
            val caps = pcf.getRtpSenderCapabilities(MediaStreamTrack.MediaType.MEDIA_TYPE_AUDIO)
            val allCodecs = caps?.codecs.orEmpty()
            val opus = allCodecs.filter { it.mimeType.orEmpty().endsWith("/opus", ignoreCase = true) }
            if (opus.isNotEmpty()) {
                transceiver.setCodecPreferences(opus + allCodecs.filterNot { it in opus })
            }
        }.onFailure {
            Log.w(TAG, "setCodecPreferences(audio=Opus) skipped", it)
        }
    }

    private fun configureVideoSenderBitrate(
        transceiver: RtpTransceiver,
        bitrateBps: Int,
        fps: Int
    ) {
        runCatching {
            val sender = transceiver.sender
            val params = sender.parameters
            params.degradationPreference = RtpParameters.DegradationPreference.DISABLED
            val minBps = if (bitrateBps > 0) (bitrateBps / 4).coerceAtLeast(500_000).coerceAtMost(bitrateBps) else 0
            params.encodings.forEach { enc ->
                if (bitrateBps > 0) {
                    enc.maxBitrateBps = bitrateBps
                    enc.minBitrateBps = minBps
                }
                if (fps > 0) enc.maxFramerate = fps
                enc.scaleResolutionDownBy = 1.0
            }
            sender.parameters = params
        }.onFailure { Log.w(TAG, "Failed applying video sender bitrate=$bitrateBps fps=$fps", it) }
    }

    private fun applyPeerConnectionBitrate(pc: PeerConnection, videoBitrateBps: Int) {
        if (videoBitrateBps <= 0) return
        runCatching {
            val minBps = (videoBitrateBps / 4).coerceAtLeast(500_000).coerceAtMost(videoBitrateBps)
            val startBps = (videoBitrateBps * 3 / 4).coerceAtLeast(minBps)
            val maxBps = videoBitrateBps + 512_000
            pc.setBitrate(minBps, startBps, maxBps)
        }.onFailure { Log.w(TAG, "Failed applying PeerConnection bitrate=$videoBitrateBps", it) }
    }

    private fun configureAudioSenderBitrate(
        transceiver: RtpTransceiver,
        bitrateBps: Int
    ) {
        runCatching {
            val sender = transceiver.sender
            val params = sender.parameters
            params.encodings.forEach { enc ->
                if (bitrateBps > 0) enc.maxBitrateBps = bitrateBps
            }
            sender.parameters = params
        }.onFailure { Log.w(TAG, "Failed applying audio sender bitrate=$bitrateBps", it) }
    }

    private fun createOfferSync(pc: PeerConnection, constraints: MediaConstraints): SessionDescription {
        val latch = CountDownLatch(1)
        val result = AtomicReference<SessionDescription?>()
        val error = AtomicReference<String?>()
        pc.createOffer(object : SdpObserver {
            override fun onCreateSuccess(sdp: SessionDescription?) {
                result.set(sdp)
                latch.countDown()
            }
            override fun onSetSuccess() = Unit
            override fun onCreateFailure(msg: String?) {
                error.set(msg ?: "createOffer failed")
                latch.countDown()
            }
            override fun onSetFailure(msg: String?) = Unit
        }, constraints)
        if (!latch.await(5, TimeUnit.SECONDS)) throw IllegalStateException("createOffer timed out")
        error.get()?.let { throw IllegalStateException(it) }
        return result.get() ?: throw IllegalStateException("createOffer returned null")
    }

    private fun setLocalDescriptionSync(pc: PeerConnection, sdp: SessionDescription) {
        val latch = CountDownLatch(1)
        val error = AtomicReference<String?>()
        pc.setLocalDescription(object : SdpObserver {
            override fun onCreateSuccess(sdp: SessionDescription?) = Unit
            override fun onSetSuccess() { latch.countDown() }
            override fun onCreateFailure(msg: String?) = Unit
            override fun onSetFailure(msg: String?) {
                error.set(msg ?: "setLocalDescription failed")
                latch.countDown()
            }
        }, sdp)
        if (!latch.await(5, TimeUnit.SECONDS)) throw IllegalStateException("setLocalDescription timed out")
        error.get()?.let { throw IllegalStateException(it) }
    }

    private fun setRemoteDescriptionSync(pc: PeerConnection, sdp: SessionDescription) {
        val latch = CountDownLatch(1)
        val error = AtomicReference<String?>()
        pc.setRemoteDescription(object : SdpObserver {
            override fun onCreateSuccess(sdp: SessionDescription?) = Unit
            override fun onSetSuccess() { latch.countDown() }
            override fun onCreateFailure(msg: String?) = Unit
            override fun onSetFailure(msg: String?) {
                error.set(msg ?: "setRemoteDescription failed")
                latch.countDown()
            }
        }, sdp)
        if (!latch.await(5, TimeUnit.SECONDS)) throw IllegalStateException("setRemoteDescription timed out")
        error.get()?.let { throw IllegalStateException(it) }
    }

    private fun isCurrentDisplayLandscape(): Boolean {
        val dm = context.getSystemService(Context.DISPLAY_SERVICE) as? DisplayManager
        val rotation = dm?.getDisplay(Display.DEFAULT_DISPLAY)?.rotation ?: Surface.ROTATION_0
        val metrics = context.resources.displayMetrics
        return when (rotation) {
            Surface.ROTATION_90, Surface.ROTATION_270 -> true
            Surface.ROTATION_0, Surface.ROTATION_180 -> metrics.widthPixels > metrics.heightPixels
            else -> metrics.widthPixels >= metrics.heightPixels
        }
    }

    private fun registerDisplayListener() {
        if (displayListenerRegistered) return
        val dm = context.getSystemService(Context.DISPLAY_SERVICE) as? DisplayManager ?: return
        dm.registerDisplayListener(displayListener, mainHandler)
        displayListenerRegistered = true
    }

    private fun unregisterDisplayListener() {
        if (!displayListenerRegistered) return
        val dm = context.getSystemService(Context.DISPLAY_SERVICE) as? DisplayManager
        runCatching { dm?.unregisterDisplayListener(displayListener) }
        displayListenerRegistered = false
    }

    private fun updateState(next: StreamEngineState) {
        if (state != next) {
            state = next
            listener.onStateChanged(next)
        }
    }

    /**
     * Android 14/15/16+ compliant [VideoCapturer] that binds directly to an already-active
     * [MediaProjection] created inside [nl.awa.cast.service.ScreenCaptureService]
     * (never re-invoking `getMediaProjection()` on the single-use consent Intent).
     */
    private class MediaProjectionVideoCapturer(
        private val context: Context,
        private val projection: MediaProjection,
    ) : VideoCapturer, VideoSink {
        private var surfaceTextureHelper: SurfaceTextureHelper? = null
        private var capturerObserver: CapturerObserver? = null
        private var virtualDisplay: VirtualDisplay? = null
        private var outputSurface: Surface? = null
        private var width = 1920
        private var height = 1080
        private var disposed = false

        @Synchronized
        override fun initialize(
            surfaceTextureHelper: SurfaceTextureHelper,
            applicationContext: Context,
            capturerObserver: CapturerObserver
        ) {
            this.surfaceTextureHelper = surfaceTextureHelper
            this.capturerObserver = capturerObserver
        }

        @Synchronized
        override fun startCapture(width: Int, height: Int, framerate: Int) {
            if (disposed) return
            this.width = width
            this.height = height
            createVirtualDisplay()
            surfaceTextureHelper?.startListening(this)
            capturerObserver?.onCapturerStarted(true)
        }

        @Synchronized
        override fun stopCapture() {
            surfaceTextureHelper?.stopListening()
            capturerObserver?.onCapturerStopped()
            releaseVirtualDisplay()
        }

        @Synchronized
        override fun changeCaptureFormat(width: Int, height: Int, framerate: Int) {
            if (disposed) return
            this.width = width
            this.height = height
            if (virtualDisplay == null) return
            surfaceTextureHelper?.handler?.post {
                synchronized(this@MediaProjectionVideoCapturer) {
                    if (disposed) return@post
                    releaseVirtualDisplay()
                    createVirtualDisplay()
                }
            }
        }

        @Synchronized
        override fun dispose() {
            disposed = true
            releaseVirtualDisplay()
        }

        override fun isScreencast(): Boolean = true

        override fun onFrame(frame: VideoFrame) {
            capturerObserver?.onFrameCaptured(frame)
        }

        private fun createVirtualDisplay() {
            val helper = surfaceTextureHelper ?: return
            helper.setTextureSize(width, height)
            val surface = Surface(helper.surfaceTexture)
            outputSurface = surface
            val dpi = context.resources.displayMetrics.densityDpi.coerceAtLeast(160)
            virtualDisplay = projection.createVirtualDisplay(
                "AWA-WHIP-Screen",
                width,
                height,
                dpi,
                DisplayManager.VIRTUAL_DISPLAY_FLAG_PUBLIC,
                surface,
                null,
                null
            )
        }

        private fun releaseVirtualDisplay() {
            runCatching { virtualDisplay?.release() }
            virtualDisplay = null
            runCatching { outputSurface?.release() }
            outputSurface = null
        }
    }
}
