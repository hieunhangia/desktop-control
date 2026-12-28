package com.gehihi.android.ui

import android.content.Context
import android.view.View
import androidx.core.widget.doAfterTextChanged
import com.gehihi.android.R
import com.gehihi.android.config.AgentConfig
import com.gehihi.android.config.CoreAgentConfigData
import com.gehihi.android.databinding.FieldSettingsVoiceBinding
import com.gehihi.android.databinding.SectionSettingsVoiceFxBinding

private fun buildVoiceFxOptions(context: Context): List<LabeledOption> = listOf(
    LabeledOption("off", context.getString(R.string.voice_fx_preset_off)),
    LabeledOption("anime_soft", context.getString(R.string.voice_fx_preset_anime_soft)),
    LabeledOption("anime_cute", context.getString(R.string.voice_fx_preset_anime_cute)),
    LabeledOption("anime_bright", context.getString(R.string.voice_fx_preset_anime_bright)),
    LabeledOption("custom", context.getString(R.string.voice_fx_preset_custom))
)

fun AgentConfig.secondarySummaryLabel(context: Context): String =
    LabeledOptions.labelFor(buildVoiceFxOptions(context), voiceFxPreset)

class SettingsActivity : BaseSettingsActivity() {

    private lateinit var voiceBinding: FieldSettingsVoiceBinding
    private lateinit var voiceFxBinding: SectionSettingsVoiceFxBinding
    private lateinit var voiceFxOptions: List<LabeledOption>

    override fun setupVoiceField() {
        voiceBinding = FieldSettingsVoiceBinding.inflate(
            layoutInflater,
            binding.containerVoiceField,
            true
        )
    }

    override fun setupVariantSection() {
        voiceFxBinding = SectionSettingsVoiceFxBinding.inflate(
            layoutInflater,
            binding.containerVariantSettingsSection,
            true
        )
        binding.containerVariantSettingsSection.visibility = View.VISIBLE
        voiceFxOptions = buildVoiceFxOptions(this)
    }

    override fun setupVariantDropdowns() {
        voiceFxBinding.inputVoiceFxPreset.bindLabeledOptions(voiceFxOptions)
    }

    override fun bindVoiceValue(voice: String) {
        voiceBinding.inputVoice.setText(voice)
    }

    override fun readVoiceValue(): String = voiceBinding.inputVoice.text?.toString().orEmpty()

    override fun bindVariantConfig(config: AgentConfig) {
        voiceFxBinding.inputVoiceFxPreset.setText(
            LabeledOptions.labelFor(voiceFxOptions, config.voiceFxPreset),
            false
        )
        voiceFxBinding.inputVoicePitch.setText(config.voicePitchSemitones)
        voiceFxBinding.inputVoiceFormant.setText(config.voiceFormantBrightness)
        voiceFxBinding.inputVoiceChestCut.setText(config.voiceChestCutDb)
        updateVoiceFxOverridesVisibility(config.voiceFxPreset)
    }

    override fun syncVariantConditionalSections() {
        updateVoiceFxOverridesVisibility(readVoiceFxPresetKey())
    }

    override fun registerVariantChangeListeners(onChanged: () -> Unit) {
        voiceBinding.inputVoice.doAfterTextChanged { onChanged() }
        voiceFxBinding.inputVoicePitch.doAfterTextChanged { onChanged() }
        voiceFxBinding.inputVoiceFormant.doAfterTextChanged { onChanged() }
        voiceFxBinding.inputVoiceChestCut.doAfterTextChanged { onChanged() }
        voiceFxBinding.inputVoiceFxPreset.setOnItemClickListener { _, _, _, _ ->
            updateVoiceFxOverridesVisibility(readVoiceFxPresetKey())
            onChanged()
        }
    }

    override fun buildCandidateConfig(core: CoreAgentConfigData): AgentConfig {
        val voiceFxPreset = readVoiceFxPresetKey()
        val fxOff = voiceFxPreset == "off"
        return AgentConfig.fromCore(
            core = core,
            voiceFxPreset = voiceFxPreset,
            voicePitchSemitones = if (fxOff) "" else voiceFxBinding.inputVoicePitch.text?.toString().orEmpty(),
            voiceFormantBrightness = if (fxOff) "" else voiceFxBinding.inputVoiceFormant.text?.toString().orEmpty(),
            voiceChestCutDb = if (fxOff) "" else voiceFxBinding.inputVoiceChestCut.text?.toString().orEmpty()
        )
    }

    private fun readVoiceFxPresetKey(): String = LabeledOptions.valueForLabel(
        voiceFxOptions,
        voiceFxBinding.inputVoiceFxPreset.text?.toString().orEmpty(),
        AgentConfig.DEFAULT_VOICE_FX_PRESET
    )

    private fun updateVoiceFxOverridesVisibility(presetKey: String) {
        val normalized = presetKey.trim().lowercase()
        voiceFxBinding.containerVoiceFxOverrides.visibility =
            if (normalized == "off") View.GONE else View.VISIBLE
    }
}
