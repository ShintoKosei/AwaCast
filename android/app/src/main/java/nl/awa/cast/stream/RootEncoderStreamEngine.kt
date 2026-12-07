package nl.awa.cast.stream

import android.content.Context
import android.media.MediaCodec
import android.util.Log
import android.view.Surface
import com.pedro.common.ConnectChecker
import com.pedro.encoder.TimestampMode
import com.pedro.encoder.utils.CodecUtil
import com.pedro.encoder.utils.gl.AspectRatioMode
import com.pedro.library.base.Camera2Base
import com.pedro.library.util.streamclient.RtmpStreamClient
import com.pedro.library.util.streamclient.RtspStreamClient
import com.pedro.library.util.streamclient.SrtStreamClient
import com.pedro.library.util.streamclient.StreamBaseClient
import com.pedro.library.util.streamclient.StreamClientListener
import com.pedro.library.view.GlStreamInterface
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
import java.util.concurrent.atomic.AtomicBoolean

/**
 * Unified RootEncoder 2.7.5 + RTSP-Server 1.4.1 streaming engine supporting:
 * - RTSP Server (UDP/TCP auto-negotiated, custom port, Basic Auth, H.264/H.265/AV1, Opus/AAC, or companion L16/L24 PCM)
 * - RTSP Client push (UDP/TCP, Basic Auth, H.264/H.265/AV1, Opus/AAC)
 * - SRT Caller push (latency, StreamID, AES Passphrase, H.264/H.265, Opus/AAC)
 * - RTMP / Enhanced RTMP push (H.264/H.265/AV1, AAC/Opus)
 *
 * Every video and audio MediaCodec output frame is timestamp-aligned through [AvSyncClock]
 * (`System.nanoTime() / 1000` with dynamic AudioRecord capture-buffer delay compensation).
 */
class RootEncoderStreamEngine(
    private val context: Context,
    private val listener: StreamEngineListener,
    private val standaloneAudioEngine: StandaloneRtspAudioEngine,
    override val avSyncClock: AvSyncClock = AvSyncClock(),
) : StreamEngine {

    companion object {
        private const val TAG = "AWA-RootEngine"
    }

    @Volatile
    override var state: StreamEngineState = StreamEngineState.IDLE
        private set

    @Volatile
    override var activeAudioPrepared: Boolean = false
        private set

    private var camera: SyncedRootEncoderCamera2? = null
    private val activeRtspClients = ConcurrentHashMap.newKeySet<ServerClient>()
    private val rtspClientBitrates = ConcurrentHashMap<ServerClient, Long>()
    @Volatile private var latestFps: Int = 0
    @Volatile private var latestTotalBps: Long = 0L
    @Volatile private var configuredAudioKbps: Int = 0

    override fun start(request: StreamStartRequest): Boolean {
        stop()
        // Always stop any leftover standalone RTSP audio before starting a RootEncoder session
        standaloneAudioEngine.stop()

        val config = request.config
        if (!RootEncoderConfigMapper.isRootEncoderProtocol(config.protocol)) {
            Log.w(TAG, "Protocol ${config.protocol} is not handled by RootEncoderStreamEngine")
            updateState(StreamEngineState.ERROR)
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

        val connectChecker = object : ConnectChecker {
            override fun onConnectionStarted(url: String) {
                Log.d(TAG, "Connection started: $url")
            }

            override fun onConnectionSuccess() {
                Log.i(TAG, "Connected (${config.protocol})")
                updateState(StreamEngineState.STREAMING)
                runCatching { camera?.requestKeyFrame() }
                listener.onConnected()
            }

            override fun onConnectionFailed(reason: String) {
                Log.e(TAG, "Connection failed (${config.protocol}): $reason")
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
                Log.i(TAG, "Disconnected (${config.protocol})")
                listener.onDisconnected()
            }

            override fun onAuthError() {
                Log.w(TAG, "Auth error (${config.protocol})")
                listener.onAuthError()
            }

            override fun onAuthSuccess() {
                Log.d(TAG, "Auth success (${config.protocol})")
            }
        }

        val backend = createBackend(config, connectChecker)
        val cam = SyncedRootEncoderCamera2(context, backend, avSyncClock) { sampleMs ->
            val prev = encodeLatencyEmaMs
            encodeLatencyEmaMs = if (prev == null) sampleMs else (prev * 0.85f + sampleMs * 0.15f)
        }
        camera = cam

        // Enforce unified monotonic clock mode inside RootEncoder's encoders
        cam.setTimestampMode(TimestampMode.CLOCK, TimestampMode.CLOCK)
        cam.forceCodecType(
            CodecUtil.CodecType.HARDWARE,
            CodecUtil.CodecType.FIRST_COMPATIBLE_FOUND
        )

        val pedroVideoCodec = RootEncoderConfigMapper.toPedroVideoCodec(config.videoCodec)
        cam.setVideoCodec(pedroVideoCodec)

        val v = request.video
        val videoOk = runCatching {
            cam.prepareVideo(
                v.width,
                v.height,
                v.fps,
                v.bitrateBps,
                v.iFrameIntervalSec,
                v.rotationDegrees
            )
        }.getOrElse {
            Log.e(TAG, "prepareVideo failed for ${config.videoCodec}", it)
            false
        }
        if (!videoOk) {
            stop()
            updateState(StreamEngineState.ERROR)
            listener.onConnectionFailed("prepareVideo failed (${config.videoCodec.label})")
            return false
        }

        // Configure audio: muxed Opus/AAC via RootEncoder, or companion L16/L24 PCM via StandaloneRtspAudioEngine
        var audioOk = false
        val usesCompanionPcm = request.enableAudio && config.audioCodec == AudioCodec.PCM && config.protocol == StreamProtocol.RTSP
        if (request.enableAudio && !usesCompanionPcm) {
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
                cam.setAudioCodec(pedroAudioCodec)
                audioOk = runCatching {
                    cam.prepareAudio(
                        config.audioBitrateBps,
                        config.audioSampleRate.hz,
                        config.audioChannel == AudioChannel.STEREO,
                        true, // echoCanceler
                        true  // noiseSuppressor
                    )
                }.getOrElse {
                    Log.e(TAG, "prepareAudio failed for ${config.audioCodec}; continuing video-only", it)
                    false
                }
                Log.i(
                    TAG,
                    "Muxed audio prepared=$audioOk codec=${config.audioCodec} rate=${config.audioSampleRate.hz}Hz " +
                        "ch=${config.audioChannel.count} bitrate=${config.audioBitrateBps} captureDelay=${captureDelayUs}us"
                )
            }
        } else {
            avSyncClock.startSession(0L)
        }

        activeAudioPrepared = audioOk
        configuredAudioKbps = if (audioOk || usesCompanionPcm) {
            if (config.audioCodec == AudioCodec.PCM) config.pcmBitrateKbps else config.audioBitrateBps / 1000
        } else {
            0
        }
        cam.getStreamClient().setOnlyVideo(!audioOk)

        // Attach RTSP Server client lifecycle listener if in RTSP Server mode
        if (backend is TransportBackend.RtspServerBackend) {
            activeRtspClients.clear()
            rtspClientBitrates.clear()
            backend.server.setClientListener(object : ClientListener {
                override fun onClientConnected(client: ServerClient) {
                    activeRtspClients.add(client)
                    rtspClientBitrates[client] = 0L
                    updateState(StreamEngineState.STREAMING)
                    // Proactively emit an IDR keyframe so rapid reconnects decode first frame immediately.
                    runCatching { cam.requestKeyFrame() }
                    mainHandler.postDelayed({ runCatching { camera?.requestKeyFrame() } }, 150L)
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

        val firstFrameDelivered = AtomicBoolean(false)
        cam.setFpsListener { fps ->
            latestFps = fps
            listener.onFpsMeasured(fps)
            emitTelemetryStats()
            if (firstFrameDelivered.compareAndSet(false, true)) {
                listener.onFirstFrameReady(cam)
            }
        }

        return try {
            if (config.isPushMode) {
                cam.startStream(targetPushUrl.orEmpty())
                updateState(StreamEngineState.STREAMING)
            } else {
                cam.startStream("")
                updateState(StreamEngineState.LISTENING)
            }

            if (audioOk && request.startMuted) {
                runCatching { cam.disableAudio() }
            }

            // Start companion lossless PCM (L16/L24) RTSP audio server sharing the exact same AvSyncClock
            if (usesCompanionPcm) {
                val pcmPort = config.standaloneRtspAudioPort
                val pcmOk = standaloneAudioEngine.start(
                    config = config,
                    port = pcmPort,
                    avSyncClock = avSyncClock,
                    startMuted = request.startMuted
                )
                activeAudioPrepared = pcmOk
                Log.i(TAG, "RTSP companion PCM audio on port $pcmPort started=$pcmOk")
            }

            Log.i(
                TAG,
                "Engine started protocol=${config.protocol} video=${config.videoCodec} " +
                    "audio=${if (request.enableAudio) config.audioCodec else "OFF"} push=${config.isPushMode}"
            )
            true
        } catch (e: Exception) {
            Log.e(TAG, "startStream threw for ${config.protocol}", e)
            stop()
            updateState(StreamEngineState.ERROR)
            listener.onConnectionFailed(e.message ?: "startStream failed")
            false
        }
    }

    override fun stop() {
        standaloneAudioEngine.stop()
        val cam = camera
        camera = null
        activeAudioPrepared = false
        activeRtspClients.clear()
        rtspClientBitrates.clear()

        if (cam != null) {
            // Invariant from docs/ANDROID_GUIDE.md: ALWAYS deAttachPreview() before stopStream() to prevent preview freeze!
            runCatching { (cam.glInterface as? GlStreamInterface)?.deAttachPreview() }
                .onFailure { Log.w(TAG, "deAttachPreview on stop failed", it) }
            runCatching { cam.stopStream() }
                .onFailure { Log.e(TAG, "stopStream failed", it) }
            runCatching { cam.stopCamera() }
                .onFailure { Log.e(TAG, "stopCamera failed", it) }
        }
        avSyncClock.reset()
        latestFps = 0
        latestTotalBps = 0L
        configuredAudioKbps = 0
        encodeLatencyEmaMs = null
        listener.onStatsUpdated(StreamStats())
        updateState(StreamEngineState.IDLE)
    }

    private val mainHandler = android.os.Handler(android.os.Looper.getMainLooper())
    @Volatile private var encodeLatencyEmaMs: Float? = null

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

    override fun isStreaming(): Boolean = camera?.isStreaming == true

    override fun setAudioMuted(muted: Boolean) {
        standaloneAudioEngine.setMuted(muted)
        val cam = camera ?: return
        if (!activeAudioPrepared || standaloneAudioEngine.isRunning) return
        runCatching {
            if (muted) cam.disableAudio() else cam.enableAudio()
        }.onFailure {
            Log.w(TAG, "Failed applying audio mute=$muted", it)
        }
    }

    override fun attachPreviewSurface(surface: Surface, width: Int, height: Int) {
        val cam = camera ?: return
        if (!surface.isValid) return
        runCatching {
            val gl = cam.glInterface as? GlStreamInterface ?: return
            gl.setAspectRatioMode(AspectRatioMode.Fill)
            if (width > 0 && height > 0) {
                gl.setPreviewResolution(width, height)
            }
            gl.attachPreview(surface)
        }.onFailure { Log.e(TAG, "GlStreamInterface.attachPreview failed", it) }
    }

    override fun updatePreviewSurfaceSize(width: Int, height: Int) {
        val cam = camera ?: return
        if (width <= 0 || height <= 0) return
        runCatching {
            (cam.glInterface as? GlStreamInterface)?.setPreviewResolution(width, height)
        }.onFailure { Log.w(TAG, "setPreviewResolution failed", it) }
    }

    override fun detachPreviewSurface() {
        val cam = camera ?: return
        runCatching {
            (cam.glInterface as? GlStreamInterface)?.deAttachPreview()
        }.onFailure { Log.w(TAG, "deAttachPreview failed", it) }
    }

    override fun getCamera2Base(): Camera2Base? = camera

    fun getActiveRtspClientCount(): Int = activeRtspClients.size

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
            StreamProtocol.RTMP -> {
                val client = RtmpClient(checker)
                TransportBackend.RtmpClientBackend(client)
            }
            else -> throw IllegalArgumentException("Unsupported RootEncoder protocol: ${config.protocol}")
        }
    }

    private sealed interface TransportBackend {
        class RtspServerBackend(val server: RtspServer) : TransportBackend
        class RtspClientBackend(val client: RtspClient) : TransportBackend
        class SrtClientBackend(val client: SrtClient) : TransportBackend
        class RtmpClientBackend(val client: RtmpClient) : TransportBackend
    }

    /**
     * Unified [Camera2Base] subclass that routes encoded video/audio through [AvSyncClock]
     * before dispatching to the active RootEncoder transport backend.
     */
    private class SyncedRootEncoderCamera2(
        context: Context,
        private val backend: TransportBackend,
        private val avSyncClock: AvSyncClock,
        private val onEncodeLatencySample: (Float) -> Unit,
    ) : Camera2Base(context) {

        private val keyframeListener = object : StreamClientListener {
            override fun onRequestKeyframe() {
                requestKeyFrame()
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

        override fun onAudioInfoImp(isStereo: Boolean, sampleRate: Int) {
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
                    val rot = videoEncoder.rotation
                    if (rot == 90 || rot == 270) {
                        backend.client.setVideoResolution(videoEncoder.height, videoEncoder.width)
                    } else {
                        backend.client.setVideoResolution(videoEncoder.width, videoEncoder.height)
                    }
                    backend.client.setFps(videoEncoder.fps)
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
