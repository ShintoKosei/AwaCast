package nl.awa.cast.stream

import com.pedro.rtsp.rtsp.Protocol as PedroRtspProtocol
import com.pedro.srt.srt.packets.control.handshake.EncryptionType
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class StreamEngineConfigMappingTest {

    @Test
    fun videoAndAudioCodecsMapToRootEncoderEnums() {
        assertEquals(com.pedro.common.VideoCodec.H264, RootEncoderConfigMapper.toPedroVideoCodec(VideoCodec.H264))
        assertEquals(com.pedro.common.VideoCodec.H265, RootEncoderConfigMapper.toPedroVideoCodec(VideoCodec.H265))
        assertEquals(com.pedro.common.VideoCodec.AV1, RootEncoderConfigMapper.toPedroVideoCodec(VideoCodec.AV1))

        assertEquals(com.pedro.common.AudioCodec.OPUS, RootEncoderConfigMapper.toPedroAudioCodec(AudioCodec.OPUS))
        assertEquals(com.pedro.common.AudioCodec.AAC, RootEncoderConfigMapper.toPedroAudioCodec(AudioCodec.AAC))
        // PCM routes to dedicated Big-Endian L16/L24 server, not RootEncoder's compressed codec enum
        assertNull(RootEncoderConfigMapper.toPedroAudioCodec(AudioCodec.PCM))

        assertEquals(PedroRtspProtocol.UDP, RootEncoderConfigMapper.toPedroRtspProtocol(RtspTransport.UDP))
        assertEquals(PedroRtspProtocol.TCP, RootEncoderConfigMapper.toPedroRtspProtocol(RtspTransport.TCP))
    }

    @Test
    fun srtCallerUrlInjectsLatencyAndStreamIdWithoutDuplicatingParams() {
        val base = StreamConfig(
            protocol = StreamProtocol.SRT,
            srtPushUrl = "srt://192.168.1.20:9000",
            srtLatencyMs = 50,
            srtStreamId = "live/cam1"
        )
        val built = RootEncoderConfigMapper.buildSrtCallerUrl(base)
        assertTrue(built.startsWith("srt://192.168.1.20:9000?"))
        assertTrue(built.contains("latency=50"))
        assertTrue(built.contains("streamid=live%2Fcam1"))

        // Existing query parameters are preserved and not duplicated
        val alreadyHasParams = base.copy(srtPushUrl = "srt://192.168.1.20:9000?latency=120&streamid=custom")
        assertEquals(
            "srt://192.168.1.20:9000?latency=120&streamid=custom",
            RootEncoderConfigMapper.buildSrtCallerUrl(alreadyHasParams)
        )
    }

    @Test
    fun targetPushUrlAndProtocolRoutingAreConsistent() {
        assertNull(RootEncoderConfigMapper.resolveTargetPushUrl(StreamConfig(protocol = StreamProtocol.RTSP, rtspMode = RtspMode.SERVER)))
        assertEquals(
            "rtsp://10.0.0.2:8554/cam",
            RootEncoderConfigMapper.resolveTargetPushUrl(
                StreamConfig(protocol = StreamProtocol.RTSP, rtspMode = RtspMode.CLIENT, rtspPushUrl = "rtsp://10.0.0.2:8554/cam")
            )
        )
        assertEquals(
            "rtmp://10.0.0.2:1935/live/cam",
            RootEncoderConfigMapper.resolveTargetPushUrl(
                StreamConfig(protocol = StreamProtocol.RTMP, rtmpUrl = "rtmp://10.0.0.2:1935/live/cam")
            )
        )
        assertNull(RootEncoderConfigMapper.resolveTargetPushUrl(StreamConfig(protocol = StreamProtocol.HTTP_MJPEG)))

        assertTrue(RootEncoderConfigMapper.isRootEncoderProtocol(StreamProtocol.RTSP))
        assertTrue(RootEncoderConfigMapper.isRootEncoderProtocol(StreamProtocol.SRT))
        assertTrue(RootEncoderConfigMapper.isRootEncoderProtocol(StreamProtocol.RTMP))
        assertFalse(RootEncoderConfigMapper.isRootEncoderProtocol(StreamProtocol.HTTP_MJPEG))
        assertFalse(RootEncoderConfigMapper.isRootEncoderProtocol(StreamProtocol.WEBRTC_WHIP))
    }

    @Test
    fun srtEncryptionTypeValidatesPassphraseLength() {
        assertEquals(EncryptionType.NONE, RootEncoderConfigMapper.resolveSrtEncryptionType(""))
        assertEquals(EncryptionType.NONE, RootEncoderConfigMapper.resolveSrtEncryptionType("short"))
        assertEquals(EncryptionType.AES128, RootEncoderConfigMapper.resolveSrtEncryptionType("valid-secret-key"))
    }
}
