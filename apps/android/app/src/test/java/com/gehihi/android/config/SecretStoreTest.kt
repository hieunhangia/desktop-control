package com.gehihi.android.config

import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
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
}
