package com.gehihi.android.config

import com.gehihi.android.avatar.AvatarScalePreset
import com.gehihi.android.uniffi.AndroidSessionConfig
import com.gehihi.android.uniffi.AndroidVoiceFxConfig

data class AgentConfig(
    override val geminiApiKey: String = "",
    override val voice: String = DEFAULT_VOICE,
    override val thinkingLevel: String = CoreAgentConfig.DEFAULT_THINKING_LEVEL,
    override val mediaResolution: String = CoreAgentConfig.DEFAULT_MEDIA_RESOLUTION,
    val voiceFxPreset: String = DEFAULT_VOICE_FX_PRESET,
    val voicePitchSemitones: String = "",
    val voiceFormantBrightness: String = "",
    val voiceChestCutDb: String = "",
    val avatarModel: String = "",
    val avatarScalePreset: String = AvatarScalePreset.DEFAULT_KEY,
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
    fun normalized(): AgentConfig {
        val normCore = normalizedCoreData()
        val normPreset = voiceFxPreset.trim().lowercase()
        val fxOff = normPreset == "off"
        return fromCore(
            core = normCore,
            voiceFxPreset = normPreset,
            voicePitchSemitones = if (fxOff) "" else voicePitchSemitones.trim(),
            voiceFormantBrightness = if (fxOff) "" else voiceFormantBrightness.trim(),
            voiceChestCutDb = if (fxOff) "" else voiceChestCutDb.trim(),
            avatarModel = avatarModel.trim(),
            avatarScalePreset = avatarScalePreset.trim().lowercase()
        )
    }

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
        val normalizedFxPreset = voiceFxPreset.trim().lowercase()
        if (normalizedFxPreset !in VOICE_FX_PRESETS) {
            add("Preset Voice FX không hợp lệ (chọn: ${VOICE_FX_PRESETS.joinToString(", ")}).")
        }
        validateOptionalFloat(
            raw = voicePitchSemitones,
            label = "Pitch (semitones)",
            min = MIN_VOICE_PITCH_SEMITONES,
            max = MAX_VOICE_PITCH_SEMITONES,
            errors = this
        )
        validateOptionalFloat(
            raw = voiceFormantBrightness,
            label = "Formant brightness",
            min = MIN_VOICE_FORMANT_BRIGHTNESS,
            max = MAX_VOICE_FORMANT_BRIGHTNESS,
            errors = this
        )
        validateOptionalFloat(
            raw = voiceChestCutDb,
            label = "Chest cut (dB)",
            min = MIN_VOICE_CHEST_CUT_DB,
            max = MAX_VOICE_CHEST_CUT_DB,
            errors = this
        )
        if (!AvatarScalePreset.isValidKey(avatarScalePreset)) {
            add("Tỉ lệ avatar không hợp lệ (chọn: ${AvatarScalePreset.ALL_KEYS.joinToString(", ")}).")
        }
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

    override fun toString(): String = formatCoreToString(
        "voiceFxPreset=$voiceFxPreset, " +
            "voicePitchSemitones=$voicePitchSemitones, " +
            "voiceFormantBrightness=$voiceFormantBrightness, " +
            "voiceChestCutDb=$voiceChestCutDb, " +
            "avatarModel=$avatarModel, " +
            "avatarScalePreset=$avatarScalePreset"
    )

    companion object {
        const val DEFAULT_VOICE = VariantIdentity.DEFAULT_VOICE
        const val DEFAULT_VOICE_FX_PRESET = "anime_cute"

        const val MIN_VOICE_PITCH_SEMITONES = -12.0
        const val MAX_VOICE_PITCH_SEMITONES = 12.0
        const val MIN_VOICE_FORMANT_BRIGHTNESS = -1.0
        const val MAX_VOICE_FORMANT_BRIGHTNESS = 1.0
        const val MIN_VOICE_CHEST_CUT_DB = -12.0
        const val MAX_VOICE_CHEST_CUT_DB = 6.0

        val VOICE_FX_PRESETS = listOf("off", "anime_soft", "anime_cute", "anime_bright", "custom")

        fun defaults(): AgentConfig = AgentConfig()

        fun fromCore(
            core: CoreAgentConfigData,
            voiceFxPreset: String = DEFAULT_VOICE_FX_PRESET,
            voicePitchSemitones: String = "",
            voiceFormantBrightness: String = "",
            voiceChestCutDb: String = "",
            avatarModel: String = "",
            avatarScalePreset: String = AvatarScalePreset.DEFAULT_KEY
        ): AgentConfig = AgentConfig(
            geminiApiKey = core.geminiApiKey,
            voice = core.voice,
            thinkingLevel = core.thinkingLevel,
            mediaResolution = core.mediaResolution,
            voiceFxPreset = voiceFxPreset,
            voicePitchSemitones = voicePitchSemitones,
            voiceFormantBrightness = voiceFormantBrightness,
            voiceChestCutDb = voiceChestCutDb,
            avatarModel = avatarModel,
            avatarScalePreset = avatarScalePreset,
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
