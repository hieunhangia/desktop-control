package com.gehihi.android.ui

import android.view.View
import android.widget.ArrayAdapter
import com.gehihi.android.config.AgentConfig
import com.gehihi.android.config.CoreAgentConfigData
import com.gehihi.android.databinding.SectionSettingsVoiceFxBinding

class SettingsActivity : BaseSettingsActivity() {

    private lateinit var voiceFxBinding: SectionSettingsVoiceFxBinding

    override fun setupVariantSection() {
        voiceFxBinding = SectionSettingsVoiceFxBinding.inflate(
            layoutInflater,
            binding.containerVariantSettingsSection,
            true
        )
        binding.containerVariantSettingsSection.visibility = View.VISIBLE
    }

    override fun setupVariantDropdowns() {
        voiceFxBinding.inputVoiceFxPreset.setAdapter(
            ArrayAdapter(
                this,
                android.R.layout.simple_dropdown_item_1line,
                AgentConfig.VOICE_FX_PRESETS
            )
        )
        voiceFxBinding.inputVoiceFxPreset.setOnItemClickListener { _, _, _, _ ->
            updateVoiceFxOverridesVisibility(
                voiceFxBinding.inputVoiceFxPreset.text?.toString().orEmpty()
            )
        }
    }

    override fun bindVariantConfig(config: AgentConfig) {
        voiceFxBinding.inputVoiceFxPreset.setText(config.voiceFxPreset, false)
        voiceFxBinding.inputVoicePitch.setText(config.voicePitchSemitones)
        voiceFxBinding.inputVoiceFormant.setText(config.voiceFormantBrightness)
        voiceFxBinding.inputVoiceChestCut.setText(config.voiceChestCutDb)
        updateVoiceFxOverridesVisibility(config.voiceFxPreset)
    }

    override fun syncVariantConditionalSections() {
        updateVoiceFxOverridesVisibility(
            voiceFxBinding.inputVoiceFxPreset.text?.toString().orEmpty()
        )
    }

    override fun buildCandidateConfig(core: CoreAgentConfigData): AgentConfig {
        val voiceFxPreset = voiceFxBinding.inputVoiceFxPreset.text?.toString().orEmpty().trim()
            .ifEmpty { AgentConfig.DEFAULT_VOICE_FX_PRESET }
        return AgentConfig.fromCore(
            core = core,
            voiceFxPreset = voiceFxPreset,
            voicePitchSemitones = voiceFxBinding.inputVoicePitch.text?.toString().orEmpty(),
            voiceFormantBrightness = voiceFxBinding.inputVoiceFormant.text?.toString().orEmpty(),
            voiceChestCutDb = voiceFxBinding.inputVoiceChestCut.text?.toString().orEmpty()
        )
    }

    private fun updateVoiceFxOverridesVisibility(preset: String) {
        val normalized = preset.trim().lowercase()
        voiceFxBinding.containerVoiceFxOverrides.visibility =
            if (normalized == "off") View.GONE else View.VISIBLE
    }
}
