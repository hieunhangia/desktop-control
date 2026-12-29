package com.gehihi.android.config

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class PromptAgentConfigTest {

    @Test
    fun defaults_matchPromptSpec() {
        val config = PromptAgentConfig.defaults()
        assertEquals(LlmProviderSpec.PROVIDER_GOOGLE, config.workerProvider)
        assertEquals("gemini-2.5-flash", config.workerModel)
        assertEquals("", config.workerBaseUrl)
        assertEquals("", config.workerApiKey)
        assertTrue(config.enableReflection)
        assertEquals("", config.reflectionProvider)
        assertEquals("", config.groundingProvider)
        assertEquals("", config.tavilyApiKey)
        assertEquals(20, config.maxSteps)
        assertEquals(8, config.maxTrajectoryImages)
        assertEquals(50, config.maxToolCallsPerTurn)
        assertEquals("", config.toolTimeoutMs)
        assertFalse(config.enabledTools.webSearch)
        assertTrue(config.enabledTools.clickScreen)
        assertTrue(config.showTapIndicator)
        assertFalse(config.allowAiToSeeOverlay)
    }

    @Test
    fun reflectionEnabledWithoutProvider_isValidAndEmitsNullOverride() {
        val config = PromptAgentConfig(
            workerApiKey = "worker-key",
            enableReflection = true,
            reflectionProvider = ""
        )
        assertTrue(config.validate().isEmpty())
        val bridge = config.toBridgeConfig()
        assertTrue(bridge.enableReflection)
        assertNull(bridge.reflection)
        assertNull(bridge.grounding)
        assertEquals("google-ai-studio", bridge.worker.provider)
        assertNull(bridge.worker.baseUrl)
        assertEquals("gemini-2.5-flash", bridge.worker.model)
        assertEquals("worker-key", bridge.worker.apiKey)
    }

    @Test
    fun workerGoogleWithCustomBaseUrl_isRejected() {
        val config = PromptAgentConfig(
            workerProvider = LlmProviderSpec.PROVIDER_GOOGLE,
            workerBaseUrl = "https://custom.example.com",
            workerModel = "gemini-2.5-flash",
            workerApiKey = "worker-key"
        )
        assertTrue(config.validate().any { it.contains("Google AI Studio") })
        assertNull(config.toBridgeConfig().worker.baseUrl)
    }

    @Test
    fun webSearchValidation_allowsEmptyKeyWhenDisabledAndRejectsWhenEnabled() {
        val disabled = PromptAgentConfig(
            workerApiKey = "worker-key",
            tavilyApiKey = "",
            enabledTools = EnabledToolsConfig(webSearch = false)
        )
        assertTrue(disabled.validate().isEmpty())

        val enabled = PromptAgentConfig(
            workerApiKey = "worker-key",
            tavilyApiKey = "   ",
            enabledTools = EnabledToolsConfig(webSearch = true)
        )
        assertTrue(enabled.validate().any { it.contains("Tavily") })
    }

    @Test
    fun validate_checksLimitsAndTimeouts() {
        val base = PromptAgentConfig(workerApiKey = "k")
        assertFalse(base.copy(maxSteps = 0).validate().isEmpty())
        assertFalse(base.copy(maxSteps = 201).validate().isEmpty())
        assertTrue(base.copy(maxSteps = 1).validate().isEmpty())
        assertTrue(base.copy(maxSteps = 200).validate().isEmpty())

        assertFalse(base.copy(maxTrajectoryImages = 0).validate().isEmpty())
        assertFalse(base.copy(maxTrajectoryImages = 33).validate().isEmpty())
        assertTrue(base.copy(maxTrajectoryImages = 1).validate().isEmpty())
        assertTrue(base.copy(maxTrajectoryImages = 32).validate().isEmpty())

        assertFalse(base.copy(maxToolCallsPerTurn = 0).validate().isEmpty())
        assertFalse(base.copy(maxToolCallsPerTurn = 501).validate().isEmpty())

        assertFalse(base.copy(toolTimeoutMs = "0").validate().isEmpty())
        assertFalse(base.copy(toolTimeoutMs = "-10").validate().isEmpty())
        assertFalse(base.copy(toolTimeoutMs = "abc").validate().isEmpty())
        assertTrue(base.copy(toolTimeoutMs = "5000").validate().isEmpty())
    }

    @Test
    fun toBridgeConfig_emitsFullOverrides() {
        val config = PromptAgentConfig(
            workerProvider = " OpenAI-Compatible ",
            workerBaseUrl = " http://127.0.0.1:8080/v1 ",
            workerModel = " gpt-4o-mini ",
            workerApiKey = " wk ",
            workerTimeoutMs = "4000",
            enableReflection = true,
            reflectionProvider = "gemini-platform-express",
            reflectionBaseUrl = "",
            reflectionModel = "gemini-2.5-flash",
            reflectionApiKey = " rk ",
            reflectionTimeoutMs = "3000",
            groundingProvider = "google-ai-studio",
            groundingModel = "gemini-2.5-flash",
            groundingApiKey = " gk ",
            groundingTimeoutMs = "2500",
            tavilyApiKey = " tvly ",
            maxSteps = 35,
            maxTrajectoryImages = 6,
            maxToolCallsPerTurn = 80,
            toolTimeoutMs = "9000",
            enabledTools = EnabledToolsConfig(webSearch = true)
        )

        assertTrue(config.validate().isEmpty())
        val bridge = config.toBridgeConfig()
        assertEquals("openai-compatible", bridge.worker.provider)
        assertEquals("http://127.0.0.1:8080/v1", bridge.worker.baseUrl)
        assertEquals("gpt-4o-mini", bridge.worker.model)
        assertEquals("wk", bridge.worker.apiKey)
        assertEquals(4000uL, bridge.worker.timeoutMs)

        assertEquals("gemini-platform-express", bridge.reflection?.provider)
        assertNull(bridge.reflection?.baseUrl)
        assertEquals("rk", bridge.reflection?.apiKey)
        assertEquals(3000uL, bridge.reflection?.timeoutMs)

        assertEquals("google-ai-studio", bridge.grounding?.provider)
        assertNull(bridge.grounding?.baseUrl)
        assertEquals("gk", bridge.grounding?.apiKey)
        assertEquals(2500uL, bridge.grounding?.timeoutMs)

        assertEquals("tvly", bridge.tavilyApiKey)
        assertEquals(35u, bridge.maxSteps)
        assertEquals(6u, bridge.maxTrajectoryImages)
        assertEquals(80u, bridge.maxToolCallsPerTurn)
        assertEquals(9000uL, bridge.toolTimeoutMs)
    }

    @Test
    fun normalized_clearsStaleFieldsWhenProvidersOffOrHardcoded() {
        val norm = PromptAgentConfig(
            workerProvider = "google-ai-studio",
            workerBaseUrl = "https://stale.example",
            reflectionProvider = "off",
            reflectionBaseUrl = "https://stale.example",
            reflectionModel = "m",
            reflectionApiKey = "k",
            reflectionTimeoutMs = "123",
            groundingProvider = "off",
            groundingBaseUrl = "https://stale.example",
            groundingModel = "m",
            groundingApiKey = "k",
            groundingTimeoutMs = "123"
        ).normalized()

        assertEquals("", norm.workerBaseUrl)
        assertEquals("", norm.reflectionProvider)
        assertEquals("", norm.reflectionBaseUrl)
        assertEquals("", norm.reflectionModel)
        assertEquals("", norm.reflectionApiKey)
        assertEquals("", norm.reflectionTimeoutMs)
        assertEquals("", norm.groundingProvider)
        assertEquals("", norm.groundingBaseUrl)
        assertEquals("", norm.groundingModel)
        assertEquals("", norm.groundingApiKey)
        assertEquals("", norm.groundingTimeoutMs)
    }

    @Test
    fun toString_redactsSecrets() {
        val rendered = PromptAgentConfig(
            workerApiKey = "worker-secret",
            reflectionApiKey = "reflection-secret",
            groundingApiKey = "grounding-secret",
            tavilyApiKey = "tavily-secret"
        ).toString()

        assertFalse(rendered.contains("worker-secret"))
        assertFalse(rendered.contains("reflection-secret"))
        assertFalse(rendered.contains("grounding-secret"))
        assertFalse(rendered.contains("tavily-secret"))
        assertTrue(rendered.contains("workerApiKey=[REDACTED]"))
        assertTrue(rendered.contains("reflectionApiKey=[REDACTED]"))
        assertTrue(rendered.contains("groundingApiKey=[REDACTED]"))
        assertTrue(rendered.contains("tavilyApiKey=[REDACTED]"))
    }

    @Test
    fun isDifferentFromDefaults_preserveApiKeys_keepsNormalizedDefaultsBehavior() {
        val onlyKeys = PromptAgentConfig.defaults().copy(
            workerApiKey = "wk",
            tavilyApiKey = "tvly"
        )
        assertFalse(onlyKeys.isDifferentFromDefaults(preserveApiKeys = true))
        assertTrue(onlyKeys.isDifferentFromDefaults(preserveApiKeys = false))

        val withOptionalOverrideKey = onlyKeys.copy(
            reflectionProvider = "",
            reflectionApiKey = "rk",
            groundingProvider = "",
            groundingApiKey = "gk"
        )
        // normalized() intentionally clears reflection/grounding keys when provider is blank.
        assertFalse(withOptionalOverrideKey.isDifferentFromDefaults(preserveApiKeys = true))

        val withNonDefaultStepCount = onlyKeys.copy(maxSteps = 42)
        assertTrue(withNonDefaultStepCount.isDifferentFromDefaults(preserveApiKeys = true))
    }
}
