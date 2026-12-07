package nl.awa.cast.stream

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class StreamConfigValidatorTest {

    private val allHwCaps = HardwareCodecCapabilities(
        hasH264HwEncoder = true,
        hasH265HwEncoder = true,
        hasAv1HwEncoder = true,
    )

    private val noAv1HwCaps = HardwareCodecCapabilities(
        hasH264HwEncoder = true,
        hasH265HwEncoder = true,
        hasAv1HwEncoder = false,
    )

    @Test
    fun httpMjpegLocksVideoCodecToMjpegAndHidesAudioByDefault() {
        val input = StreamConfig(
            protocol = StreamProtocol.HTTP_MJPEG,
            videoCodec = VideoCodec.H265,
            mjpegStandaloneRtspAudio = false,
        )
        val out = StreamConfigValidator.sanitize(input, allHwCaps, apiLevel = 34)
        assertEquals(VideoCodec.MJPEG, out.videoCodec)
        assertFalse(out.isAudioSectionVisible)
        assertFalse(out.isPushMode)
        assertEquals(8080, out.activeServerPort)

        val withStandalone = out.copy(mjpegStandaloneRtspAudio = true)
        assertTrue(withStandalone.isAudioSectionVisible)
        assertEquals(
            listOf(AudioCodec.OPUS, AudioCodec.AAC, AudioCodec.PCM),
            StreamConfigValidator.allowedAudioCodecs(withStandalone)
        )
    }

    @Test
    fun rtspAllowsAv1WithHwAndSrtBlocksAv1AndForcesCaller() {
        // RTSP blocks MJPEG, falls back AV1 without HW, allows AV1 with HW
        val rtspMjpeg = StreamConfig(protocol = StreamProtocol.RTSP, videoCodec = VideoCodec.MJPEG)
        val sanitizedMjpeg = StreamConfigValidator.sanitize(rtspMjpeg, noAv1HwCaps, apiLevel = 34)
        assertEquals(VideoCodec.H264, sanitizedMjpeg.videoCodec)
        assertFalse(VideoCodec.MJPEG in StreamConfigValidator.displayedVideoCodecs(sanitizedMjpeg))

        val rtspAv1 = StreamConfig(protocol = StreamProtocol.RTSP, videoCodec = VideoCodec.AV1)
        assertEquals(VideoCodec.H264, StreamConfigValidator.sanitize(rtspAv1, noAv1HwCaps, apiLevel = 34).videoCodec)
        assertEquals(VideoCodec.AV1, StreamConfigValidator.sanitize(rtspAv1, allHwCaps, apiLevel = 34).videoCodec)
        assertTrue(StreamConfigValidator.isVideoCodecSelectable(VideoCodec.AV1, rtspAv1, allHwCaps))

        // SRT (1A + 2A + 3A): forces Caller mode, blocks AV1 (H.264/H.265 only), blocks PCM (Opus/AAC only)
        val srtInvalid = StreamConfig(
            protocol = StreamProtocol.SRT,
            srtMode = SrtMode.LISTENER,
            videoCodec = VideoCodec.AV1,
            audioCodec = AudioCodec.PCM,
        )
        val sanitizedSrt = StreamConfigValidator.sanitize(srtInvalid, allHwCaps, apiLevel = 34)
        assertEquals(SrtMode.CALLER, sanitizedSrt.srtMode)
        assertEquals(VideoCodec.H264, sanitizedSrt.videoCodec)
        assertEquals(AudioCodec.OPUS, sanitizedSrt.audioCodec)
        assertEquals(listOf(VideoCodec.H264, VideoCodec.H265), StreamConfigValidator.displayedVideoCodecs(sanitizedSrt))
        assertEquals(listOf(AudioCodec.OPUS, AudioCodec.AAC), StreamConfigValidator.allowedAudioCodecs(sanitizedSrt))
    }

    @Test
    fun rtmpEnhancedToggleControlsVideoAndAudioCodecs() {
        val enhanced = StreamConfig(
            protocol = StreamProtocol.RTMP,
            enhancedRtmp = true,
            videoCodec = VideoCodec.H265,
            audioCodec = AudioCodec.PCM, // blocked on RTMP even with Enhanced
        )
        val sanitizedEnhanced = StreamConfigValidator.sanitize(enhanced, allHwCaps, apiLevel = 34)
        assertEquals(VideoCodec.H265, sanitizedEnhanced.videoCodec)
        assertEquals(AudioCodec.OPUS, sanitizedEnhanced.audioCodec)
        assertEquals(listOf(AudioCodec.OPUS, AudioCodec.AAC), StreamConfigValidator.allowedAudioCodecs(sanitizedEnhanced))
        assertTrue(sanitizedEnhanced.isPushMode)
        assertNull(sanitizedEnhanced.activeServerPort)

        // Turning Enhanced RTMP OFF forces H.264 + AAC
        val standard = sanitizedEnhanced.copy(enhancedRtmp = false)
        val sanitizedStandard = StreamConfigValidator.sanitize(standard, allHwCaps, apiLevel = 34)
        assertEquals(VideoCodec.H264, sanitizedStandard.videoCodec)
        assertEquals(AudioCodec.AAC, sanitizedStandard.audioCodec)
        assertEquals(listOf(VideoCodec.H264), StreamConfigValidator.displayedVideoCodecs(sanitizedStandard))
        assertEquals(listOf(AudioCodec.AAC), StreamConfigValidator.allowedAudioCodecs(sanitizedStandard))
    }

    @Test
    fun webrtcWhipBlocksH265AndForcesOpusAndValidOpusSampleRates() {
        val input = StreamConfig(
            protocol = StreamProtocol.WEBRTC_WHIP,
            videoCodec = VideoCodec.H265,               // blocked on WHIP -> fallback to H.264
            audioCodec = AudioCodec.AAC,
            audioSampleRate = AudioSampleRate.SR_44100, // illegal for Opus
            audioBitDepth = AudioBitDepth.BIT_24,       // illegal for Opus
        )
        val out = StreamConfigValidator.sanitize(input, allHwCaps, apiLevel = 34)
        assertEquals(VideoCodec.H264, out.videoCodec)
        assertEquals(listOf(VideoCodec.H264, VideoCodec.AV1), StreamConfigValidator.displayedVideoCodecs(out))
        assertFalse(StreamConfigValidator.isVideoCodecSelectable(VideoCodec.H265, out, allHwCaps))
        assertTrue(StreamConfigValidator.isVideoCodecSelectable(VideoCodec.AV1, out, allHwCaps))
        assertFalse(StreamConfigValidator.isVideoCodecSelectable(VideoCodec.AV1, out, noAv1HwCaps))
        assertEquals(
            VideoCodec.AV1,
            StreamConfigValidator.sanitize(input.copy(videoCodec = VideoCodec.AV1), allHwCaps, apiLevel = 34).videoCodec
        )
        assertEquals(
            VideoCodec.H264,
            StreamConfigValidator.sanitize(input.copy(videoCodec = VideoCodec.AV1), noAv1HwCaps, apiLevel = 34).videoCodec
        )
        assertEquals(AudioCodec.OPUS, out.audioCodec)
        assertEquals(AudioSampleRate.SR_48000, out.audioSampleRate)
        assertEquals(AudioBitDepth.BIT_16, out.audioBitDepth)
        assertFalse(StreamConfigValidator.isBitDepthVisible(out.audioCodec))
        assertTrue(out.isPushMode)
    }

    @Test
    fun aacBlocks32kbpsAnd96kHz() {
        val input = StreamConfig(
            protocol = StreamProtocol.RTSP,
            audioCodec = AudioCodec.AAC,
            audioSampleRate = AudioSampleRate.SR_96000,
            audioBitrateBps = 32_000,
        )
        val out = StreamConfigValidator.sanitize(input, allHwCaps, apiLevel = 34)
        assertEquals(AudioSampleRate.SR_48000, out.audioSampleRate)
        assertEquals(128_000, out.audioBitrateBps)
        assertFalse(32_000 in StreamConfigValidator.allowedAudioBitrates(AudioCodec.AAC))
    }

    @Test
    fun pcmSupports96kHzAnd24BitOnlyOnApi31PlusAndComputesLiveBitrate() {
        val api30 = StreamConfigValidator.sanitize(
            StreamConfig(
                protocol = StreamProtocol.RTSP,
                audioEnabled = true,
                audioCodec = AudioCodec.PCM,
                audioChannel = AudioChannel.STEREO,
                audioSampleRate = AudioSampleRate.SR_96000,
                audioBitDepth = AudioBitDepth.BIT_24,
            ),
            allHwCaps,
            apiLevel = 30
        )
        assertEquals(AudioSampleRate.SR_96000, api30.audioSampleRate)
        assertEquals(AudioBitDepth.BIT_16, api30.audioBitDepth)
        assertEquals(3072, api30.pcmBitrateKbps) // 96000 * 16 * 2 / 1000
        assertTrue(api30.usesCompanionPcmAudioServer)
        assertEquals(8555, api30.standaloneRtspAudioPort)

        val api31 = StreamConfigValidator.sanitize(
            StreamConfig(
                protocol = StreamProtocol.RTSP,
                audioEnabled = true,
                audioCodec = AudioCodec.PCM,
                audioChannel = AudioChannel.STEREO,
                audioSampleRate = AudioSampleRate.SR_96000,
                audioBitDepth = AudioBitDepth.BIT_24,
            ),
            allHwCaps,
            apiLevel = 31
        )
        assertEquals(AudioBitDepth.BIT_24, api31.audioBitDepth)
        assertTrue(StreamConfigValidator.isBitDepthVisible(AudioCodec.PCM))
        assertEquals(4608, api31.pcmBitrateKbps) // 96000 * 24 * 2 / 1000
    }

    @Test
    fun pushPullModesComputeServerPortsCorrectly() {
        val rtspServer = StreamConfig(protocol = StreamProtocol.RTSP, rtspMode = RtspMode.SERVER, rtspPort = 8554)
        assertFalse(rtspServer.isPushMode)
        assertEquals(8554, rtspServer.activeServerPort)

        val rtspClient = rtspServer.copy(rtspMode = RtspMode.CLIENT)
        assertTrue(rtspClient.isPushMode)
        assertNull(rtspClient.activeServerPort)

        val srtCaller = StreamConfig(protocol = StreamProtocol.SRT, srtMode = SrtMode.CALLER, srtPort = 9000)
        assertTrue(srtCaller.isPushMode)
        assertNull(srtCaller.activeServerPort)
    }

    @Test
    fun softwareAv1EncoderIsRejectedByHardwarePredicate() {
        assertFalse(HardwareCodecDetector.isHardwareEncoderName("c2.android.av1.encoder", isHardwareAccelerated = false, isSoftwareOnly = true))
        assertFalse(HardwareCodecDetector.isHardwareEncoderName("c2.android.av1.encoder", isHardwareAccelerated = true, isSoftwareOnly = false))
        assertFalse(HardwareCodecDetector.isHardwareEncoderName("OMX.google.h264.encoder", isHardwareAccelerated = null, isSoftwareOnly = null))
        assertTrue(HardwareCodecDetector.isHardwareEncoderName("c2.qti.av1.encoder", isHardwareAccelerated = true, isSoftwareOnly = false))
        assertTrue(HardwareCodecDetector.isHardwareEncoderName("c2.mtk.hevc.encoder", isHardwareAccelerated = true, isSoftwareOnly = false))
    }

    @Test
    fun screenModeBlocksHttpMjpegAndPcmAndHandlesApi28AudioFallback() {
        val fromMjpeg = StreamConfig(
            source = StreamSource.SCREEN,
            protocol = StreamProtocol.HTTP_MJPEG,
            videoCodec = VideoCodec.MJPEG,
            audioCodec = AudioCodec.PCM,
            screenAudioSource = ScreenAudioSource.INTERNAL,
        )
        // Android 9 (API 28): INTERNAL/MIX hidden -> fallback to MICROPHONE; HTTP_MJPEG -> RTSP; PCM -> OPUS
        val api28 = StreamConfigValidator.sanitize(fromMjpeg, allHwCaps, apiLevel = 28)
        assertEquals(StreamProtocol.RTSP, api28.protocol)
        assertEquals(VideoCodec.H264, api28.videoCodec)
        assertEquals(AudioCodec.OPUS, api28.audioCodec)
        assertEquals(ScreenAudioSource.MICROPHONE, api28.screenAudioSource)
        assertFalse(StreamProtocol.HTTP_MJPEG in StreamConfigValidator.allowedProtocols(StreamSource.SCREEN))
        assertEquals(
            listOf(ScreenAudioSource.MICROPHONE, ScreenAudioSource.NONE),
            StreamConfigValidator.allowedScreenAudioSources(apiLevel = 28)
        )

        // Android 10+ (API 29): INTERNAL & MIX available for RTSP; NONE hides audio section
        val api29 = StreamConfigValidator.sanitize(fromMjpeg, allHwCaps, apiLevel = 29)
        assertEquals(ScreenAudioSource.INTERNAL, api29.screenAudioSource)
        assertTrue(api29.isAudioSectionVisible)
        assertFalse(api29.copy(screenAudioSource = ScreenAudioSource.NONE).isAudioSectionVisible)
        assertEquals(4, StreamConfigValidator.allowedScreenAudioSources(StreamProtocol.RTSP, apiLevel = 29).size)

        // WebRTC WHIP in Screen mode restricts audio sources to MICROPHONE / NONE (auto-fallback from INTERNAL)
        val whipScreen = StreamConfigValidator.sanitize(
            fromMjpeg.copy(protocol = StreamProtocol.WEBRTC_WHIP, screenAudioSource = ScreenAudioSource.INTERNAL),
            allHwCaps,
            apiLevel = 34
        )
        assertEquals(ScreenAudioSource.MICROPHONE, whipScreen.screenAudioSource)
        assertEquals(
            listOf(ScreenAudioSource.MICROPHONE, ScreenAudioSource.NONE),
            StreamConfigValidator.allowedScreenAudioSources(StreamProtocol.WEBRTC_WHIP, apiLevel = 34)
        )
    }

    @Test
    fun screenCanvasResolutionFollowsOrientationPolicy() {
        val res = ScreenCanvasResolution.P1080
        assertEquals(1920 to 1080, res.resolveDimensions(ScreenOrientationMode.LOCK_LANDSCAPE, displayIsLandscape = false))
        assertEquals(1080 to 1920, res.resolveDimensions(ScreenOrientationMode.LOCK_PORTRAIT, displayIsLandscape = true))
        assertEquals(1920 to 1080, res.resolveDimensions(ScreenOrientationMode.ADAPTIVE, displayIsLandscape = true))
        assertEquals(1080 to 1920, res.resolveDimensions(ScreenOrientationMode.ADAPTIVE, displayIsLandscape = false))

        // Dynamic hardware resolution key + orientation resolution
        val customCfg = StreamConfig(
            source = StreamSource.SCREEN,
            screenResolutionKey = "2768x1264",
            screenOrientationMode = ScreenOrientationMode.LOCK_PORTRAIT
        )
        assertEquals(1264 to 2768, customCfg.resolveScreenCanvasDimensions(displayIsLandscape = true))
    }

    @Test
    fun screenHardwareBuildersFilterResolutionsAndHighRefreshRatesByHardware() {
        // 144Hz gaming screen whose encoder supports up to 120fps -> 144Hz excluded, 120/90/60 included
        val fps120Cap = HardwareCodecDetector.buildScreenFpsOptions(
            displayRefreshRates = setOf(60, 90, 120, 144),
            maxDisplayRefreshHz = 144,
            isRateSupported = { it <= 120 }
        )
        assertEquals(0, fps120Cap.first())
        assertTrue(120 in fps120Cap)
        assertTrue(90 in fps120Cap)
        assertFalse(144 in fps120Cap)

        // 144Hz screen with 144Hz-capable encoder -> 144Hz included!
        val fps144 = HardwareCodecDetector.buildScreenFpsOptions(
            displayRefreshRates = setOf(60, 120, 144),
            maxDisplayRefreshHz = 144,
            isRateSupported = { it <= 144 }
        )
        assertTrue(144 in fps144)

        // 60Hz screen never advertises 90/120/144Hz even if encoder allows higher
        val fps60 = HardwareCodecDetector.buildScreenFpsOptions(
            displayRefreshRates = setOf(60),
            maxDisplayRefreshHz = 60,
            isRateSupported = { true }
        )
        assertFalse(90 in fps60)
        assertFalse(120 in fps60)
        assertTrue(60 in fps60)

        // 165Hz gaming screen with 165Hz-capable encoder -> 165Hz included, and 16px alignment for NATIVE
        val fps165 = HardwareCodecDetector.buildScreenFpsOptions(
            displayRefreshRates = setOf(60, 90, 120, 144, 165),
            maxDisplayRefreshHz = 165,
            isRateSupported = { it <= 165 }
        )
        assertTrue(165 in fps165)
        assertEquals(2768, HardwareCodecDetector.align16(2772))
        assertEquals(1264, HardwareCodecDetector.align16(1272))
        assertEquals(
            2768 to 1264,
            ScreenCanvasResolution.NATIVE.resolveDimensions(
                ScreenOrientationMode.LOCK_LANDSCAPE,
                displayIsLandscape = true,
                nativeLongEdge = 2772,
                nativeShortEdge = 1272,
            )
        )

        // Native 2772x1272 display with encoder capped at 2560x1440 -> excludes native 2768x1264, keeps scaled 1080p & 720p
        val resolutions = HardwareCodecDetector.buildScreenResolutions(
            nativeLong = 2768,
            nativeShort = 1264,
            isSizeSupported = { w, h -> w <= 2560 && h <= 1440 }
        )
        assertFalse(resolutions.any { it.longEdge > 2560 })
        assertTrue(resolutions.any { it.key == "1920x1080" })
        assertTrue(resolutions.any { it.key == "1280x720" })
    }
}
