package com.gehihi.android.config

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class AgentConfigTest {

    @Test
    fun variantIdentity_matchesGehihiVoiceControlMobile() {
        assertEquals("android_bridge_gehihi_voice_control_mobile", VariantIdentity.NATIVE_LIB_NAME)
        assertEquals("gehihi_voice_control_mobile_config", VariantIdentity.PREFS_NAME)
        assertEquals("gehihi_voice_control_mobile_agent", VariantIdentity.NOTIFICATION_CHANNEL_ID)
        assertEquals("com.gehihivoicecontrolmobile.android.action", VariantIdentity.ACTION_PREFIX)
        assertEquals("gehihi-voice-control-mobile", VariantIdentity.CLIPBOARD_LABEL)
        assertEquals("Aoede", VariantIdentity.DEFAULT_VOICE)
    }

    @Test
    fun defaults_matchGehihiVariantSpecifics() {
        val config = AgentConfig.defaults()
        assertEquals("Aoede", config.voice)
        assertEquals("medium", config.mediaResolution)
        assertEquals("Aoede", config.toBridgeConfig().voice)
        assertEquals(
            listOf("Aoede", "Zephyr", "Puck", "Charon", "Kore", "Fenrir", "Leda", "Orus"),
            AgentConfig.SUPPORTED_VOICES
        )
    }

    @Test
    fun validate_acceptsSupportedVoicesAndRejectsUnknownVoice() {
        for (voice in AgentConfig.SUPPORTED_VOICES) {
            val cfg = AgentConfig(
                geminiApiKey = "k",
                voice = voice,
                enabledTools = EnabledToolsConfig(webSearch = false)
            )
            assertTrue("Expected voice '$voice' to be valid", cfg.validate().isEmpty())
        }

        val unknown = AgentConfig(
            geminiApiKey = "k",
            voice = "ja-jp-assistant-7",
            enabledTools = EnabledToolsConfig(webSearch = false)
        )
        assertTrue(unknown.validate().any { it.contains("Giọng nói không hợp lệ") })
    }

    @Test
    fun normalizedAndDifferentFromDefaults_behavesAsExpected() {
        val defaultWithKeys = AgentConfig.defaults().copy(
            geminiApiKey = "  gem  ",
            tavilyApiKey = "  tvly  ",
            thinkingLevel = "  MINIMAL  ",
            mediaResolution = "  MEDIUM  ",
            groundingProvider = "off"
        )
        assertFalse(defaultWithKeys.isDifferentFromDefaults(preserveApiKeys = true))
        assertTrue(defaultWithKeys.isDifferentFromDefaults(preserveApiKeys = false))

        val changedVoice = defaultWithKeys.copy(voice = "Puck")
        assertTrue(changedVoice.isDifferentFromDefaults(preserveApiKeys = true))
        assertEquals("Puck", changedVoice.normalized().voice)

        val allowOverlay = defaultWithKeys.copy(allowAiToSeeOverlay = true)
        assertTrue(allowOverlay.isDifferentFromDefaults(preserveApiKeys = true))
        assertTrue(allowOverlay.normalized().allowAiToSeeOverlay)
        assertTrue(allowOverlay.toString().contains("allowAiToSeeOverlay=true"))
        assertFalse(defaultWithKeys.allowAiToSeeOverlay)
    }
}
