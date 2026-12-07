package nl.awa.cast.stream

import android.media.MediaCodec
import java.util.concurrent.atomic.AtomicLong

/**
 * Unified monotonic A/V synchronization clock using `System.nanoTime() / 1000` (microseconds).
 *
 * Eliminates long-term drift between Camera2/Surface timestamps and AudioRecord capture by
 * anchoring both video and audio streams to one monotonic origin and compensating audio PTS
 * for the actual AudioRecord capture buffer latency:
 *
 *   captureDelayUs = (bufferSizeInBytes * 1_000_000L) / (sampleRate * channelCount * (bitDepth / 8))
 */
class AvSyncClock(
    private val nanoTimeProvider: () -> Long = System::nanoTime
) {
    @Volatile
    var originUs: Long = 0L
        private set

    @Volatile
    var audioCaptureDelayUs: Long = 0L
        private set

    @Volatile
    var sessionStarted: Boolean = false
        private set

    private val lastVideoPtsUs = AtomicLong(-1L)
    private val lastAudioPtsUs = AtomicLong(-1L)

    fun nowUs(): Long = nanoTimeProvider() / 1_000L

    fun startSession(audioCaptureDelayUs: Long = 0L) {
        this.audioCaptureDelayUs = audioCaptureDelayUs.coerceAtLeast(0L)
        this.originUs = nowUs()
        this.lastVideoPtsUs.set(-1L)
        this.lastAudioPtsUs.set(-1L)
        this.sessionStarted = true
    }

    fun updateAudioCaptureDelayUs(delayUs: Long) {
        this.audioCaptureDelayUs = delayUs.coerceAtLeast(0L)
    }

    fun reset() {
        sessionStarted = false
        originUs = 0L
        audioCaptureDelayUs = 0L
        lastVideoPtsUs.set(-1L)
        lastAudioPtsUs.set(-1L)
    }

    /** Returns a strictly non-decreasing video PTS in microseconds anchored to [originUs]. */
    fun nextVideoPtsUs(): Long {
        if (!sessionStarted) startSession(audioCaptureDelayUs)
        val raw = (nowUs() - originUs).coerceAtLeast(0L)
        return advanceMonotonic(lastVideoPtsUs, raw)
    }

    /**
     * Returns a strictly non-decreasing audio PTS in microseconds anchored to [originUs]
     * with [audioCaptureDelayUs] subtracted so audio aligns with video across 16k/48k/96k rates.
     */
    fun nextAudioPtsUs(): Long {
        if (!sessionStarted) startSession(audioCaptureDelayUs)
        val raw = (nowUs() - originUs - audioCaptureDelayUs).coerceAtLeast(0L)
        return advanceMonotonic(lastAudioPtsUs, raw)
    }

    /**
     * Rewrites [BufferInfo.presentationTimeUs] in-place to the unified monotonic clock.
     * Codec config buffers (SPS/PPS/CSD) keep their existing timestamp unchanged.
     */
    fun calibrateBufferInfo(info: MediaCodec.BufferInfo, isAudio: Boolean): Long {
        if ((info.flags and MediaCodec.BUFFER_FLAG_CODEC_CONFIG) != 0) {
            return info.presentationTimeUs
        }
        val ptsUs = if (isAudio) nextAudioPtsUs() else nextVideoPtsUs()
        info.presentationTimeUs = ptsUs
        return ptsUs
    }

    /** Latest audio-minus-video PTS delta in microseconds (for diagnostics / telemetry). */
    fun estimateAvOffsetUs(): Long {
        val v = lastVideoPtsUs.get()
        val a = lastAudioPtsUs.get()
        if (v < 0L || a < 0L) return 0L
        return a - v
    }

    private fun advanceMonotonic(tracker: AtomicLong, candidateUs: Long): Long {
        while (true) {
            val prev = tracker.get()
            val next = if (prev >= 0L && candidateUs <= prev) prev + 1L else candidateUs
            if (tracker.compareAndSet(prev, next)) return next
        }
    }

    companion object {
        /**
         * Dynamic audio capture buffer latency in microseconds:
         * `captureDelayUs = (bufferSizeInBytes * 1_000_000L) / (sampleRate * channelCount * (bitDepth / 8))`
         */
        fun computeCaptureDelayUs(
            bufferSizeInBytes: Int,
            sampleRateHz: Int,
            channelCount: Int,
            bitDepthBits: Int
        ): Long {
            if (bufferSizeInBytes <= 0 || sampleRateHz <= 0 || channelCount <= 0 || bitDepthBits < 8) {
                return 0L
            }
            val bytesPerSample = bitDepthBits / 8
            val bytesPerSecond = sampleRateHz.toLong() * channelCount.toLong() * bytesPerSample.toLong()
            if (bytesPerSecond <= 0L) return 0L
            return (bufferSizeInBytes.toLong() * 1_000_000L) / bytesPerSecond
        }
    }
}
