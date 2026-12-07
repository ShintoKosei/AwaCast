package nl.awa.cast.stream

import android.view.Surface
import com.pedro.library.base.Camera2Base
import com.pedro.rtsp.rtsp.Protocol as PedroRtspProtocol
import com.pedro.srt.srt.packets.control.handshake.EncryptionType
import java.net.URLEncoder

enum class StreamEngineState {
    IDLE,
    PREPARING,
    LISTENING,
    STREAMING,
    ERROR
}

data class StreamVideoParams(
    val width: Int,
    val height: Int,
    val fps: Int,
    val bitrateBps: Int,
    val iFrameIntervalSec: Int,
    val rotationDegrees: Int,
    val lowLatency: Boolean,
)

data class StreamStartRequest(
    val config: StreamConfig,
    val video: StreamVideoParams,
    val enableAudio: Boolean,
    val startMuted: Boolean,
)

data class StreamStats(
    val videoBitrateKbps: Int = 0,
    val audioBitrateKbps: Int = 0,
    val fps: Int = 0,
    val rttMs: Int? = null,
    val avSyncOffsetMs: Long? = null,
    val encodeLatencyMs: Float? = null,
)

interface StreamEngineListener {
    fun onStateChanged(state: StreamEngineState) = Unit
    fun onConnected() = Unit
    fun onDisconnected() = Unit
    fun onConnectionFailed(reason: String) = Unit
    fun onAuthError() = Unit
    fun onClientCountChanged(count: Int) = Unit
    fun onBitrateChanged(totalBps: Long) = Unit
    fun onFpsMeasured(fps: Int) = Unit
    fun onStatsUpdated(stats: StreamStats) = Unit
    fun onFirstFrameReady(camera: Camera2Base) = Unit
}

/**
 * Protocol-agnostic streaming engine interface decoupling [nl.awa.cast.viewModel.CameraViewModel]
 * from concrete RootEncoder (RTSP / SRT / RTMP), HTTP-MJPEG, and future Phase 3 WebRTC (WHIP) backends.
 */
interface StreamEngine {
    val state: StreamEngineState
    val activeAudioPrepared: Boolean
    val avSyncClock: AvSyncClock

    fun start(request: StreamStartRequest): Boolean
    fun stop()
    fun isStreaming(): Boolean
    fun setAudioMuted(muted: Boolean)
    fun attachPreviewSurface(surface: Surface, width: Int, height: Int)
    fun updatePreviewSurfaceSize(width: Int, height: Int)
    fun detachPreviewSurface()
    fun getCamera2Base(): Camera2Base?
}

/**
 * Pure configuration mapping helpers between AWA [StreamConfig] and RootEncoder 2.7.5 APIs.
 * Separated so unit tests can verify every protocol parameter & URL construction without Android runtime.
 */
object RootEncoderConfigMapper {

    fun toPedroVideoCodec(codec: VideoCodec): com.pedro.common.VideoCodec = when (codec) {
        VideoCodec.H264 -> com.pedro.common.VideoCodec.H264
        VideoCodec.H265 -> com.pedro.common.VideoCodec.H265
        VideoCodec.AV1 -> com.pedro.common.VideoCodec.AV1
        VideoCodec.MJPEG -> com.pedro.common.VideoCodec.H264
    }

    /**
     * Maps AWA [AudioCodec] to RootEncoder's codec enum.
     * Returns `null` for lossless [AudioCodec.PCM], which is routed through the dedicated
     * Big-Endian L16/L24 RTP server (`StandaloneRtspAudioEngine`).
     */
    fun toPedroAudioCodec(codec: AudioCodec): com.pedro.common.AudioCodec? = when (codec) {
        AudioCodec.OPUS -> com.pedro.common.AudioCodec.OPUS
        AudioCodec.AAC -> com.pedro.common.AudioCodec.AAC
        AudioCodec.PCM -> null
    }

    fun toPedroRtspProtocol(transport: RtspTransport): PedroRtspProtocol = when (transport) {
        RtspTransport.UDP -> PedroRtspProtocol.UDP
        RtspTransport.TCP -> PedroRtspProtocol.TCP
    }

    /**
     * Builds the SRT Caller URL, injecting `latency` and optional `streamid` query parameters
     * when not already present in the user's URL.
     */
    fun buildSrtCallerUrl(config: StreamConfig): String {
        val base = config.srtPushUrl.trim()
        if (base.isEmpty()) return ""
        val params = mutableListOf<String>()
        val lower = base.lowercase()
        if (!lower.contains("latency=")) {
            params += "latency=${config.srtLatencyMs}"
        }
        if (config.srtStreamId.isNotBlank() && !lower.contains("streamid=")) {
            val encoded = URLEncoder.encode(config.srtStreamId.trim(), "UTF-8")
            params += "streamid=$encoded"
        }
        if (params.isEmpty()) return base
        val sep = if (base.contains("?")) "&" else "?"
        return "$base$sep${params.joinToString("&")}"
    }

    /** Resolves the push URL for push-mode protocols, or `null` for server/listener modes. */
    fun resolveTargetPushUrl(config: StreamConfig): String? = when (config.protocol) {
        StreamProtocol.RTSP -> if (config.rtspMode == RtspMode.CLIENT) config.rtspPushUrl.trim() else null
        StreamProtocol.SRT -> buildSrtCallerUrl(config)
        StreamProtocol.RTMP -> config.rtmpUrl.trim()
        StreamProtocol.WEBRTC_WHIP -> config.whipUrl.trim()
        StreamProtocol.HTTP_MJPEG -> null
    }

    /** Selects AES-128 by default for SRT passphrases (valid SRT passphrases are 10..79 chars). */
    fun resolveSrtEncryptionType(passphrase: String): EncryptionType =
        if (passphrase.length in 10..79) EncryptionType.AES128 else EncryptionType.NONE

    /** Whether the current protocol uses RootEncoder's muxed pipeline in Phase 2. */
    fun isRootEncoderProtocol(protocol: StreamProtocol): Boolean = when (protocol) {
        StreamProtocol.RTSP,
        StreamProtocol.SRT,
        StreamProtocol.RTMP -> true
        StreamProtocol.HTTP_MJPEG,
        StreamProtocol.WEBRTC_WHIP -> false
    }

    /**
     * Estimates the actual AudioRecord buffer size in bytes that RootEncoder allocates
     * (`max(minBufferSize * 2, 4096)`) so [AvSyncClock] can compute capture latency accurately.
     */
    fun estimateRootEncoderAudioBufferBytes(minBufferBytes: Int): Int {
        if (minBufferBytes <= 0) return 4096
        return maxOf(minBufferBytes, 4096)
    }
}
