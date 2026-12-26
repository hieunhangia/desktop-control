package com.gehihi.android.config

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class AgentConfigTest {

    @Test
    fun variantIdentity_matchesGewibuVoiceDesktopControl() {
        assertEquals("android_bridge_gewibu_voice_desktop_control", VariantIdentity.NATIVE_LIB_NAME)
        assertEquals("gewibu_voice_desktop_control_config", VariantIdentity.PREFS_NAME)
        assertEquals("gewibu_voice_desktop_control_agent", VariantIdentity.NOTIFICATION_CHANNEL_ID)
        assertEquals("com.gewibuvoicedesktopcontrol.android.action", VariantIdentity.ACTION_PREFIX)
        assertEquals("gewibu-voice-desktop-control", VariantIdentity.CLIPBOARD_LABEL)
        assertEquals("ja-jp-assistant-7", VariantIdentity.DEFAULT_VOICE)
    }

    @Test
    fun defaults_matchDesktopEnvExample() {
        val config = AgentConfig.defaults()
        assertEquals("", config.geminiApiKey)
        assertEquals("ja-jp-assistant-7", config.voice)
        assertEquals("minimal", config.thinkingLevel)
        assertEquals("medium", config.mediaResolution)
        assertEquals("anime_cute", config.voiceFxPreset)
        assertEquals("anime_cute", config.secondarySummaryValue())
        assertEquals("", config.voicePitchSemitones)
        assertEquals("", config.voiceFormantBrightness)
        assertEquals("", config.voiceChestCutDb)
        assertEquals("", config.tavilyApiKey)
        assertEquals("https://api.tavily.com/search", config.tavilyApiUrl)
        assertEquals(50, config.maxToolCallsPerTurn)
        assertEquals("", config.vlmProfile)
        assertEquals("", config.vlmBaseUrl)
        assertEquals("", config.vlmModel)
        assertEquals("", config.vlmApiKey)
        assertEquals("", config.vlmTimeoutMs)
        assertFalse(config.hasAnyVlmConfig())
        assertFalse(config.isVlmConfigured())
        assertTrue(config.showTapIndicator)
        assertFalse(AgentConfig.THINKING_LEVELS.contains(""))
        assertEquals(listOf("minimal", "low", "medium", "high"), AgentConfig.THINKING_LEVELS)

        val tools = config.enabledTools
        assertTrue(tools.webSearch)
        assertTrue(tools.typeText)
        assertTrue(tools.clipboard)
        assertTrue(tools.wait)
        assertTrue(tools.clickScreen)
        assertTrue(tools.scrollScreen)
        assertTrue(tools.dragScreen)
        assertTrue(tools.systemControl)
        assertTrue(tools.deviceControl)
    }

    @Test
    fun validate_rejectsBlankGeminiApiKey() {
        val config = AgentConfig(geminiApiKey = "   ")
        assertFalse(config.validate().isEmpty())
    }

    @Test
    fun validate_acceptsMinimalValidConfig() {
        val config = AgentConfig(geminiApiKey = "test-key")
        assertTrue(config.validate().isEmpty())
    }

    @Test
    fun validate_rejectsBlankOrInvalidThinkingLevelAndMediaResolution() {
        assertFalse(AgentConfig(geminiApiKey = "k", thinkingLevel = "").validate().isEmpty())
        assertFalse(AgentConfig(geminiApiKey = "k", thinkingLevel = "ultra").validate().isEmpty())
        assertFalse(AgentConfig(geminiApiKey = "k", mediaResolution = "4k").validate().isEmpty())
        assertTrue(AgentConfig(geminiApiKey = "k", mediaResolution = "auto").validate().isEmpty())
    }

    @Test
    fun validate_rejectsInvalidVoiceFxValues() {
        assertFalse(AgentConfig(geminiApiKey = "k", voiceFxPreset = "chipmunk").validate().isEmpty())
        assertFalse(AgentConfig(geminiApiKey = "k", voicePitchSemitones = "20.0").validate().isEmpty())
        assertFalse(AgentConfig(geminiApiKey = "k", voicePitchSemitones = "NaN").validate().isEmpty())
        assertFalse(AgentConfig(geminiApiKey = "k", voiceFormantBrightness = "1.5").validate().isEmpty())
        assertFalse(AgentConfig(geminiApiKey = "k", voiceChestCutDb = "-13.0").validate().isEmpty())
        assertFalse(AgentConfig(geminiApiKey = "k", voiceChestCutDb = "7.0").validate().isEmpty())
    }

    @Test
    fun validate_rejectsInvalidTavilyUrlAndToolBudget() {
        assertFalse(AgentConfig(geminiApiKey = "k", tavilyApiUrl = "ftp://example.com").validate().isEmpty())
        assertFalse(AgentConfig(geminiApiKey = "k", tavilyApiUrl = "not-a-url").validate().isEmpty())
        assertFalse(AgentConfig(geminiApiKey = "k", maxToolCallsPerTurn = 0).validate().isEmpty())
        assertFalse(AgentConfig(geminiApiKey = "k", maxToolCallsPerTurn = 501).validate().isEmpty())
        assertTrue(AgentConfig(geminiApiKey = "k", maxToolCallsPerTurn = 1).validate().isEmpty())
        assertTrue(AgentConfig(geminiApiKey = "k", maxToolCallsPerTurn = 500).validate().isEmpty())
    }

    @Test
    fun validate_acceptsVlmDisabledAndValidProfiles() {
        val disabled = AgentConfig(geminiApiKey = "k")
        assertTrue(disabled.validate().isEmpty())
        assertNull(disabled.toVlmBridgeConfig())

        val offProfile = AgentConfig(geminiApiKey = "k", vlmProfile = "off")
        assertFalse(offProfile.hasAnyVlmConfig())
        assertFalse(offProfile.isVlmConfigured())
        assertTrue(offProfile.validate().isEmpty())
        assertNull(offProfile.toVlmBridgeConfig())

        val lfm3 = AgentConfig(
            geminiApiKey = "k",
            vlmProfile = "  LFM3-VL  ",
            vlmBaseUrl = "  http://192.168.1.10:8080/v1  ",
            vlmModel = "   ",
            vlmApiKey = "\t",
            vlmTimeoutMs = " "
        )
        assertTrue(lfm3.hasAnyVlmConfig())
        assertTrue(lfm3.isVlmConfigured())
        assertTrue(lfm3.validate().isEmpty())
        val lfm3Bridge = lfm3.toVlmBridgeConfig()!!
        assertEquals("lfm3-vl", lfm3Bridge.profile)
        assertEquals("http://192.168.1.10:8080/v1", lfm3Bridge.baseUrl)
        assertNull(lfm3Bridge.model)
        assertNull(lfm3Bridge.apiKey)
        assertNull(lfm3Bridge.timeoutMs)

        val holo = AgentConfig(
            geminiApiKey = "k",
            vlmProfile = "holo3.1",
            vlmBaseUrl = "https://vlm.example.com/v1",
            vlmModel = "  custom-holo  ",
            vlmApiKey = "  secret-vlm  ",
            vlmTimeoutMs = "2500"
        )
        assertTrue(holo.isVlmConfigured())
        assertTrue(holo.validate().isEmpty())
        val holoBridge = holo.toVlmBridgeConfig()!!
        assertEquals("holo3.1", holoBridge.profile)
        assertEquals("https://vlm.example.com/v1", holoBridge.baseUrl)
        assertEquals("custom-holo", holoBridge.model)
        assertEquals("secret-vlm", holoBridge.apiKey)
        assertEquals(2500uL, holoBridge.timeoutMs)
    }

    @Test
    fun validate_rejectsPartialOrInvalidVlmConfig() {
        val missingProfile = AgentConfig(
            geminiApiKey = "k",
            vlmBaseUrl = "http://127.0.0.1:8080/v1"
        )
        assertFalse(missingProfile.isVlmConfigured())
        assertTrue(missingProfile.validate().any { it.contains("lfm3-vl") && it.contains("holo3.1") })

        val badProfile = AgentConfig(
            geminiApiKey = "k",
            vlmProfile = "qwen",
            vlmBaseUrl = "http://127.0.0.1:8080/v1"
        )
        assertFalse(badProfile.isVlmConfigured())
        assertTrue(badProfile.validate().any { it.contains("lfm3-vl") && it.contains("holo3.1") })

        val missingUrl = AgentConfig(geminiApiKey = "k", vlmProfile = "lfm3-vl")
        assertFalse(missingUrl.isVlmConfigured())
        assertTrue(missingUrl.validate().any { it.contains("http://") })

        val badUrl = AgentConfig(
            geminiApiKey = "k",
            vlmProfile = "holo3.1",
            vlmBaseUrl = "not-a-url"
        )
        assertFalse(badUrl.isVlmConfigured())
        assertTrue(badUrl.validate().any { it.contains("http://") })

        for (badTimeout in listOf("0", "-1", "abc")) {
            val cfg = AgentConfig(
                geminiApiKey = "k",
                vlmProfile = "holo3.1",
                vlmBaseUrl = "http://127.0.0.1:8080/v1",
                vlmTimeoutMs = badTimeout
            )
            assertFalse(cfg.isVlmConfigured())
            assertTrue(cfg.validate().any { it.contains("Timeout") })
        }
    }

    @Test
    fun toBridgeConfig_emitsTypedDefaults() {
        val config = AgentConfig(
            geminiApiKey = "  my-secret  ",
            tavilyApiKey = "   "
        )

        val bridge = config.toBridgeConfig()
        assertEquals("my-secret", bridge.geminiApiKey)
        assertEquals("ja-jp-assistant-7", bridge.voice)
        assertEquals("minimal", bridge.thinkingLevel)
        assertEquals("medium", bridge.mediaResolution)
        assertEquals("https://api.tavily.com/search", bridge.tavilyApiUrl)
        assertEquals(50u, bridge.maxToolCallsPerTurn)
        assertNull(bridge.tavilyApiKey)
        assertNull(bridge.vlm)
        assertEquals("anime_cute", bridge.voiceFx.preset)
        assertNull(bridge.voiceFx.pitchSemitones)
        assertNull(bridge.voiceFx.formantBrightness)
        assertNull(bridge.voiceFx.chestCutDb)
        assertTrue(bridge.enabledTools.webSearch)
        assertTrue(bridge.enabledTools.deviceControl)
    }

    @Test
    fun toBridgeConfig_emitsFullOverrides() {
        val config = AgentConfig(
            geminiApiKey = "k",
            voice = "Puck",
            thinkingLevel = "HIGH",
            mediaResolution = "auto",
            voiceFxPreset = "anime_soft",
            voicePitchSemitones = "2.4",
            voiceFormantBrightness = "0.35",
            voiceChestCutDb = "-4.5",
            tavilyApiKey = "tvly-123",
            tavilyApiUrl = "https://tavily.local/search",
            maxToolCallsPerTurn = 120,
            enabledTools = EnabledToolsConfig(
                webSearch = false,
                deviceControl = false
            ),
            vlmProfile = "holo3.1",
            vlmBaseUrl = "http://127.0.0.1:8080/v1",
            vlmModel = "custom-model",
            vlmApiKey = "vlm-key",
            vlmTimeoutMs = "3000"
        )

        val bridge = config.toBridgeConfig()
        assertEquals("Puck", bridge.voice)
        assertEquals("high", bridge.thinkingLevel)
        assertEquals("auto", bridge.mediaResolution)
        assertEquals("tvly-123", bridge.tavilyApiKey)
        assertEquals("https://tavily.local/search", bridge.tavilyApiUrl)
        assertEquals(120u, bridge.maxToolCallsPerTurn)
        assertEquals("holo3.1", bridge.vlm?.profile)
        assertEquals("http://127.0.0.1:8080/v1", bridge.vlm?.baseUrl)
        assertEquals("custom-model", bridge.vlm?.model)
        assertEquals("vlm-key", bridge.vlm?.apiKey)
        assertEquals(3000uL, bridge.vlm?.timeoutMs)
        assertEquals("anime_soft", bridge.voiceFx.preset)
        assertEquals(2.4f, bridge.voiceFx.pitchSemitones!!, 1e-5f)
        assertEquals(0.35f, bridge.voiceFx.formantBrightness!!, 1e-5f)
        assertEquals(-4.5f, bridge.voiceFx.chestCutDb!!, 1e-5f)
        assertFalse(bridge.enabledTools.webSearch)
        assertFalse(bridge.enabledTools.deviceControl)
        assertTrue(bridge.enabledTools.typeText)
    }

    @Test
    fun toString_redactsNonBlankSecretsAndKeepsBlankEmpty() {
        val withSecrets = AgentConfig(
            geminiApiKey = "gem-secret-123",
            tavilyApiKey = "tvly-secret-456",
            vlmApiKey = "vlm-secret-789",
            voice = "ja-jp-assistant-7",
            vlmProfile = "holo3.1",
            vlmBaseUrl = "https://vlm.example.com/v1"
        )
        val rendered = withSecrets.toString()
        assertFalse(rendered.contains("gem-secret-123"))
        assertFalse(rendered.contains("tvly-secret-456"))
        assertFalse(rendered.contains("vlm-secret-789"))
        assertTrue(rendered.contains("geminiApiKey=[REDACTED]"))
        assertTrue(rendered.contains("tavilyApiKey=[REDACTED]"))
        assertTrue(rendered.contains("vlmApiKey=[REDACTED]"))
        assertTrue(rendered.contains("voice=ja-jp-assistant-7"))
        assertTrue(rendered.contains("vlmProfile=holo3.1"))
        assertTrue(rendered.contains("vlmBaseUrl=https://vlm.example.com/v1"))

        val blankSecrets = AgentConfig(
            geminiApiKey = "",
            tavilyApiKey = "   ",
            vlmApiKey = "\t"
        )
        val blankRendered = blankSecrets.toString()
        assertTrue(blankRendered.contains("geminiApiKey=, "))
        assertTrue(blankRendered.contains("tavilyApiKey=, "))
        assertTrue(blankRendered.contains("vlmApiKey=, "))
        assertFalse(blankRendered.contains("[REDACTED]"))
    }
}
