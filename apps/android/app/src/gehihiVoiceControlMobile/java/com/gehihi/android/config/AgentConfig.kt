package com.gehihi.android.config

import com.gehihi.android.uniffi.AndroidSessionConfig

data class AgentConfig(
    override val geminiApiKey: String = "",
    override val voice: String = DEFAULT_VOICE,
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
) : CoreAgentConfig {
    fun normalized(): AgentConfig = fromCore(normalizedCoreData())

    fun isDifferentFromDefaults(preserveApiKeys: Boolean = true): Boolean {
        val baseline = if (preserveApiKeys) {
            defaults().copy(
                geminiApiKey = geminiApiKey,
                tavilyApiKey = tavilyApiKey
            )
        } else {
            defaults()
        }
        return normalized() != baseline.normalized()
    }

    fun validate(): List<String> = buildList {
        validateCore(this)
        if (voice.isNotBlank() && voice.trim() !in SUPPORTED_VOICES) {
            add("Giọng nói không hợp lệ.")
        }
    }

    fun toBridgeConfig(): AndroidSessionConfig = AndroidSessionConfig(
        geminiApiKey = geminiApiKey.trim(),
        geminiWsUrl = null,
        voice = voice.trim(),
        thinkingLevel = thinkingLevel.trim().lowercase(),
        mediaResolution = mediaResolution.trim().lowercase(),
        maxToolCallsPerTurn = maxToolCallsPerTurn.toUInt(),
        enabledTools = enabledTools.toBridgeConfig(),
        enableSessionResumption = true,
        initialScreenActive = true,
        greetOnConnect = true,
        enableAudio = true,
        tavilyApiKey = tavilyApiKey.trim().takeIf { it.isNotEmpty() },
        grounding = toGroundingBridgeConfig()
    )

    override fun toString(): String = formatCoreToString()

    companion object {
        const val DEFAULT_VOICE = VariantIdentity.DEFAULT_VOICE
        val SUPPORTED_VOICES = listOf(
            "Aoede",
            "Zephyr",
            "Puck",
            "Charon",
            "Kore",
            "Fenrir",
            "Leda",
            "Orus"
        )

        fun defaults(): AgentConfig = AgentConfig()

        fun fromCore(core: CoreAgentConfigData): AgentConfig = AgentConfig(
            geminiApiKey = core.geminiApiKey,
            voice = core.voice,
            thinkingLevel = core.thinkingLevel,
            mediaResolution = core.mediaResolution,
            tavilyApiKey = core.tavilyApiKey,
            maxToolCallsPerTurn = core.maxToolCallsPerTurn,
            enabledTools = core.enabledTools,
            groundingProvider = core.groundingProvider,
            groundingBaseUrl = core.groundingBaseUrl,
            groundingModel = core.groundingModel,
            groundingApiKey = core.groundingApiKey,
            groundingTimeoutMs = core.groundingTimeoutMs,
            showTapIndicator = core.showTapIndicator,
            allowAiToSeeOverlay = core.allowAiToSeeOverlay
        )
    }
}
