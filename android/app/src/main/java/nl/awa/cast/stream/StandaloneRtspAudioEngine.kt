package nl.awa.cast.stream

import android.annotation.SuppressLint
import android.media.AudioFormat
import android.media.AudioRecord
import android.media.MediaCodec
import android.media.MediaRecorder
import android.os.Build
import android.util.Log
import com.pedro.common.ConnectChecker
import com.pedro.encoder.TimestampMode
import com.pedro.library.base.OnlyAudioBase
import com.pedro.library.util.streamclient.StreamBaseClient
import com.pedro.rtspserver.server.RtspServer
import com.pedro.rtspserver.util.RtspServerStreamClient
import java.io.BufferedReader
import java.io.InputStreamReader
import java.io.OutputStream
import java.net.DatagramPacket
import java.net.DatagramSocket
import java.net.InetAddress
import java.net.InetSocketAddress
import java.net.ServerSocket
import java.net.Socket
import java.nio.ByteBuffer
import java.security.MessageDigest
import java.util.Base64
import java.util.concurrent.CopyOnWriteArrayList
import java.util.concurrent.atomic.AtomicBoolean
import java.util.concurrent.atomic.AtomicInteger
import kotlin.random.Random

/**
 * Manages standalone RTSP audio serving for two mutually exclusive scenarios:
 * 1. `HTTP-MJPEG` with the compatibility toggle "Standalone RTSP Audio" enabled (Opus / AAC / PCM).
 * 2. `RTSP` with lossless `PCM (L16 / L24)` selected (companion Big-Endian RTP audio track on `rtspPort + 1`).
 *
 * Always stopped before any non-PCM muxed protocol (`RTSP Opus/AAC`, `SRT`, `RTMP`, `WHIP`) starts
 * to guarantee zero port or microphone contention.
 */
class StandaloneRtspAudioEngine {

    companion object {
        private const val TAG = "AWA-AudioRTSP"
    }

    private var rootEncoderAudio: SyncedRtspServerOnlyAudio? = null
    private var pcmServer: PcmRtspAudioServer? = null

    @Volatile
    var activePort: Int? = null
        private set

    @Volatile
    var isRunning: Boolean = false
        private set

    @Volatile
    private var muted: Boolean = false

    fun start(
        config: StreamConfig,
        port: Int,
        avSyncClock: AvSyncClock,
        startMuted: Boolean = false
    ): Boolean {
        stop()
        muted = startMuted

        return if (config.audioCodec == AudioCodec.PCM) {
            val server = PcmRtspAudioServer(
                port = port,
                sampleRate = config.audioSampleRate,
                channel = config.audioChannel,
                bitDepth = config.audioBitDepth,
                username = config.rtspUsername,
                password = config.rtspPassword,
                avSyncClock = avSyncClock
            )
            server.setMuted(startMuted)
            val ok = server.start()
            if (ok) {
                pcmServer = server
                activePort = port
                isRunning = true
                Log.i(
                    TAG,
                    "Started lossless PCM (${PcmRtpUtils.encodingName(config.audioBitDepth)} " +
                        "${config.audioSampleRate.hz}Hz ${config.audioChannel.count}ch) RTSP server on port $port"
                )
            }
            ok
        } else {
            startCompressedOnlyAudio(config, port, avSyncClock, startMuted)
        }
    }

    private fun startCompressedOnlyAudio(
        config: StreamConfig,
        port: Int,
        avSyncClock: AvSyncClock,
        startMuted: Boolean
    ): Boolean {
        val pedroCodec = RootEncoderConfigMapper.toPedroAudioCodec(config.audioCodec) ?: return false
        val minBuf = HardwareCodecDetector.queryMinAudioBufferSize(
            sampleRate = config.audioSampleRate,
            channel = config.audioChannel,
            bitDepth = AudioBitDepth.BIT_16
        )
        val estimatedBuf = RootEncoderConfigMapper.estimateRootEncoderAudioBufferBytes(minBuf)
        val delayUs = AvSyncClock.computeCaptureDelayUs(
            bufferSizeInBytes = estimatedBuf,
            sampleRateHz = config.audioSampleRate.hz,
            channelCount = config.audioChannel.count,
            bitDepthBits = 16
        )
        if (!avSyncClock.sessionStarted) {
            avSyncClock.startSession(delayUs)
        } else {
            avSyncClock.updateAudioCaptureDelayUs(delayUs)
        }

        val checker = object : ConnectChecker {
            override fun onConnectionStarted(url: String) = Unit
            override fun onConnectionSuccess() { Log.d(TAG, "Standalone RTSP audio ready on :$port") }
            override fun onConnectionFailed(reason: String) { Log.w(TAG, "Standalone RTSP audio failed: $reason") }
            override fun onNewBitrate(bitrate: Long) = Unit
            override fun onDisconnect() { Log.d(TAG, "Standalone RTSP audio disconnected") }
            override fun onAuthError() { Log.w(TAG, "Standalone RTSP audio auth error") }
            override fun onAuthSuccess() = Unit
        }

        val audio = SyncedRtspServerOnlyAudio(checker, port, avSyncClock)
        audio.setTimestampMode(TimestampMode.CLOCK)
        audio.setAudioCodec(pedroCodec)
        if (config.rtspUsername.isNotBlank() && config.rtspPassword.isNotBlank()) {
            audio.getStreamClient().setAuthorization(config.rtspUsername, config.rtspPassword)
        }
        val prepared = runCatching {
            audio.prepareAudio(
                config.audioBitrateBps,
                config.audioSampleRate.hz,
                config.audioChannel == AudioChannel.STEREO,
                true,
                true
            )
        }.getOrElse {
            Log.e(TAG, "Standalone RTSP prepareAudio failed", it)
            false
        }
        if (!prepared) {
            runCatching { audio.stopStream() }
            return false
        }
        return runCatching {
            audio.startStream()
            if (startMuted) audio.disableAudio()
            rootEncoderAudio = audio
            activePort = port
            isRunning = true
            Log.i(TAG, "Started standalone RTSP ${config.audioCodec.name} audio on port $port (delay=${delayUs}us)")
            true
        }.getOrElse {
            Log.e(TAG, "Standalone RTSP audio startStream failed", it)
            runCatching { audio.stopStream() }
            false
        }
    }

    fun setMuted(muted: Boolean) {
        this.muted = muted
        pcmServer?.setMuted(muted)
        rootEncoderAudio?.let { audio ->
            runCatching {
                if (muted) audio.disableAudio() else audio.enableAudio()
            }
        }
    }

    fun stop() {
        val pcm = pcmServer
        pcmServer = null
        runCatching { pcm?.stop() }

        val compressed = rootEncoderAudio
        rootEncoderAudio = null
        runCatching { compressed?.stopStream() }

        activePort = null
        isRunning = false
    }

    private class SyncedRtspServerOnlyAudio(
        connectChecker: ConnectChecker,
        port: Int,
        private val avSyncClock: AvSyncClock
    ) : OnlyAudioBase() {
        private val rtspServer = RtspServer(connectChecker, port).apply {
            setOnlyAudio(true)
            // RTSP-Server 1.4.3 ServerClient.kt:55 unconditionally checks `sps!!` on client connect
            // even when onlyAudio=true (video SDP is skipped when videoDisabled=true).
            setVideoInfo(ByteBuffer.allocate(0), null, null)
        }
        private val client = RtspServerStreamClient(rtspServer)

        fun startStream() {
            super.startStream("")
        }

        override fun onAudioInfoImp(isStereo: Boolean, sampleRate: Int) {
            rtspServer.setAudioInfo(sampleRate, isStereo)
        }

        override fun startStreamImp(url: String) {
            rtspServer.startServer()
        }

        override fun stopStreamImp() {
            rtspServer.stopServer()
        }

        override fun getAudioDataImp(audioBuffer: ByteBuffer, info: MediaCodec.BufferInfo) {
            avSyncClock.calibrateBufferInfo(info, isAudio = true)
            rtspServer.sendAudio(audioBuffer, info)
        }

        override fun getStreamClient(): StreamBaseClient = client

        override fun setAudioCodecImp(codec: com.pedro.common.AudioCodec) {
            rtspServer.setAudioCodec(codec)
        }
    }
}

/**
 * Lightweight RFC 2326 / RFC 3551 (L16) / RFC 3190 (L24) RTSP audio server.
 *
 * Captures linear PCM via [AudioRecord] (16-bit or Android 12+ 24-bit), converts Android
 * Little-Endian samples to network Big-Endian, and stamps RTP packets from [AvSyncClock]
 * compensated by `captureDelayUs = (bufferBytes * 1_000_000L) / (sampleRate * channels * bytesPerSample)`.
 * Supports both `RTP/AVP/TCP` (interleaved) and `RTP/AVP/UDP` clients.
 */
internal class PcmRtspAudioServer(
    private val port: Int,
    private val sampleRate: AudioSampleRate,
    private val channel: AudioChannel,
    private val bitDepth: AudioBitDepth,
    private val username: String,
    private val password: String,
    private val avSyncClock: AvSyncClock,
) {
    companion object {
        private const val TAG = "AWA-PcmRtsp"
        private const val MAX_CLIENTS = 8
        private const val MAX_HEADER_LINES = 64
        private const val MAX_LINE_LENGTH = 2048
        private const val CLIENT_SO_TIMEOUT_MS = 15_000

        internal fun verifyBasicAuth(authHeader: String?, username: String, password: String): Boolean {
            if (username.isBlank() || password.isBlank()) return true
            val raw = authHeader?.trim() ?: return false
            if (!raw.startsWith("Basic ", ignoreCase = true)) return false
            val encoded = raw.substring(6).trim()
            if (encoded.isEmpty()) return false
            val decoded = runCatching { Base64.getDecoder().decode(encoded) }.getOrNull() ?: return false
            val expected = "$username:$password".toByteArray(Charsets.UTF_8)
            val digestA = MessageDigest.getInstance("SHA-256").digest(decoded)
            val digestB = MessageDigest.getInstance("SHA-256").digest(expected)
            return MessageDigest.isEqual(digestA, digestB)
        }

        internal fun sanitizeCSeq(raw: String?): String {
            val trimmed = raw?.trim().orEmpty()
            return if (trimmed.isNotEmpty() && trimmed.length <= 10 && trimmed.all { it.isDigit() }) {
                trimmed
            } else {
                "1"
            }
        }
    }

    private class PcmClient(
        val socket: Socket,
        val output: OutputStream,
        val remoteAddress: InetAddress,
        val sessionId: String,
        @Volatile var isTcpInterleaved: Boolean = false,
        @Volatile var interleavedChannel: Int = 0,
        @Volatile var udpRtpPort: Int = 0,
        @Volatile var playing: Boolean = false,
    )

    private val running = AtomicBoolean(false)
    private val muted = AtomicBoolean(false)
    private val clients = CopyOnWriteArrayList<PcmClient>()
    private val seqCounter = AtomicInteger(Random.nextInt(0, 65535))
    private val ssrc = Random.nextInt()

    private var serverSocket: ServerSocket? = null
    private var udpSocket: DatagramSocket? = null
    private var acceptThread: Thread? = null
    private var captureThread: Thread? = null

    fun setMuted(muted: Boolean) {
        this.muted.set(muted)
    }

    fun start(): Boolean {
        if (!running.compareAndSet(false, true)) return true
        return try {
            val ss = ServerSocket().apply {
                reuseAddress = true
                bind(InetSocketAddress(port))
            }
            serverSocket = ss
            udpSocket = DatagramSocket()

            acceptThread = Thread({ acceptLoop(ss) }, "AWA-PCM-RTSP-Accept").apply {
                isDaemon = true
                start()
            }
            captureThread = Thread({ captureAndBroadcastLoop() }, "AWA-PCM-RTSP-Capture").apply {
                isDaemon = true
                start()
            }
            true
        } catch (e: Exception) {
            Log.e(TAG, "Failed to start PCM RTSP server on port $port", e)
            stop()
            false
        }
    }

    fun stop() {
        if (!running.compareAndSet(true, false)) return
        runCatching { serverSocket?.close() }
        serverSocket = null
        runCatching { udpSocket?.close() }
        udpSocket = null
        clients.forEach { runCatching { it.socket.close() } }
        clients.clear()
        acceptThread?.interrupt()
        captureThread?.interrupt()
        acceptThread = null
        captureThread = null
    }

    private fun acceptLoop(ss: ServerSocket) {
        while (running.get() && !ss.isClosed) {
            try {
                val sock = ss.accept()
                if (clients.size >= MAX_CLIENTS) {
                    runCatching { sock.close() }
                    continue
                }
                sock.tcpNoDelay = true
                sock.soTimeout = CLIENT_SO_TIMEOUT_MS
                val worker = Thread({ handleClient(sock) }, "AWA-PCM-RTSP-Client")
                worker.isDaemon = true
                worker.start()
            } catch (_: Exception) {
                if (!running.get()) break
            }
        }
    }

    private fun handleClient(socket: Socket) {
        val sessionId = (10000000 + Random.nextInt(89999999)).toString()
        val client = PcmClient(
            socket = socket,
            output = socket.getOutputStream(),
            remoteAddress = socket.inetAddress,
            sessionId = sessionId
        )
        clients.add(client)
        try {
            val reader = BufferedReader(InputStreamReader(socket.getInputStream()))
            while (running.get() && !socket.isClosed) {
                val requestLine = reader.readLine() ?: break
                if (requestLine.length > MAX_LINE_LENGTH) break
                if (requestLine.isBlank()) continue
                val parts = requestLine.split(" ")
                val method = parts.getOrNull(0) ?: continue
                val headers = mutableMapOf<String, String>()
                var headerCount = 0
                var malformed = false
                while (true) {
                    val line = reader.readLine() ?: break
                    if (line.isEmpty()) break
                    if (++headerCount > MAX_HEADER_LINES || line.length > MAX_LINE_LENGTH) {
                        malformed = true
                        break
                    }
                    val sep = line.indexOf(':')
                    if (sep > 0) {
                        headers[line.substring(0, sep).trim().lowercase()] = line.substring(sep + 1).trim()
                    }
                }
                if (malformed) break
                val cseq = sanitizeCSeq(headers["cseq"])
                if (!isAuthorized(headers["authorization"])) {
                    sendRtspResponse(
                        client,
                        "RTSP/1.0 401 Unauthorized\r\n" +
                            "CSeq: $cseq\r\n" +
                            "WWW-Authenticate: Basic realm=\"AWA\"\r\n\r\n"
                    )
                    continue
                }

                when (method) {
                    "OPTIONS" -> sendRtspResponse(
                        client,
                        "RTSP/1.0 200 OK\r\nCSeq: $cseq\r\nPublic: OPTIONS, DESCRIBE, SETUP, PLAY, TEARDOWN\r\n\r\n"
                    )
                    "DESCRIBE" -> {
                        val ip = socket.localAddress?.hostAddress ?: "127.0.0.1"
                        val sdp = PcmRtpUtils.buildPcmSdp(
                            sessionIp = ip,
                            sampleRate = sampleRate,
                            channel = channel,
                            bitDepth = bitDepth
                        )
                        val bytes = sdp.toByteArray(Charsets.UTF_8)
                        sendRtspResponse(
                            client,
                            "RTSP/1.0 200 OK\r\n" +
                                "CSeq: $cseq\r\n" +
                                "Content-Type: application/sdp\r\n" +
                                "Content-Length: ${bytes.size}\r\n\r\n" +
                                sdp
                        )
                    }
                    "SETUP" -> {
                        val transport = headers["transport"].orEmpty()
                        val responseTransport = if (transport.contains("TCP", ignoreCase = true)) {
                            client.isTcpInterleaved = true
                            val chMatch = Regex("interleaved=(\\d+)").find(transport)
                            client.interleavedChannel = (chMatch?.groupValues?.get(1)?.toIntOrNull() ?: 0).coerceIn(0, 254)
                            "RTP/AVP/TCP;unicast;interleaved=${client.interleavedChannel}-${client.interleavedChannel + 1}"
                        } else {
                            client.isTcpInterleaved = false
                            val portMatch = Regex("client_port=(\\d+)").find(transport)
                            val parsedPort = portMatch?.groupValues?.get(1)?.toIntOrNull()
                            client.udpRtpPort = if (parsedPort != null && parsedPort in 1024..65534) parsedPort else 5004
                            val serverPort = udpSocket?.localPort ?: 50000
                            "RTP/AVP;unicast;client_port=${client.udpRtpPort}-${client.udpRtpPort + 1};server_port=$serverPort-${serverPort + 1}"
                        }
                        sendRtspResponse(
                            client,
                            "RTSP/1.0 200 OK\r\n" +
                                "CSeq: $cseq\r\n" +
                                "Session: $sessionId\r\n" +
                                "Transport: $responseTransport\r\n\r\n"
                        )
                    }
                    "PLAY" -> {
                        client.playing = true
                        sendRtspResponse(
                            client,
                            "RTSP/1.0 200 OK\r\nCSeq: $cseq\r\nSession: $sessionId\r\nRange: npt=0.000-\r\n\r\n"
                        )
                    }
                    "TEARDOWN" -> {
                        client.playing = false
                        sendRtspResponse(
                            client,
                            "RTSP/1.0 200 OK\r\nCSeq: $cseq\r\nSession: $sessionId\r\n\r\n"
                        )
                        break
                    }
                    else -> sendRtspResponse(client, "RTSP/1.0 501 Not Implemented\r\nCSeq: $cseq\r\n\r\n")
                }
            }
        } catch (_: Exception) {
            // Client closed connection
        } finally {
            client.playing = false
            clients.remove(client)
            runCatching { socket.close() }
        }
    }

    private fun isAuthorized(authHeader: String?): Boolean =
        verifyBasicAuth(authHeader, username, password)

    private fun sendRtspResponse(client: PcmClient, response: String) {
        synchronized(client.output) {
            client.output.write(response.toByteArray(Charsets.UTF_8))
            client.output.flush()
        }
    }

    @SuppressLint("MissingPermission")
    private fun captureAndBroadcastLoop() {
        val channelMask = HardwareCodecDetector.audioChannelConfig(channel)
        val encoding = HardwareCodecDetector.audioEncoding(bitDepth)
        val effectiveBits = if (bitDepth == AudioBitDepth.BIT_24 && Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) 24 else 16
        val minBuf = AudioRecord.getMinBufferSize(sampleRate.hz, channelMask, encoding)
        if (minBuf <= 0) {
            Log.e(TAG, "AudioRecord.getMinBufferSize failed ($minBuf) for ${sampleRate.hz}Hz ${effectiveBits}bit")
            return
        }
        val actualBufferSize = minBuf * 2
        val captureDelayUs = AvSyncClock.computeCaptureDelayUs(
            bufferSizeInBytes = actualBufferSize,
            sampleRateHz = sampleRate.hz,
            channelCount = channel.count,
            bitDepthBits = effectiveBits
        )
        if (!avSyncClock.sessionStarted) {
            avSyncClock.startSession(captureDelayUs)
        } else {
            avSyncClock.updateAudioCaptureDelayUs(captureDelayUs)
        }
        Log.i(TAG, "PCM AudioRecord buffer=${actualBufferSize}B captureDelay=${captureDelayUs}us")

        val recorder = try {
            AudioRecord(
                MediaRecorder.AudioSource.MIC,
                sampleRate.hz,
                channelMask,
                encoding,
                actualBufferSize
            )
        } catch (e: Exception) {
            Log.e(TAG, "Failed creating AudioRecord for PCM RTSP", e)
            return
        }
        if (recorder.state != AudioRecord.STATE_INITIALIZED) {
            Log.e(TAG, "PCM AudioRecord failed to initialize")
            runCatching { recorder.release() }
            return
        }

        val chunkBytes = PcmRtpUtils.recommendedRtpPayloadBytes(sampleRate, channel, bitDepth)
        val rawBuf = ByteArray(chunkBytes)
        val beBuf = ByteArray(chunkBytes)
        val rtpPacket = ByteArray(PcmRtpUtils.RTP_HEADER_SIZE + chunkBytes)
        val tcpFrame = ByteArray(4 + rtpPacket.size)

        try {
            recorder.startRecording()
            while (running.get()) {
                val read = recorder.read(rawBuf, 0, rawBuf.size)
                if (read <= 0) continue

                val hasListeners = clients.any { it.playing }
                if (!hasListeners) continue

                if (muted.get()) {
                    rawBuf.fill(0, 0, read)
                }

                val converted = PcmRtpUtils.littleEndianToBigEndian(rawBuf, read, beBuf, bitDepth)
                if (converted <= 0) continue

                val ptsUs = avSyncClock.nextAudioPtsUs()
                val rtpTs = PcmRtpUtils.ptsUsToRtpTimestamp(ptsUs, sampleRate.hz)
                val seq = seqCounter.getAndIncrement() and 0xFFFF

                PcmRtpUtils.writeRtpHeader(
                    dst = rtpPacket,
                    payloadType = PcmRtpUtils.DEFAULT_PCM_PAYLOAD_TYPE,
                    sequenceNumber = seq,
                    rtpTimestamp = rtpTs,
                    ssrc = ssrc
                )
                System.arraycopy(beBuf, 0, rtpPacket, PcmRtpUtils.RTP_HEADER_SIZE, converted)
                val totalLen = PcmRtpUtils.RTP_HEADER_SIZE + converted

                for (c in clients) {
                    if (!c.playing) continue
                    runCatching {
                        if (c.isTcpInterleaved) {
                            tcpFrame[0] = '$'.code.toByte()
                            tcpFrame[1] = c.interleavedChannel.toByte()
                            tcpFrame[2] = ((totalLen ushr 8) and 0xFF).toByte()
                            tcpFrame[3] = (totalLen and 0xFF).toByte()
                            System.arraycopy(rtpPacket, 0, tcpFrame, 4, totalLen)
                            synchronized(c.output) {
                                c.output.write(tcpFrame, 0, 4 + totalLen)
                                c.output.flush()
                            }
                        } else if (c.udpRtpPort > 0) {
                            udpSocket?.send(DatagramPacket(rtpPacket, totalLen, c.remoteAddress, c.udpRtpPort))
                        }
                    }.onFailure {
                        c.playing = false
                    }
                }
            }
        } catch (e: Exception) {
            if (running.get()) Log.e(TAG, "PCM capture loop error", e)
        } finally {
            runCatching { recorder.stop() }
            runCatching { recorder.release() }
        }
    }
}
