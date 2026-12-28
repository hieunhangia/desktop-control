package com.gehihi.android.ui

import android.content.Context
import com.gehihi.android.R
import com.gehihi.android.config.AgentConfig
import com.gehihi.android.config.CoreAgentConfigData
import com.gehihi.android.databinding.FieldSettingsVoiceBinding

fun AgentConfig.secondarySummaryLabel(context: Context): String =
    SettingsDisplayLabels.mediaResolutionLabel(context, mediaResolution)

class SettingsActivity : BaseSettingsActivity() {

    private lateinit var voiceBinding: FieldSettingsVoiceBinding
    private lateinit var voiceOptions: List<LabeledOption>

    override fun setupVoiceField() {
        voiceBinding = FieldSettingsVoiceBinding.inflate(
            layoutInflater,
            binding.containerVoiceField,
            true
        )
        voiceOptions = listOf(
            LabeledOption("Aoede", getString(R.string.voice_option_aoede)),
            LabeledOption("Zephyr", getString(R.string.voice_option_zephyr)),
            LabeledOption("Puck", getString(R.string.voice_option_puck)),
            LabeledOption("Charon", getString(R.string.voice_option_charon)),
            LabeledOption("Kore", getString(R.string.voice_option_kore)),
            LabeledOption("Fenrir", getString(R.string.voice_option_fenrir)),
            LabeledOption("Leda", getString(R.string.voice_option_leda)),
            LabeledOption("Orus", getString(R.string.voice_option_orus))
        )
    }

    override fun setupVariantDropdowns() {
        voiceBinding.inputVoice.bindLabeledOptions(voiceOptions)
    }

    override fun bindVoiceValue(voice: String) {
        voiceBinding.inputVoice.setText(LabeledOptions.labelFor(voiceOptions, voice), false)
    }

    override fun readVoiceValue(): String = LabeledOptions.valueForLabel(
        voiceOptions,
        voiceBinding.inputVoice.text?.toString().orEmpty(),
        AgentConfig.DEFAULT_VOICE
    )

    override fun registerVariantChangeListeners(onChanged: () -> Unit) {
        voiceBinding.inputVoice.setOnItemClickListener { _, _, _, _ -> onChanged() }
    }

    override fun buildCandidateConfig(core: CoreAgentConfigData): AgentConfig =
        AgentConfig.fromCore(core)
}
