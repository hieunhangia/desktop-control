package com.gehihiwibu.android.config

import com.gehihiwibu.android.uniffi.AndroidSessionConfig
import com.gehihiwibu.android.uniffi.AndroidToolsEnableConfig
import com.gehihiwibu.android.uniffi.AndroidVlmConfig
import com.gehihiwibu.android.uniffi.AndroidVoiceFxConfig
import java.net.URI

data class EnabledToolsConfig(
    val webSearch: Boolean = true,
    val typeText: Boolean = true,
    val clipboard: Boolean = true,
    val wait: Boolean = true,
    val clickScreen: Boolean = true,
    val scrollScreen: Boolean = true,
    val dragScreen: Boolean = true,
    val systemControl: Boolean = true,
    val deviceControl: Boolean = true
) {
    fun toBridgeConfig(): AndroidToolsEnableConfig = AndroidToolsEnableConfig(
        webSearch = webSearch,
        typeText = typeText,
        clipboard = clipboard,
        wait = wait,
        clickScreen = clickScreen,
        scrollScreen = scrollScreen,
        dragScreen = dragScreen,
        systemControl = systemControl,
        deviceControl = deviceControl
    )
}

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
    val vlmProfile: String = "",
    val vlmBaseUrl: String = "",
    val vlmModel: String = "",
    val vlmApiKey: String = "",
    val vlmTimeoutMs: String = "",
    val showTapIndicator: Boolean = true
) {
    fun hasAnyVlmConfig(): Boolean {
        val normalizedProfile = normalizedVlmProfile()
        return normalizedProfile.isNotEmpty() ||
            vlmBaseUrl.isNotBlank() ||
            vlmModel.isNotBlank() ||
            vlmApiKey.isNotBlank() ||
            vlmTimeoutMs.isNotBlank()
    }

    fun isVlmConfigured(): Boolean {
        if (!hasAnyVlmConfig()) return false
        val normalizedProfile = normalizedVlmProfile()
        if (normalizedProfile !in VLM_PROFILES) return false
        if (!isValidHttpUrl(vlmBaseUrl.trim())) return false
        val trimmedTimeout = vlmTimeoutMs.trim()
        if (trimmedTimeout.isNotEmpty()) {
            val ms = trimmedTimeout.toLongOrNull()
            if (ms == null || ms <= 0L) return false
        }
        return true
    }

    fun toVlmBridgeConfig(): AndroidVlmConfig? {
        if (!hasAnyVlmConfig()) return null
        return AndroidVlmConfig(
            profile = normalizedVlmProfile(),
            baseUrl = vlmBaseUrl.trim(),
            model = vlmModel.trim().takeIf { it.isNotEmpty() },
            apiKey = vlmApiKey.trim().takeIf { it.isNotEmpty() },
            timeoutMs = vlmTimeoutMs.trim().toLongOrNull()?.takeIf { it > 0L }?.toULong()
        )
    }

    private fun normalizedVlmProfile(): String {
        val normalized = vlmProfile.trim().lowercase()
        return if (normalized == VLM_PROFILE_OFF) "" else normalized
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
        if (hasAnyVlmConfig()) {
            val normalizedProfile = normalizedVlmProfile()
            if (normalizedProfile.isEmpty() || normalizedProfile !in VLM_PROFILES) {
                errors.add("Profile VLM API không hợp lệ (chọn: ${VLM_PROFILES.joinToString(", ")}).")
            }
            if (!isValidHttpUrl(vlmBaseUrl.trim())) {
                errors.add("VLM API Base URL phải bắt đầu bằng http:// hoặc https:// và hợp lệ.")
            }
            val trimmedTimeout = vlmTimeoutMs.trim()
            if (trimmedTimeout.isNotEmpty()) {
                val ms = trimmedTimeout.toLongOrNull()
                if (ms == null || ms <= 0L) {
                    errors.add("VLM API Timeout (ms) phải là số nguyên dương.")
                }
            }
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
        vlm = toVlmBridgeConfig()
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
            "vlmProfile=$vlmProfile, " +
            "vlmBaseUrl=$vlmBaseUrl, " +
            "vlmModel=$vlmModel, " +
            "vlmApiKey=${redactSecret(vlmApiKey)}, " +
            "vlmTimeoutMs=$vlmTimeoutMs, " +
            "showTapIndicator=$showTapIndicator" +
            ")"

    private fun redactSecret(value: String): String =
        if (value.isNotBlank()) "[REDACTED]" else ""

    companion object {
        const val DEFAULT_VOICE = "ja-jp-assistant-7"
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

        const val VLM_PROFILE_OFF = "off"
        val VLM_PROFILES = listOf("lfm3-vl", "holo3.1")
        val VLM_PROFILE_OPTIONS = listOf(VLM_PROFILE_OFF) + VLM_PROFILES

        fun defaults(): AgentConfig = AgentConfig()
    }
}
