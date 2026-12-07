package nl.awa.cast.stream

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertThrows
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.BufferedReader
import java.io.InputStreamReader
import java.net.ServerSocket
import java.util.concurrent.atomic.AtomicReference

class WhipSignalingAndStatsTest {

    @Test
    fun whipPost201ResolvesRelativeLocationAndDeleteReleasesSession() {
        val receivedPostAuth = AtomicReference<String?>()
        val receivedDeleteLine = AtomicReference<String?>()
        val receivedDeleteAuth = AtomicReference<String?>()

        val server = ServerSocket(0)
        val port = server.localPort
        val serverThread = Thread {
            server.use { ss ->
                // 1. Handle POST /cam/whip -> 201 Created with relative Location
                ss.accept().use { sock ->
                    val reader = BufferedReader(InputStreamReader(sock.getInputStream()))
                    val reqLine = reader.readLine()
                    var contentLen = 0
                    while (true) {
                        val line = reader.readLine() ?: break
                        if (line.isEmpty()) break
                        if (line.startsWith("Authorization:", ignoreCase = true)) {
                            receivedPostAuth.set(line.substringAfter(":").trim())
                        }
                        if (line.startsWith("Content-Length:", ignoreCase = true)) {
                            contentLen = line.substringAfter(":").trim().toIntOrNull() ?: 0
                        }
                    }
                    if (contentLen > 0) {
                        val buf = CharArray(contentLen)
                        reader.read(buf, 0, contentLen)
                    }
                    val answer = "v=0\r\no=- 1 1 IN IP4 127.0.0.1\r\ns=WHIP\r\nt=0 0\r\n"
                    val resp = "HTTP/1.1 201 Created\r\n" +
                        "Content-Type: application/sdp\r\n" +
                        "Location: /cam/whip/sessions/abc123\r\n" +
                        "Content-Length: ${answer.toByteArray().size}\r\n" +
                        "Connection: close\r\n\r\n" +
                        answer
                    sock.getOutputStream().write(resp.toByteArray())
                    sock.getOutputStream().flush()
                    assertTrue(reqLine.startsWith("POST /cam/whip "))
                }

                // 2. Handle DELETE /cam/whip/sessions/abc123 -> 200 OK
                ss.accept().use { sock ->
                    val reader = BufferedReader(InputStreamReader(sock.getInputStream()))
                    receivedDeleteLine.set(reader.readLine())
                    while (true) {
                        val line = reader.readLine() ?: break
                        if (line.isEmpty()) break
                        if (line.startsWith("Authorization:", ignoreCase = true)) {
                            receivedDeleteAuth.set(line.substringAfter(":").trim())
                        }
                    }
                    val resp = "HTTP/1.1 200 OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                    sock.getOutputStream().write(resp.toByteArray())
                    sock.getOutputStream().flush()
                }
            }
        }.apply { start() }

        val whipUrl = "http://127.0.0.1:$port/cam/whip"
        val result = WhipSignalingClient.postOffer(
            whipUrl = whipUrl,
            offerSdp = "v=0\r\no=- 0 0 IN IP4 127.0.0.1\r\ns=-\r\nt=0 0\r\n",
            bearerToken = "secret-token-42"
        )
        assertEquals(201, result.statusCode)
        assertTrue(result.answerSdp.contains("s=WHIP"))
        assertEquals("http://127.0.0.1:$port/cam/whip/sessions/abc123", result.resourceUrl)
        assertEquals("Bearer secret-token-42", receivedPostAuth.get())

        val deleteCode = WhipSignalingClient.deleteSession(result.resourceUrl!!, bearerToken = "secret-token-42")
        serverThread.join(3_000)

        assertEquals(200, deleteCode)
        assertTrue(receivedDeleteLine.get()?.startsWith("DELETE /cam/whip/sessions/abc123 ") == true)
        assertEquals("Bearer secret-token-42", receivedDeleteAuth.get())
    }

    @Test
    fun whipPost401ThrowsAuthException() {
        val server = ServerSocket(0)
        val port = server.localPort
        val serverThread = Thread {
            server.use { ss ->
                ss.accept().use { sock ->
                    val reader = BufferedReader(InputStreamReader(sock.getInputStream()))
                    var contentLen = 0
                    while (true) {
                        val line = reader.readLine() ?: break
                        if (line.isEmpty()) break
                        if (line.startsWith("Content-Length:", ignoreCase = true)) {
                            contentLen = line.substringAfter(":").trim().toIntOrNull() ?: 0
                        }
                    }
                    if (contentLen > 0) reader.read(CharArray(contentLen), 0, contentLen)
                    val body = "Unauthorized"
                    val resp = "HTTP/1.1 401 Unauthorized\r\n" +
                        "Content-Length: ${body.length}\r\n" +
                        "Connection: close\r\n\r\n" +
                        body
                    sock.getOutputStream().write(resp.toByteArray())
                    sock.getOutputStream().flush()
                }
            }
        }.apply { start() }

        val ex = assertThrows(WhipSignalingException::class.java) {
            WhipSignalingClient.postOffer(
                whipUrl = "http://127.0.0.1:$port/whip",
                offerSdp = "v=0\r\n",
                bearerToken = "bad-token"
            )
        }
        serverThread.join(3_000)
        assertEquals(401, ex.statusCode)
    }

    @Test
    fun sdpCodecPrioritizerMovesPreferredVideoCodecAndRtxFirst() {
        val sampleSdp = listOf(
            "v=0",
            "o=- 0 2 IN IP4 127.0.0.1",
            "s=-",
            "t=0 0",
            "m=video 9 UDP/TLS/RTP/SAVPF 96 97 98 99 100 101",
            "a=rtpmap:96 VP8/90000",
            "a=rtpmap:97 rtx/90000",
            "a=fmtp:97 apt=96",
            "a=rtpmap:98 H264/90000",
            "a=rtpmap:99 rtx/90000",
            "a=fmtp:99 apt=98",
            "a=rtpmap:100 H265/90000",
            "a=rtpmap:101 AV1/90000",
            "m=audio 9 UDP/TLS/RTP/SAVPF 111",
            "a=rtpmap:111 opus/48000/2"
        ).joinToString("\r\n")

        val h264First = SdpCodecPrioritizer.preferVideoCodec(sampleSdp, VideoCodec.H264)
        assertTrue(h264First.contains("m=video 9 UDP/TLS/RTP/SAVPF 98 99 96 97 100 101"))

        val h265First = SdpCodecPrioritizer.preferVideoCodec(sampleSdp, VideoCodec.H265)
        assertTrue(h265First.contains("m=video 9 UDP/TLS/RTP/SAVPF 100 96 97 98 99 101"))

        val av1First = SdpCodecPrioritizer.preferVideoCodec(sampleSdp, VideoCodec.AV1)
        assertTrue(av1First.contains("m=video 9 UDP/TLS/RTP/SAVPF 101 96 97 98 99 100"))
    }

    @Test
    fun iceServerParserAllowsEmptyLanDirectAndMultipleUrls() {
        assertTrue(SdpCodecPrioritizer.parseIceServerUrls("").isEmpty())
        assertTrue(SdpCodecPrioritizer.parseIceServerUrls("   ").isEmpty())
        val parsed = SdpCodecPrioritizer.parseIceServerUrls("stun:stun.l.google.com:19302, turn:192.168.1.5:3478")
        assertEquals(listOf("stun:stun.l.google.com:19302", "turn:192.168.1.5:3478"), parsed)
    }

    @Test
    fun webRtcStatsCalculatorComputesBitratesFpsAndRttMs() {
        val calc = WebRtcStatsCalculator()

        // First sample establishes baseline (0 delta)
        val first = calc.compute(
            videoBytesSent = 100_000L,
            videoTimestampUs = 1_000_000.0,
            videoFps = 60,
            audioBytesSent = 10_000L,
            audioTimestampUs = 1_000_000.0,
            rttSeconds = 0.0125
        )
        assertEquals(0, first.videoBitrateKbps)
        assertEquals(0, first.audioBitrateKbps)
        assertEquals(60, first.fps)
        assertEquals(12, first.rttMs)

        // +1s later: +500,000 video bytes (4000 kbps), +16,000 audio bytes (128 kbps), RTT 18 ms
        val second = calc.compute(
            videoBytesSent = 600_000L,
            videoTimestampUs = 2_000_000.0,
            videoFps = 59,
            audioBytesSent = 26_000L,
            audioTimestampUs = 2_000_000.0,
            rttSeconds = 0.018
        )
        assertEquals(4000, second.videoBitrateKbps)
        assertEquals(128, second.audioBitrateKbps)
        assertEquals(59, second.fps)
        assertEquals(18, second.rttMs)

        calc.reset()
        val afterReset = calc.compute(700_000L, 3_000_000.0, 30, null, null, null)
        assertEquals(0, afterReset.videoBitrateKbps)
        assertNull(afterReset.rttMs)
    }
}
