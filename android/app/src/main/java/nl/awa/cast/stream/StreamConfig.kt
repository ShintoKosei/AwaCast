package nl.awa.cast.stream

import android.os.Build

enum class StreamSource(val label: String) {
    CAMERA("摄像头"),
    SCREEN("屏幕采集")
}

enum class ScreenAudioSource(val label: String, val minApi: Int) {
    INTERNAL("系统内录 (默认)", 29),
    MICROPHONE("麦克风", 21),
    MIX("内录 + 麦克风混音", 29),
    NONE("静音", 21)
}

enum class ScreenOrientationMode(val label: String) {
    LOCK_LANDSCAPE("锁定横屏 (默认)"),
    LOCK_PORTRAIT("锁定竖屏"),
    ADAPTIVE("动态自适应")
}

data class ScreenResolutionOption(
    val longEdge: Int,
    val shortEdge: Int,
    val label: String,
    val isNative: Boolean = false,
) {
    val key: String get() = "${longEdge}x${shortEdge}"

    fun resolveDimensions(mode: ScreenOrientationMode, displayIsLandscape: Boolean): Pair<Int, Int> =
        when (mode) {
            ScreenOrientationMode.LOCK_LANDSCAPE -> longEdge to shortEdge
            ScreenOrientationMode.LOCK_PORTRAIT -> shortEdge to longEdge
            ScreenOrientationMode.ADAPTIVE ->
                if (displayIsLandscape) longEdge to shortEdge else shortEdge to longEdge
        }

    companion object {
        val FALLBACK = listOf(
            ScreenResolutionOption(1920, 1080, "1920×1080 (1080p)"),
            ScreenResolutionOption(1280, 720, "1280×720 (720p)"),
        )

        fun parseDimensions(key: String?): Pair<Int, Int>? {
            if (key.isNullOrBlank()) return null
            // Legacy enum migration (P720 / P1080 / P1440)
            when (key.uppercase()) {
                "P720" -> return 1280 to 720
                "P1080" -> return 1920 to 1080
                "P1440" -> return 2560 to 1440
            }
            val parts = key.lowercase().split('x')
            if (parts.size != 2) return null
            val a = parts[0].toIntOrNull() ?: return null
            val b = parts[1].toIntOrNull() ?: return null
            if (a < 320 || b < 240) return null
            return maxOf(a, b) to minOf(a, b)
        }
    }
}

enum class ScreenCanvasResolution(val longEdge: Int, val shortEdge: Int, val label: String) {
    P720(1280, 720, "720p (1280×720)"),
    P1080(1920, 1080, "1080p (1920×1080)"),
    P1440(2560, 1440, "1440p (2560×1440)"),
    NATIVE(0, 0, "原生分辨率 (16px 对齐)");

    fun resolveDimensions(
        mode: ScreenOrientationMode,
        displayIsLandscape: Boolean,
        nativeLongEdge: Int = 1920,
        nativeShortEdge: Int = 1080,
    ): Pair<Int, Int> {
        val l = if (this == NATIVE) HardwareCodecDetector.align16(nativeLongEdge) else longEdge
        val s = if (this == NATIVE) HardwareCodecDetector.align16(nativeShortEdge) else shortEdge
        return when (mode) {
            ScreenOrientationMode.LOCK_LANDSCAPE -> l to s
            ScreenOrientationMode.LOCK_PORTRAIT -> s to l
            ScreenOrientationMode.ADAPTIVE ->
                if (displayIsLandscape) l to s else s to l
        }
    }
}

enum class StreamProtocol(val label: String, val isPushDefault: Boolean) {
    RTSP("RTSP (默认)", false),
    SRT("SRT (抗丢包低延迟)", true), // Phase 2 (1A): 默认 Caller 推流至桌面端 Listener
    WEBRTC_WHIP("WebRTC (WHIP)", true),
    RTMP("RTMP / Enhanced RTMP", true),
    HTTP_MJPEG("HTTP-MJPEG (纯网页预览)", false)
}

enum class VideoCodec(val label: String, val mimeType: String) {
    H264("H.264 (AVC)", "video/avc"),
    H265("H.265 (HEVC)", "video/hevc"),
    AV1("AV1 (实验性)", "video/av01"),
    MJPEG("MJPEG", "image/jpeg")
}

enum class AudioCodec(val label: String) {
    OPUS("Opus (低延迟推荐)"),
    AAC("AAC-LC (高兼容)"),
    PCM("PCM (内网无损)")
}

enum class AudioChannel(val count: Int, val label: String) {
    MONO(1, "单声道 (Mono)"),
    STEREO(2, "立体声 (Stereo)")
}

enum class AudioSampleRate(val hz: Int, val label: String) {
    SR_16000(16000, "16 kHz"),
    SR_24000(24000, "24 kHz"),
    SR_44100(44100, "44.1 kHz"),
    SR_48000(48000, "48 kHz"),
    SR_96000(96000, "96 kHz");

    companion object {
        fun fromHz(hz: Int): AudioSampleRate? = entries.firstOrNull { it.hz == hz }
    }
}

enum class AudioBitDepth(val bits: Int, val minApi: Int, val label: String) {
    BIT_16(16, 21, "16-bit"),
    BIT_24(24, 31, "24-bit") // 需 Android 12 (API 31)+
}

// 音频比特率档位 (bps)
val AUDIO_BITRATES = listOf(32_000, 64_000, 96_000, 128_000, 192_000, 256_000, 320_000)

enum class RtspTransport {
    UDP,
    TCP
}

enum class RtspMode {
    SERVER,
    CLIENT
}

enum class SrtMode {
    LISTENER,
    CALLER
}

val SRT_LATENCY_OPTIONS_MS = listOf(20, 50, 100, 200)

data class HardwareCodecCapabilities(
    val hasH264HwEncoder: Boolean = true,
    val hasH265HwEncoder: Boolean = false,
    val hasAv1HwEncoder: Boolean = false,
    val h264EncoderName: String? = null,
    val h265EncoderName: String? = null,
    val av1EncoderName: String? = null,
) {
    fun isHardwareSupported(codec: VideoCodec): Boolean = when (codec) {
        VideoCodec.H264 -> hasH264HwEncoder
        VideoCodec.H265 -> hasH265HwEncoder
        VideoCodec.AV1 -> hasAv1HwEncoder
        VideoCodec.MJPEG -> true
    }
}

data class StreamConfig(
    val source: StreamSource = StreamSource.CAMERA,
    val protocol: StreamProtocol = StreamProtocol.RTSP,
    val videoCodec: VideoCodec = VideoCodec.H264,
    // Screen mirroring settings (Phase 2.5)
    val screenAudioSource: ScreenAudioSource = ScreenAudioSource.INTERNAL,
    val screenOrientationMode: ScreenOrientationMode = ScreenOrientationMode.LOCK_LANDSCAPE,
    val screenResolution: ScreenCanvasResolution = ScreenCanvasResolution.P1080,
    val screenResolutionKey: String = "1920x1080",
    val screenTargetFps: Int = 0, // 0 = auto (hardware default), otherwise e.g. 30/60/90/120/144
    // Audio settings
    val audioEnabled: Boolean = false,
    val audioCodec: AudioCodec = AudioCodec.OPUS,
    val audioChannel: AudioChannel = AudioChannel.MONO,
    val audioSampleRate: AudioSampleRate = AudioSampleRate.SR_48000,
    val audioBitDepth: AudioBitDepth = AudioBitDepth.BIT_16,
    val audioBitrateBps: Int = 128_000,
    // RTSP settings
    val rtspTransport: RtspTransport = RtspTransport.UDP,
    val rtspMode: RtspMode = RtspMode.SERVER,
    val rtspPort: Int = 8554,
    val rtspPushUrl: String = "",
    val rtspUsername: String = "",
    val rtspPassword: String = "",
    // SRT settings (1A: Caller mode active; Listener deferred)
    val srtMode: SrtMode = SrtMode.CALLER,
    val srtLatencyMs: Int = 50,
    val srtPort: Int = 9000,
    val srtPushUrl: String = "",
    val srtStreamId: String = "",
    val srtPassphrase: String = "",
    // RTMP settings
    val rtmpUrl: String = "",
    val enhancedRtmp: Boolean = true,
    // WebRTC (WHIP) settings
    val whipUrl: String = "",
    val whipBearerToken: String = "",
    val whipIceServer: String = "",
    // HTTP-MJPEG & Control server settings
    val httpPort: Int = 8080,
    val controlBindLoopbackOnly: Boolean = false,
    val jpegQuality: Int = 80,
    val mjpegStandaloneRtspAudio: Boolean = false,
) {
    val isPushMode: Boolean
        get() = when (protocol) {
            StreamProtocol.RTSP -> rtspMode == RtspMode.CLIENT
            StreamProtocol.SRT -> srtMode == SrtMode.CALLER
            StreamProtocol.WEBRTC_WHIP -> true
            StreamProtocol.RTMP -> true
            StreamProtocol.HTTP_MJPEG -> false
        }

    val activeServerPort: Int?
        get() = when (protocol) {
            StreamProtocol.RTSP -> if (rtspMode == RtspMode.SERVER) rtspPort else null
            StreamProtocol.SRT -> if (srtMode == SrtMode.LISTENER) srtPort else null
            StreamProtocol.HTTP_MJPEG -> httpPort
            StreamProtocol.RTMP, StreamProtocol.WEBRTC_WHIP -> null
        }

    /** Audio panel visibility: hidden for HTTP-MJPEG (unless standalone RTSP audio ON) and Screen NONE. */
    val isAudioSectionVisible: Boolean
        get() = when {
            source == StreamSource.SCREEN -> screenAudioSource != ScreenAudioSource.NONE
            else -> protocol != StreamProtocol.HTTP_MJPEG || mjpegStandaloneRtspAudio
        }

    /** Whether screen mirroring requires RECORD_AUDIO permission (MICROPHONE or MIX). */
    val screenRequiresMicPermission: Boolean
        get() = source == StreamSource.SCREEN &&
            (screenAudioSource == ScreenAudioSource.MICROPHONE || screenAudioSource == ScreenAudioSource.MIX)

    /** Live uncompressed PCM bitrate in kbps: hz * bits * ch / 1000. */
    val pcmBitrateKbps: Int
        get() = ((audioSampleRate.hz.toLong() * audioBitDepth.bits * audioChannel.count) / 1000L).toInt()

    val shortProtocolBadge: String
        get() = when (protocol) {
            StreamProtocol.RTSP -> "RTSP"
            StreamProtocol.SRT -> "SRT"
            StreamProtocol.WEBRTC_WHIP -> "WHIP"
            StreamProtocol.RTMP -> if (enhancedRtmp) "eRTMP" else "RTMP"
            StreamProtocol.HTTP_MJPEG -> "MJPEG"
        }

    /** Resolves screen capture canvas (width, height) from hardware-probed key + orientation policy. */
    fun resolveScreenCanvasDimensions(displayIsLandscape: Boolean): Pair<Int, Int> {
        val (longEdge, shortEdge) = ScreenResolutionOption.parseDimensions(screenResolutionKey)
            ?: (screenResolution.longEdge to screenResolution.shortEdge)
        return when (screenOrientationMode) {
            ScreenOrientationMode.LOCK_LANDSCAPE -> longEdge to shortEdge
            ScreenOrientationMode.LOCK_PORTRAIT -> shortEdge to longEdge
            ScreenOrientationMode.ADAPTIVE ->
                if (displayIsLandscape) longEdge to shortEdge else shortEdge to longEdge
        }
    }

    /** Port used by StandaloneRtspAudioEngine when PCM (L16/L24) or HTTP-MJPEG standalone RTSP audio runs. */
    val standaloneRtspAudioPort: Int
        get() = when {
            protocol == StreamProtocol.RTSP && rtspMode == RtspMode.SERVER -> (rtspPort + 1).coerceAtMost(65535)
            else -> rtspPort
        }

    /** True when PCM (L16/L24) audio must run via the dedicated Big-Endian RTP audio server. */
    val usesCompanionPcmAudioServer: Boolean
        get() = source == StreamSource.CAMERA &&
            audioEnabled &&
            audioCodec == AudioCodec.PCM &&
            (protocol == StreamProtocol.RTSP || (protocol == StreamProtocol.HTTP_MJPEG && mjpegStandaloneRtspAudio))

    fun serverEndpointPreview(localIp: String): String? = when (protocol) {
        StreamProtocol.RTSP -> if (rtspMode == RtspMode.SERVER) "rtsp://$localIp:$rtspPort/" else null
        StreamProtocol.SRT -> if (srtMode == SrtMode.LISTENER) "srt://$localIp:$srtPort" else null
        StreamProtocol.HTTP_MJPEG -> "http://$localIp:$httpPort/video"
        StreamProtocol.RTMP, StreamProtocol.WEBRTC_WHIP -> null
    }
}

object StreamConfigValidator {

    /** Screen mirroring excludes HTTP-MJPEG; Camera exposes all protocols. */
    fun allowedProtocols(source: StreamSource): List<StreamProtocol> = when (source) {
        StreamSource.CAMERA -> StreamProtocol.entries
        StreamSource.SCREEN -> StreamProtocol.entries.filter { it != StreamProtocol.HTTP_MJPEG }
    }

    /**
     * Android < 10 (API < 29) hides AudioPlaybackCapture sources (INTERNAL / MIX).
     * WebRTC's JavaAudioDeviceModule does not expose AudioPlaybackCapture natively, so
     * WEBRTC_WHIP in Screen Capture mode is restricted to MICROPHONE / NONE to avoid silent audio.
     */
    fun allowedScreenAudioSources(
        protocol: StreamProtocol = StreamProtocol.RTSP,
        apiLevel: Int = Build.VERSION.SDK_INT
    ): List<ScreenAudioSource> {
        if (protocol == StreamProtocol.WEBRTC_WHIP) {
            return listOf(ScreenAudioSource.MICROPHONE, ScreenAudioSource.NONE)
        }
        return ScreenAudioSource.entries.filter { apiLevel >= it.minApi }
            .ifEmpty { listOf(ScreenAudioSource.MICROPHONE, ScreenAudioSource.NONE) }
    }

    /**
     * Video codecs displayed in UI for the current protocol & Enhanced RTMP state.
     * Note: AV1 remains visible for non-MJPEG / Enhanced-RTMP protocols so the UI can show it
     * grayed-out with a hardware-unsupported annotation when the SoC lacks an AV1 hardware encoder.
     */
    fun displayedVideoCodecs(config: StreamConfig): List<VideoCodec> = when (config.protocol) {
        StreamProtocol.HTTP_MJPEG -> listOf(VideoCodec.MJPEG)
        // 3A: RootEncoder 2.7.5 MPEG-TS (SRT) only supports H.264 / H.265
        StreamProtocol.SRT -> listOf(VideoCodec.H264, VideoCodec.H265)
        StreamProtocol.RTMP -> if (config.enhancedRtmp) {
            listOf(VideoCodec.H264, VideoCodec.H265, VideoCodec.AV1)
        } else {
            listOf(VideoCodec.H264)
        }
        StreamProtocol.RTSP -> listOf(VideoCodec.H264, VideoCodec.H265, VideoCodec.AV1)
        // MediaMTX gortsplib caps H.265 RTP depacketization at 21 NALUs/AU, which Qualcomm HEVC
        // multi-slice encoders exceed; expose H.264 (+ HW AV1) only under WHIP.
        StreamProtocol.WEBRTC_WHIP -> listOf(VideoCodec.H264, VideoCodec.AV1)
    }

    /** Whether a displayed video codec can actually be selected on this device. */
    fun isVideoCodecSelectable(
        codec: VideoCodec,
        config: StreamConfig,
        caps: HardwareCodecCapabilities
    ): Boolean {
        if (codec !in displayedVideoCodecs(config)) return false
        return when (codec) {
            VideoCodec.AV1 -> caps.hasAv1HwEncoder
            VideoCodec.H265 -> caps.hasH265HwEncoder
            VideoCodec.H264, VideoCodec.MJPEG -> true
        }
    }

    fun allowedAudioCodecs(config: StreamConfig): List<AudioCodec> = when (config.protocol) {
        StreamProtocol.WEBRTC_WHIP -> listOf(AudioCodec.OPUS)
        StreamProtocol.RTMP -> if (config.enhancedRtmp) {
            listOf(AudioCodec.OPUS, AudioCodec.AAC)
        } else {
            listOf(AudioCodec.AAC)
        }
        // 2A: MPEG-TS over SRT carries Opus / AAC only; lossless PCM (L16/L24) is RTSP-only
        StreamProtocol.SRT -> listOf(AudioCodec.OPUS, AudioCodec.AAC)
        StreamProtocol.RTSP -> if (config.source == StreamSource.SCREEN) {
            listOf(AudioCodec.OPUS, AudioCodec.AAC)
        } else {
            listOf(AudioCodec.OPUS, AudioCodec.AAC, AudioCodec.PCM)
        }
        StreamProtocol.HTTP_MJPEG -> listOf(AudioCodec.OPUS, AudioCodec.AAC, AudioCodec.PCM)
    }

    fun allowedSampleRates(
        codec: AudioCodec,
        hardwareSupportedHz: Set<Int>? = null
    ): List<AudioSampleRate> {
        val codecAllowed = when (codec) {
            AudioCodec.OPUS -> listOf(
                AudioSampleRate.SR_16000,
                AudioSampleRate.SR_24000,
                AudioSampleRate.SR_48000
            )
            AudioCodec.AAC -> listOf(
                AudioSampleRate.SR_16000,
                AudioSampleRate.SR_24000,
                AudioSampleRate.SR_44100,
                AudioSampleRate.SR_48000
            )
            AudioCodec.PCM -> AudioSampleRate.entries
        }
        if (hardwareSupportedHz.isNullOrEmpty()) return codecAllowed
        val intersected = codecAllowed.filter { it.hz in hardwareSupportedHz }
        return intersected.ifEmpty { codecAllowed }
    }

    fun allowedBitDepths(
        codec: AudioCodec,
        apiLevel: Int = Build.VERSION.SDK_INT
    ): List<AudioBitDepth> = when (codec) {
        AudioCodec.OPUS, AudioCodec.AAC -> listOf(AudioBitDepth.BIT_16)
        AudioCodec.PCM -> AudioBitDepth.entries.filter { apiLevel >= it.minApi }
            .ifEmpty { listOf(AudioBitDepth.BIT_16) }
    }

    fun isBitDepthVisible(codec: AudioCodec): Boolean = codec == AudioCodec.PCM

    fun allowedAudioBitrates(codec: AudioCodec): List<Int> = when (codec) {
        AudioCodec.OPUS -> AUDIO_BITRATES
        AudioCodec.AAC -> AUDIO_BITRATES.filter { it >= 64_000 }
        AudioCodec.PCM -> emptyList() // Read-only computed bitrate
    }

    /**
     * Applies the full Protocol × VideoCodec × AudioCodec × AudioParams validation matrix
     * and auto-falls back any illegal combination so invalid parameters can never reach encoders.
     */
    fun sanitize(
        config: StreamConfig,
        caps: HardwareCodecCapabilities,
        apiLevel: Int = Build.VERSION.SDK_INT,
        hardwareSupportedHz: Set<Int>? = null
    ): StreamConfig {
        val allowedProtos = allowedProtocols(config.source)
        val validProtocol = if (config.protocol in allowedProtos) config.protocol else StreamProtocol.RTSP

        val allowedScreenAudio = allowedScreenAudioSources(validProtocol, apiLevel)
        val validScreenAudio = if (config.screenAudioSource in allowedScreenAudio) {
            config.screenAudioSource
        } else {
            ScreenAudioSource.MICROPHONE
        }

        val working = config.copy(
            protocol = validProtocol,
            screenAudioSource = validScreenAudio,
        )

        val displayedVideo = displayedVideoCodecs(working)
        val validVideo = if (
            working.videoCodec in displayedVideo &&
            isVideoCodecSelectable(working.videoCodec, working, caps)
        ) {
            working.videoCodec
        } else {
            displayedVideo.firstOrNull { isVideoCodecSelectable(it, working, caps) }
                ?: if (working.protocol == StreamProtocol.HTTP_MJPEG) VideoCodec.MJPEG else VideoCodec.H264
        }

        val allowedAudio = allowedAudioCodecs(working)
        val validAudioCodec = if (working.audioCodec in allowedAudio) {
            working.audioCodec
        } else {
            when {
                AudioCodec.OPUS in allowedAudio -> AudioCodec.OPUS
                AudioCodec.AAC in allowedAudio -> AudioCodec.AAC
                else -> allowedAudio.first()
            }
        }

        val allowedRates = allowedSampleRates(validAudioCodec, hardwareSupportedHz)
        val validSampleRate = if (working.audioSampleRate in allowedRates) {
            working.audioSampleRate
        } else {
            if (AudioSampleRate.SR_48000 in allowedRates) AudioSampleRate.SR_48000
            else allowedRates.last()
        }

        val allowedDepths = allowedBitDepths(validAudioCodec, apiLevel)
        val validBitDepth = if (working.audioBitDepth in allowedDepths) {
            working.audioBitDepth
        } else {
            AudioBitDepth.BIT_16
        }

        val allowedBitrates = allowedAudioBitrates(validAudioCodec)
        val validBitrate = if (allowedBitrates.isEmpty()) {
            working.audioBitrateBps.coerceIn(32_000, 320_000)
        } else if (working.audioBitrateBps in allowedBitrates) {
            working.audioBitrateBps
        } else {
            if (128_000 in allowedBitrates) 128_000 else allowedBitrates.first()
        }

        val validSrtLatency = if (working.srtLatencyMs in SRT_LATENCY_OPTIONS_MS) {
            working.srtLatencyMs
        } else {
            50
        }
        // 1A: SRT Listener is unavailable in RootEncoder 2.7.5; force Caller mode
        val validSrtMode = SrtMode.CALLER

        return working.copy(
            videoCodec = validVideo,
            audioCodec = validAudioCodec,
            audioSampleRate = validSampleRate,
            audioBitDepth = validBitDepth,
            audioBitrateBps = validBitrate,
            srtMode = validSrtMode,
            rtspPort = working.rtspPort.coerceIn(1024, 65535),
            srtPort = working.srtPort.coerceIn(1024, 65535),
            httpPort = working.httpPort.coerceIn(1024, 65535),
            srtLatencyMs = validSrtLatency,
            jpegQuality = working.jpegQuality.coerceIn(10, 100),
        )
    }
}
