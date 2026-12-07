package nl.awa.cast.stream

import android.content.Context
import android.hardware.display.DisplayManager
import android.media.AudioFormat
import android.media.AudioRecord
import android.media.MediaCodecInfo
import android.media.MediaCodecList
import android.os.Build
import android.util.DisplayMetrics
import android.util.Log
import android.view.Display
import android.view.WindowManager
import kotlin.math.roundToInt

data class ScreenHardwareCapabilities(
    val nativeLongEdge: Int,
    val nativeShortEdge: Int,
    val maxDisplayRefreshHz: Int,
    val supportedResolutions: List<ScreenResolutionOption>,
    val supportedFpsOptions: List<Int>,
    val displayRefreshRates: List<Int> = emptyList(),
)

object HardwareCodecDetector {

    private const val TAG = "AWA"

    private val KNOWN_SOFTWARE_PREFIXES = listOf(
        "c2.android.",
        "omx.google.",
        "c2.google.",
        "omx.ffmpeg.",
        "avcodec.",
    )

    /**
     * Pure predicate so unit tests can verify software-encoder exclusion
     * (including `c2.android.av1.encoder`) without an Android runtime.
     */
    internal fun isHardwareEncoderName(
        name: String,
        isHardwareAccelerated: Boolean? = null,
        isSoftwareOnly: Boolean? = null
    ): Boolean {
        val lower = name.lowercase()
        if (KNOWN_SOFTWARE_PREFIXES.any { lower.startsWith(it) }) return false
        if (lower.contains(".sw.") || lower.endsWith(".sw")) return false
        if (isSoftwareOnly == true) return false
        if (isHardwareAccelerated != null) return isHardwareAccelerated
        return true
    }

    /**
     * Scans MediaCodecList for hardware video encoders (H.264, H.265, AV1).
     * Explicitly excludes software encoders such as `c2.android.av1.encoder`.
     */
    fun detect(): HardwareCodecCapabilities {
        var h264Name: String? = null
        var h265Name: String? = null
        var av1Name: String? = null

        runCatching {
            val codecInfos = MediaCodecList(MediaCodecList.REGULAR_CODECS).codecInfos
            for (info in codecInfos) {
                if (!info.isEncoder) continue
                val hwFlag = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) info.isHardwareAccelerated else null
                val swFlag = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) info.isSoftwareOnly else null
                if (!isHardwareEncoderName(info.name, hwFlag, swFlag)) continue

                for (type in info.supportedTypes) {
                    when {
                        type.equals(VideoCodec.H264.mimeType, ignoreCase = true) && h264Name == null ->
                            h264Name = info.name
                        type.equals(VideoCodec.H265.mimeType, ignoreCase = true) && h265Name == null ->
                            h265Name = info.name
                        type.equals(VideoCodec.AV1.mimeType, ignoreCase = true) && av1Name == null ->
                            av1Name = info.name
                    }
                }
            }
        }.onFailure {
            Log.w(TAG, "Hardware codec detection failed", it)
        }

        val caps = HardwareCodecCapabilities(
            hasH264HwEncoder = h264Name != null,
            hasH265HwEncoder = h265Name != null,
            hasAv1HwEncoder = av1Name != null,
            h264EncoderName = h264Name,
            h265EncoderName = h265Name,
            av1EncoderName = av1Name,
        )
        Log.d(
            TAG,
            "HW encoders detected: H264=${caps.h264EncoderName} H265=${caps.h265EncoderName} AV1=${caps.av1EncoderName}"
        )
        return caps
    }

    fun audioChannelConfig(channel: AudioChannel): Int = when (channel) {
        AudioChannel.MONO -> AudioFormat.CHANNEL_IN_MONO
        AudioChannel.STEREO -> AudioFormat.CHANNEL_IN_STEREO
    }

    fun audioEncoding(bitDepth: AudioBitDepth, apiLevel: Int = Build.VERSION.SDK_INT): Int =
        when (bitDepth) {
            AudioBitDepth.BIT_16 -> AudioFormat.ENCODING_PCM_16BIT
            AudioBitDepth.BIT_24 -> if (apiLevel >= Build.VERSION_CODES.S) {
                AudioFormat.ENCODING_PCM_24BIT_PACKED
            } else {
                AudioFormat.ENCODING_PCM_16BIT
            }
        }

    /**
     * Queries AudioRecord.getMinBufferSize for the requested capture format.
     * Returns the buffer size in bytes (> 0 if supported), or <= 0 if unsupported.
     */
    fun queryMinAudioBufferSize(
        sampleRate: AudioSampleRate,
        channel: AudioChannel,
        bitDepth: AudioBitDepth,
        apiLevel: Int = Build.VERSION.SDK_INT
    ): Int {
        if (bitDepth == AudioBitDepth.BIT_24 && apiLevel < AudioBitDepth.BIT_24.minApi) {
            return AudioRecord.ERROR_BAD_VALUE
        }
        return runCatching {
            AudioRecord.getMinBufferSize(
                sampleRate.hz,
                audioChannelConfig(channel),
                audioEncoding(bitDepth, apiLevel)
            )
        }.getOrDefault(AudioRecord.ERROR)
    }

    /** Probes which AudioSampleRate entries are supported by AudioRecord on this device. */
    fun probeSupportedSampleRates(
        channel: AudioChannel = AudioChannel.MONO,
        bitDepth: AudioBitDepth = AudioBitDepth.BIT_16
    ): Set<Int> {
        val supported = AudioSampleRate.entries
            .filter { queryMinAudioBufferSize(it, channel, bitDepth) > 0 }
            .map { it.hz }
            .toSet()
        return supported.ifEmpty { setOf(AudioSampleRate.SR_48000.hz, AudioSampleRate.SR_44100.hz) }
    }

    /**
     * Queries real display physical resolution, supported refresh rates (60/90/120/144Hz+),
     * and the selected video codec's hardware MediaCodec VideoCapabilities to build hardware-safe
     * screen capture resolution & FPS lists.
     */
    fun probeScreenCapabilities(
        context: Context,
        videoCodec: VideoCodec,
        selectedResolutionKey: String? = null,
    ): ScreenHardwareCapabilities {
        val (rawW, rawH) = readPhysicalDisplayPixels(context)
        val nativeLong = align16(maxOf(rawW, rawH).coerceAtLeast(1280))
        val nativeShort = align16(minOf(rawW, rawH).coerceAtLeast(720))

        val displayRates = readSupportedDisplayRefreshRates(context)
        val maxDisplayHz = displayRates.maxOrNull()?.coerceAtLeast(60) ?: 60

        val videoCaps = findHardwareVideoCapabilities(videoCodec)

        val resolutions = buildScreenResolutions(
            nativeLong = nativeLong,
            nativeShort = nativeShort,
            isSizeSupported = { w, h ->
                videoCaps?.let { caps ->
                    runCatching { caps.isSizeSupported(w, h) || caps.isSizeSupported(h, w) }.getOrDefault(false)
                } ?: (w <= 3840 && h <= 2160)
            }
        )

        val (activeLong, activeShort) = ScreenResolutionOption.parseDimensions(selectedResolutionKey)
            ?.takeIf { (l, s) -> resolutions.any { it.longEdge == l && it.shortEdge == s } }
            ?: resolutions.firstOrNull()?.let { it.longEdge to it.shortEdge }
            ?: (1920 to 1080)

        val fpsOptions = probeSupportedFpsForSize(
            videoCaps = videoCaps,
            width = activeLong,
            height = activeShort,
            displayRates = displayRates,
            maxDisplayHz = maxDisplayHz,
        )

        Log.d(
            TAG,
            "Screen HW caps (${videoCodec.name}): native=${nativeLong}x${nativeShort} maxHz=$maxDisplayHz " +
                "res=${resolutions.map { it.key }} fps=$fpsOptions"
        )
        return ScreenHardwareCapabilities(
            nativeLongEdge = nativeLong,
            nativeShortEdge = nativeShort,
            maxDisplayRefreshHz = maxDisplayHz,
            supportedResolutions = resolutions,
            supportedFpsOptions = fpsOptions,
            displayRefreshRates = displayRates.sortedDescending(),
        )
    }

    internal fun alignEven(value: Int): Int = (value / 2) * 2

    /** Downward 16-pixel alignment required by Qualcomm/MediaTek hardware encoders for NATIVE canvases. */
    internal fun align16(value: Int): Int = (value / 16) * 16

    fun readNativeDisplayPixels16(context: Context): Pair<Int, Int> {
        val (rawW, rawH) = readPhysicalDisplayPixels(context)
        return align16(maxOf(rawW, rawH).coerceAtLeast(1280)) to align16(minOf(rawW, rawH).coerceAtLeast(720))
    }

    fun probeSupportedFpsForCodecAndSize(
        context: Context,
        codec: VideoCodec,
        width: Int,
        height: Int,
    ): List<Int> {
        val displayRates = readSupportedDisplayRefreshRates(context)
        val maxDisplayHz = displayRates.maxOrNull()?.coerceAtLeast(60) ?: 60
        val videoCaps = findHardwareVideoCapabilities(codec)
        return probeSupportedFpsForSize(videoCaps, width, height, displayRates, maxDisplayHz)
    }

    private fun probeSupportedFpsForSize(
        videoCaps: MediaCodecInfo.VideoCapabilities?,
        width: Int,
        height: Int,
        displayRates: Set<Int>,
        maxDisplayHz: Int,
    ): List<Int> = buildScreenFpsOptions(
        displayRefreshRates = displayRates,
        maxDisplayRefreshHz = maxDisplayHz,
        isRateSupported = { fps ->
            videoCaps?.let { caps ->
                runCatching {
                    caps.areSizeAndRateSupported(width, height, fps.toDouble()) ||
                        caps.areSizeAndRateSupported(height, width, fps.toDouble())
                }.getOrDefault(false)
            } ?: (fps <= 60)
        }
    )

    /** Pure builder for unit testing resolution filtering against native display & encoder limits. */
    internal fun buildScreenResolutions(
        nativeLong: Int,
        nativeShort: Int,
        isSizeSupported: (width: Int, height: Int) -> Boolean,
    ): List<ScreenResolutionOption> {
        val result = mutableListOf<ScreenResolutionOption>()
        val seen = mutableSetOf<Pair<Int, Int>>()

        fun addIfValid(longEdge: Int, shortEdge: Int, label: String, isNative: Boolean = false) {
            val l = alignEven(maxOf(longEdge, shortEdge))
            val s = alignEven(minOf(longEdge, shortEdge))
            if (l < 640 || s < 360) return
            if (!seen.add(l to s)) return
            if (isSizeSupported(l, s)) {
                result += ScreenResolutionOption(l, s, label, isNative)
            }
        }

        // 1. Native physical screen resolution (16px downward aligned for Qualcomm/MediaTek encoders)
        val alignedNativeLong = align16(nativeLong)
        val alignedNativeShort = align16(nativeShort)
        addIfValid(alignedNativeLong, alignedNativeShort, "${alignedNativeLong}×${alignedNativeShort} (原生)", isNative = true)

        // 2. Native aspect-ratio scaled presets (great for 20:9 / 21:9 phones!)
        val aspect = nativeLong.toDouble() / nativeShort.toDouble()
        for (targetShort in listOf(1440, 1080, 720)) {
            if (targetShort < nativeShort) {
                val scaledLong = align16((targetShort * aspect).roundToInt())
                addIfValid(scaledLong, targetShort, "${scaledLong}×${targetShort} (${targetShort}p 满屏)")
            }
        }

        // 3. Standard 16:9 presets within display/encoder capability
        val standard = listOf(
            Triple(3840, 2160, "3840×2160 (4K)"),
            Triple(2560, 1440, "2560×1440 (2K)"),
            Triple(1920, 1080, "1920×1080 (1080p)"),
            Triple(1280, 720, "1280×720 (720p)"),
        )
        for ((l, s, label) in standard) {
            if (l <= nativeLong + 16 || l <= 1920) {
                addIfValid(l, s, label)
            }
        }

        return result.ifEmpty { ScreenResolutionOption.FALLBACK }
    }

    /** Pure builder for unit testing screen FPS options (including 90 / 120 / 144 / 165 Hz when hardware supports). */
    internal fun buildScreenFpsOptions(
        displayRefreshRates: Set<Int>,
        maxDisplayRefreshHz: Int,
        isRateSupported: (fps: Int) -> Boolean,
    ): List<Int> {
        val standardCandidates = listOf(165, 144, 120, 90, 60, 30, 24, 15)
        val candidates = (displayRefreshRates + standardCandidates)
            .filter { it in 15..maxDisplayRefreshHz }
            .distinct()
            .sortedDescending()

        val supported = candidates.filter { isRateSupported(it) }
        val finalRates = if (supported.isNotEmpty()) supported else listOf(60, 30, 15).filter { it <= maxDisplayRefreshHz }.ifEmpty { listOf(30) }
        return listOf(0) + finalRates
    }

    private fun readPhysicalDisplayPixels(context: Context): Pair<Int, Int> {
        return runCatching {
            val wm = context.getSystemService(Context.WINDOW_SERVICE) as WindowManager
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
                val bounds = wm.maximumWindowMetrics.bounds
                bounds.width() to bounds.height()
            } else {
                val metrics = DisplayMetrics()
                @Suppress("DEPRECATION")
                wm.defaultDisplay.getRealMetrics(metrics)
                metrics.widthPixels to metrics.heightPixels
            }
        }.getOrElse { 1920 to 1080 }
    }

    fun readSupportedDisplayRefreshRates(context: Context): Set<Int> {
        return runCatching {
            val dm = context.getSystemService(Context.DISPLAY_SERVICE) as? DisplayManager
            val display = dm?.getDisplay(Display.DEFAULT_DISPLAY) ?: return@runCatching setOf(60)
            val rates = mutableSetOf<Int>()
            rates += display.refreshRate.roundToInt()
            display.supportedModes?.forEach { mode ->
                val hz = mode.refreshRate.roundToInt()
                if (hz >= 24) rates += hz
            }
            rates.ifEmpty { setOf(60) }
        }.getOrElse { setOf(60) }
    }

    private fun findHardwareVideoCapabilities(codec: VideoCodec): MediaCodecInfo.VideoCapabilities? {
        if (codec == VideoCodec.MJPEG) return null
        return runCatching {
            val infos = MediaCodecList(MediaCodecList.REGULAR_CODECS).codecInfos
            for (info in infos) {
                if (!info.isEncoder) continue
                val hwFlag = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) info.isHardwareAccelerated else null
                val swFlag = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) info.isSoftwareOnly else null
                if (!isHardwareEncoderName(info.name, hwFlag, swFlag)) continue
                if (info.supportedTypes.any { it.equals(codec.mimeType, ignoreCase = true) }) {
                    return@runCatching info.getCapabilitiesForType(codec.mimeType).videoCapabilities
                }
            }
            null
        }.getOrNull()
    }
}
