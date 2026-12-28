package com.gehihi.android.config

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class CoreAgentConfigTest {

    @Test
    fun defaults_matchCoreDefaults() {
        val config = AgentConfig.defaults()
        assertEquals("", config.geminiApiKey)
        assertEquals(VariantIdentity.DEFAULT_VOICE, config.voice)
        assertEquals(CoreAgentConfig.DEFAULT_THINKING_LEVEL, config.thinkingLevel)
        assertEquals(CoreAgentConfig.DEFAULT_MEDIA_RESOLUTION, config.mediaResolution)
        assertEquals("", config.tavilyApiKey)
        assertEquals(CoreAgentConfig.DEFAULT_MAX_TOOL_CALLS_PER_TURN, config.maxToolCallsPerTurn)
        assertEquals("", config.groundingProvider)
        assertEquals("", config.groundingBaseUrl)
        assertEquals("", config.groundingModel)
        assertEquals("", config.groundingApiKey)
        assertEquals("", config.groundingTimeoutMs)
        assertFalse(config.hasAnyGroundingConfig())
        assertFalse(config.isGroundingConfigured())
        assertNull(config.toBridgeConfig().grounding)
        assertTrue(config.showTapIndicator)
        assertFalse(config.allowAiToSeeOverlay)
        assertFalse(CoreAgentConfig.THINKING_LEVELS.contains(""))
        assertEquals(listOf("minimal", "low", "medium", "high"), CoreAgentConfig.THINKING_LEVELS)

        val tools = config.enabledTools
        assertTrue(tools.webSearch)
        assertTrue(tools.typeText)
        assertTrue(tools.clipboard)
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
        val config = AgentConfig(geminiApiKey = "test-key", tavilyApiKey = "tvly-key")
        assertTrue(config.validate().isEmpty())

        val webSearchOff = AgentConfig(
            geminiApiKey = "test-key",
            tavilyApiKey = "   ",
            enabledTools = EnabledToolsConfig(webSearch = false)
        )
        assertTrue(webSearchOff.validate().isEmpty())
    }

    @Test
    fun validate_requiresTavilyApiKeyWhenWebSearchEnabled() {
        val missingKey = AgentConfig(
            geminiApiKey = "k",
            tavilyApiKey = "",
            enabledTools = EnabledToolsConfig(webSearch = true)
        )
        assertTrue(missingKey.validate().any { it.contains("Tavily") })

        val blankKey = AgentConfig(
            geminiApiKey = "k",
            tavilyApiKey = "   ",
            enabledTools = EnabledToolsConfig(webSearch = true)
        )
        assertTrue(blankKey.validate().any { it.contains("Tavily") })

        val disabled = AgentConfig(
            geminiApiKey = "k",
            tavilyApiKey = "",
            enabledTools = EnabledToolsConfig(webSearch = false)
        )
        assertTrue(disabled.validate().isEmpty())
    }

    @Test
    fun validate_rejectsBlankOrInvalidThinkingLevelAndMediaResolution() {
        val noWeb = EnabledToolsConfig(webSearch = false)
        assertFalse(AgentConfig(geminiApiKey = "k", thinkingLevel = "", enabledTools = noWeb).validate().isEmpty())
        assertFalse(AgentConfig(geminiApiKey = "k", thinkingLevel = "ultra", enabledTools = noWeb).validate().isEmpty())
        assertFalse(AgentConfig(geminiApiKey = "k", mediaResolution = "4k", enabledTools = noWeb).validate().isEmpty())
        assertTrue(AgentConfig(geminiApiKey = "k", mediaResolution = "auto", enabledTools = noWeb).validate().isEmpty())
    }

    @Test
    fun validate_rejectsInvalidToolBudget() {
        val noWeb = EnabledToolsConfig(webSearch = false)
        assertFalse(AgentConfig(geminiApiKey = "k", maxToolCallsPerTurn = 0, enabledTools = noWeb).validate().isEmpty())
        assertFalse(AgentConfig(geminiApiKey = "k", maxToolCallsPerTurn = 501, enabledTools = noWeb).validate().isEmpty())
        assertTrue(AgentConfig(geminiApiKey = "k", maxToolCallsPerTurn = 1, enabledTools = noWeb).validate().isEmpty())
        assertTrue(AgentConfig(geminiApiKey = "k", maxToolCallsPerTurn = 500, enabledTools = noWeb).validate().isEmpty())
    }

    @Test
    fun validate_acceptsGroundingDisabledAndValidProviders() {
        val noWeb = EnabledToolsConfig(webSearch = false)
        val disabled = AgentConfig(geminiApiKey = "k", enabledTools = noWeb)
        assertTrue(disabled.validate().isEmpty())
        assertNull(disabled.toGroundingBridgeConfig())

        val offProvider = AgentConfig(geminiApiKey = "k", groundingProvider = "off", enabledTools = noWeb)
        assertFalse(offProvider.hasAnyGroundingConfig())
        assertFalse(offProvider.isGroundingConfigured())
        assertTrue(offProvider.validate().isEmpty())
        assertNull(offProvider.toGroundingBridgeConfig())

        val openaiNoKey = AgentConfig(
            geminiApiKey = "k",
            enabledTools = noWeb,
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
            enabledTools = noWeb,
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
            enabledTools = noWeb,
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
            enabledTools = noWeb,
            groundingProvider = "google-ai-studio",
            groundingBaseUrl = "https://generativelanguage.example.com",
            groundingModel = "gemini-2.5-flash",
            groundingApiKey = "google-key"
        )
        assertFalse(googleCustomUrl.isGroundingConfigured())
        assertTrue(googleCustomUrl.validate().any { it.contains("Google AI Studio") })
        assertNull(googleCustomUrl.toGroundingBridgeConfig()?.baseUrl)

        for (expressModel in listOf(
            "gemini-2.5-flash",
            "models/gemini-2.5-flash",
            "publishers/google/models/gemini-2.5-flash"
        )) {
            val express = AgentConfig(
                geminiApiKey = "k",
                enabledTools = noWeb,
                groundingProvider = "  Gemini-Platform-Express  ",
                groundingBaseUrl = "   ",
                groundingModel = "  $expressModel  ",
                groundingApiKey = "  express-key  ",
                groundingTimeoutMs = "3500"
            )
            assertTrue("Expected valid for '$expressModel'", express.isGroundingConfigured())
            assertTrue("Expected no errors for '$expressModel'", express.validate().isEmpty())
            val expressBridge = express.toGroundingBridgeConfig()!!
            assertEquals("gemini-platform-express", expressBridge.provider)
            assertNull(expressBridge.baseUrl)
            assertEquals(expressModel, expressBridge.model)
            assertEquals("express-key", expressBridge.apiKey)
            assertEquals(3500uL, expressBridge.timeoutMs)
        }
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
                cfg.validate().any {
                    it.contains("openai-compatible") &&
                        it.contains("google-ai-studio") &&
                        it.contains("gemini-platform-express")
                }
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
            groundingBaseUrl = "https://custom.example.com",
            groundingModel = "gemini-2.5-flash",
            groundingApiKey = "google-key"
        )
        assertFalse(badGoogleUrl.isGroundingConfigured())
        assertTrue(badGoogleUrl.validate().any { it.contains("Google AI Studio dùng địa chỉ máy chủ mặc định") })

        for (badExpressModel in listOf(
            "publishers/google/models/",
            "models/",
            "a/b",
            "m?x",
            "m#f",
            "m n"
        )) {
            val cfg = AgentConfig(
                geminiApiKey = "k",
                groundingProvider = "gemini-platform-express",
                groundingModel = badExpressModel,
                groundingApiKey = "express-key"
            )
            assertFalse(cfg.isGroundingConfigured())
            assertTrue(
                "Expected express model error for '$badExpressModel'",
                cfg.validate().any { it.contains("Model Gemini Platform (Express Mode)") }
            )
        }

        val missingExpressKey = AgentConfig(
            geminiApiKey = "main-gemini-key-must-not-be-reused",
            groundingProvider = "gemini-platform-express",
            groundingModel = "gemini-2.5-flash",
            groundingApiKey = "   "
        )
        assertFalse(missingExpressKey.isGroundingConfigured())
        assertTrue(missingExpressKey.validate().any { it.contains("Khóa Gemini Platform (Express Mode)") })

        val badExpressUrl = AgentConfig(
            geminiApiKey = "k",
            groundingProvider = "gemini-platform-express",
            groundingBaseUrl = "https://custom.example.com",
            groundingModel = "gemini-2.5-flash",
            groundingApiKey = "express-key"
        )
        assertFalse(badExpressUrl.isGroundingConfigured())
        assertTrue(badExpressUrl.validate().any { it.contains("Gemini Platform (Express Mode) dùng địa chỉ máy chủ mặc định") })
        assertNull(badExpressUrl.toGroundingBridgeConfig()?.baseUrl)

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
        assertEquals(VariantIdentity.DEFAULT_VOICE, bridge.voice)
        assertEquals(CoreAgentConfig.DEFAULT_THINKING_LEVEL, bridge.thinkingLevel)
        assertEquals(CoreAgentConfig.DEFAULT_MEDIA_RESOLUTION, bridge.mediaResolution)
        assertEquals(50u, bridge.maxToolCallsPerTurn)
        assertNull(bridge.tavilyApiKey)
        assertNull(bridge.grounding)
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
            tavilyApiKey = "tvly-123",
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
        assertEquals(120u, bridge.maxToolCallsPerTurn)
        assertEquals("openai-compatible", bridge.grounding?.provider)
        assertEquals("http://127.0.0.1:8080/v1", bridge.grounding?.baseUrl)
        assertEquals("gpt-4o-mini", bridge.grounding?.model)
        assertEquals("grounding-key", bridge.grounding?.apiKey)
        assertEquals(3000uL, bridge.grounding?.timeoutMs)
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
            voice = VariantIdentity.DEFAULT_VOICE,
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
        assertTrue(rendered.contains("voice=${VariantIdentity.DEFAULT_VOICE}"))
        assertTrue(rendered.contains("groundingProvider=google-ai-studio"))
        assertTrue(rendered.contains("groundingBaseUrl=https://generativelanguage.googleapis.com"))
        assertTrue(rendered.contains("groundingModel=gemini-2.5-flash"))
        assertTrue(rendered.contains("allowAiToSeeOverlay=false"))

        val allowOverlay = AgentConfig(allowAiToSeeOverlay = true)
        assertTrue(allowOverlay.toString().contains("allowAiToSeeOverlay=true"))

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

    @Test
    fun normalizedCoreData_trimsAndClearsUnusedGroundingFields() {
        val off = AgentConfig(
            geminiApiKey = "  gem  ",
            voice = "  Puck  ",
            thinkingLevel = "  HIGH  ",
            mediaResolution = "  AUTO  ",
            tavilyApiKey = "  tvly  ",
            groundingProvider = "  OFF  ",
            groundingBaseUrl = "  http://127.0.0.1:8080/v1  ",
            groundingModel = "  gpt-4o-mini  ",
            groundingApiKey = "  gk  ",
            groundingTimeoutMs = "  1234  ",
            allowAiToSeeOverlay = true
        ).normalizedCoreData()
        assertEquals("gem", off.geminiApiKey)
        assertEquals("Puck", off.voice)
        assertEquals("high", off.thinkingLevel)
        assertEquals("auto", off.mediaResolution)
        assertEquals("tvly", off.tavilyApiKey)
        assertEquals("", off.groundingProvider)
        assertEquals("", off.groundingBaseUrl)
        assertEquals("", off.groundingModel)
        assertEquals("", off.groundingApiKey)
        assertEquals("", off.groundingTimeoutMs)
        assertTrue(off.allowAiToSeeOverlay)

        val google = AgentConfig(
            geminiApiKey = "gem",
            groundingProvider = "  Google-AI-Studio  ",
            groundingBaseUrl = "  https://proxy.example.com  ",
            groundingModel = "  gemini-2.5-flash  ",
            groundingApiKey = "  gk  ",
            groundingTimeoutMs = "  5000  "
        ).normalizedCoreData()
        assertEquals("google-ai-studio", google.groundingProvider)
        assertEquals("", google.groundingBaseUrl)
        assertEquals("gemini-2.5-flash", google.groundingModel)
        assertEquals("gk", google.groundingApiKey)
        assertEquals("5000", google.groundingTimeoutMs)

        val express = AgentConfig(
            geminiApiKey = "gem",
            groundingProvider = "  Gemini-Platform-Express  ",
            groundingBaseUrl = "  https://proxy.example.com  ",
            groundingModel = "  gemini-2.5-flash  ",
            groundingApiKey = "  ek  ",
            groundingTimeoutMs = "  4000  "
        ).normalizedCoreData()
        assertEquals("gemini-platform-express", express.groundingProvider)
        assertEquals("", express.groundingBaseUrl)
        assertEquals("gemini-2.5-flash", express.groundingModel)
        assertEquals("ek", express.groundingApiKey)
        assertEquals("4000", express.groundingTimeoutMs)

        val openai = AgentConfig(
            geminiApiKey = "gem",
            groundingProvider = "  OpenAI-Compatible  ",
            groundingBaseUrl = "  http://127.0.0.1:8080/v1  ",
            groundingModel = "  gpt-4o-mini  ",
            groundingApiKey = "  gk  ",
            groundingTimeoutMs = "  5000  "
        ).normalizedCoreData()
        assertEquals("openai-compatible", openai.groundingProvider)
        assertEquals("http://127.0.0.1:8080/v1", openai.groundingBaseUrl)
        assertEquals("gpt-4o-mini", openai.groundingModel)
        assertEquals("gk", openai.groundingApiKey)
        assertEquals("5000", openai.groundingTimeoutMs)
    }
}
