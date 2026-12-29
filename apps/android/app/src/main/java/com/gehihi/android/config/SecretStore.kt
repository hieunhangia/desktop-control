package com.gehihi.android.config

import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import android.util.Log
import java.io.IOException
import java.nio.charset.StandardCharsets
import java.security.GeneralSecurityException
import java.security.KeyStore
import java.security.ProviderException
import java.util.Base64
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec

class SecretStorageException(message: String, cause: Throwable? = null) :
    IllegalStateException(message, cause)

interface SecretCipher {
    fun encrypt(plaintext: String): String
    fun decrypt(stored: String): String
}

object SecretStoreHelper {
    const val PREFIX_V1 = "enc:v1:"
    const val GCM_IV_LENGTH_BYTES = 12
    const val GCM_TAG_BITS = 128
    private const val TRANSFORMATION = "AES/GCM/NoPadding"

    fun defaultAlias(prefsName: String): String = "${prefsName}_secret_v1"

    fun encryptWithKey(plaintext: String, key: SecretKey): String {
        if (plaintext.isEmpty()) {
            return ""
        }
        val cipher = Cipher.getInstance(TRANSFORMATION)
        cipher.init(Cipher.ENCRYPT_MODE, key)
        val iv = cipher.iv
        require(iv != null && iv.size == GCM_IV_LENGTH_BYTES) {
            "Unexpected GCM IV length: ${iv?.size}"
        }
        val ciphertext = cipher.doFinal(plaintext.toByteArray(StandardCharsets.UTF_8))
        val payload = ByteArray(iv.size + ciphertext.size)
        System.arraycopy(iv, 0, payload, 0, iv.size)
        System.arraycopy(ciphertext, 0, payload, iv.size, ciphertext.size)
        return PREFIX_V1 + Base64.getEncoder().encodeToString(payload)
    }

    fun decryptWithKey(
        stored: String,
        key: SecretKey,
        onError: (Throwable) -> Unit = {}
    ): String {
        if (stored.isEmpty()) {
            return ""
        }
        if (!stored.startsWith(PREFIX_V1)) {
            return stored
        }
        val encoded = stored.substring(PREFIX_V1.length)
        return try {
            val bytes = Base64.getDecoder().decode(encoded)
            if (bytes.size <= GCM_IV_LENGTH_BYTES) {
                throw IllegalArgumentException("Encrypted secret payload is too short")
            }
            val iv = bytes.copyOfRange(0, GCM_IV_LENGTH_BYTES)
            val ciphertext = bytes.copyOfRange(GCM_IV_LENGTH_BYTES, bytes.size)
            val cipher = Cipher.getInstance(TRANSFORMATION)
            cipher.init(Cipher.DECRYPT_MODE, key, GCMParameterSpec(GCM_TAG_BITS, iv))
            String(cipher.doFinal(ciphertext), StandardCharsets.UTF_8)
        } catch (e: GeneralSecurityException) {
            onError(e)
            ""
        } catch (e: ProviderException) {
            onError(e)
            ""
        } catch (e: IllegalArgumentException) {
            onError(e)
            ""
        }
    }
}

class AndroidKeyStoreCipher(private val keyAlias: String) : SecretCipher {

    private val keyLock = Any()

    override fun encrypt(plaintext: String): String {
        if (plaintext.isEmpty()) {
            return ""
        }
        return try {
            SecretStoreHelper.encryptWithKey(plaintext, getOrCreateKey())
        } catch (e: GeneralSecurityException) {
            Log.e(TAG, "Failed to encrypt secret for alias '$keyAlias'", e)
            throw SecretStorageException("Không thể mã hóa khóa API an toàn trên thiết bị.", e)
        } catch (e: ProviderException) {
            Log.e(TAG, "Keystore provider error encrypting secret for alias '$keyAlias'", e)
            throw SecretStorageException("Không thể mã hóa khóa API an toàn trên thiết bị.", e)
        } catch (e: IOException) {
            Log.e(TAG, "Keystore I/O error encrypting secret for alias '$keyAlias'", e)
            throw SecretStorageException("Không thể mã hóa khóa API an toàn trên thiết bị.", e)
        }
    }

    override fun decrypt(stored: String): String {
        if (stored.isEmpty() || !stored.startsWith(SecretStoreHelper.PREFIX_V1)) {
            return stored
        }
        return try {
            SecretStoreHelper.decryptWithKey(stored, getOrCreateKey()) { err ->
                Log.w(TAG, "Failed to decrypt stored secret for alias '$keyAlias'", err)
            }
        } catch (e: GeneralSecurityException) {
            Log.w(TAG, "Failed to access keystore key for alias '$keyAlias'", e)
            ""
        } catch (e: ProviderException) {
            Log.w(TAG, "Keystore provider error accessing key for alias '$keyAlias'", e)
            ""
        } catch (e: IOException) {
            Log.w(TAG, "Keystore I/O error accessing key for alias '$keyAlias'", e)
            ""
        } catch (e: IllegalArgumentException) {
            Log.w(TAG, "Invalid stored secret metadata for alias '$keyAlias'", e)
            ""
        }
    }

    private fun getOrCreateKey(): SecretKey = synchronized(keyLock) {
        val keyStore = KeyStore.getInstance(ANDROID_KEYSTORE).apply { load(null) }
        val existing = keyStore.getKey(keyAlias, null) as? SecretKey
        if (existing != null) {
            return@synchronized existing
        }
        val generator = KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, ANDROID_KEYSTORE)
        val spec = KeyGenParameterSpec.Builder(
            keyAlias,
            KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT
        )
            .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
            .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
            .setKeySize(KEY_SIZE_BITS)
            .build()
        generator.init(spec)
        generator.generateKey()
    }

    companion object {
        private const val TAG = "AndroidKeyStoreCipher"
        private const val ANDROID_KEYSTORE = "AndroidKeyStore"
        private const val KEY_SIZE_BITS = 256
    }
}
