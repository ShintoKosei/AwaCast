package nl.awa.cast.stream

import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyPermanentlyInvalidatedException
import android.security.keystore.KeyProperties
import android.util.Log
import java.security.GeneralSecurityException
import java.security.InvalidKeyException
import java.security.KeyStore
import java.security.UnrecoverableKeyException
import java.util.Base64
import javax.crypto.AEADBadTagException
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec

/**
 * Encrypts sensitive stream credentials stored in SharedPreferences using an
 * AndroidKeyStore AES-256-GCM key without introducing third-party dependencies.
 *
 * - Always calls `cipher.init(Cipher.ENCRYPT_MODE, key)` without a custom IV so
 *   hardware-backed AndroidKeyStore (`RandomizedEncryptionRequired = true`) generates
 *   the 12-byte IV via `cipher.iv`.
 * - Self-heals on `AEADBadTagException` / `UnrecoverableKeyException` /
 *   `KeyPermanentlyInvalidatedException` by rotating the keystore alias and returning
 *   an empty credential (`corrupted = true`) so the caller can purge stale ciphertext.
 */
internal object SecretPrefsCipher {
    private const val TAG = "AWA-SecretPrefs"
    private const val KEYSTORE_PROVIDER = "AndroidKeyStore"
    private const val KEY_ALIAS = "awacast_stream_secrets_v1"
    private const val TRANSFORMATION = "AES/GCM/NoPadding"
    private const val PREFIX = "enc:v1:"
    private const val IV_LEN_BYTES = 12
    private const val TAG_LEN_BITS = 128

    internal data class DecryptResult(val value: String, val corrupted: Boolean = false)

    @Synchronized
    private fun resetKeystoreKey() {
        runCatching {
            val ks = KeyStore.getInstance(KEYSTORE_PROVIDER).apply { load(null) }
            if (ks.containsAlias(KEY_ALIAS)) {
                ks.deleteEntry(KEY_ALIAS)
            }
        }
    }

    @Synchronized
    private fun getOrCreateKey(): SecretKey? {
        return try {
            val ks = KeyStore.getInstance(KEYSTORE_PROVIDER).apply { load(null) }
            val existing = try {
                ks.getKey(KEY_ALIAS, null) as? SecretKey
            } catch (_: UnrecoverableKeyException) {
                resetKeystoreKey()
                null
            }
            existing ?: generateKeystoreKey()
        } catch (_: Throwable) {
            null
        }
    }

    @Synchronized
    private fun generateKeystoreKey(): SecretKey {
        val gen = KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, KEYSTORE_PROVIDER)
        gen.init(
            KeyGenParameterSpec.Builder(
                KEY_ALIAS,
                KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT
            )
                .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
                .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
                .setKeySize(256)
                .setRandomizedEncryptionRequired(true)
                .build()
        )
        return gen.generateKey()
    }

    fun encrypt(plain: String): String {
        if (plain.isEmpty()) return ""
        val key = getOrCreateKey() ?: return plain
        return try {
            encryptWithKey(plain, key)
        } catch (e: Throwable) {
            if (isKeyInvalidationError(e)) {
                // Self-heal invalidated key alias once and retry with a freshly generated key.
                resetKeystoreKey()
                val rotated = getOrCreateKey() ?: return plain
                runCatching { encryptWithKey(plain, rotated) }.getOrElse { plain }
            } else {
                plain
            }
        }
    }

    fun decrypt(stored: String): String = decryptDetailed(stored).value

    fun decryptDetailed(stored: String): DecryptResult {
        if (stored.isEmpty()) return DecryptResult("")
        if (!stored.startsWith(PREFIX)) return DecryptResult(stored, corrupted = false)
        val key = getOrCreateKey() ?: return DecryptResult("", corrupted = true)
        val result = decryptWithKeyDetailed(stored, key)
        if (result.corrupted && result.keyInvalidated) {
            resetKeystoreKey()
        }
        return DecryptResult(result.value, result.corrupted)
    }

    internal data class DetailedKeyDecrypt(
        val value: String,
        val corrupted: Boolean,
        val keyInvalidated: Boolean = false,
    )

    internal fun encryptWithKey(plain: String, key: SecretKey): String {
        if (plain.isEmpty()) return ""
        val cipher = Cipher.getInstance(TRANSFORMATION)
        // Never pass a custom GCMParameterSpec in ENCRYPT_MODE; let KeyStore/JCA generate IV.
        cipher.init(Cipher.ENCRYPT_MODE, key)
        val iv = cipher.iv
        require(iv != null && iv.size == IV_LEN_BYTES) { "Unexpected GCM IV length" }
        val ct = cipher.doFinal(plain.toByteArray(Charsets.UTF_8))
        val packed = ByteArray(iv.size + ct.size)
        System.arraycopy(iv, 0, packed, 0, iv.size)
        System.arraycopy(ct, 0, packed, iv.size, ct.size)
        return PREFIX + Base64.getEncoder().encodeToString(packed)
    }

    internal fun decryptWithKey(stored: String, key: SecretKey): String =
        decryptWithKeyDetailed(stored, key).value

    internal fun decryptWithKeyDetailed(stored: String, key: SecretKey): DetailedKeyDecrypt {
        if (stored.isEmpty()) return DetailedKeyDecrypt("", corrupted = false)
        if (!stored.startsWith(PREFIX)) return DetailedKeyDecrypt(stored, corrupted = false)
        return try {
            val packed = Base64.getDecoder().decode(stored.removePrefix(PREFIX))
            if (packed.size <= IV_LEN_BYTES) {
                return DetailedKeyDecrypt("", corrupted = true)
            }
            val iv = packed.copyOfRange(0, IV_LEN_BYTES)
            val ct = packed.copyOfRange(IV_LEN_BYTES, packed.size)
            val cipher = Cipher.getInstance(TRANSFORMATION)
            cipher.init(Cipher.DECRYPT_MODE, key, GCMParameterSpec(TAG_LEN_BITS, iv))
            DetailedKeyDecrypt(String(cipher.doFinal(ct), Charsets.UTF_8), corrupted = false)
        } catch (e: AEADBadTagException) {
            logWarn("Stored credential failed GCM authentication; clearing value")
            DetailedKeyDecrypt("", corrupted = true, keyInvalidated = false)
        } catch (e: Throwable) {
            val invalidated = isKeyInvalidationError(e)
            if (e is GeneralSecurityException || e is IllegalArgumentException || invalidated) {
                logWarn("Failed to decrypt stored credential (invalidated=$invalidated); resetting")
                DetailedKeyDecrypt("", corrupted = true, keyInvalidated = invalidated)
            } else {
                logWarn("Unexpected credential decrypt failure; failing closed")
                DetailedKeyDecrypt("", corrupted = true, keyInvalidated = false)
            }
        }
    }

    private fun isKeyInvalidationError(t: Throwable): Boolean =
        t is UnrecoverableKeyException ||
            t is InvalidKeyException ||
            t is KeyPermanentlyInvalidatedException ||
            t.cause?.let {
                it is UnrecoverableKeyException ||
                    it is InvalidKeyException ||
                    it is KeyPermanentlyInvalidatedException
            } == true

    private fun logWarn(msg: String) {
        val _ignored = runCatching { Log.w(TAG, msg) }
    }
}
