package com.gehihi.android.config

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class AgentConfigTest {

    @Test
    fun variantIdentity_matchesGewibuVoiceControlMobile() {
        assertEquals("android_bridge_gewibu_voice_control_mobile", VariantIdentity.NATIVE_LIB_NAME)
        assertEquals("gewibu_voice_control_mobile_config", VariantIdentity.PREFS_NAME)
        assertEquals("gewibu_voice_control_mobile_agent", VariantIdentity.NOTIFICATION_CHANNEL_ID)
        assertEquals("com.gewibuvoicecontrolmobile.android.action", VariantIdentity.ACTION_PREFIX)
        assertEquals("gewibu-voice-control-mobile", VariantIdentity.CLIPBOARD_LABEL)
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
        assertEquals("", config.groundingProvider)
        assertEquals("", config.groundingBaseUrl)
        assertEquals("", config.groundingModel)
        assertEquals("", config.groundingApiKey)
        assertEquals("", config.groundingTimeoutMs)
        assertFalse(config.hasAnyGroundingConfig())
        assertFalse(config.isGroundingConfigured())
        assertNull(config.toBridgeConfig().grounding)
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
    fun validate_acceptsGroundingDisabledAndValidProviders() {
        val disabled = AgentConfig(geminiApiKey = "k")
        assertTrue(disabled.validate().isEmpty())
        assertNull(disabled.toGroundingBridgeConfig())

        val offProvider = AgentConfig(geminiApiKey = "k", groundingProvider = "off")
        assertFalse(offProvider.hasAnyGroundingConfig())
        assertFalse(offProvider.isGroundingConfigured())
        assertTrue(offProvider.validate().isEmpty())
        assertNull(offProvider.toGroundingBridgeConfig())

        val openaiNoKey = AgentConfig(
            geminiApiKey = "k",
            groundingProvider = "  OpenAI-Compatible  ",
            groundingBaseUrl = "  http://192.168.1.10:8080/v1  ",
            groundingModel = "  gpt-4o-mini  ",
            groundingApiKey = "\t",
            groundingTimeoutMs = " "
        )
        assertTrue(openaiNoKey.hasAnyGroundingConfig())
        assertTrue(openaiNoKey.isGroundingConfigured())
        assertTrue(openaiNoKey.validate().isEmpty())
        val openaiBridge = openaiNoKey.toGroundingBridgeConfig()!!
        assertEquals("openai-compatible", openaiBridge.provider)
        assertEquals("http://192.168.1.10:8080/v1", openaiBridge.baseUrl)
        assertEquals("gpt-4o-mini", openaiBridge.model)
        assertNull(openaiBridge.apiKey)
        assertNull(openaiBridge.timeoutMs)

        val openaiWithKeyAndTimeout = AgentConfig(
            geminiApiKey = "k",
            groundingProvider = "openai-compatible",
            groundingBaseUrl = "https://api.openai.com/v1",
            groundingModel = "gpt-4o-mini",
            groundingApiKey = "  sk-test  ",
            groundingTimeoutMs = "5000"
        )
        assertTrue(openaiWithKeyAndTimeout.isGroundingConfigured())
        assertTrue(openaiWithKeyAndTimeout.validate().isEmpty())
        val openaiFullBridge = openaiWithKeyAndTimeout.toGroundingBridgeConfig()!!
        assertEquals("sk-test", openaiFullBridge.apiKey)
        assertEquals(5000uL, openaiFullBridge.timeoutMs)

        val googleDefaultUrl = AgentConfig(
            geminiApiKey = "k",
            groundingProvider = "  Google-AI-Studio  ",
            groundingBaseUrl = "   ",
            groundingModel = "  models/gemini-2.5-flash  ",
            groundingApiKey = "  google-key  ",
            groundingTimeoutMs = "2500"
        )
        assertTrue(googleDefaultUrl.isGroundingConfigured())
        assertTrue(googleDefaultUrl.validate().isEmpty())
        val googleBridge = googleDefaultUrl.toGroundingBridgeConfig()!!
        assertEquals("google-ai-studio", googleBridge.provider)
        assertNull(googleBridge.baseUrl)
        assertEquals("models/gemini-2.5-flash", googleBridge.model)
        assertEquals("google-key", googleBridge.apiKey)
        assertEquals(2500uL, googleBridge.timeoutMs)

        val googleCustomUrl = AgentConfig(
            geminiApiKey = "k",
            groundingProvider = "google-ai-studio",
            groundingBaseUrl = "https://generativelanguage.example.com",
            groundingModel = "gemini-2.5-flash",
            groundingApiKey = "google-key"
        )
        assertTrue(googleCustomUrl.isGroundingConfigured())
        assertTrue(googleCustomUrl.validate().isEmpty())
        assertEquals("https://generativelanguage.example.com", googleCustomUrl.toGroundingBridgeConfig()?.baseUrl)
    }

    @Test
    fun validate_rejectsPartialOrInvalidGroundingConfig() {
        for (legacyProvider in listOf("lfm3-vl", "holo3.1", "qwen", "off", "")) {
            val cfg = AgentConfig(
                geminiApiKey = "k",
                groundingProvider = legacyProvider,
                groundingBaseUrl = "http://127.0.0.1:8080/v1",
                groundingModel = "gpt-4o-mini"
            )
            assertTrue(cfg.hasAnyGroundingConfig())
            assertFalse(cfg.isGroundingConfigured())
            assertTrue(
                "Expected provider error for '$legacyProvider'",
                cfg.validate().any { it.contains("openai-compatible") && it.contains("google-ai-studio") }
            )
        }

        val missingOpenAiUrl = AgentConfig(
            geminiApiKey = "k",
            groundingProvider = "openai-compatible",
            groundingModel = "gpt-4o-mini"
        )
        assertFalse(missingOpenAiUrl.isGroundingConfigured())
        assertTrue(missingOpenAiUrl.validate().any { it.contains("OpenAI-compatible Base URL") })

        val badOpenAiUrl = AgentConfig(
            geminiApiKey = "k",
            groundingProvider = "openai-compatible",
            groundingBaseUrl = "not-a-url",
            groundingModel = "gpt-4o-mini"
        )
        assertFalse(badOpenAiUrl.isGroundingConfigured())
        assertTrue(badOpenAiUrl.validate().any { it.contains("OpenAI-compatible Base URL") })

        val missingModel = AgentConfig(
            geminiApiKey = "k",
            groundingProvider = "openai-compatible",
            groundingBaseUrl = "http://127.0.0.1:8080/v1",
            groundingModel = "   "
        )
        assertFalse(missingModel.isGroundingConfigured())
        assertTrue(missingModel.validate().any { it.contains("Model LLM API tọa độ") })

        for (badGoogleModel in listOf("models/", "gemini?x", "gemini#y", "gemini 2.5", "models/a/b")) {
            val cfg = AgentConfig(
                geminiApiKey = "k",
                groundingProvider = "google-ai-studio",
                groundingModel = badGoogleModel,
                groundingApiKey = "google-key"
            )
            assertFalse(cfg.isGroundingConfigured())
            assertTrue(
                "Expected google model error for '$badGoogleModel'",
                cfg.validate().any { it.contains("Model Google AI Studio") }
            )
        }

        val missingGoogleKey = AgentConfig(
            geminiApiKey = "main-gemini-key-must-not-be-reused",
            groundingProvider = "google-ai-studio",
            groundingModel = "gemini-2.5-flash",
            groundingApiKey = "   "
        )
        assertFalse(missingGoogleKey.isGroundingConfigured())
        assertTrue(missingGoogleKey.validate().any { it.contains("Google AI Studio API Key") })

        val badGoogleUrl = AgentConfig(
            geminiApiKey = "k",
            groundingProvider = "google-ai-studio",
            groundingBaseUrl = "ftp://bad.example.com",
            groundingModel = "gemini-2.5-flash",
            groundingApiKey = "google-key"
        )
        assertFalse(badGoogleUrl.isGroundingConfigured())
        assertTrue(badGoogleUrl.validate().any { it.contains("Google AI Studio Base URL") })

        for (badTimeout in listOf("0", "-1", "abc")) {
            val cfg = AgentConfig(
                geminiApiKey = "k",
                groundingProvider = "openai-compatible",
                groundingBaseUrl = "http://127.0.0.1:8080/v1",
                groundingModel = "gpt-4o-mini",
                groundingTimeoutMs = badTimeout
            )
            assertFalse(cfg.isGroundingConfigured())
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
        assertNull(bridge.grounding)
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
            groundingProvider = "openai-compatible",
            groundingBaseUrl = "http://127.0.0.1:8080/v1",
            groundingModel = "gpt-4o-mini",
            groundingApiKey = "grounding-key",
            groundingTimeoutMs = "3000"
        )

        val bridge = config.toBridgeConfig()
        assertEquals("Puck", bridge.voice)
        assertEquals("high", bridge.thinkingLevel)
        assertEquals("auto", bridge.mediaResolution)
        assertEquals("tvly-123", bridge.tavilyApiKey)
        assertEquals("https://tavily.local/search", bridge.tavilyApiUrl)
        assertEquals(120u, bridge.maxToolCallsPerTurn)
        assertEquals("openai-compatible", bridge.grounding?.provider)
        assertEquals("http://127.0.0.1:8080/v1", bridge.grounding?.baseUrl)
        assertEquals("gpt-4o-mini", bridge.grounding?.model)
        assertEquals("grounding-key", bridge.grounding?.apiKey)
        assertEquals(3000uL, bridge.grounding?.timeoutMs)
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
            groundingApiKey = "grounding-secret-789",
            voice = "ja-jp-assistant-7",
            groundingProvider = "google-ai-studio",
            groundingBaseUrl = "https://generativelanguage.googleapis.com",
            groundingModel = "gemini-2.5-flash"
        )
        val rendered = withSecrets.toString()
        assertFalse(rendered.contains("gem-secret-123"))
        assertFalse(rendered.contains("tvly-secret-456"))
        assertFalse(rendered.contains("grounding-secret-789"))
        assertTrue(rendered.contains("geminiApiKey=[REDACTED]"))
        assertTrue(rendered.contains("tavilyApiKey=[REDACTED]"))
        assertTrue(rendered.contains("groundingApiKey=[REDACTED]"))
        assertTrue(rendered.contains("voice=ja-jp-assistant-7"))
        assertTrue(rendered.contains("groundingProvider=google-ai-studio"))
        assertTrue(rendered.contains("groundingBaseUrl=https://generativelanguage.googleapis.com"))
        assertTrue(rendered.contains("groundingModel=gemini-2.5-flash"))

        val blankSecrets = AgentConfig(
            geminiApiKey = "",
            tavilyApiKey = "   ",
            groundingApiKey = "\t"
        )
        val blankRendered = blankSecrets.toString()
        assertTrue(blankRendered.contains("geminiApiKey=, "))
        assertTrue(blankRendered.contains("tavilyApiKey=, "))
        assertTrue(blankRendered.contains("groundingApiKey=, "))
        assertFalse(blankRendered.contains("[REDACTED]"))
    }
}
