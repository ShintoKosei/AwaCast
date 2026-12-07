package nl.awa.cast.stream

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class AvSyncClockTest {

    @Test
    fun computeCaptureDelayMatchesExactFormulaAcrossSampleRatesAndBitDepths() {
        // 48 kHz, Mono, 16-bit -> 96,000 B/s; 9600 B buffer = 100,000 us (100 ms)
        assertEquals(
            100_000L,
            AvSyncClock.computeCaptureDelayUs(
                bufferSizeInBytes = 9_600,
                sampleRateHz = 48_000,
                channelCount = 1,
                bitDepthBits = 16
            )
        )
        // 16 kHz, Mono, 16-bit -> 32,000 B/s; 3200 B buffer = 100,000 us
        assertEquals(
            100_000L,
            AvSyncClock.computeCaptureDelayUs(
                bufferSizeInBytes = 3_200,
                sampleRateHz = 16_000,
                channelCount = 1,
                bitDepthBits = 16
            )
        )
        // 96 kHz, Stereo, 24-bit -> 576,000 B/s; 11,520 B buffer = 20,000 us (20 ms)
        assertEquals(
            20_000L,
            AvSyncClock.computeCaptureDelayUs(
                bufferSizeInBytes = 11_520,
                sampleRateHz = 96_000,
                channelCount = 2,
                bitDepthBits = 24
            )
        )
        // Invalid inputs safely return 0
        assertEquals(0L, AvSyncClock.computeCaptureDelayUs(0, 48_000, 1, 16))
        assertEquals(0L, AvSyncClock.computeCaptureDelayUs(4096, 0, 1, 16))
    }

    @Test
    fun audioPtsSubtractsCaptureDelayAndMaintainsStrictMonotonicity() {
        var fakeNano = 1_000_000_000_000L // 1,000,000,000 us
        val clock = AvSyncClock { fakeNano }

        clock.startSession(audioCaptureDelayUs = 40_000L) // 40 ms capture buffer
        assertTrue(clock.sessionStarted)

        // At t + 100 ms: video = 100,000 us, audio = 60,000 us (compensated)
        fakeNano += 100_000_000L
        assertEquals(100_000L, clock.nextVideoPtsUs())
        assertEquals(60_000L, clock.nextAudioPtsUs())
        assertEquals(-40_000L, clock.estimateAvOffsetUs())

        // Duplicate timestamp call still advances strictly by +1 us
        assertEquals(100_001L, clock.nextVideoPtsUs())
        assertEquals(60_001L, clock.nextAudioPtsUs())

        // Reset clears session
        clock.reset()
        assertFalse(clock.sessionStarted)
        assertEquals(0L, clock.estimateAvOffsetUs())
    }

    @Test
    fun earlyAudioPtsClampsToZeroBeforeCaptureDelayElapses() {
        var fakeNano = 5_000_000_000L
        val clock = AvSyncClock { fakeNano }
        clock.startSession(audioCaptureDelayUs = 50_000L)

        // Only 10 ms elapsed (< 50 ms delay) -> clamped to 0 us (not negative)
        fakeNano += 10_000_000L
        assertEquals(0L, clock.nextAudioPtsUs())
    }
}
