package com.gehihiwibu.android.ui

import android.os.Bundle
import android.view.View
import android.widget.ArrayAdapter
import androidx.appcompat.app.AppCompatActivity
import androidx.core.content.ContextCompat
import com.gehihiwibu.android.R
import com.gehihiwibu.android.config.AgentConfig
import com.gehihiwibu.android.config.AgentConfigStore
import com.gehihiwibu.android.config.EnabledToolsConfig
import com.gehihiwibu.android.databinding.ActivitySettingsBinding
import com.gehihiwibu.android.service.AgentRuntimeHub
import com.google.android.material.dialog.MaterialAlertDialogBuilder
import java.util.Locale

class SettingsActivity : AppCompatActivity() {

    private lateinit var binding: ActivitySettingsBinding
    private lateinit var configStore: AgentConfigStore

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        binding = ActivitySettingsBinding.inflate(layoutInflater)
        setContentView(binding.root)

        configStore = AgentConfigStore(this)

        binding.toolbarSettings.setNavigationOnClickListener { finish() }

        setupDropdowns()
        loadConfigIntoForm(configStore.load())
        bindControls()
    }

    private fun setupDropdowns() {
        binding.inputThinkingLevel.setAdapter(
            ArrayAdapter(
                this,
                android.R.layout.simple_dropdown_item_1line,
                AgentConfig.THINKING_LEVELS
            )
        )
        binding.inputMediaResolution.setAdapter(
            ArrayAdapter(
                this,
                android.R.layout.simple_dropdown_item_1line,
                AgentConfig.MEDIA_RESOLUTIONS
            )
        )
        binding.inputVoiceFxPreset.setAdapter(
            ArrayAdapter(
                this,
                android.R.layout.simple_dropdown_item_1line,
                AgentConfig.VOICE_FX_PRESETS
            )
        )

        binding.inputVoiceFxPreset.setOnItemClickListener { _, _, _, _ ->
            updateVoiceFxOverridesVisibility(
                binding.inputVoiceFxPreset.text?.toString().orEmpty()
            )
        }

        binding.inputVlmProfile.setAdapter(
            ArrayAdapter(
                this,
                android.R.layout.simple_dropdown_item_1line,
                AgentConfig.VLM_PROFILE_OPTIONS
            )
        )
        binding.inputVlmProfile.setOnItemClickListener { _, _, _, _ ->
            updateVlmApiFieldsVisibility(
                binding.inputVlmProfile.text?.toString().orEmpty()
            )
        }
    }

    private fun loadConfigIntoForm(config: AgentConfig) {
        binding.inputGeminiApiKey.setText(config.geminiApiKey)
        binding.inputVoice.setText(config.voice)
        binding.inputThinkingLevel.setText(config.thinkingLevel, false)
        binding.inputMediaResolution.setText(config.mediaResolution, false)

        binding.inputVoiceFxPreset.setText(config.voiceFxPreset, false)
        binding.inputVoicePitch.setText(config.voicePitchSemitones)
        binding.inputVoiceFormant.setText(config.voiceFormantBrightness)
        binding.inputVoiceChestCut.setText(config.voiceChestCutDb)
        updateVoiceFxOverridesVisibility(config.voiceFxPreset)

        binding.inputTavilyApiKey.setText(config.tavilyApiKey)
        binding.inputTavilyApiUrl.setText(config.tavilyApiUrl)

        val vlmProfileSelection = config.vlmProfile.ifBlank { AgentConfig.VLM_PROFILE_OFF }
        binding.inputVlmProfile.setText(vlmProfileSelection, false)
        binding.inputVlmBaseUrl.setText(config.vlmBaseUrl)
        binding.inputVlmModel.setText(config.vlmModel)
        binding.inputVlmApiKey.setText(config.vlmApiKey)
        binding.inputVlmTimeoutMs.setText(config.vlmTimeoutMs)
        updateVlmApiFieldsVisibility(vlmProfileSelection)

        binding.inputMaxToolCallsPerTurn.setText(
            String.format(Locale.US, "%d", config.maxToolCallsPerTurn)
        )
        binding.switchToolWebSearch.isChecked = config.enabledTools.webSearch
        binding.switchToolTypeText.isChecked = config.enabledTools.typeText
        binding.switchToolClipboard.isChecked = config.enabledTools.clipboard
        binding.switchToolWait.isChecked = config.enabledTools.wait
        binding.switchToolClickScreen.isChecked = config.enabledTools.clickScreen
        binding.switchToolScrollScreen.isChecked = config.enabledTools.scrollScreen
        binding.switchToolDragScreen.isChecked = config.enabledTools.dragScreen
        binding.switchToolSystemControl.isChecked = config.enabledTools.systemControl
        binding.switchToolDeviceControl.isChecked = config.enabledTools.deviceControl
        binding.switchShowTapIndicator.isChecked = config.showTapIndicator
    }

    private fun updateVoiceFxOverridesVisibility(preset: String) {
        val normalized = preset.trim().lowercase()
        binding.containerVoiceFxOverrides.visibility =
            if (normalized == "off") View.GONE else View.VISIBLE
    }

    private fun updateVlmApiFieldsVisibility(profile: String) {
        val normalized = profile.trim().lowercase()
        binding.containerVlmApiFields.visibility =
            if (normalized.isEmpty() || normalized == AgentConfig.VLM_PROFILE_OFF) {
                View.GONE
            } else {
                View.VISIBLE
            }
    }

    private fun bindControls() {
        binding.btnSaveSettings.setOnClickListener {
            saveSettings()
        }

        binding.btnResetDefaults.setOnClickListener {
            MaterialAlertDialogBuilder(this)
                .setTitle(R.string.dialog_reset_defaults_title)
                .setMessage(R.string.dialog_reset_defaults_message)
                .setNegativeButton(R.string.btn_cancel, null)
                .setPositiveButton(R.string.btn_reset_confirm) { _, _ ->
                    val defaults = configStore.resetToDefaults(preserveApiKeys = true)
                    loadConfigIntoForm(defaults)
                    showFeedback(getString(R.string.msg_defaults_restored), isError = false)
                }
                .show()
        }
    }

    private fun saveSettings() {
        val rawMaxToolCalls = binding.inputMaxToolCallsPerTurn.text?.toString()?.trim().orEmpty()
        val parsedMaxToolCalls = rawMaxToolCalls.toIntOrNull()
        if (parsedMaxToolCalls == null) {
            showFeedback(
                getString(
                    R.string.err_invalid_max_tool_calls,
                    AgentConfig.MIN_MAX_TOOL_CALLS_PER_TURN,
                    AgentConfig.MAX_MAX_TOOL_CALLS_PER_TURN
                ),
                isError = true
            )
            return
        }

        val voice = binding.inputVoice.text?.toString().orEmpty().trim()
            .ifEmpty { AgentConfig.DEFAULT_VOICE }
        val thinkingLevel = binding.inputThinkingLevel.text?.toString().orEmpty().trim()
            .ifEmpty { AgentConfig.DEFAULT_THINKING_LEVEL }
        val mediaResolution = binding.inputMediaResolution.text?.toString().orEmpty().trim()
            .ifEmpty { AgentConfig.DEFAULT_MEDIA_RESOLUTION }
        val voiceFxPreset = binding.inputVoiceFxPreset.text?.toString().orEmpty().trim()
            .ifEmpty { AgentConfig.DEFAULT_VOICE_FX_PRESET }
        val tavilyApiUrl = binding.inputTavilyApiUrl.text?.toString().orEmpty().trim()
            .ifEmpty { AgentConfig.DEFAULT_TAVILY_API_URL }

        val rawVlmProfile = binding.inputVlmProfile.text?.toString().orEmpty().trim().lowercase()
        val vlmEnabled = rawVlmProfile.isNotEmpty() && rawVlmProfile != AgentConfig.VLM_PROFILE_OFF
        val vlmProfile = if (vlmEnabled) rawVlmProfile else ""
        val vlmBaseUrl = if (vlmEnabled) binding.inputVlmBaseUrl.text?.toString().orEmpty().trim() else ""
        val vlmModel = if (vlmEnabled) binding.inputVlmModel.text?.toString().orEmpty().trim() else ""
        val vlmApiKey = if (vlmEnabled) binding.inputVlmApiKey.text?.toString().orEmpty().trim() else ""
        val vlmTimeoutMs = if (vlmEnabled) binding.inputVlmTimeoutMs.text?.toString().orEmpty().trim() else ""

        val candidate = AgentConfig(
            geminiApiKey = binding.inputGeminiApiKey.text?.toString().orEmpty(),
            voice = voice,
            thinkingLevel = thinkingLevel,
            mediaResolution = mediaResolution,
            voiceFxPreset = voiceFxPreset,
            voicePitchSemitones = binding.inputVoicePitch.text?.toString().orEmpty(),
            voiceFormantBrightness = binding.inputVoiceFormant.text?.toString().orEmpty(),
            voiceChestCutDb = binding.inputVoiceChestCut.text?.toString().orEmpty(),
            tavilyApiKey = binding.inputTavilyApiKey.text?.toString().orEmpty(),
            tavilyApiUrl = tavilyApiUrl,
            maxToolCallsPerTurn = parsedMaxToolCalls,
            enabledTools = EnabledToolsConfig(
                webSearch = binding.switchToolWebSearch.isChecked,
                typeText = binding.switchToolTypeText.isChecked,
                clipboard = binding.switchToolClipboard.isChecked,
                wait = binding.switchToolWait.isChecked,
                clickScreen = binding.switchToolClickScreen.isChecked,
                scrollScreen = binding.switchToolScrollScreen.isChecked,
                dragScreen = binding.switchToolDragScreen.isChecked,
                systemControl = binding.switchToolSystemControl.isChecked,
                deviceControl = binding.switchToolDeviceControl.isChecked
            ),
            vlmProfile = vlmProfile,
            vlmBaseUrl = vlmBaseUrl,
            vlmModel = vlmModel,
            vlmApiKey = vlmApiKey,
            vlmTimeoutMs = vlmTimeoutMs,
            showTapIndicator = binding.switchShowTapIndicator.isChecked
        )

        val errors = candidate.validate()
        if (errors.isNotEmpty()) {
            showFeedback(errors.joinToString("\n"), isError = true)
            return
        }

        configStore.save(candidate)
        AgentRuntimeHub.setTapIndicatorEnabled(candidate.showTapIndicator)
        showFeedback(getString(R.string.msg_settings_saved), isError = false)
    }

    private fun showFeedback(message: String, isError: Boolean) {
        binding.textSettingsFeedback.visibility = View.VISIBLE
        binding.textSettingsFeedback.setTextColor(
            ContextCompat.getColor(
                this,
                if (isError) android.R.color.holo_red_dark else android.R.color.holo_green_dark
            )
        )
        binding.textSettingsFeedback.text = message
    }
}
