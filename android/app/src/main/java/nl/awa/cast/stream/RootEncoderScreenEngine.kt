package nl.awa.cast.stream

import android.content.Context
import android.hardware.display.DisplayManager
import android.media.MediaCodec
import android.media.projection.MediaProjection
import android.os.Build
import android.os.Handler
import android.os.Looper
import android.util.Log
import android.view.Display
import android.view.Surface
import com.pedro.common.ConnectChecker
import com.pedro.encoder.TimestampMode
import com.pedro.encoder.input.sources.audio.AudioSource
import com.pedro.encoder.input.sources.audio.InternalAudioSource
import com.pedro.encoder.input.sources.audio.MicrophoneSource
import com.pedro.encoder.input.sources.audio.MixAudioSource
import com.pedro.encoder.input.sources.audio.NoAudioSource
import com.pedro.encoder.input.sources.video.ScreenSource
import com.pedro.encoder.utils.CodecUtil
import com.pedro.library.base.Camera2Base
import com.pedro.library.base.StreamBase
import com.pedro.library.util.streamclient.RtmpStreamClient
import com.pedro.library.util.streamclient.RtspStreamClient
import com.pedro.library.util.streamclient.SrtStreamClient
import com.pedro.library.util.streamclient.StreamBaseClient
import com.pedro.library.util.streamclient.StreamClientListener
import com.pedro.rtmp.rtmp.RtmpClient
import com.pedro.rtsp.rtsp.RtspClient
import com.pedro.rtspserver.server.ClientListener
import com.pedro.rtspserver.server.RtspServer
import com.pedro.rtspserver.server.ServerClient
import com.pedro.rtspserver.util.RtspServerStreamClient
import com.pedro.srt.srt.SrtClient
import com.pedro.srt.srt.packets.control.handshake.EncryptionType
import java.nio.ByteBuffer
import java.util.concurrent.ConcurrentHashMap

/**
 * Zero-dependency Screen Mirroring engine built directly on RootEncoder 2.7.5 [StreamBase]
 * (`ScreenSource` + `InternalAudioSource` / `MixAudioSource` / `MicrophoneSource` / `NoAudioSource`)
 * and `RTSP-Server 1.4.1`, sharing the unified [StreamEngine] contract and [AvSyncClock].
 *
 * Orientation policies:
 * - [ScreenOrientationMode.LOCK_LANDSCAPE] / [ScreenOrientationMode.LOCK_PORTRAIT]: fixed canvas,
 *   zero encoder interruption when rotating the device.
 * - [ScreenOrientationMode.ADAPTIVE]: listens to [DisplayManager.DisplayListener] with 300 ms
 *   debounce, safely tears down encoder + VirtualDisplay while preserving the live [MediaProjection]
 *   token (Android 14+ compliant), swaps width/height, and resumes streaming automatically.
 */
class RootEncoderScreenEngine(
    private val context: Context,
    private val listener: StreamEngineListener,
    private val mediaProjectionProvider: () -> MediaProjection?,
    private val onCanvasSizeChanged: (width: Int, height: Int) -> Unit = { _, _ -> },
    override val avSyncClock: AvSyncClock = AvSyncClock(),
) : StreamEngine {

    companion object {
        private const val TAG = "AWA-ScreenEngine"
        const val ADAPTIVE_ROTATION_DEBOUNCE_MS = 300L
    }

    @Volatile
    override var state: StreamEngineState = StreamEngineState.IDLE
        private set

    @Volatile
    override var activeAudioPrepared: Boolean = false
        private set

    private val mainHandler = Handler(Looper.getMainLooper())
    private var stream: SyncedRootEncoderScreenStream? = null
    private var activeRequest: StreamStartRequest? = null
    private var lastDisplayLandscape: Boolean = true
    private var isMutedState: Boolean = false
    private var rotationRebuildRunnable: Runnable? = null
    private var displayListenerRegistered: Boolean = false

    private val activeRtspClients = ConcurrentHashMap.newKeySet<ServerClient>()
    private val rtspClientBitrates = ConcurrentHashMap<ServerClient, Long>()
    @Volatile private var latestFps: Int = 0
    @Volatile private var latestTotalBps: Long = 0L
    @Volatile private var configuredAudioKbps: Int = 0
    @Volatile private var encodeLatencyEmaMs: Float? = null

    private val displayListener = object : DisplayManager.DisplayListener {
        override fun onDisplayAdded(displayId: Int) = Unit
        override fun onDisplayRemoved(displayId: Int) = Unit
        override fun onDisplayChanged(displayId: Int) {
            if (displayId != Display.DEFAULT_DISPLAY) return
            val req = activeRequest ?: return
            if (req.config.screenOrientationMode != ScreenOrientationMode.ADAPTIVE) return
            val nowLandscape = isCurrentDisplayLandscape()
            if (nowLandscape == lastDisplayLandscape) return

            rotationRebuildRunnable?.let { mainHandler.removeCallbacks(it) }
            val rebuild = Runnable {
                rotationRebuildRunnable = null
                val latestLandscape = isCurrentDisplayLandscape()
                if (latestLandscape == lastDisplayLandscape) return@Runnable
                val currentReq = activeRequest ?: return@Runnable
                if (stream == null) return@Runnable
                Log.i(TAG, "Adaptive screen rotation detected (landscape=$latestLandscape); rebuilding encoder cleanly")
                lastDisplayLandscape = latestLandscape
                startInternal(currentReq, preserveListener = true)
            }
            rotationRebuildRunnable = rebuild
            mainHandler.postDelayed(rebuild, ADAPTIVE_ROTATION_DEBOUNCE_MS)
        }
    }

    override fun start(request: StreamStartRequest): Boolean {
        stop()
        activeRequest = request
        isMutedState = request.startMuted
        lastDisplayLandscape = isCurrentDisplayLandscape()

        val ok = startInternal(request, preserveListener = false)
        if (ok && request.config.screenOrientationMode == ScreenOrientationMode.ADAPTIVE) {
            registerDisplayListener()
        } else if (!ok) {
            activeRequest = null
        }
        return ok
    }

    private fun startInternal(request: StreamStartRequest, preserveListener: Boolean): Boolean {
        stopStreamOnly()

        val config = request.config
        if (!RootEncoderConfigMapper.isRootEncoderProtocol(config.protocol)) {
            Log.w(TAG, "Protocol ${config.protocol} is not supported by RootEncoderScreenEngine")
            updateState(StreamEngineState.ERROR)
            return false
        }

        val projection = mediaProjectionProvider()
        if (projection == null) {
            Log.e(TAG, "MediaProjection is null; ScreenCaptureService must start foreground first")
            updateState(StreamEngineState.ERROR)
            listener.onConnectionFailed("MediaProjection not available")
            return false
        }

        val targetPushUrl = RootEncoderConfigMapper.resolveTargetPushUrl(config)
        if (config.isPushMode && targetPushUrl.isNullOrBlank()) {
            val msg = "Push URL is empty for ${config.protocol}"
            Log.w(TAG, msg)
            updateState(StreamEngineState.ERROR)
            listener.onConnectionFailed(msg)
            return false
        }

        updateState(StreamEngineState.PREPARING)

        val (canvasW, canvasH) = config.resolveScreenCanvasDimensions(
            displayIsLandscape = lastDisplayLandscape
        )
        onCanvasSizeChanged(canvasW, canvasH)

        val checker = object : ConnectChecker {
            override fun onConnectionStarted(url: String) {
                Log.d(TAG, "Screen stream connecting: $url")
            }

            override fun onConnectionSuccess() {
                Log.i(TAG, "Screen stream connected (${config.protocol})")
                updateState(StreamEngineState.STREAMING)
                listener.onConnected()
            }

            override fun onConnectionFailed(reason: String) {
                Log.e(TAG, "Screen stream failed (${config.protocol}): $reason")
                updateState(StreamEngineState.ERROR)
                listener.onConnectionFailed(reason)
            }

            override fun onNewBitrate(bitrate: Long) {
                if (config.protocol != StreamProtocol.RTSP || config.rtspMode != RtspMode.SERVER) {
                    val safe = bitrate.coerceAtLeast(0L)
                    latestTotalBps = safe
                    listener.onBitrateChanged(safe)
                    emitTelemetryStats()
                }
            }

            override fun onDisconnect() {
                Log.i(TAG, "Screen stream disconnected (${config.protocol})")
                listener.onDisconnected()
            }

            override fun onAuthError() {
                Log.w(TAG, "Screen stream auth error")
                listener.onAuthError()
            }

            override fun onAuthSuccess() = Unit
        }

        // MediaProjection.Callback is owned by ScreenCaptureService; pass lightweight no-op callback to sources
        val sourceCallback = object : MediaProjection.Callback() {}
        val videoSource = ScreenSource(context, projection, sourceCallback)
        val effectiveAudioSource = resolveScreenAudioSource(config.screenAudioSource, projection, sourceCallback)
        val wantAudio = request.enableAudio && effectiveAudioSource !is NoAudioSource

        val backend = createBackend(config, checker)
        val screenStream = SyncedRootEncoderScreenStream(
            context = context,
            videoSource = videoSource,
            audioSource = effectiveAudioSource,
            backend = backend,
            avSyncClock = avSyncClock,
            streamWidth = canvasW,
            streamHeight = canvasH,
            streamFps = request.video.fps,
            onEncodeLatencySample = { sampleMs ->
                val prev = encodeLatencyEmaMs
                encodeLatencyEmaMs = if (prev == null) sampleMs else (prev * 0.85f + sampleMs * 0.15f)
            }
        )
        stream = screenStream

        screenStream.setTimestampMode(TimestampMode.CLOCK, TimestampMode.CLOCK)
        screenStream.forceCodecType(
            CodecUtil.CodecType.HARDWARE,
            CodecUtil.CodecType.FIRST_COMPATIBLE_FOUND
        )
        screenStream.setVideoCodec(RootEncoderConfigMapper.toPedroVideoCodec(config.videoCodec))

        val v = request.video
        // Note: StreamBase.prepareVideo signature is (width, height, bitrate, fps, iFrameInterval, rotation)
        val videoOk = runCatching {
            screenStream.prepareVideo(
                canvasW,
                canvasH,
                v.bitrateBps,
                v.fps,
                v.iFrameIntervalSec,
                0
            )
        }.getOrElse {
            Log.e(TAG, "Screen prepareVideo failed (${canvasW}x${canvasH}, ${config.videoCodec})", it)
            false
        }
        if (!videoOk) {
            stopStreamOnly()
            if (!preserveListener) unregisterDisplayListener()
            updateState(StreamEngineState.ERROR)
            listener.onConnectionFailed("Screen prepareVideo failed (${canvasW}x${canvasH})")
            return false
        }

        var audioOk = false
        if (wantAudio) {
            val pedroAudioCodec = RootEncoderConfigMapper.toPedroAudioCodec(config.audioCodec)
            if (pedroAudioCodec != null) {
                val minBuf = HardwareCodecDetector.queryMinAudioBufferSize(
                    sampleRate = config.audioSampleRate,
                    channel = config.audioChannel,
                    bitDepth = AudioBitDepth.BIT_16
                )
                val estimatedBuf = RootEncoderConfigMapper.estimateRootEncoderAudioBufferBytes(minBuf)
                val captureDelayUs = AvSyncClock.computeCaptureDelayUs(
                    bufferSizeInBytes = estimatedBuf,
                    sampleRateHz = config.audioSampleRate.hz,
                    channelCount = config.audioChannel.count,
                    bitDepthBits = 16
                )
                avSyncClock.startSession(captureDelayUs)
                screenStream.setAudioCodec(pedroAudioCodec)
                val useAec = config.screenAudioSource == ScreenAudioSource.MICROPHONE ||
                    config.screenAudioSource == ScreenAudioSource.MIX
                // Note: StreamBase.prepareAudio signature is (sampleRate, isStereo, bitrate, echoCanceler, noiseSuppressor)
                audioOk = runCatching {
                    screenStream.prepareAudio(
                        config.audioSampleRate.hz,
                        config.audioChannel == AudioChannel.STEREO,
                        config.audioBitrateBps,
                        useAec,
                        useAec
                    )
                }.getOrElse {
                    Log.e(TAG, "Screen prepareAudio failed (${config.screenAudioSource}); continuing video-only", it)
                    false
                }
                Log.i(
                    TAG,
                    "Screen audio prepared=$audioOk source=${config.screenAudioSource} codec=${config.audioCodec} " +
                        "rate=${config.audioSampleRate.hz}Hz captureDelay=${captureDelayUs}us"
                )
            }
        } else {
            avSyncClock.startSession(0L)
        }

        activeAudioPrepared = audioOk
        configuredAudioKbps = if (audioOk) config.audioBitrateBps / 1000 else 0
        screenStream.getStreamClient().setOnlyVideo(!audioOk)

        if (backend is TransportBackend.RtspServerBackend) {
            activeRtspClients.clear()
            rtspClientBitrates.clear()
            backend.server.setClientListener(object : ClientListener {
                override fun onClientConnected(client: ServerClient) {
                    activeRtspClients.add(client)
                    rtspClientBitrates[client] = 0L
                    updateState(StreamEngineState.STREAMING)
                    runCatching { screenStream.requestKeyframe() }
                    mainHandler.postDelayed({ runCatching { stream?.requestKeyframe() } }, 150L)
                    listener.onClientCountChanged(activeRtspClients.size)
                }

                override fun onClientDisconnected(client: ServerClient) {
                    if (!activeRtspClients.remove(client)) return
                    rtspClientBitrates.remove(client)
                    listener.onBitrateChanged(rtspClientBitrates.values.sum())
                    listener.onClientCountChanged(activeRtspClients.size)
                    if (activeRtspClients.isEmpty() && state != StreamEngineState.IDLE) {
                        updateState(StreamEngineState.LISTENING)
                    }
                }

                override fun onClientNewBitrate(bitrate: Long, client: ServerClient) {
                    rtspClientBitrates[client] = bitrate.coerceAtLeast(0L)
                    val total = rtspClientBitrates.values.sum()
                    latestTotalBps = total
                    listener.onBitrateChanged(total)
                    emitTelemetryStats()
                }
            })
        }

        screenStream.setFpsListener { fps ->
            latestFps = fps
            listener.onFpsMeasured(fps)
            emitTelemetryStats()
        }

        return try {
            if (config.isPushMode) {
                screenStream.startStream(targetPushUrl.orEmpty())
                updateState(StreamEngineState.STREAMING)
            } else {
                screenStream.startStream("")
                updateState(StreamEngineState.LISTENING)
            }
            if (audioOk && isMutedState) {
                applySourceMute(screenStream.audioSource, muted = true)
            }
            Log.i(
                TAG,
                "Screen mirroring started: ${canvasW}x${canvasH}@${v.fps} protocol=${config.protocol} " +
                    "codec=${config.videoCodec} audioSource=${config.screenAudioSource} orient=${config.screenOrientationMode}"
            )
            true
        } catch (e: Exception) {
            Log.e(TAG, "Screen startStream threw", e)
            stopStreamOnly()
            if (!preserveListener) unregisterDisplayListener()
            updateState(StreamEngineState.ERROR)
            listener.onConnectionFailed(e.message ?: "Screen startStream failed")
            false
        }
    }

    override fun stop() {
        rotationRebuildRunnable?.let { mainHandler.removeCallbacks(it) }
        rotationRebuildRunnable = null
        unregisterDisplayListener()
        activeRequest = null
        stopStreamOnly()
        avSyncClock.reset()
        latestFps = 0
        latestTotalBps = 0L
        configuredAudioKbps = 0
        listener.onStatsUpdated(StreamStats())
        updateState(StreamEngineState.IDLE)
    }

    private fun emitTelemetryStats() {
        val totalKbps = (latestTotalBps / 1000L).toInt().coerceAtLeast(0)
        val audioKbps = if (activeAudioPrepared) configuredAudioKbps else 0
        val videoKbps = (totalKbps - audioKbps).coerceAtLeast(if (totalKbps > 0) totalKbps else 0)
        val syncOffsetMs = if (activeAudioPrepared) avSyncClock.audioCaptureDelayUs / 1000L else null
        listener.onStatsUpdated(
            StreamStats(
                videoBitrateKbps = videoKbps,
                audioBitrateKbps = audioKbps,
                fps = latestFps,
                rttMs = null,
                avSyncOffsetMs = syncOffsetMs,
                encodeLatencyMs = encodeLatencyEmaMs
            )
        )
    }

    private fun stopStreamOnly() {
        val current = stream
        stream = null
        activeAudioPrepared = false
        encodeLatencyEmaMs = null
        activeRtspClients.clear()
        rtspClientBitrates.clear()
        if (current != null) {
            runCatching { current.stopStream() }
                .onFailure { Log.w(TAG, "Screen stopStream failed", it) }
            runCatching { current.videoSource.release() }
                .onFailure { Log.w(TAG, "Screen videoSource.release failed", it) }
            runCatching { current.audioSource.release() }
                .onFailure { Log.w(TAG, "Screen audioSource.release failed", it) }
        }
    }

    override fun isStreaming(): Boolean = stream?.isStreaming == true

    override fun setAudioMuted(muted: Boolean) {
        isMutedState = muted
        val src = stream?.audioSource ?: return
        applySourceMute(src, muted)
    }

    override fun attachPreviewSurface(surface: Surface, width: Int, height: Int) = Unit
    override fun updatePreviewSurfaceSize(width: Int, height: Int) = Unit
    override fun detachPreviewSurface() = Unit
    override fun getCamera2Base(): Camera2Base? = null

    fun getActiveRtspClientCount(): Int = activeRtspClients.size

    private fun applySourceMute(source: AudioSource, muted: Boolean) {
        runCatching {
            when (source) {
                is InternalAudioSource -> if (muted) source.mute() else source.unMute()
                is MixAudioSource -> if (muted) source.mute() else source.unMute()
                is MicrophoneSource -> if (muted) source.mute() else source.unMute()
            }
        }.onFailure { Log.w(TAG, "Failed setting screen audio mute=$muted", it) }
    }

    private fun resolveScreenAudioSource(
        desired: ScreenAudioSource,
        projection: MediaProjection,
        callback: MediaProjection.Callback,
    ): AudioSource = when (desired) {
        ScreenAudioSource.NONE -> NoAudioSource()
        ScreenAudioSource.MICROPHONE -> MicrophoneSource()
        ScreenAudioSource.INTERNAL -> if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
            InternalAudioSource(projection, callback)
        } else {
            MicrophoneSource()
        }
        ScreenAudioSource.MIX -> if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
            MixAudioSource(projection, callback)
        } else {
            MicrophoneSource()
        }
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

    private fun createBackend(config: StreamConfig, checker: ConnectChecker): TransportBackend {
        return when (config.protocol) {
            StreamProtocol.RTSP -> {
                if (config.rtspMode == RtspMode.SERVER) {
                    val server = RtspServer(checker, config.rtspPort).apply {
                        if (config.rtspUsername.isNotBlank() && config.rtspPassword.isNotBlank()) {
                            setAuth(config.rtspUsername, config.rtspPassword)
                        }
                    }
                    TransportBackend.RtspServerBackend(server)
                } else {
                    val client = RtspClient(checker).apply {
                        setProtocol(RootEncoderConfigMapper.toPedroRtspProtocol(config.rtspTransport))
                        if (config.rtspUsername.isNotBlank() && config.rtspPassword.isNotBlank()) {
                            setAuthorization(config.rtspUsername, config.rtspPassword)
                        }
                    }
                    TransportBackend.RtspClientBackend(client)
                }
            }
            StreamProtocol.SRT -> {
                val client = SrtClient(checker).apply {
                    setLatency(config.srtLatencyMs)
                    setCheckServerAlive(true)
                    val encType = RootEncoderConfigMapper.resolveSrtEncryptionType(config.srtPassphrase)
                    if (encType != EncryptionType.NONE) {
                        setPassphrase(config.srtPassphrase, encType)
                    }
                }
                TransportBackend.SrtClientBackend(client)
            }
            StreamProtocol.RTMP -> TransportBackend.RtmpClientBackend(RtmpClient(checker))
            else -> throw IllegalArgumentException("Unsupported screen protocol: ${config.protocol}")
        }
    }

    private sealed interface TransportBackend {
        class RtspServerBackend(val server: RtspServer) : TransportBackend
        class RtspClientBackend(val client: RtspClient) : TransportBackend
        class SrtClientBackend(val client: SrtClient) : TransportBackend
        class RtmpClientBackend(val client: RtmpClient) : TransportBackend
    }

    private class SyncedRootEncoderScreenStream(
        context: Context,
        videoSource: ScreenSource,
        audioSource: AudioSource,
        private val backend: TransportBackend,
        private val avSyncClock: AvSyncClock,
        private val streamWidth: Int,
        private val streamHeight: Int,
        private val streamFps: Int,
        private val onEncodeLatencySample: (Float) -> Unit,
    ) : StreamBase(context, videoSource, audioSource) {

        private val keyframeListener = object : StreamClientListener {
            override fun onRequestKeyframe() {
                requestKeyframe()
            }
        }

        private val streamClientWrapper: StreamBaseClient = when (backend) {
            is TransportBackend.RtspServerBackend -> RtspServerStreamClient(backend.server)
            is TransportBackend.RtspClientBackend -> RtspStreamClient(backend.client, keyframeListener)
            is TransportBackend.SrtClientBackend -> SrtStreamClient(backend.client, keyframeListener)
            is TransportBackend.RtmpClientBackend -> RtmpStreamClient(backend.client, keyframeListener)
        }

        override fun getStreamClient(): StreamBaseClient = streamClientWrapper

        override fun setVideoCodecImp(codec: com.pedro.common.VideoCodec) {
            when (backend) {
                is TransportBackend.RtspServerBackend -> backend.server.setVideoCodec(codec)
                is TransportBackend.RtspClientBackend -> backend.client.setVideoCodec(codec)
                is TransportBackend.SrtClientBackend -> backend.client.setVideoCodec(codec)
                is TransportBackend.RtmpClientBackend -> backend.client.setVideoCodec(codec)
            }
        }

        override fun setAudioCodecImp(codec: com.pedro.common.AudioCodec) {
            when (backend) {
                is TransportBackend.RtspServerBackend -> backend.server.setAudioCodec(codec)
                is TransportBackend.RtspClientBackend -> backend.client.setAudioCodec(codec)
                is TransportBackend.SrtClientBackend -> backend.client.setAudioCodec(codec)
                is TransportBackend.RtmpClientBackend -> backend.client.setAudioCodec(codec)
            }
        }

        override fun onAudioInfoImp(sampleRate: Int, isStereo: Boolean) {
            when (backend) {
                is TransportBackend.RtspServerBackend -> backend.server.setAudioInfo(sampleRate, isStereo)
                is TransportBackend.RtspClientBackend -> backend.client.setAudioInfo(sampleRate, isStereo)
                is TransportBackend.SrtClientBackend -> backend.client.setAudioInfo(sampleRate, isStereo)
                is TransportBackend.RtmpClientBackend -> backend.client.setAudioInfo(sampleRate, isStereo)
            }
        }

        override fun onVideoInfoImp(sps: ByteBuffer, pps: ByteBuffer?, vps: ByteBuffer?) {
            val s = sps.duplicate()
            val p = pps?.duplicate()
            val v = vps?.duplicate()
            when (backend) {
                is TransportBackend.RtspServerBackend -> backend.server.setVideoInfo(s, p, v)
                is TransportBackend.RtspClientBackend -> backend.client.setVideoInfo(s, p, v)
                is TransportBackend.SrtClientBackend -> backend.client.setVideoInfo(s, p, v)
                is TransportBackend.RtmpClientBackend -> backend.client.setVideoInfo(s, p, v)
            }
        }

        override fun startStreamImp(url: String) {
            when (backend) {
                is TransportBackend.RtspServerBackend -> backend.server.startServer()
                is TransportBackend.RtspClientBackend -> backend.client.connect(url)
                is TransportBackend.SrtClientBackend -> backend.client.connect(url)
                is TransportBackend.RtmpClientBackend -> {
                    backend.client.setVideoResolution(streamWidth, streamHeight)
                    backend.client.setFps(streamFps)
                    backend.client.connect(url)
                }
            }
        }

        override fun stopStreamImp() {
            when (backend) {
                is TransportBackend.RtspServerBackend -> backend.server.stopServer()
                is TransportBackend.RtspClientBackend -> backend.client.disconnect()
                is TransportBackend.SrtClientBackend -> backend.client.disconnect()
                is TransportBackend.RtmpClientBackend -> backend.client.disconnect()
            }
        }

        override fun getVideoDataImp(videoBuffer: ByteBuffer, info: MediaCodec.BufferInfo) {
            // RootEncoder VideoEncoder.checkBuffer overwrites presentationTimeUs at output time,
            // so frame-enqueue delta cannot be measured reliably here; encodeLatencyMs stays null.
            avSyncClock.calibrateBufferInfo(info, isAudio = false)
            when (backend) {
                is TransportBackend.RtspServerBackend -> backend.server.sendVideo(videoBuffer, info)
                is TransportBackend.RtspClientBackend -> backend.client.sendVideo(videoBuffer, info)
                is TransportBackend.SrtClientBackend -> backend.client.sendVideo(videoBuffer, info)
                is TransportBackend.RtmpClientBackend -> backend.client.sendVideo(videoBuffer, info)
            }
        }

        override fun getAudioDataImp(audioBuffer: ByteBuffer, info: MediaCodec.BufferInfo) {
            avSyncClock.calibrateBufferInfo(info, isAudio = true)
            when (backend) {
                is TransportBackend.RtspServerBackend -> backend.server.sendAudio(audioBuffer, info)
                is TransportBackend.RtspClientBackend -> backend.client.sendAudio(audioBuffer, info)
                is TransportBackend.SrtClientBackend -> backend.client.sendAudio(audioBuffer, info)
                is TransportBackend.RtmpClientBackend -> backend.client.sendAudio(audioBuffer, info)
            }
        }
    }
}
