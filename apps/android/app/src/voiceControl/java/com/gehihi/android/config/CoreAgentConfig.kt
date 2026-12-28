package com.gehihi.android.config

import com.gehihi.android.uniffi.AndroidGroundingConfig

interface CoreAgentConfig {
    val geminiApiKey: String
    val voice: String
    val thinkingLevel: String
    val mediaResolution: String
    val tavilyApiKey: String
    val maxToolCallsPerTurn: Int
    val enabledTools: EnabledToolsConfig
    val groundingProvider: String
    val groundingBaseUrl: String
    val groundingModel: String
    val groundingApiKey: String
    val groundingTimeoutMs: String
    val showTapIndicator: Boolean
    val allowAiToSeeOverlay: Boolean

    fun hasAnyGroundingConfig(): Boolean {
        val normalizedProvider = normalizeGroundingProvider(groundingProvider)
        return normalizedProvider.isNotEmpty() ||
            groundingBaseUrl.isNotBlank() ||
            groundingModel.isNotBlank() ||
            groundingApiKey.isNotBlank() ||
            groundingTimeoutMs.isNotBlank()
    }

    fun isGroundingConfigured(): Boolean {
        if (!hasAnyGroundingConfig()) return false
        val errors = mutableListOf<String>()
        validateGrounding(errors)
        return errors.isEmpty()
    }

    fun toGroundingBridgeConfig(): AndroidGroundingConfig? {
        if (!hasAnyGroundingConfig()) return null
        val provider = normalizeGroundingProvider(groundingProvider)
        return AndroidGroundingConfig(
            provider = provider,
            baseUrl = if (usesHardcodedGroundingBaseUrl(provider)) {
                null
            } else {
                groundingBaseUrl.trim().takeIf { it.isNotEmpty() }
            },
            model = groundingModel.trim(),
            apiKey = groundingApiKey.trim().takeIf { it.isNotEmpty() },
            timeoutMs = groundingTimeoutMs.trim().toLongOrNull()?.takeIf { it > 0L }?.toULong()
        )
    }

    fun validateCore(errors: MutableList<String>) {
        if (geminiApiKey.isBlank()) {
            errors.add("Gemini API Key không được để trống.")
        }
        if (voice.isBlank()) {
            errors.add("Giọng nói không được để trống.")
        }
        val normalizedThinking = thinkingLevel.trim().lowercase()
        if (normalizedThinking !in THINKING_LEVELS) {
            errors.add("Mức suy luận không hợp lệ (chọn: ${THINKING_LEVELS.joinToString(", ")}).")
        }
        val normalizedRes = mediaResolution.trim().lowercase()
        if (normalizedRes !in MEDIA_RESOLUTIONS) {
            errors.add("Độ phân giải media không hợp lệ (chọn: ${MEDIA_RESOLUTIONS.joinToString(", ")}).")
        }
        if (enabledTools.webSearch && tavilyApiKey.isBlank()) {
            errors.add("Cần nhập khóa API Tavily khi bật tìm kiếm web (hoặc tắt công cụ tìm kiếm web).")
        }
        if (maxToolCallsPerTurn !in MIN_MAX_TOOL_CALLS_PER_TURN..MAX_MAX_TOOL_CALLS_PER_TURN) {
            errors.add(
                "Giới hạn tool mỗi lượt phải nằm trong khoảng $MIN_MAX_TOOL_CALLS_PER_TURN..$MAX_MAX_TOOL_CALLS_PER_TURN."
            )
        }
        if (hasAnyGroundingConfig()) {
            validateGrounding(errors)
        }
    }

    fun formatCoreToString(extraAfterMediaResolution: String = ""): String =
        "AgentConfig(" +
            "geminiApiKey=${LlmProviderSpec.redactSecret(geminiApiKey)}, " +
            "voice=$voice, " +
            "thinkingLevel=$thinkingLevel, " +
            "mediaResolution=$mediaResolution" +
            (if (extraAfterMediaResolution.isNotEmpty()) ", $extraAfterMediaResolution" else "") +
            ", tavilyApiKey=${LlmProviderSpec.redactSecret(tavilyApiKey)}, " +
            "maxToolCallsPerTurn=$maxToolCallsPerTurn, " +
            "enabledTools=$enabledTools, " +
            "groundingProvider=$groundingProvider, " +
            "groundingBaseUrl=$groundingBaseUrl, " +
            "groundingModel=$groundingModel, " +
            "groundingApiKey=${LlmProviderSpec.redactSecret(groundingApiKey)}, " +
            "groundingTimeoutMs=$groundingTimeoutMs, " +
            "showTapIndicator=$showTapIndicator, " +
            "allowAiToSeeOverlay=$allowAiToSeeOverlay" +
            ")"

    private fun validateGrounding(errors: MutableList<String>) {
        LlmProviderSpec.validateLlmEndpoint(
            label = "LLM API tọa độ",
            provider = groundingProvider,
            baseUrl = groundingBaseUrl,
            model = groundingModel,
            apiKey = groundingApiKey,
            timeoutMs = groundingTimeoutMs,
            errors = errors
        )
    }

    companion object {
        const val DEFAULT_THINKING_LEVEL = "minimal"
        const val DEFAULT_MEDIA_RESOLUTION = "medium"
        const val DEFAULT_MAX_TOOL_CALLS_PER_TURN = 50
        const val MIN_MAX_TOOL_CALLS_PER_TURN = 1
        const val MAX_MAX_TOOL_CALLS_PER_TURN = 500

        val THINKING_LEVELS = listOf("minimal", "low", "medium", "high")
        val MEDIA_RESOLUTIONS = listOf("low", "medium", "high", "auto")

        const val GROUNDING_PROVIDER_OFF = LlmProviderSpec.PROVIDER_OFF
        const val GROUNDING_PROVIDER_OPENAI = LlmProviderSpec.PROVIDER_OPENAI
        const val GROUNDING_PROVIDER_GOOGLE = LlmProviderSpec.PROVIDER_GOOGLE
        const val GROUNDING_PROVIDER_GEMINI_PLATFORM_EXPRESS =
            LlmProviderSpec.PROVIDER_GEMINI_PLATFORM_EXPRESS
        val GROUNDING_PROVIDERS = LlmProviderSpec.PROVIDERS
        val GROUNDING_PROVIDER_OPTIONS = LlmProviderSpec.PROVIDER_OPTIONS

        internal fun usesHardcodedGroundingBaseUrl(provider: String): Boolean =
            LlmProviderSpec.usesHardcodedBaseUrl(provider)

        internal fun normalizeGroundingProvider(raw: String): String =
            LlmProviderSpec.normalizeProvider(raw)
    }
}

data class CoreAgentConfigData(
    override val geminiApiKey: String = "",
    override val voice: String = VariantIdentity.DEFAULT_VOICE,
    override val thinkingLevel: String = CoreAgentConfig.DEFAULT_THINKING_LEVEL,
    override val mediaResolution: String = CoreAgentConfig.DEFAULT_MEDIA_RESOLUTION,
    override val tavilyApiKey: String = "",
    override val maxToolCallsPerTurn: Int = CoreAgentConfig.DEFAULT_MAX_TOOL_CALLS_PER_TURN,
    override val enabledTools: EnabledToolsConfig = EnabledToolsConfig(),
    override val groundingProvider: String = "",
    override val groundingBaseUrl: String = "",
    override val groundingModel: String = "",
    override val groundingApiKey: String = "",
    override val groundingTimeoutMs: String = "",
    override val showTapIndicator: Boolean = true,
    override val allowAiToSeeOverlay: Boolean = false
) : CoreAgentConfig

fun CoreAgentConfig.normalizedCoreData(): CoreAgentConfigData {
    val normProvider = CoreAgentConfig.normalizeGroundingProvider(groundingProvider)
    return CoreAgentConfigData(
        geminiApiKey = geminiApiKey.trim(),
        voice = voice.trim(),
        thinkingLevel = thinkingLevel.trim().lowercase(),
        mediaResolution = mediaResolution.trim().lowercase(),
        tavilyApiKey = tavilyApiKey.trim(),
        maxToolCallsPerTurn = maxToolCallsPerTurn,
        enabledTools = enabledTools,
        groundingProvider = normProvider,
        groundingBaseUrl = if (normProvider == CoreAgentConfig.GROUNDING_PROVIDER_OPENAI) {
            groundingBaseUrl.trim()
        } else {
            ""
        },
        groundingModel = if (normProvider.isNotEmpty()) groundingModel.trim() else "",
        groundingApiKey = if (normProvider.isNotEmpty()) groundingApiKey.trim() else "",
        groundingTimeoutMs = if (normProvider.isNotEmpty()) groundingTimeoutMs.trim() else "",
        showTapIndicator = showTapIndicator,
        allowAiToSeeOverlay = allowAiToSeeOverlay
    )
}
