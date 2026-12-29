package com.gehihi.android.ui

import android.os.Bundle
import android.view.View
import androidx.activity.enableEdgeToEdge
import androidx.appcompat.app.AppCompatActivity
import androidx.core.content.ContextCompat
import androidx.core.widget.doAfterTextChanged
import com.gehihi.android.R
import com.gehihi.android.config.AgentConfig
import com.gehihi.android.config.AgentConfigStore
import com.gehihi.android.config.CoreAgentConfig
import com.gehihi.android.config.CoreAgentConfigData
import com.gehihi.android.config.EnabledToolsConfig
import com.gehihi.android.config.SecretStorageException
import com.gehihi.android.databinding.ActivitySettingsBinding
import com.gehihi.android.service.AgentRuntimeHub
import com.google.android.material.dialog.MaterialAlertDialogBuilder
import java.util.Locale

abstract class BaseSettingsActivity : AppCompatActivity() {

    protected lateinit var binding: ActivitySettingsBinding
    protected lateinit var configStore: AgentConfigStore

    private lateinit var savedConfig: AgentConfig
    private var isBindingForm: Boolean = false
    private var showingSuccessFeedback: Boolean = false

    private lateinit var thinkingLevelOptions: List<LabeledOption>
    private lateinit var mediaResolutionOptions: List<LabeledOption>
    private lateinit var groundingProviderOptions: List<LabeledOption>

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge()
        binding = ActivitySettingsBinding.inflate(layoutInflater)
        setContentView(binding.root)
        applyScaffoldInsets(binding.root, binding.toolbarContainerSettings, binding.scrollSettings)

        configStore = AgentConfigStore(this)
        savedConfig = configStore.load().normalized()

        thinkingLevelOptions = SettingsDisplayLabels.thinkingLevelOptions(this)
        mediaResolutionOptions = SettingsDisplayLabels.mediaResolutionOptions(this)
        groundingProviderOptions = SettingsDisplayLabels.groundingProviderOptions(this)

        binding.toolbarSettings.setNavigationOnClickListener { finish() }

        setupVoiceField()
        setupVariantSection()
        setupDropdowns()
        if (savedInstanceState == null) {
            loadConfigIntoForm(savedConfig)
        }
        bindControls()
        registerFormChangeListeners()
        updateToolbarActionStates()
    }

    override fun onRestoreInstanceState(savedInstanceState: Bundle) {
        super.onRestoreInstanceState(savedInstanceState)
        updateGroundingFieldsState(readGroundingProviderKey())
        syncVariantConditionalSections()
        updateToolbarActionStates()
    }

    protected abstract fun setupVoiceField()

    protected abstract fun bindVoiceValue(voice: String)

    protected abstract fun readVoiceValue(): String

    protected open fun setupVariantSection() {}

    protected open fun setupVariantDropdowns() {}

    protected open fun bindVariantConfig(config: AgentConfig) {}

    protected open fun syncVariantConditionalSections() {}

    protected open fun registerVariantChangeListeners(onChanged: () -> Unit) {}

    protected abstract fun buildCandidateConfig(core: CoreAgentConfigData): AgentConfig

    private fun setupDropdowns() {
        binding.inputThinkingLevel.bindLabeledOptions(thinkingLevelOptions)
        binding.inputMediaResolution.bindLabeledOptions(mediaResolutionOptions)
        setupVariantDropdowns()
        binding.inputGroundingProvider.bindLabeledOptions(groundingProviderOptions)
    }

    private fun loadConfigIntoForm(config: AgentConfig) {
        isBindingForm = true
        try {
            binding.inputGeminiApiKey.setText(config.geminiApiKey)
            bindVoiceValue(config.voice)
            binding.inputThinkingLevel.setText(
                LabeledOptions.labelFor(thinkingLevelOptions, config.thinkingLevel),
                false
            )
            binding.inputMediaResolution.setText(
                LabeledOptions.labelFor(mediaResolutionOptions, config.mediaResolution),
                false
            )

            bindVariantConfig(config)

            binding.inputTavilyApiKey.setText(config.tavilyApiKey)

            val groundingKey = config.groundingProvider.ifBlank { CoreAgentConfig.GROUNDING_PROVIDER_OFF }
            binding.inputGroundingProvider.setText(
                LabeledOptions.labelFor(groundingProviderOptions, groundingKey),
                false
            )
            binding.inputGroundingBaseUrl.setText(config.groundingBaseUrl)
            binding.inputGroundingModel.setText(config.groundingModel)
            binding.inputGroundingApiKey.setText(config.groundingApiKey)
            binding.inputGroundingTimeoutMs.setText(config.groundingTimeoutMs)
            updateGroundingFieldsState(groundingKey)

            binding.inputMaxToolCallsPerTurn.setText(
                String.format(Locale.US, "%d", config.maxToolCallsPerTurn)
            )
            binding.switchToolWebSearch.isChecked = config.enabledTools.webSearch
            binding.switchToolTypeText.isChecked = config.enabledTools.typeText
            binding.switchToolClipboard.isChecked = config.enabledTools.clipboard
            binding.switchToolClickScreen.isChecked = config.enabledTools.clickScreen
            binding.switchToolScrollScreen.isChecked = config.enabledTools.scrollScreen
            binding.switchToolDragScreen.isChecked = config.enabledTools.dragScreen
            binding.switchToolSystemControl.isChecked = config.enabledTools.systemControl
            binding.switchToolDeviceControl.isChecked = config.enabledTools.deviceControl
            binding.switchShowTapIndicator.isChecked = config.showTapIndicator
            binding.switchAllowAiToSeeOverlay.isChecked = config.allowAiToSeeOverlay
        } finally {
            isBindingForm = false
        }
        updateToolbarActionStates()
    }

    private fun readGroundingProviderKey(): String = LabeledOptions.valueForLabel(
        groundingProviderOptions,
        binding.inputGroundingProvider.text?.toString().orEmpty(),
        CoreAgentConfig.GROUNDING_PROVIDER_OFF
    )

    private fun updateGroundingFieldsState(providerKey: String) {
        val normalized = providerKey.trim().lowercase()
        when (normalized) {
            "", CoreAgentConfig.GROUNDING_PROVIDER_OFF -> {
                binding.containerGroundingApiFields.visibility = View.GONE
            }
            CoreAgentConfig.GROUNDING_PROVIDER_GOOGLE -> {
                binding.containerGroundingApiFields.visibility = View.VISIBLE
                binding.layoutGroundingBaseUrl.visibility = View.GONE
                binding.layoutGroundingModel.hint = getString(R.string.hint_grounding_model_google)
                binding.layoutGroundingApiKey.hint = getString(R.string.hint_grounding_api_key_google)
            }
            CoreAgentConfig.GROUNDING_PROVIDER_GEMINI_PLATFORM_EXPRESS -> {
                binding.containerGroundingApiFields.visibility = View.VISIBLE
                binding.layoutGroundingBaseUrl.visibility = View.GONE
                binding.layoutGroundingModel.hint = getString(R.string.hint_grounding_model_gemini_platform_express)
                binding.layoutGroundingApiKey.hint = getString(R.string.hint_grounding_api_key_gemini_platform_express)
            }
            else -> {
                binding.containerGroundingApiFields.visibility = View.VISIBLE
                binding.layoutGroundingBaseUrl.visibility = View.VISIBLE
                binding.layoutGroundingBaseUrl.hint = getString(R.string.hint_grounding_base_url_openai)
                binding.layoutGroundingModel.hint = getString(R.string.hint_grounding_model_openai)
                binding.layoutGroundingApiKey.hint = getString(R.string.hint_grounding_api_key_openai)
            }
        }
    }

    private fun registerFormChangeListeners() {
        val textFields = listOf(
            binding.inputGeminiApiKey,
            binding.inputTavilyApiKey,
            binding.inputGroundingBaseUrl,
            binding.inputGroundingModel,
            binding.inputGroundingApiKey,
            binding.inputGroundingTimeoutMs,
            binding.inputMaxToolCallsPerTurn
        )
        for (field in textFields) {
            field.doAfterTextChanged { onFormChanged() }
        }

        binding.inputThinkingLevel.setOnItemClickListener { _, _, _, _ -> onFormChanged() }
        binding.inputMediaResolution.setOnItemClickListener { _, _, _, _ -> onFormChanged() }
        binding.inputGroundingProvider.setOnItemClickListener { _, _, _, _ ->
            updateGroundingFieldsState(readGroundingProviderKey())
            onFormChanged()
        }

        val switches = listOf(
            binding.switchToolWebSearch,
            binding.switchToolTypeText,
            binding.switchToolClipboard,
            binding.switchToolClickScreen,
            binding.switchToolScrollScreen,
            binding.switchToolDragScreen,
            binding.switchToolSystemControl,
            binding.switchToolDeviceControl,
            binding.switchShowTapIndicator,
            binding.switchAllowAiToSeeOverlay
        )
        for (toggle in switches) {
            toggle.setOnCheckedChangeListener { _, _ -> onFormChanged() }
        }

        registerVariantChangeListeners { onFormChanged() }
    }

    private fun onFormChanged() {
        if (isBindingForm) return
        if (showingSuccessFeedback) {
            binding.textSettingsFeedback.visibility = View.GONE
            binding.textSettingsFeedback.text = ""
            showingSuccessFeedback = false
        }
        updateToolbarActionStates()
    }

    private fun buildFormCandidate(): AgentConfig? {
        val rawMaxToolCalls = binding.inputMaxToolCallsPerTurn.text?.toString()?.trim().orEmpty()
        val parsedMaxToolCalls = rawMaxToolCalls.toIntOrNull() ?: return null

        val voice = readVoiceValue().trim()
        val thinkingLevel = LabeledOptions.valueForLabel(
            thinkingLevelOptions,
            binding.inputThinkingLevel.text?.toString().orEmpty(),
            CoreAgentConfig.DEFAULT_THINKING_LEVEL
        )
        val mediaResolution = LabeledOptions.valueForLabel(
            mediaResolutionOptions,
            binding.inputMediaResolution.text?.toString().orEmpty(),
            CoreAgentConfig.DEFAULT_MEDIA_RESOLUTION
        )

        val rawGroundingProvider = readGroundingProviderKey().trim().lowercase()
        val groundingEnabled =
            rawGroundingProvider.isNotEmpty() && rawGroundingProvider != CoreAgentConfig.GROUNDING_PROVIDER_OFF
        val groundingProvider = if (groundingEnabled) rawGroundingProvider else ""
        val groundingBaseUrl =
            if (groundingEnabled && groundingProvider == CoreAgentConfig.GROUNDING_PROVIDER_OPENAI) {
                binding.inputGroundingBaseUrl.text?.toString().orEmpty().trim()
            } else {
                ""
            }
        val groundingModel =
            if (groundingEnabled) binding.inputGroundingModel.text?.toString().orEmpty().trim() else ""
        val groundingApiKey =
            if (groundingEnabled) binding.inputGroundingApiKey.text?.toString().orEmpty().trim() else ""
        val groundingTimeoutMs =
            if (groundingEnabled) binding.inputGroundingTimeoutMs.text?.toString().orEmpty().trim() else ""

        val core = CoreAgentConfigData(
            geminiApiKey = binding.inputGeminiApiKey.text?.toString().orEmpty(),
            voice = voice,
            thinkingLevel = thinkingLevel,
            mediaResolution = mediaResolution,
            tavilyApiKey = binding.inputTavilyApiKey.text?.toString().orEmpty(),
            maxToolCallsPerTurn = parsedMaxToolCalls,
            enabledTools = EnabledToolsConfig(
                webSearch = binding.switchToolWebSearch.isChecked,
                typeText = binding.switchToolTypeText.isChecked,
                clipboard = binding.switchToolClipboard.isChecked,
                clickScreen = binding.switchToolClickScreen.isChecked,
                scrollScreen = binding.switchToolScrollScreen.isChecked,
                dragScreen = binding.switchToolDragScreen.isChecked,
                systemControl = binding.switchToolSystemControl.isChecked,
                deviceControl = binding.switchToolDeviceControl.isChecked
            ),
            groundingProvider = groundingProvider,
            groundingBaseUrl = groundingBaseUrl,
            groundingModel = groundingModel,
            groundingApiKey = groundingApiKey,
            groundingTimeoutMs = groundingTimeoutMs,
            showTapIndicator = binding.switchShowTapIndicator.isChecked,
            allowAiToSeeOverlay = binding.switchAllowAiToSeeOverlay.isChecked
        )

        return buildCandidateConfig(core)
    }

    private fun updateToolbarActionStates() {
        val state = computeSettingsActionState(savedConfig, buildFormCandidate())
        binding.btnSaveSettings.isEnabled = state.canSave
        binding.btnResetDefaults.isEnabled = state.canResetToDefaults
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
                    val defaults = try {
                        configStore.resetToDefaults(preserveApiKeys = true)
                    } catch (e: SecretStorageException) {
                        showFeedback(e.message ?: "Không thể lưu cấu hình an toàn.", isError = true)
                        return@setPositiveButton
                    }
                    savedConfig = defaults.normalized()
                    AgentRuntimeHub.setTapIndicatorEnabled(savedConfig.showTapIndicator)
                    AgentRuntimeHub.setAllowAiToSeeOverlay(savedConfig.allowAiToSeeOverlay)
                    AgentRuntimeHub.notifyConfigUpdated(savedConfig)
                    loadConfigIntoForm(savedConfig)
                    showFeedback(getString(R.string.msg_defaults_restored), isError = false)
                }
                .show()
        }
    }

    private fun saveSettings() {
        val candidate = buildFormCandidate()
        if (candidate == null) {
            showFeedback(
                getString(
                    R.string.err_invalid_max_tool_calls,
                    CoreAgentConfig.MIN_MAX_TOOL_CALLS_PER_TURN,
                    CoreAgentConfig.MAX_MAX_TOOL_CALLS_PER_TURN
                ),
                isError = true
            )
            return
        }

        val errors = candidate.validate()
        if (errors.isNotEmpty()) {
            showFeedback(errors.joinToString("\n"), isError = true)
            return
        }

        try {
            configStore.save(candidate)
        } catch (e: SecretStorageException) {
            showFeedback(e.message ?: "Không thể lưu cấu hình an toàn.", isError = true)
            return
        }
        savedConfig = candidate.normalized()
        AgentRuntimeHub.setTapIndicatorEnabled(savedConfig.showTapIndicator)
        AgentRuntimeHub.setAllowAiToSeeOverlay(savedConfig.allowAiToSeeOverlay)
        AgentRuntimeHub.notifyConfigUpdated(savedConfig)
        loadConfigIntoForm(savedConfig)
        showFeedback(getString(R.string.msg_settings_saved), isError = false)
    }

    private fun showFeedback(message: String, isError: Boolean) {
        showingSuccessFeedback = !isError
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
