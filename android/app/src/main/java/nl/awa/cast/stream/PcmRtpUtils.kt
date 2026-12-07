package nl.awa.cast.stream

/**
 * Pure utilities for lossless linear PCM (RFC 3551 L16 / RFC 3190 L24) RTP packetization,
 * Android Little-Endian to network Big-Endian conversion, and SDP generation.
 */
object PcmRtpUtils {
    const val RTP_HEADER_SIZE = 12
    const val DEFAULT_PCM_PAYLOAD_TYPE = 97
    const val DEFAULT_OPUS_PAYLOAD_TYPE = 96
    const val MAX_RTP_PAYLOAD_BYTES = 1380

    /**
     * Converts 16-bit Little-Endian PCM (`[lo, hi]`) to network Big-Endian (`[hi, lo]`).
     * Returns the number of converted bytes (rounded down to a multiple of 2).
     */
    fun littleEndianToBigEndianL16(src: ByteArray, length: Int, dst: ByteArray): Int {
        val aligned = (length.coerceAtMost(src.size).coerceAtMost(dst.size) / 2) * 2
        var i = 0
        while (i < aligned) {
            val lo = src[i]
            val hi = src[i + 1]
            dst[i] = hi
            dst[i + 1] = lo
            i += 2
        }
        return aligned
    }

    /**
     * Converts packed 24-bit Little-Endian PCM (`[b0, b1, b2]`) to network Big-Endian (`[b2, b1, b0]`).
     * Returns the number of converted bytes (rounded down to a multiple of 3).
     */
    fun littleEndianToBigEndianL24(src: ByteArray, length: Int, dst: ByteArray): Int {
        val aligned = (length.coerceAtMost(src.size).coerceAtMost(dst.size) / 3) * 3
        var i = 0
        while (i < aligned) {
            val b0 = src[i]
            val b1 = src[i + 1]
            val b2 = src[i + 2]
            dst[i] = b2
            dst[i + 1] = b1
            dst[i + 2] = b0
            i += 3
        }
        return aligned
    }

    fun littleEndianToBigEndian(
        src: ByteArray,
        length: Int,
        dst: ByteArray,
        bitDepth: AudioBitDepth
    ): Int = when (bitDepth) {
        AudioBitDepth.BIT_16 -> littleEndianToBigEndianL16(src, length, dst)
        AudioBitDepth.BIT_24 -> littleEndianToBigEndianL24(src, length, dst)
    }

    /** RFC 3551 (`L16`) / RFC 3190 (`L24`) encoding name. */
    fun encodingName(bitDepth: AudioBitDepth): String = when (bitDepth) {
        AudioBitDepth.BIT_16 -> "L16"
        AudioBitDepth.BIT_24 -> "L24"
    }

    /** RFC 7587 requires RTSP SDP rtpmap for Opus to always advertise `opus/48000/2`. */
    fun buildOpusRtpMap(payloadType: Int = DEFAULT_OPUS_PAYLOAD_TYPE): String =
        "a=rtpmap:$payloadType opus/48000/2"

    /** Builds an RFC 4566 SDP body for lossless linear PCM audio over RTSP/RTP. */
    fun buildPcmSdp(
        sessionIp: String,
        sampleRate: AudioSampleRate,
        channel: AudioChannel,
        bitDepth: AudioBitDepth,
        payloadType: Int = DEFAULT_PCM_PAYLOAD_TYPE
    ): String {
        val enc = encodingName(bitDepth)
        return buildString {
            append("v=0\r\n")
            append("o=- 0 0 IN IP4 $sessionIp\r\n")
            append("s=AWA Lossless PCM Audio\r\n")
            append("c=IN IP4 $sessionIp\r\n")
            append("t=0 0\r\n")
            append("m=audio 0 RTP/AVP $payloadType\r\n")
            append("a=rtpmap:$payloadType $enc/${sampleRate.hz}/${channel.count}\r\n")
            append("a=control:trackID=0\r\n")
        }
    }

    /** Converts microsecond PTS into 32-bit unsigned RTP sample clock timestamp. */
    fun ptsUsToRtpTimestamp(ptsUs: Long, sampleRateHz: Int): Long =
        ((ptsUs.coerceAtLeast(0L) * sampleRateHz.toLong()) / 1_000_000L) and 0xFFFF_FFFFL

    /**
     * Computes an MTU-safe RTP payload size aligned to the PCM frame stride (`channels * bytesPerSample`).
     * Aims for [targetDurationMs] (default 10 ms) while never exceeding [MAX_RTP_PAYLOAD_BYTES].
     */
    fun recommendedRtpPayloadBytes(
        sampleRate: AudioSampleRate,
        channel: AudioChannel,
        bitDepth: AudioBitDepth,
        targetDurationMs: Int = 10
    ): Int {
        val frameStride = channel.count * (bitDepth.bits / 8)
        val desiredBytes = (sampleRate.hz.toLong() * targetDurationMs / 1000L * frameStride).toInt()
        val capped = desiredBytes.coerceIn(frameStride, MAX_RTP_PAYLOAD_BYTES)
        return (capped / frameStride) * frameStride
    }

    /** Writes a 12-byte RFC 3550 RTP header at offset 0 of [dst]. */
    fun writeRtpHeader(
        dst: ByteArray,
        payloadType: Int,
        sequenceNumber: Int,
        rtpTimestamp: Long,
        ssrc: Int,
        marker: Boolean = false
    ) {
        dst[0] = 0x80.toByte() // V=2, P=0, X=0, CC=0
        dst[1] = ((if (marker) 0x80 else 0x00) or (payloadType and 0x7F)).toByte()
        dst[2] = ((sequenceNumber ushr 8) and 0xFF).toByte()
        dst[3] = (sequenceNumber and 0xFF).toByte()
        dst[4] = ((rtpTimestamp ushr 24) and 0xFF).toByte()
        dst[5] = ((rtpTimestamp ushr 16) and 0xFF).toByte()
        dst[6] = ((rtpTimestamp ushr 8) and 0xFF).toByte()
        dst[7] = (rtpTimestamp and 0xFF).toByte()
        dst[8] = ((ssrc ushr 24) and 0xFF).toByte()
        dst[9] = ((ssrc ushr 16) and 0xFF).toByte()
        dst[10] = ((ssrc ushr 8) and 0xFF).toByte()
        dst[11] = (ssrc and 0xFF).toByte()
    }
}
