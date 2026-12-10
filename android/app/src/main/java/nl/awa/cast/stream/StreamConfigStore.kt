package nl.awa.cast.stream

import android.content.Context
import android.content.SharedPreferences
import java.security.SecureRandom

object StreamConfigStore {
    private const val PREFS_NAME = "awacast_settings"
    private const val INITIAL_AUTH_USER = "awacast"
    private const val PASSWORD_ALPHABET = "ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz23456789"
    private val secureRandom = SecureRandom()

    private const val KEY_SOURCE = "stream_source_v1"
    private const val KEY_SCREEN_AUDIO_SOURCE = "stream_screen_audio_source"
    private const val KEY_SCREEN_ORIENTATION_MODE = "stream_screen_orientation_mode"
    private const val KEY_SCREEN_RESOLUTION = "stream_screen_resolution"
    private const val KEY_SCREEN_RESOLUTION_KEY = "stream_screen_resolution_key"
    private const val KEY_SCREEN_TARGET_FPS = "stream_screen_target_fps"
    private const val KEY_PROTOCOL = "stream_protocol_v2"
    private const val KEY_VIDEO_CODEC = "stream_video_codec"
    private const val KEY_AUDIO_ENABLED = "audio_enabled"
    private const val KEY_AUDIO_CODEC = "stream_audio_codec"
    private const val KEY_AUDIO_CHANNEL = "stream_audio_channel"
    private const val KEY_AUDIO_SAMPLE_RATE = "audio_sample_rate"
    private const val KEY_AUDIO_BIT_DEPTH = "stream_audio_bit_depth"
    private const val KEY_AUDIO_BITRATE_BPS = "stream_audio_bitrate_bps"

    private const val KEY_RTSP_TRANSPORT = "stream_rtsp_transport"
    private const val KEY_RTSP_MODE = "stream_rtsp_mode"
    private const val KEY_RTSP_PORT = "stream_rtsp_port"
    private const val KEY_RTSP_PUSH_URL = "stream_rtsp_push_url"
    private const val KEY_RTSP_USERNAME = "stream_rtsp_username"
    private const val KEY_RTSP_PASSWORD = "stream_rtsp_password"

    private const val KEY_SRT_MODE = "stream_srt_mode"
    private const val KEY_SRT_LATENCY_MS = "stream_srt_latency_ms"
    private const val KEY_SRT_PORT = "stream_srt_port"
    private const val KEY_SRT_PUSH_URL = "stream_srt_push_url"
    private const val KEY_SRT_STREAM_ID = "stream_srt_stream_id"
    private const val KEY_SRT_PASSPHRASE = "stream_srt_passphrase"

    private const val KEY_RTMP_URL = "stream_rtmp_url"
    private const val KEY_ENHANCED_RTMP = "stream_enhanced_rtmp"

    private const val KEY_WHIP_URL = "stream_whip_url"
    private const val KEY_WHIP_BEARER_TOKEN = "stream_whip_bearer_token"
    private const val KEY_WHIP_ICE_SERVER = "stream_whip_ice_server"

    private const val KEY_HTTP_PORT = "stream_http_port"
    private const val KEY_CONTROL_LOOPBACK_ONLY = "security_control_loopback_only"
    private const val KEY_INITIAL_AUTH_SEEDED = "security_initial_auth_seeded_v1"
    private const val KEY_JPEG_QUALITY = "jpeg_quality"
    private const val KEY_MJPEG_STANDALONE_RTSP_AUDIO = "stream_mjpeg_standalone_rtsp_audio"

    internal fun generateInitialPassword(length: Int = 12): String {
        val sb = StringBuilder(length)
        repeat(length) {
            sb.append(PASSWORD_ALPHABET[secureRandom.nextInt(PASSWORD_ALPHABET.length)])
        }
        return sb.toString()
    }

    // Legacy key from pre-refactor builds
    private const val LEGACY_STREAM_MODE = "stream_mode"

    fun load(context: Context): StreamConfig =
        load(context.applicationContext.getSharedPreferences(PREFS_NAME, Context.MODE_PRIVATE))

    fun load(prefs: SharedPreferences): StreamConfig {
        val source = prefs.getString(KEY_SOURCE, null)?.let { name ->
            runCatching { StreamSource.valueOf(name) }.getOrNull()
        } ?: StreamSource.CAMERA

        val screenAudioSource = prefs.getString(KEY_SCREEN_AUDIO_SOURCE, null)?.let { name ->
            runCatching { ScreenAudioSource.valueOf(name) }.getOrNull()
        } ?: ScreenAudioSource.INTERNAL

        val screenOrientationMode = prefs.getString(KEY_SCREEN_ORIENTATION_MODE, null)?.let { name ->
            runCatching { ScreenOrientationMode.valueOf(name) }.getOrNull()
        } ?: ScreenOrientationMode.LOCK_LANDSCAPE

        val screenResolution = prefs.getString(KEY_SCREEN_RESOLUTION, null)?.let { name ->
            runCatching { ScreenCanvasResolution.valueOf(name) }.getOrNull()
        } ?: ScreenCanvasResolution.P1080

        val screenResolutionKey = prefs.getString(KEY_SCREEN_RESOLUTION_KEY, null)?.takeIf {
            ScreenResolutionOption.parseDimensions(it) != null
        } ?: "${screenResolution.longEdge}x${screenResolution.shortEdge}"

        val screenTargetFps = prefs.getInt(KEY_SCREEN_TARGET_FPS, 0).coerceIn(0, 240)

        val protocol = prefs.getString(KEY_PROTOCOL, null)?.let { name ->
            runCatching { StreamProtocol.valueOf(name) }.getOrNull()
        } ?: run {
            when (prefs.getString(LEGACY_STREAM_MODE, null)) {
                "MJPEG" -> StreamProtocol.HTTP_MJPEG
                else -> StreamProtocol.RTSP
            }
        }

        val videoCodec = prefs.getString(KEY_VIDEO_CODEC, null)?.let { name ->
            runCatching { VideoCodec.valueOf(name) }.getOrNull()
        } ?: if (protocol == StreamProtocol.HTTP_MJPEG) VideoCodec.MJPEG else VideoCodec.H264

        val audioCodec = prefs.getString(KEY_AUDIO_CODEC, null)?.let { name ->
            runCatching { AudioCodec.valueOf(name) }.getOrNull()
        } ?: AudioCodec.OPUS

        val audioChannel = prefs.getString(KEY_AUDIO_CHANNEL, null)?.let { name ->
            runCatching { AudioChannel.valueOf(name) }.getOrNull()
        } ?: AudioChannel.MONO

        val audioSampleRate = AudioSampleRate.fromHz(
            prefs.getInt(KEY_AUDIO_SAMPLE_RATE, AudioSampleRate.SR_48000.hz)
        ) ?: AudioSampleRate.SR_48000

        val audioBitDepth = prefs.getString(KEY_AUDIO_BIT_DEPTH, null)?.let { name ->
            runCatching { AudioBitDepth.valueOf(name) }.getOrNull()
        } ?: AudioBitDepth.BIT_16

        val rtspTransport = prefs.getString(KEY_RTSP_TRANSPORT, null)?.let { name ->
            runCatching { RtspTransport.valueOf(name) }.getOrNull()
        } ?: RtspTransport.UDP

        val rtspMode = prefs.getString(KEY_RTSP_MODE, null)?.let { name ->
            runCatching { RtspMode.valueOf(name) }.getOrNull()
        } ?: RtspMode.SERVER

        val srtMode = prefs.getString(KEY_SRT_MODE, null)?.let { name ->
            runCatching { SrtMode.valueOf(name) }.getOrNull()
        } ?: SrtMode.CALLER

        val rtspPassDec = SecretPrefsCipher.decryptDetailed(prefs.getString(KEY_RTSP_PASSWORD, "") ?: "")
        val srtPassDec = SecretPrefsCipher.decryptDetailed(prefs.getString(KEY_SRT_PASSPHRASE, "") ?: "")
        val whipTokDec = SecretPrefsCipher.decryptDetailed(prefs.getString(KEY_WHIP_BEARER_TOKEN, "") ?: "")

        var rtspUser = prefs.getString(KEY_RTSP_USERNAME, "") ?: ""
        var rtspPass = rtspPassDec.value
        val cleanupEditor = if (rtspPassDec.corrupted || srtPassDec.corrupted || whipTokDec.corrupted) {
            prefs.edit().apply {
                if (rtspPassDec.corrupted) remove(KEY_RTSP_PASSWORD)
                if (srtPassDec.corrupted) remove(KEY_SRT_PASSPHRASE)
                if (whipTokDec.corrupted) remove(KEY_WHIP_BEARER_TOKEN)
            }
        } else {
            null
        }
        cleanupEditor?.apply()

        // Secure-by-default on fresh installs: seed a random per-install credential so :8080 / :8554
        // are not exposed unauthenticated on shared LANs. Existing installs keep their saved settings.
        val isFreshInstall = !prefs.contains(KEY_INITIAL_AUTH_SEEDED) &&
            !prefs.contains(KEY_PROTOCOL) &&
            !prefs.contains(LEGACY_STREAM_MODE) &&
            !prefs.contains(KEY_RTSP_USERNAME) &&
            !prefs.contains(KEY_RTSP_PASSWORD)
        if (isFreshInstall) {
            rtspUser = INITIAL_AUTH_USER
            rtspPass = generateInitialPassword(12)
            prefs.edit()
                .putString(KEY_RTSP_USERNAME, rtspUser)
                .putString(KEY_RTSP_PASSWORD, SecretPrefsCipher.encrypt(rtspPass))
                .putBoolean(KEY_INITIAL_AUTH_SEEDED, true)
                .apply()
        } else if (!prefs.contains(KEY_INITIAL_AUTH_SEEDED)) {
            prefs.edit().putBoolean(KEY_INITIAL_AUTH_SEEDED, true).apply()
        }

        return StreamConfig(
            source = source,
            protocol = protocol,
            videoCodec = videoCodec,
            screenAudioSource = screenAudioSource,
            screenOrientationMode = screenOrientationMode,
            screenResolution = screenResolution,
            screenResolutionKey = screenResolutionKey,
            screenTargetFps = screenTargetFps,
            audioEnabled = prefs.getBoolean(KEY_AUDIO_ENABLED, false),
            audioCodec = audioCodec,
            audioChannel = audioChannel,
            audioSampleRate = audioSampleRate,
            audioBitDepth = audioBitDepth,
            audioBitrateBps = prefs.getInt(KEY_AUDIO_BITRATE_BPS, 128_000),
            rtspTransport = rtspTransport,
            rtspMode = rtspMode,
            rtspPort = prefs.getInt(KEY_RTSP_PORT, 8554),
            rtspPushUrl = prefs.getString(KEY_RTSP_PUSH_URL, "") ?: "",
            rtspUsername = rtspUser,
            rtspPassword = rtspPass,
            srtMode = srtMode,
            srtLatencyMs = prefs.getInt(KEY_SRT_LATENCY_MS, 50),
            srtPort = prefs.getInt(KEY_SRT_PORT, 9000),
            srtPushUrl = prefs.getString(KEY_SRT_PUSH_URL, "") ?: "",
            srtStreamId = prefs.getString(KEY_SRT_STREAM_ID, "") ?: "",
            srtPassphrase = srtPassDec.value,
            rtmpUrl = prefs.getString(KEY_RTMP_URL, "") ?: "",
            enhancedRtmp = prefs.getBoolean(KEY_ENHANCED_RTMP, true),
            whipUrl = prefs.getString(KEY_WHIP_URL, "") ?: "",
            whipBearerToken = whipTokDec.value,
            whipIceServer = prefs.getString(KEY_WHIP_ICE_SERVER, "") ?: "",
            httpPort = prefs.getInt(KEY_HTTP_PORT, 8080),
            controlBindLoopbackOnly = prefs.getBoolean(KEY_CONTROL_LOOPBACK_ONLY, false),
            jpegQuality = prefs.getInt(KEY_JPEG_QUALITY, 80).coerceIn(10, 100),
            mjpegStandaloneRtspAudio = prefs.getBoolean(KEY_MJPEG_STANDALONE_RTSP_AUDIO, false),
        )
    }

    fun save(context: Context, config: StreamConfig) {
        save(context.applicationContext.getSharedPreferences(PREFS_NAME, Context.MODE_PRIVATE), config)
    }

    fun save(prefs: SharedPreferences, config: StreamConfig) {
        prefs.edit()
            .putString(KEY_SOURCE, config.source.name)
            .putString(KEY_SCREEN_AUDIO_SOURCE, config.screenAudioSource.name)
            .putString(KEY_SCREEN_ORIENTATION_MODE, config.screenOrientationMode.name)
            .putString(KEY_SCREEN_RESOLUTION, config.screenResolution.name)
            .putString(KEY_SCREEN_RESOLUTION_KEY, config.screenResolutionKey)
            .putInt(KEY_SCREEN_TARGET_FPS, config.screenTargetFps)
            .putString(KEY_PROTOCOL, config.protocol.name)
            .putString(
                LEGACY_STREAM_MODE,
                if (config.protocol == StreamProtocol.HTTP_MJPEG) "MJPEG" else "H264_RTSP"
            )
            .putString(KEY_VIDEO_CODEC, config.videoCodec.name)
            .putBoolean(KEY_AUDIO_ENABLED, config.audioEnabled)
            .putString(KEY_AUDIO_CODEC, config.audioCodec.name)
            .putString(KEY_AUDIO_CHANNEL, config.audioChannel.name)
            .putInt(KEY_AUDIO_SAMPLE_RATE, config.audioSampleRate.hz)
            .putString(KEY_AUDIO_BIT_DEPTH, config.audioBitDepth.name)
            .putInt(KEY_AUDIO_BITRATE_BPS, config.audioBitrateBps)
            .putString(KEY_RTSP_TRANSPORT, config.rtspTransport.name)
            .putString(KEY_RTSP_MODE, config.rtspMode.name)
            .putInt(KEY_RTSP_PORT, config.rtspPort)
            .putString(KEY_RTSP_PUSH_URL, config.rtspPushUrl)
            .putString(KEY_RTSP_USERNAME, config.rtspUsername)
            .putString(KEY_RTSP_PASSWORD, SecretPrefsCipher.encrypt(config.rtspPassword))
            .putString(KEY_SRT_MODE, config.srtMode.name)
            .putInt(KEY_SRT_LATENCY_MS, config.srtLatencyMs)
            .putInt(KEY_SRT_PORT, config.srtPort)
            .putString(KEY_SRT_PUSH_URL, config.srtPushUrl)
            .putString(KEY_SRT_STREAM_ID, config.srtStreamId)
            .putString(KEY_SRT_PASSPHRASE, SecretPrefsCipher.encrypt(config.srtPassphrase))
            .putString(KEY_RTMP_URL, config.rtmpUrl)
            .putBoolean(KEY_ENHANCED_RTMP, config.enhancedRtmp)
            .putString(KEY_WHIP_URL, config.whipUrl)
            .putString(KEY_WHIP_BEARER_TOKEN, SecretPrefsCipher.encrypt(config.whipBearerToken))
            .putString(KEY_WHIP_ICE_SERVER, config.whipIceServer)
            .putInt(KEY_HTTP_PORT, config.httpPort)
            .putBoolean(KEY_CONTROL_LOOPBACK_ONLY, config.controlBindLoopbackOnly)
            .putBoolean(KEY_INITIAL_AUTH_SEEDED, true)
            .putInt(KEY_JPEG_QUALITY, config.jpegQuality)
            .putBoolean(KEY_MJPEG_STANDALONE_RTSP_AUDIO, config.mjpegStandaloneRtspAudio)
            .apply()
    }
}
