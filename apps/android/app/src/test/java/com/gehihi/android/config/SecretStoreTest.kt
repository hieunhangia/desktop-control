package com.gehihi.android.config

import java.security.ProviderException
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertSame
import org.junit.Assert.assertTrue
import org.junit.Test

class SecretStoreTest {

    private fun testKey(): SecretKey = KeyGenerator.getInstance("AES").apply {
        init(256)
    }.generateKey()

    @Test
    fun encryptAndDecrypt_emptyString_roundTripsAsEmpty() {
        val key = testKey()
        assertEquals("", SecretStoreHelper.encryptWithKey("", key))
        assertEquals("", SecretStoreHelper.decryptWithKey("", key))
    }

    @Test
    fun encryptAndDecrypt_secretString_usesPrefixAndHidesPlaintext() {
        val key = testKey()
        val secret = "sk-test-super-secret-value-12345"

        val stored = SecretStoreHelper.encryptWithKey(secret, key)
        assertTrue(stored.startsWith(SecretStoreHelper.PREFIX_V1))
        assertFalse(stored.contains(secret))

        val decrypted = SecretStoreHelper.decryptWithKey(stored, key)
        assertEquals(secret, decrypted)
    }

    @Test
    fun decrypt_plaintextLegacyValue_returnsAsIs() {
        val key = testKey()
        val legacy = "AIzaLegacyPlaintextKey"
        assertEquals(legacy, SecretStoreHelper.decryptWithKey(legacy, key))
    }

    @Test
    fun decrypt_corruptedOrTruncatedOrWrongKey_returnsEmptyWithoutThrowing() {
        val key = testKey()
        val otherKey = testKey()
        var errors = 0

        assertEquals(
            "",
            SecretStoreHelper.decryptWithKey("${SecretStoreHelper.PREFIX_V1}!!!", key) {
                errors += 1
            }
        )
        assertEquals(
            "",
            SecretStoreHelper.decryptWithKey("${SecretStoreHelper.PREFIX_V1}AAAA", key) {
                errors += 1
            }
        )
        val valid = SecretStoreHelper.encryptWithKey("top-secret", key)
        assertEquals(
            "",
            SecretStoreHelper.decryptWithKey(valid, otherKey) {
                errors += 1
            }
        )
        assertEquals(3, errors)
    }

    @Test
    fun decrypt_providerException_returnsEmptyWithoutThrowing() {
        val key = testKey()
        val valid = SecretStoreHelper.encryptWithKey("top-secret", key)
        val failingKey = object : SecretKey {
            override fun getAlgorithm(): String = "AES"
            override fun getFormat(): String = "RAW"
            override fun getEncoded(): ByteArray {
                throw ProviderException("KeyStore provider offline")
            }
        }
        var caught: Throwable? = null

        val result = SecretStoreHelper.decryptWithKey(valid, failingKey) { err ->
            caught = err
        }

        assertEquals("", result)
        assertTrue(caught is ProviderException)
    }

    @Test
    fun secretStorageException_preservesMessageAndCause() {
        val cause = ProviderException("keystore unavailable")
        val ex: Throwable = SecretStorageException("save failed", cause)
        assertTrue(ex is IllegalStateException)
        assertEquals("save failed", ex.message)
        assertSame(cause, ex.cause)
    }
}
