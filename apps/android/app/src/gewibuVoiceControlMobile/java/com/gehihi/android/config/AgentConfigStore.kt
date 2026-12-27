package com.gehihi.android.config

import android.content.Context
import android.content.SharedPreferences

class AgentConfigStore(context: Context) : BaseAgentConfigStore(context) {
    override fun buildConfig(core: CoreAgentConfigData, prefs: SharedPreferences): AgentConfig {
        val rawFxPreset = prefs.getString(KEY_VOICE_FX_PRESET, AgentConfig.DEFAULT_VOICE_FX_PRESET)
            ?.trim()
            ?.lowercase()
            .orEmpty()
        val voiceFxPreset = if (rawFxPreset in AgentConfig.VOICE_FX_PRESETS) {
            rawFxPreset
        } else {
            AgentConfig.DEFAULT_VOICE_FX_PRESET
        }
        return AgentConfig.fromCore(
            core = core,
            voiceFxPreset = voiceFxPreset,
            voicePitchSemitones = prefs.getString(KEY_VOICE_PITCH_SEMITONES, "") ?: "",
            voiceFormantBrightness = prefs.getString(KEY_VOICE_FORMANT_BRIGHTNESS, "") ?: "",
            voiceChestCutDb = prefs.getString(KEY_VOICE_CHEST_CUT_DB, "") ?: ""
        )
    }

    override fun saveExtra(editor: SharedPreferences.Editor, config: AgentConfig) {
        editor.putString(KEY_VOICE_FX_PRESET, config.voiceFxPreset.trim().lowercase())
        editor.putString(KEY_VOICE_PITCH_SEMITONES, config.voicePitchSemitones.trim())
        editor.putString(KEY_VOICE_FORMANT_BRIGHTNESS, config.voiceFormantBrightness.trim())
        editor.putString(KEY_VOICE_CHEST_CUT_DB, config.voiceChestCutDb.trim())
    }

    companion object {
        private const val KEY_VOICE_FX_PRESET = "voice_fx_preset"
        private const val KEY_VOICE_PITCH_SEMITONES = "voice_pitch_semitones"
        private const val KEY_VOICE_FORMANT_BRIGHTNESS = "voice_formant_brightness"
        private const val KEY_VOICE_CHEST_CUT_DB = "voice_chest_cut_db"
    }
}
