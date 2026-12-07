package nl.awa.cast.stream

import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class PcmRtpUtilsTest {

    @Test
    fun littleEndianToBigEndianL16SwapsBytePairs() {
        val src = byteArrayOf(0x34, 0x12, 0x78, 0x56, 0xFF.toByte()) // trailing odd byte ignored
        val dst = ByteArray(5)
        val written = PcmRtpUtils.littleEndianToBigEndianL16(src, src.size, dst)
        assertEquals(4, written)
        assertArrayEquals(byteArrayOf(0x12, 0x34, 0x56, 0x78), dst.copyOf(written))
    }

    @Test
    fun littleEndianToBigEndianL24ReversesTriplets() {
        val src = byteArrayOf(0x56, 0x34, 0x12, 0xBC.toByte(), 0x9A.toByte(), 0x78)
        val dst = ByteArray(6)
        val written = PcmRtpUtils.littleEndianToBigEndianL24(src, src.size, dst)
        assertEquals(6, written)
        assertArrayEquals(
            byteArrayOf(0x12, 0x34, 0x56, 0x78, 0x9A.toByte(), 0xBC.toByte()),
            dst
        )
    }

    @Test
    fun sdpMatchesRfc3551L16Rfc3190L24AndRfc7587Opus() {
        val sdpL16 = PcmRtpUtils.buildPcmSdp("192.168.1.50", AudioSampleRate.SR_48000, AudioChannel.MONO, AudioBitDepth.BIT_16)
        assertTrue(sdpL16.contains("a=rtpmap:97 L16/48000/1"))
        assertTrue(sdpL16.contains("c=IN IP4 192.168.1.50"))

        val sdpL24 = PcmRtpUtils.buildPcmSdp("192.168.1.50", AudioSampleRate.SR_96000, AudioChannel.STEREO, AudioBitDepth.BIT_24)
        assertTrue(sdpL24.contains("a=rtpmap:97 L24/96000/2"))

        // RFC 7587 Opus SDP rtpmap check
        assertEquals("a=rtpmap:96 opus/48000/2", PcmRtpUtils.buildOpusRtpMap(96))
    }

    @Test
    fun rtpHeaderAndTimestampConversionFollowRfc3550() {
        val pkt = ByteArray(12)
        val ts = PcmRtpUtils.ptsUsToRtpTimestamp(1_000_000L, 48_000)
        assertEquals(48_000L, ts)

        PcmRtpUtils.writeRtpHeader(
            dst = pkt,
            payloadType = 97,
            sequenceNumber = 0x1234,
            rtpTimestamp = 0x01020304L,
            ssrc = 0x11223344,
            marker = true
        )
        assertEquals(0x80.toByte(), pkt[0])
        assertEquals((0x80 or 97).toByte(), pkt[1])
        assertEquals(0x12.toByte(), pkt[2])
        assertEquals(0x34.toByte(), pkt[3])
        assertEquals(0x01.toByte(), pkt[4])
        assertEquals(0x02.toByte(), pkt[5])
        assertEquals(0x03.toByte(), pkt[6])
        assertEquals(0x04.toByte(), pkt[7])
        assertEquals(0x11.toByte(), pkt[8])
        assertEquals(0x44.toByte(), pkt[11])
    }

    @Test
    fun recommendedPayloadBytesRespectsMtuAndSampleFrameStride() {
        val highRate = PcmRtpUtils.recommendedRtpPayloadBytes(
            sampleRate = AudioSampleRate.SR_96000,
            channel = AudioChannel.STEREO,
            bitDepth = AudioBitDepth.BIT_24,
            targetDurationMs = 20
        )
        assertTrue(highRate <= PcmRtpUtils.MAX_RTP_PAYLOAD_BYTES)
        assertEquals(0, highRate % 6) // 2 channels * 3 bytes = 6-byte stride
    }
}
