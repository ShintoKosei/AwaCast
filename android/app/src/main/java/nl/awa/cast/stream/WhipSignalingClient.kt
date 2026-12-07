package nl.awa.cast.stream

import java.io.IOException
import java.net.HttpURLConnection
import java.net.URI
import java.net.URL

data class WhipSessionAnswer(
    val answerSdp: String,
    val resourceUrl: String?,
    val statusCode: Int,
)

class WhipSignalingException(
    val statusCode: Int,
    message: String,
    cause: Throwable? = null,
) : IOException(message, cause)

/**
 * RFC 9725 WebRTC-HTTP Ingestion Protocol (WHIP) signaling client.
 *
 * - `POST` local SDP Offer (`Content-Type: application/sdp`) with optional `Authorization: Bearer <token>`.
 * - Parses `201 Created` (or `200 OK`) SDP Answer and resolves the `Location` header (absolute or relative).
 * - `DELETE` the saved resource URL on graceful disconnect to release server-side sessions immediately.
 */
object WhipSignalingClient {
    const val DEFAULT_CONNECT_TIMEOUT_MS = 5_000
    const val DEFAULT_READ_TIMEOUT_MS = 8_000

    @Throws(WhipSignalingException::class, IOException::class)
    fun postOffer(
        whipUrl: String,
        offerSdp: String,
        bearerToken: String = "",
        connectTimeoutMs: Int = DEFAULT_CONNECT_TIMEOUT_MS,
        readTimeoutMs: Int = DEFAULT_READ_TIMEOUT_MS,
    ): WhipSessionAnswer {
        val trimmedUrl = whipUrl.trim()
        if (trimmedUrl.isEmpty()) {
            throw WhipSignalingException(0, "WHIP endpoint URL is empty")
        }

        val conn = (URL(trimmedUrl).openConnection() as HttpURLConnection).apply {
            requestMethod = "POST"
            connectTimeout = connectTimeoutMs
            readTimeout = readTimeoutMs
            doOutput = true
            doInput = true
            instanceFollowRedirects = true
            setRequestProperty("Content-Type", "application/sdp")
            setRequestProperty("Accept", "application/sdp")
            if (bearerToken.isNotBlank()) {
                setRequestProperty("Authorization", "Bearer ${bearerToken.trim()}")
            }
        }

        try {
            val offerBytes = offerSdp.toByteArray(Charsets.UTF_8)
            conn.setFixedLengthStreamingMode(offerBytes.size)
            conn.outputStream.use { it.write(offerBytes) }

            val code = conn.responseCode
            val body = readResponseBody(conn, isError = code !in 200..299)
            if (code == HttpURLConnection.HTTP_UNAUTHORIZED || code == HttpURLConnection.HTTP_FORBIDDEN) {
                throw WhipSignalingException(code, "WHIP auth failed (HTTP $code): ${body.take(160)}")
            }
            if (code != HttpURLConnection.HTTP_CREATED && code != HttpURLConnection.HTTP_OK) {
                throw WhipSignalingException(code, "WHIP POST rejected (HTTP $code): ${body.take(200)}")
            }
            if (body.isBlank() || !body.contains("v=0")) {
                throw WhipSignalingException(code, "WHIP response did not contain a valid SDP Answer")
            }

            val rawLocation = conn.getHeaderField("Location")
            val resolvedLocation = resolveLocation(trimmedUrl, rawLocation)
            return WhipSessionAnswer(
                answerSdp = body,
                resourceUrl = resolvedLocation,
                statusCode = code,
            )
        } finally {
            conn.disconnect()
        }
    }

    /** Sends HTTP DELETE to the WHIP resource URL returned in `Location` to tear down the session. */
    fun deleteSession(
        resourceUrl: String,
        bearerToken: String = "",
        connectTimeoutMs: Int = 3_000,
        readTimeoutMs: Int = 3_000,
    ): Int {
        val trimmed = resourceUrl.trim()
        if (trimmed.isEmpty()) return 0
        val conn = (URL(trimmed).openConnection() as HttpURLConnection).apply {
            requestMethod = "DELETE"
            connectTimeout = connectTimeoutMs
            readTimeout = readTimeoutMs
            if (bearerToken.isNotBlank()) {
                setRequestProperty("Authorization", "Bearer ${bearerToken.trim()}")
            }
        }
        return try {
            conn.responseCode
        } finally {
            conn.disconnect()
        }
    }

    /** Resolves relative or absolute RFC 9725 `Location` headers against the original WHIP URL. */
    fun resolveLocation(baseWhipUrl: String, locationHeader: String?): String? {
        val raw = locationHeader?.trim().orEmpty()
        if (raw.isEmpty()) return null
        return runCatching {
            URI(baseWhipUrl.trim()).resolve(raw).toString()
        }.getOrNull()
    }

    private fun readResponseBody(conn: HttpURLConnection, isError: Boolean): String {
        val stream = if (isError) conn.errorStream else runCatching { conn.inputStream }.getOrNull()
        return stream?.bufferedReader(Charsets.UTF_8)?.use { it.readText() }.orEmpty()
    }
}

/**
 * Pure SDP codec prioritization and ICE server parsing utilities for WebRTC WHIP.
 */
object SdpCodecPrioritizer {

    fun sdpCodecName(codec: VideoCodec): String = when (codec) {
        VideoCodec.H264 -> "H264"
        VideoCodec.H265 -> "H265"
        VideoCodec.AV1 -> "AV1"
        VideoCodec.MJPEG -> "H264"
    }

    /**
     * Reorders payload types on the `m=video` line so [preferredCodec] (and any associated `rtx`
     * payload referencing it via `apt=<pt>`) appear first while preserving all fallback codecs.
     */
    fun preferVideoCodec(sdp: String, preferredCodec: VideoCodec): String {
        val targetName = sdpCodecName(preferredCodec)
        val lineSep = if (sdp.contains("\r\n")) "\r\n" else "\n"
        val lines = sdp.split(Regex("\r?\n")).toMutableList()

        val videoIndex = lines.indexOfFirst { it.startsWith("m=video ") }
        if (videoIndex < 0) return sdp

        val nextMediaIndex = ((videoIndex + 1) until lines.size)
            .firstOrNull { lines[it].startsWith("m=") }
            ?: lines.size

        val rtpMapRegex = Regex("^a=rtpmap:(\\d+)\\s+([^/\\s]+)/\\d+", RegexOption.IGNORE_CASE)
        val aptRegex = Regex("^a=fmtp:(\\d+)\\s+.*apt=(\\d+)", RegexOption.IGNORE_CASE)

        val primaryPayloads = linkedSetOf<String>()
        val rtxToApt = mutableMapOf<String, String>()

        for (i in (videoIndex + 1) until nextMediaIndex) {
            val line = lines[i]
            rtpMapRegex.find(line)?.let { m ->
                val pt = m.groupValues[1]
                val name = m.groupValues[2]
                if (name.equals(targetName, ignoreCase = true) ||
                    (targetName == "H265" && name.equals("HEVC", ignoreCase = true))
                ) {
                    primaryPayloads += pt
                }
            }
            aptRegex.find(line)?.let { m ->
                rtxToApt[m.groupValues[1]] = m.groupValues[2]
            }
        }
        if (primaryPayloads.isEmpty()) return sdp

        val prioritized = mutableListOf<String>()
        for (pt in primaryPayloads) {
            prioritized += pt
            rtxToApt.entries.filter { it.value == pt }.forEach { prioritized += it.key }
        }

        val mParts = lines[videoIndex].split(" ")
        if (mParts.size <= 3) return sdp
        val header = mParts.take(3)
        val existingPayloads = mParts.drop(3)
        val orderedPayloads = buildList {
            for (pt in prioritized) {
                if (pt in existingPayloads && pt !in this) add(pt)
            }
            for (pt in existingPayloads) {
                if (pt !in this) add(pt)
            }
        }
        lines[videoIndex] = (header + orderedPayloads).joinToString(" ")
        return lines.joinToString(lineSep)
    }

    /**
     * Parses optional ICE/STUN/TURN server URLs (comma/whitespace/newline separated).
     * Returns empty list when blank so LAN direct connections use Host Candidates immediately.
     */
    fun parseIceServerUrls(raw: String): List<String> {
        if (raw.isBlank()) return emptyList()
        return raw.split(',', ';', '\n', ' ')
            .map { it.trim() }
            .filter { it.startsWith("stun:", ignoreCase = true) || it.startsWith("turn:", ignoreCase = true) || it.startsWith("turns:", ignoreCase = true) }
            .distinct()
    }
}

/**
 * Stateful delta calculator converting WebRTC `RTCStatsReport` counters (cumulative `bytesSent`,
 * timestamps, FPS, and `currentRoundTripTime`) into per-second [StreamStats].
 */
class WebRtcStatsCalculator {
    private var prevVideoBytes: Long? = null
    private var prevVideoTsUs: Double? = null
    private var prevAudioBytes: Long? = null
    private var prevAudioTsUs: Double? = null

    fun reset() {
        prevVideoBytes = null
        prevVideoTsUs = null
        prevAudioBytes = null
        prevAudioTsUs = null
    }

    fun compute(
        videoBytesSent: Long?,
        videoTimestampUs: Double?,
        videoFps: Int,
        audioBytesSent: Long?,
        audioTimestampUs: Double?,
        rttSeconds: Double?,
    ): StreamStats {
        val videoKbps = computeKbps(
            bytes = videoBytesSent,
            tsUs = videoTimestampUs,
            prevBytes = prevVideoBytes,
            prevTsUs = prevVideoTsUs
        )
        if (videoBytesSent != null && videoTimestampUs != null) {
            prevVideoBytes = videoBytesSent
            prevVideoTsUs = videoTimestampUs
        }

        val audioKbps = computeKbps(
            bytes = audioBytesSent,
            tsUs = audioTimestampUs,
            prevBytes = prevAudioBytes,
            prevTsUs = prevAudioTsUs
        )
        if (audioBytesSent != null && audioTimestampUs != null) {
            prevAudioBytes = audioBytesSent
            prevAudioTsUs = audioTimestampUs
        }

        val rttMs = rttSeconds?.takeIf { it >= 0.0 }?.let { (it * 1000.0).toInt() }
        return StreamStats(
            videoBitrateKbps = videoKbps,
            audioBitrateKbps = audioKbps,
            fps = videoFps.coerceAtLeast(0),
            rttMs = rttMs,
            avSyncOffsetMs = null
        )
    }

    private fun computeKbps(
        bytes: Long?,
        tsUs: Double?,
        prevBytes: Long?,
        prevTsUs: Double?,
    ): Int {
        if (bytes == null || tsUs == null || prevBytes == null || prevTsUs == null) return 0
        val deltaBytes = bytes - prevBytes
        val deltaSec = (tsUs - prevTsUs) / 1_000_000.0
        if (deltaBytes <= 0L || deltaSec <= 0.05) return 0
        return ((deltaBytes * 8.0) / deltaSec / 1000.0).toInt().coerceAtLeast(0)
    }
}
