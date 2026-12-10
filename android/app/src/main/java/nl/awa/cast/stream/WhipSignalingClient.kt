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
    const val MAX_REDIRECTS = 3

    private fun isRedirectStatus(code: Int): Boolean =
        code == HttpURLConnection.HTTP_MOVED_PERM ||
            code == HttpURLConnection.HTTP_MOVED_TEMP ||
            code == HttpURLConnection.HTTP_SEE_OTHER ||
            code == 307 ||
            code == 308

    @Throws(WhipSignalingException::class, IOException::class)
    fun postOffer(
        whipUrl: String,
        offerSdp: String,
        bearerToken: String = "",
        connectTimeoutMs: Int = DEFAULT_CONNECT_TIMEOUT_MS,
        readTimeoutMs: Int = DEFAULT_READ_TIMEOUT_MS,
    ): WhipSessionAnswer {
        val initialUrl = whipUrl.trim()
        if (initialUrl.isEmpty()) {
            throw WhipSignalingException(0, "WHIP endpoint URL is empty")
        }
        if (parseAllowedHttpUri(initialUrl) == null) {
            throw WhipSignalingException(0, "WHIP endpoint URL must use http:// or https://")
        }

        val offerBytes = offerSdp.toByteArray(Charsets.UTF_8)
        var currentUrl = initialUrl
        var redirects = 0

        while (true) {
            val parsedUri = parseAllowedHttpUri(currentUrl)
                ?: throw WhipSignalingException(0, "WHIP redirect target has disallowed scheme")
            val conn = (parsedUri.toURL().openConnection() as HttpURLConnection).apply {
                requestMethod = "POST"
                connectTimeout = connectTimeoutMs
                readTimeout = readTimeoutMs
                doOutput = true
                doInput = true
                // Handle redirects manually so Authorization: Bearer never leaks cross-origin and hops are bounded.
                instanceFollowRedirects = false
                setRequestProperty("Content-Type", "application/sdp")
                setRequestProperty("Accept", "application/sdp")
                if (bearerToken.isNotBlank()) {
                    setRequestProperty("Authorization", "Bearer ${bearerToken.trim()}")
                }
            }

            try {
                conn.setFixedLengthStreamingMode(offerBytes.size)
                conn.outputStream.use { it.write(offerBytes) }

                val code = conn.responseCode
                if (isRedirectStatus(code)) {
                    val rawLoc = conn.getHeaderField("Location")
                    if (redirects >= MAX_REDIRECTS) {
                        throw WhipSignalingException(code, "WHIP exceeded max redirects ($MAX_REDIRECTS)")
                    }
                    val nextUrl = resolveLocation(currentUrl, rawLoc)
                        ?: throw WhipSignalingException(code, "WHIP blocked cross-origin or invalid redirect")
                    currentUrl = nextUrl
                    redirects++
                    continue
                }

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
                val resolvedLocation = resolveLocation(currentUrl, rawLocation)
                return WhipSessionAnswer(
                    answerSdp = body,
                    resourceUrl = resolvedLocation,
                    statusCode = code,
                )
            } finally {
                conn.disconnect()
            }
        }
    }

    /** Sends HTTP DELETE to the WHIP resource URL returned in `Location` to tear down the session. */
    fun deleteSession(
        resourceUrl: String,
        bearerToken: String = "",
        connectTimeoutMs: Int = 3_000,
        readTimeoutMs: Int = 3_000,
    ): Int {
        var currentUrl = resourceUrl.trim()
        if (currentUrl.isEmpty()) return 0
        var redirects = 0

        while (true) {
            val parsedUri = parseAllowedHttpUri(currentUrl) ?: return 0
            val conn = (parsedUri.toURL().openConnection() as HttpURLConnection).apply {
                requestMethod = "DELETE"
                connectTimeout = connectTimeoutMs
                readTimeout = readTimeoutMs
                instanceFollowRedirects = false
                if (bearerToken.isNotBlank()) {
                    setRequestProperty("Authorization", "Bearer ${bearerToken.trim()}")
                }
            }
            val code = try {
                conn.responseCode
            } finally {
                conn.disconnect()
            }
            if (isRedirectStatus(code)) {
                if (redirects >= MAX_REDIRECTS) return 0
                val nextUrl = resolveLocation(currentUrl, conn.getHeaderField("Location")) ?: return 0
                currentUrl = nextUrl
                redirects++
                continue
            }
            return code
        }
    }

    internal fun normalizedPort(uri: URI): Int = when {
        uri.port != -1 -> uri.port
        uri.scheme.equals("https", ignoreCase = true) -> 443
        else -> 80
    }

    internal fun parseAllowedHttpUri(raw: String): URI? = runCatching {
        val uri = URI(raw.trim())
        val scheme = uri.scheme?.lowercase()
        if ((scheme == "http" || scheme == "https") && !uri.host.isNullOrBlank()) uri else null
    }.getOrNull()

    /**
     * Resolves relative or absolute RFC 9725 `Location` headers against [baseWhipUrl].
     * Strictly enforces same-origin (scheme, host, port) so a malicious server cannot
     * redirect DELETE requests with the caller's Bearer token to an external host.
     */
    fun resolveLocation(baseWhipUrl: String, locationHeader: String?): String? {
        val raw = locationHeader?.trim().orEmpty()
        if (raw.isEmpty()) return null
        val base = parseAllowedHttpUri(baseWhipUrl) ?: return null
        val resolved = runCatching { base.resolve(raw) }.getOrNull() ?: return null
        val scheme = resolved.scheme?.lowercase()
        if (scheme != "http" && scheme != "https") return null
        if (!scheme.equals(base.scheme, ignoreCase = true)) return null
        if (!resolved.host.equals(base.host, ignoreCase = true)) return null
        if (normalizedPort(resolved) != normalizedPort(base)) return null
        return resolved.toString()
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
