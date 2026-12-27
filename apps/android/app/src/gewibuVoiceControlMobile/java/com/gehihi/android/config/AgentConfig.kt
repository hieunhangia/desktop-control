package com.gehihi.android.config

import com.gehihi.android.uniffi.AndroidGroundingConfig
import com.gehihi.android.uniffi.AndroidSessionConfig
import com.gehihi.android.uniffi.AndroidVoiceFxConfig
import java.net.URI

data class AgentConfig(
    val geminiApiKey: String = "",
    val voice: String = DEFAULT_VOICE,
    val thinkingLevel: String = DEFAULT_THINKING_LEVEL,
    val mediaResolution: String = DEFAULT_MEDIA_RESOLUTION,
    val voiceFxPreset: String = DEFAULT_VOICE_FX_PRESET,
    val voicePitchSemitones: String = "",
    val voiceFormantBrightness: String = "",
    val voiceChestCutDb: String = "",
    val tavilyApiKey: String = "",
    val tavilyApiUrl: String = DEFAULT_TAVILY_API_URL,
    val maxToolCallsPerTurn: Int = DEFAULT_MAX_TOOL_CALLS_PER_TURN,
    val enabledTools: EnabledToolsConfig = EnabledToolsConfig(),
    val groundingProvider: String = "",
    val groundingBaseUrl: String = "",
    val groundingModel: String = "",
    val groundingApiKey: String = "",
    val groundingTimeoutMs: String = "",
    val showTapIndicator: Boolean = true
) {
    fun secondarySummaryValue(): String = voiceFxPreset

    fun hasAnyGroundingConfig(): Boolean {
        val normalizedProvider = normalizedGroundingProvider()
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
        return AndroidGroundingConfig(
            provider = normalizedGroundingProvider(),
            baseUrl = groundingBaseUrl.trim().takeIf { it.isNotEmpty() },
            model = groundingModel.trim(),
            apiKey = groundingApiKey.trim().takeIf { it.isNotEmpty() },
            timeoutMs = groundingTimeoutMs.trim().toLongOrNull()?.takeIf { it > 0L }?.toULong()
        )
    }

    private fun normalizedGroundingProvider(): String {
        val normalized = groundingProvider.trim().lowercase()
        return if (normalized == GROUNDING_PROVIDER_OFF) "" else normalized
    }

    private fun validateGrounding(errors: MutableList<String>) {
        val provider = normalizedGroundingProvider()
        if (provider !in GROUNDING_PROVIDERS) {
            errors.add("Nhà cung cấp LLM API tọa độ không hợp lệ (chọn: ${GROUNDING_PROVIDERS.joinToString(", ")}).")
        }
        val model = groundingModel.trim()
        if (model.isEmpty()) {
            errors.add("Model LLM API tọa độ không được để trống.")
        }
        val trimmedBaseUrl = groundingBaseUrl.trim()
        when (provider) {
            GROUNDING_PROVIDER_OPENAI -> {
                if (!isValidHttpUrl(trimmedBaseUrl)) {
                    errors.add("OpenAI-compatible Base URL phải bắt đầu bằng http:// hoặc https:// và hợp lệ.")
                }
            }
            GROUNDING_PROVIDER_GOOGLE -> {
                if (model.isNotEmpty()) {
                    val normalizedModel = model.removePrefix("models/")
                    if (normalizedModel.isEmpty() ||
                        normalizedModel.any { it.isWhitespace() || it == '?' || it == '#' || it == '/' }
                    ) {
                        errors.add("Model Google AI Studio không hợp lệ (không được chứa khoảng trắng, ?, #, /).")
                    }
                }
                if (groundingApiKey.trim().isEmpty()) {
                    errors.add("Google AI Studio API Key không được để trống.")
                }
                if (trimmedBaseUrl.isNotEmpty() && !isValidHttpUrl(trimmedBaseUrl)) {
                    errors.add("Google AI Studio Base URL phải bắt đầu bằng http:// hoặc https:// và hợp lệ.")
                }
            }
        }
        val trimmedTimeout = groundingTimeoutMs.trim()
        if (trimmedTimeout.isNotEmpty()) {
            val ms = trimmedTimeout.toLongOrNull()
            if (ms == null || ms <= 0L) {
                errors.add("Timeout LLM API tọa độ (ms) phải là số nguyên dương.")
            }
        }
    }

    fun validate(): List<String> {
        val errors = mutableListOf<String>()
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
        val normalizedFxPreset = voiceFxPreset.trim().lowercase()
        if (normalizedFxPreset !in VOICE_FX_PRESETS) {
            errors.add("Preset Voice FX không hợp lệ (chọn: ${VOICE_FX_PRESETS.joinToString(", ")}).")
        }
        validateOptionalFloat(
            raw = voicePitchSemitones,
            label = "Pitch (semitones)",
            min = MIN_VOICE_PITCH_SEMITONES,
            max = MAX_VOICE_PITCH_SEMITONES,
            errors = errors
        )
        validateOptionalFloat(
            raw = voiceFormantBrightness,
            label = "Formant brightness",
            min = MIN_VOICE_FORMANT_BRIGHTNESS,
            max = MAX_VOICE_FORMANT_BRIGHTNESS,
            errors = errors
        )
        validateOptionalFloat(
            raw = voiceChestCutDb,
            label = "Chest cut (dB)",
            min = MIN_VOICE_CHEST_CUT_DB,
            max = MAX_VOICE_CHEST_CUT_DB,
            errors = errors
        )
        val trimmedTavilyUrl = tavilyApiUrl.trim()
        if (!isValidHttpUrl(trimmedTavilyUrl)) {
            errors.add("Tavily API URL phải bắt đầu bằng http:// hoặc https:// và hợp lệ.")
        }
        if (maxToolCallsPerTurn !in MIN_MAX_TOOL_CALLS_PER_TURN..MAX_MAX_TOOL_CALLS_PER_TURN) {
            errors.add(
                "Giới hạn tool mỗi lượt phải nằm trong khoảng $MIN_MAX_TOOL_CALLS_PER_TURN..$MAX_MAX_TOOL_CALLS_PER_TURN."
            )
        }
        if (hasAnyGroundingConfig()) {
            validateGrounding(errors)
        }
        return errors
    }

    fun toBridgeConfig(): AndroidSessionConfig = AndroidSessionConfig(
        geminiApiKey = geminiApiKey.trim(),
        geminiWsUrl = null,
        voice = voice.trim(),
        thinkingLevel = thinkingLevel.trim().lowercase(),
        mediaResolution = mediaResolution.trim().lowercase(),
        voiceFx = AndroidVoiceFxConfig(
            preset = voiceFxPreset.trim().lowercase(),
            pitchSemitones = voicePitchSemitones.trim().toFloatOrNull()?.takeIf { it.isFinite() },
            formantBrightness = voiceFormantBrightness.trim().toFloatOrNull()?.takeIf { it.isFinite() },
            chestCutDb = voiceChestCutDb.trim().toFloatOrNull()?.takeIf { it.isFinite() }
        ),
        maxToolCallsPerTurn = maxToolCallsPerTurn.toUInt(),
        enabledTools = enabledTools.toBridgeConfig(),
        enableSessionResumption = true,
        initialScreenActive = true,
        greetOnConnect = true,
        enableAudio = true,
        tavilyApiKey = tavilyApiKey.trim().takeIf { it.isNotEmpty() },
        tavilyApiUrl = tavilyApiUrl.trim().ifEmpty { DEFAULT_TAVILY_API_URL },
        grounding = toGroundingBridgeConfig()
    )

    private fun validateOptionalFloat(
        raw: String,
        label: String,
        min: Double,
        max: Double,
        errors: MutableList<String>
    ) {
        val trimmed = raw.trim()
        if (trimmed.isEmpty()) return
        val value = trimmed.toDoubleOrNull()
        if (value == null || !value.isFinite() || value !in min..max) {
            errors.add("$label phải là số thực trong khoảng $min..$max.")
        }
    }

    private fun isValidHttpUrl(raw: String): Boolean {
        if (raw.isEmpty()) return false
        return try {
            val uri = URI(raw)
            val scheme = uri.scheme?.lowercase()
            (scheme == "http" || scheme == "https") && !uri.host.isNullOrBlank()
        } catch (_: Exception) {
            false
        }
    }

    override fun toString(): String =
        "AgentConfig(" +
            "geminiApiKey=${redactSecret(geminiApiKey)}, " +
            "voice=$voice, " +
            "thinkingLevel=$thinkingLevel, " +
            "mediaResolution=$mediaResolution, " +
            "voiceFxPreset=$voiceFxPreset, " +
            "voicePitchSemitones=$voicePitchSemitones, " +
            "voiceFormantBrightness=$voiceFormantBrightness, " +
            "voiceChestCutDb=$voiceChestCutDb, " +
            "tavilyApiKey=${redactSecret(tavilyApiKey)}, " +
            "tavilyApiUrl=$tavilyApiUrl, " +
            "maxToolCallsPerTurn=$maxToolCallsPerTurn, " +
            "enabledTools=$enabledTools, " +
            "groundingProvider=$groundingProvider, " +
            "groundingBaseUrl=$groundingBaseUrl, " +
            "groundingModel=$groundingModel, " +
            "groundingApiKey=${redactSecret(groundingApiKey)}, " +
            "groundingTimeoutMs=$groundingTimeoutMs, " +
            "showTapIndicator=$showTapIndicator" +
            ")"

    private fun redactSecret(value: String): String =
        if (value.isNotBlank()) "[REDACTED]" else ""

    companion object {
        const val DEFAULT_VOICE = VariantIdentity.DEFAULT_VOICE
        const val DEFAULT_THINKING_LEVEL = "minimal"
        const val DEFAULT_MEDIA_RESOLUTION = "medium"
        const val DEFAULT_VOICE_FX_PRESET = "anime_cute"
        const val DEFAULT_TAVILY_API_URL = "https://api.tavily.com/search"
        const val DEFAULT_MAX_TOOL_CALLS_PER_TURN = 50
        const val MIN_MAX_TOOL_CALLS_PER_TURN = 1
        const val MAX_MAX_TOOL_CALLS_PER_TURN = 500

        const val MIN_VOICE_PITCH_SEMITONES = -12.0
        const val MAX_VOICE_PITCH_SEMITONES = 12.0
        const val MIN_VOICE_FORMANT_BRIGHTNESS = -1.0
        const val MAX_VOICE_FORMANT_BRIGHTNESS = 1.0
        const val MIN_VOICE_CHEST_CUT_DB = -12.0
        const val MAX_VOICE_CHEST_CUT_DB = 6.0

        val THINKING_LEVELS = listOf("minimal", "low", "medium", "high")
        val MEDIA_RESOLUTIONS = listOf("low", "medium", "high", "auto")
        val VOICE_FX_PRESETS = listOf("off", "anime_soft", "anime_cute", "anime_bright", "custom")

        const val GROUNDING_PROVIDER_OFF = "off"
        const val GROUNDING_PROVIDER_OPENAI = "openai-compatible"
        const val GROUNDING_PROVIDER_GOOGLE = "google-ai-studio"
        val GROUNDING_PROVIDERS = listOf(GROUNDING_PROVIDER_OPENAI, GROUNDING_PROVIDER_GOOGLE)
        val GROUNDING_PROVIDER_OPTIONS = listOf(GROUNDING_PROVIDER_OFF) + GROUNDING_PROVIDERS

        fun defaults(): AgentConfig = AgentConfig()
    }
}
