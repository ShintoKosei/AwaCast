package nl.awa.cast.stream

import android.content.SharedPreferences
import nl.awa.cast.server.VideoStreamServer
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertThrows
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.BufferedReader
import java.io.InputStreamReader
import java.net.ServerSocket
import java.util.Base64
import javax.crypto.KeyGenerator

class SecurityHardeningTest {

    @Test
    fun videoStreamServerBasicAuthFailsClosedWithSha256ConstantTimeCheck() {
        assertTrue(VideoStreamServer.isBasicAuthAuthorized(null, "", ""))
        assertTrue(VideoStreamServer.isBasicAuthAuthorized(null, "user", ""))

        val valid = "Basic " + Base64.getEncoder().encodeToString("awacast:s3cr3t!".toByteArray())
        val wrongSameLen = "Basic " + Base64.getEncoder().encodeToString("awacast:s3cr3t?".toByteArray())
        val wrongDiffLen = "Basic " + Base64.getEncoder().encodeToString("awacast:x".toByteArray())

        assertTrue(VideoStreamServer.isBasicAuthAuthorized(valid, "awacast", "s3cr3t!"))
        assertFalse(VideoStreamServer.isBasicAuthAuthorized(null, "awacast", "s3cr3t!"))
        assertFalse(VideoStreamServer.isBasicAuthAuthorized("", "awacast", "s3cr3t!"))
        assertFalse(VideoStreamServer.isBasicAuthAuthorized("Bearer abc", "awacast", "s3cr3t!"))
        assertFalse(VideoStreamServer.isBasicAuthAuthorized("Basic !!!not-base64!!!", "awacast", "s3cr3t!"))
        assertFalse(VideoStreamServer.isBasicAuthAuthorized(wrongSameLen, "awacast", "s3cr3t!"))
        assertFalse(VideoStreamServer.isBasicAuthAuthorized(wrongDiffLen, "awacast", "s3cr3t!"))
    }

    @Test
    fun pcmRtspAudioAuthAndCSeqSanitizationBlockInjection() {
        val valid = "Basic " + Base64.getEncoder().encodeToString("studio:pass123".toByteArray())
        assertTrue(PcmRtspAudioServer.verifyBasicAuth(valid, "studio", "pass123"))
        assertFalse(PcmRtspAudioServer.verifyBasicAuth(null, "studio", "pass123"))
        assertFalse(PcmRtspAudioServer.verifyBasicAuth("Basic bad", "studio", "pass123"))

        assertEquals("42", PcmRtspAudioServer.sanitizeCSeq(" 42 "))
        assertEquals("1", PcmRtspAudioServer.sanitizeCSeq("1\r\nX-Injected: evil"))
        assertEquals("1", PcmRtspAudioServer.sanitizeCSeq("abc"))
        assertEquals("1", PcmRtspAudioServer.sanitizeCSeq(null))
    }

    @Test
    fun whipClientNormalizesDefaultPortsAndRejectsCrossOriginRedirects() {
        val base = "http://192.168.1.50:8889/awacast/whip"
        assertEquals(
            "http://192.168.1.50:8889/awacast/whip/sessions/42",
            WhipSignalingClient.resolveLocation(base, "/awacast/whip/sessions/42")
        )
        assertEquals(
            "http://192.168.1.50:8889/awacast/whip/sessions/42",
            WhipSignalingClient.resolveLocation(base, "http://192.168.1.50:8889/awacast/whip/sessions/42")
        )
        // Explicit default ports (80/443) match implicit (-1) ports for same-origin checks
        assertEquals(
            "http://192.168.1.50/awacast/whip/s1",
            WhipSignalingClient.resolveLocation("http://192.168.1.50:80/awacast/whip", "http://192.168.1.50/awacast/whip/s1")
        )
        assertEquals(
            "https://cam.local:443/awacast/whip/s1",
            WhipSignalingClient.resolveLocation("https://cam.local/awacast/whip", "https://cam.local:443/awacast/whip/s1")
        )
        // Cross-origin host / port / scheme must be rejected
        assertNull(WhipSignalingClient.resolveLocation(base, "https://attacker.example/steal"))
        assertNull(WhipSignalingClient.resolveLocation(base, "http://192.168.1.50:9999/other"))
        assertNull(WhipSignalingClient.resolveLocation(base, "file:///etc/passwd"))

        assertThrows(WhipSignalingException::class.java) {
            WhipSignalingClient.postOffer("file:///etc/passwd", "v=0\r\n", bearerToken = "tok")
        }
    }

    @Test
    fun whipPostFollowsSameOriginRedirectAndEnforcesMaxRedirectCap() {
        // 1. Single same-origin 307 redirect succeeds
        val ss1 = ServerSocket(0)
        val p1 = ss1.localPort
        val t1 = Thread {
            ss1.use { ss ->
                ss.accept().use { sock ->
                    drainHttpRequest(sock)
                    val resp = "HTTP/1.1 307 Temporary Redirect\r\n" +
                        "Location: /v2/whip\r\n" +
                        "Content-Length: 0\r\nConnection: close\r\n\r\n"
                    sock.getOutputStream().write(resp.toByteArray())
                    sock.getOutputStream().flush()
                }
                ss.accept().use { sock ->
                    drainHttpRequest(sock)
                    val sdp = "v=0\r\no=- 1 1 IN IP4 127.0.0.1\r\ns=OK\r\nt=0 0\r\n"
                    val resp = "HTTP/1.1 201 Created\r\n" +
                        "Content-Type: application/sdp\r\n" +
                        "Location: /v2/whip/session1\r\n" +
                        "Content-Length: ${sdp.length}\r\nConnection: close\r\n\r\n$sdp"
                    sock.getOutputStream().write(resp.toByteArray())
                    sock.getOutputStream().flush()
                }
            }
        }.apply { start() }

        val ok = WhipSignalingClient.postOffer("http://127.0.0.1:$p1/whip", "v=0\r\n", bearerToken = "tok")
        t1.join(3_000)
        assertEquals(201, ok.statusCode)
        assertEquals("http://127.0.0.1:$p1/v2/whip/session1", ok.resourceUrl)

        // 2. Infinite same-origin redirect loop is aborted at MAX_REDIRECTS (3)
        val ss2 = ServerSocket(0)
        val p2 = ss2.localPort
        val t2 = Thread {
            ss2.use { ss ->
                repeat(WhipSignalingClient.MAX_REDIRECTS + 1) {
                    ss.accept().use { sock ->
                        drainHttpRequest(sock)
                        val resp = "HTTP/1.1 307 Temporary Redirect\r\n" +
                            "Location: /loop\r\n" +
                            "Content-Length: 0\r\nConnection: close\r\n\r\n"
                        sock.getOutputStream().write(resp.toByteArray())
                        sock.getOutputStream().flush()
                    }
                }
            }
        }.apply { start() }

        val loopEx = assertThrows(WhipSignalingException::class.java) {
            WhipSignalingClient.postOffer("http://127.0.0.1:$p2/loop", "v=0\r\n", bearerToken = "tok")
        }
        t2.join(3_000)
        assertTrue(loopEx.message.orEmpty().contains("max redirects"))

        // 3. Cross-origin redirect is blocked immediately
        val ss3 = ServerSocket(0)
        val p3 = ss3.localPort
        val t3 = Thread {
            ss3.use { ss ->
                ss.accept().use { sock ->
                    drainHttpRequest(sock)
                    val resp = "HTTP/1.1 302 Found\r\n" +
                        "Location: https://evil.example/steal\r\n" +
                        "Content-Length: 0\r\nConnection: close\r\n\r\n"
                    sock.getOutputStream().write(resp.toByteArray())
                    sock.getOutputStream().flush()
                }
            }
        }.apply { start() }

        val crossEx = assertThrows(WhipSignalingException::class.java) {
            WhipSignalingClient.postOffer("http://127.0.0.1:$p3/whip", "v=0\r\n", bearerToken = "tok")
        }
        t3.join(3_000)
        assertTrue(crossEx.message.orEmpty().contains("cross-origin"))
    }

    @Test
    fun secretPrefsCipherUsesRandomIvAndSelfHealsOnTampering() {
        val key = KeyGenerator.getInstance("AES").apply { init(256) }.generateKey()
        val plain = "super-secret-rtsp-pass-!@#"
        val enc1 = SecretPrefsCipher.encryptWithKey(plain, key)
        val enc2 = SecretPrefsCipher.encryptWithKey(plain, key)
        assertTrue(enc1.startsWith("enc:v1:"))
        // Fresh JCA-generated IV per encryption guarantees distinct ciphertexts
        assertNotEquals(enc1, enc2)
        assertEquals(plain, SecretPrefsCipher.decryptWithKey(enc1, key))
        assertEquals(plain, SecretPrefsCipher.decryptWithKey(enc2, key))

        // Legacy plaintext migrates transparently
        val legacy = SecretPrefsCipher.decryptWithKeyDetailed("legacy-plain", key)
        assertEquals("legacy-plain", legacy.value)
        assertFalse(legacy.corrupted)

        // Tampered GCM tag fails closed and marks corrupted = true for self-healing purge
        val tampered = enc1.dropLast(4) + "AAAA"
        val bad = SecretPrefsCipher.decryptWithKeyDetailed(tampered, key)
        assertEquals("", bad.value)
        assertTrue(bad.corrupted)
    }

    @Test
    fun streamConfigStoreSeedsInitialRandomCredentialsAndPurgesCorruptedCiphertext() {
        // Fresh install seeds random credentials automatically
        val freshPrefs = InMemorySharedPreferences()
        val freshCfg = StreamConfigStore.load(freshPrefs)
        assertEquals("awacast", freshCfg.rtspUsername)
        assertEquals(12, freshCfg.rtspPassword.length)
        assertFalse(freshCfg.controlBindLoopbackOnly)

        // Subsequent load preserves seeded credentials without regenerating
        val reloadCfg = StreamConfigStore.load(freshPrefs)
        assertEquals(freshCfg.rtspPassword, reloadCfg.rtspPassword)

        // Corrupted enc:v1: entry is safely purged without throwing
        val badPrefs = InMemorySharedPreferences().apply {
            edit()
                .putBoolean("security_initial_auth_seeded_v1", true)
                .putString("stream_rtsp_username", "awacast")
                .putString("stream_rtsp_password", "enc:v1:not-valid-ciphertext!!!")
                .apply()
        }
        val healedCfg = StreamConfigStore.load(badPrefs)
        assertEquals("", healedCfg.rtspPassword)
        assertFalse(badPrefs.contains("stream_rtsp_password"))
    }

    private fun drainHttpRequest(sock: java.net.Socket) {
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
    }

    private class InMemorySharedPreferences : SharedPreferences {
        private val map = linkedMapOf<String, Any?>()
        override fun getAll(): MutableMap<String, *> = map.toMutableMap()
        override fun getString(key: String?, defValue: String?): String? = (map[key] as? String) ?: defValue
        @Suppress("UNCHECKED_CAST")
        override fun getStringSet(key: String?, defValues: MutableSet<String>?): MutableSet<String>? =
            (map[key] as? MutableSet<String>) ?: defValues
        override fun getInt(key: String?, defValue: Int): Int = (map[key] as? Int) ?: defValue
        override fun getLong(key: String?, defValue: Long): Long = (map[key] as? Long) ?: defValue
        override fun getFloat(key: String?, defValue: Float): Float = (map[key] as? Float) ?: defValue
        override fun getBoolean(key: String?, defValue: Boolean): Boolean = (map[key] as? Boolean) ?: defValue
        override fun contains(key: String?): Boolean = map.containsKey(key)
        override fun registerOnSharedPreferenceChangeListener(listener: SharedPreferences.OnSharedPreferenceChangeListener?) = Unit
        override fun unregisterOnSharedPreferenceChangeListener(listener: SharedPreferences.OnSharedPreferenceChangeListener?) = Unit
        override fun edit(): SharedPreferences.Editor = object : SharedPreferences.Editor {
            private val pending = linkedMapOf<String, Any?>()
            private val removals = linkedSetOf<String>()
            private var clearAll = false
            override fun putString(key: String?, value: String?) = apply { if (key != null) pending[key] = value }
            override fun putStringSet(key: String?, values: MutableSet<String>?) = apply { if (key != null) pending[key] = values }
            override fun putInt(key: String?, value: Int) = apply { if (key != null) pending[key] = value }
            override fun putLong(key: String?, value: Long) = apply { if (key != null) pending[key] = value }
            override fun putFloat(key: String?, value: Float) = apply { if (key != null) pending[key] = value }
            override fun putBoolean(key: String?, value: Boolean) = apply { if (key != null) pending[key] = value }
            override fun remove(key: String?) = apply { if (key != null) removals += key }
            override fun clear() = apply { clearAll = true }
            override fun commit(): Boolean { apply(); return true }
            override fun apply() {
                if (clearAll) map.clear()
                removals.forEach { map.remove(it) }
                map.putAll(pending)
            }
        }
    }
}
