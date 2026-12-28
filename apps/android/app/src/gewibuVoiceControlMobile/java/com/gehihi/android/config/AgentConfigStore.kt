package com.gehihi.android.config

import android.content.Context
import android.content.SharedPreferences
import androidx.core.content.edit
import com.gehihi.android.avatar.AvatarScalePreset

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
        val rawScalePreset = prefs.getString(KEY_AVATAR_SCALE_PRESET, AvatarScalePreset.DEFAULT_KEY)
        val avatarScalePreset = if (AvatarScalePreset.isValidKey(rawScalePreset)) {
            AvatarScalePreset.fromKey(rawScalePreset).key
        } else {
            AvatarScalePreset.DEFAULT_KEY
        }
        return AgentConfig.fromCore(
            core = core,
            voiceFxPreset = voiceFxPreset,
            voicePitchSemitones = prefs.getString(KEY_VOICE_PITCH_SEMITONES, "") ?: "",
            voiceFormantBrightness = prefs.getString(KEY_VOICE_FORMANT_BRIGHTNESS, "") ?: "",
            voiceChestCutDb = prefs.getString(KEY_VOICE_CHEST_CUT_DB, "") ?: "",
            avatarModel = prefs.getString(KEY_AVATAR_MODEL, "") ?: "",
            avatarScalePreset = avatarScalePreset
        )
    }

    override fun saveExtra(editor: SharedPreferences.Editor, config: AgentConfig) {
        editor.putString(KEY_VOICE_FX_PRESET, config.voiceFxPreset.trim().lowercase())
        editor.putString(KEY_VOICE_PITCH_SEMITONES, config.voicePitchSemitones.trim())
        editor.putString(KEY_VOICE_FORMANT_BRIGHTNESS, config.voiceFormantBrightness.trim())
        editor.putString(KEY_VOICE_CHEST_CUT_DB, config.voiceChestCutDb.trim())
        editor.putString(KEY_AVATAR_MODEL, config.avatarModel.trim())
        editor.putString(
            KEY_AVATAR_SCALE_PRESET,
            AvatarScalePreset.fromKey(config.avatarScalePreset).key
        )
    }

    fun saveAvatarScalePreset(presetKey: String) {
        val resolved = AvatarScalePreset.fromKey(presetKey).key
        prefs.edit {
            putString(KEY_AVATAR_SCALE_PRESET, resolved)
        }
    }

    companion object {
        private const val KEY_VOICE_FX_PRESET = "voice_fx_preset"
        private const val KEY_VOICE_PITCH_SEMITONES = "voice_pitch_semitones"
        private const val KEY_VOICE_FORMANT_BRIGHTNESS = "voice_formant_brightness"
        private const val KEY_VOICE_CHEST_CUT_DB = "voice_chest_cut_db"
        private const val KEY_AVATAR_MODEL = "avatar_model"
        private const val KEY_AVATAR_SCALE_PRESET = "avatar_scale_preset"
    }
}
