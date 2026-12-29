package com.gehihi.android.ui

import android.os.Bundle
import android.view.View
import androidx.activity.enableEdgeToEdge
import androidx.appcompat.app.AppCompatActivity
import androidx.core.content.ContextCompat
import androidx.core.view.isVisible
import androidx.core.widget.doAfterTextChanged
import com.gehihi.android.R
import com.gehihi.android.config.EnabledToolsConfig
import com.gehihi.android.config.LlmProviderSpec
import com.gehihi.android.config.PromptAgentConfig
import com.gehihi.android.config.PromptAgentConfigStore
import com.gehihi.android.config.SecretStorageException
import com.gehihi.android.databinding.ActivitySettingsBinding
import com.gehihi.android.databinding.IncludeLlmEndpointFieldsBinding
import com.gehihi.android.service.PromptRuntimeHub
import com.google.android.material.dialog.MaterialAlertDialogBuilder
import java.util.Locale

class SettingsActivity : AppCompatActivity() {

    private lateinit var binding: ActivitySettingsBinding
    private lateinit var configStore: PromptAgentConfigStore

    private lateinit var savedConfig: PromptAgentConfig
    private var isBindingForm: Boolean = false
    private var showingSuccessFeedback: Boolean = false

    private lateinit var workerProviderOptions: List<LabeledOption>
    private lateinit var reflectionProviderOptions: List<LabeledOption>
    private lateinit var groundingProviderOptions: List<LabeledOption>

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge()
        binding = ActivitySettingsBinding.inflate(layoutInflater)
        setContentView(binding.root)
        applyScaffoldInsets(binding.root, binding.toolbarContainerSettings, binding.scrollSettings)

        configStore = PromptAgentConfigStore(this)
        savedConfig = configStore.load().normalized()

        workerProviderOptions = listOf(
            LabeledOption(LlmProviderSpec.PROVIDER_GOOGLE, getString(R.string.option_grounding_google)),
            LabeledOption(
                LlmProviderSpec.PROVIDER_GEMINI_PLATFORM_EXPRESS,
                getString(R.string.option_grounding_gemini_platform_express)
            ),
            LabeledOption(LlmProviderSpec.PROVIDER_OPENAI, getString(R.string.option_grounding_openai))
        )
        reflectionProviderOptions = listOf(
            LabeledOption(LlmProviderSpec.PROVIDER_OFF, getString(R.string.option_reflection_reuse_worker))
        ) + workerProviderOptions
        groundingProviderOptions = listOf(
            LabeledOption(LlmProviderSpec.PROVIDER_OFF, getString(R.string.option_grounding_off))
        ) + workerProviderOptions

        binding.toolbarSettings.setNavigationOnClickListener { finish() }

        binding.inputWorkerProvider.bindLabeledOptions(workerProviderOptions)
        binding.inputReflectionProvider.bindLabeledOptions(reflectionProviderOptions)
        binding.inputGroundingProvider.bindLabeledOptions(groundingProviderOptions)

        if (savedInstanceState == null) {
            loadConfigIntoForm(savedConfig)
        }
        bindControls()
        registerFormChangeListeners()
        updateToolbarActionStates()
    }

    override fun onSaveInstanceState(outState: Bundle) {
        super.onSaveInstanceState(outState)
        outState.putBoolean(
            KEY_FEEDBACK_VISIBLE,
            binding.textSettingsFeedback.isVisible
        )
        outState.putString(
            KEY_FEEDBACK_TEXT,
            binding.textSettingsFeedback.text?.toString().orEmpty()
        )
        outState.putBoolean(KEY_FEEDBACK_IS_ERROR, !showingSuccessFeedback)
    }

    override fun onRestoreInstanceState(savedInstanceState: Bundle) {
        super.onRestoreInstanceState(savedInstanceState)
        updateWorkerFieldsState(readWorkerProviderKey())
        updateReflectionFieldsState(binding.switchEnableReflection.isChecked, readReflectionProviderKey())
        updateGroundingFieldsState(readGroundingProviderKey())
        val feedbackVisible = savedInstanceState.getBoolean(KEY_FEEDBACK_VISIBLE, false)
        val feedbackText = savedInstanceState.getString(KEY_FEEDBACK_TEXT).orEmpty()
        if (feedbackVisible && feedbackText.isNotEmpty()) {
            showFeedback(
                feedbackText,
                isError = savedInstanceState.getBoolean(KEY_FEEDBACK_IS_ERROR, false)
            )
        } else {
            showingSuccessFeedback = false
            binding.textSettingsFeedback.visibility = View.GONE
            binding.textSettingsFeedback.text = ""
        }
        updateToolbarActionStates()
    }

    private fun loadConfigIntoForm(config: PromptAgentConfig) {
        isBindingForm = true
        try {
            val workerKey = config.workerProvider.ifBlank { PromptAgentConfig.DEFAULT_WORKER_PROVIDER }
            binding.inputWorkerProvider.setText(
                LabeledOptions.labelFor(workerProviderOptions, workerKey),
                false
            )
            binding.workerFields.inputBaseUrl.setText(config.workerBaseUrl)
            binding.workerFields.inputModel.setText(config.workerModel)
            binding.workerFields.inputApiKey.setText(config.workerApiKey)
            binding.workerFields.inputTimeoutMs.setText(config.workerTimeoutMs)
            updateWorkerFieldsState(workerKey)

            binding.switchEnableReflection.isChecked = config.enableReflection
            val reflectionKey = config.reflectionProvider.ifBlank { LlmProviderSpec.PROVIDER_OFF }
            binding.inputReflectionProvider.setText(
                LabeledOptions.labelFor(reflectionProviderOptions, reflectionKey),
                false
            )
            binding.reflectionFields.inputBaseUrl.setText(config.reflectionBaseUrl)
            binding.reflectionFields.inputModel.setText(config.reflectionModel)
            binding.reflectionFields.inputApiKey.setText(config.reflectionApiKey)
            binding.reflectionFields.inputTimeoutMs.setText(config.reflectionTimeoutMs)
            updateReflectionFieldsState(config.enableReflection, reflectionKey)

            val groundingKey = config.groundingProvider.ifBlank { LlmProviderSpec.PROVIDER_OFF }
            binding.inputGroundingProvider.setText(
                LabeledOptions.labelFor(groundingProviderOptions, groundingKey),
                false
            )
            binding.groundingFields.inputBaseUrl.setText(config.groundingBaseUrl)
            binding.groundingFields.inputModel.setText(config.groundingModel)
            binding.groundingFields.inputApiKey.setText(config.groundingApiKey)
            binding.groundingFields.inputTimeoutMs.setText(config.groundingTimeoutMs)
            updateGroundingFieldsState(groundingKey)

            binding.inputMaxSteps.setText(String.format(Locale.US, "%d", config.maxSteps))
            binding.inputMaxTrajectoryImages.setText(
                String.format(Locale.US, "%d", config.maxTrajectoryImages)
            )
            binding.inputMaxToolCallsPerTurn.setText(
                String.format(Locale.US, "%d", config.maxToolCallsPerTurn)
            )
            binding.inputToolTimeoutMs.setText(config.toolTimeoutMs)
            binding.inputTavilyApiKey.setText(config.tavilyApiKey)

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

    private fun readWorkerProviderKey(): String = LabeledOptions.valueForLabel(
        workerProviderOptions,
        binding.inputWorkerProvider.text?.toString().orEmpty(),
        PromptAgentConfig.DEFAULT_WORKER_PROVIDER
    )

    private fun readReflectionProviderKey(): String = LabeledOptions.valueForLabel(
        reflectionProviderOptions,
        binding.inputReflectionProvider.text?.toString().orEmpty(),
        LlmProviderSpec.PROVIDER_OFF
    )

    private fun readGroundingProviderKey(): String = LabeledOptions.valueForLabel(
        groundingProviderOptions,
        binding.inputGroundingProvider.text?.toString().orEmpty(),
        LlmProviderSpec.PROVIDER_OFF
    )

    private fun updateEndpointHints(
        providerKey: String,
        fields: IncludeLlmEndpointFieldsBinding
    ) {
        when (providerKey.trim().lowercase()) {
            LlmProviderSpec.PROVIDER_GOOGLE -> {
                fields.layoutBaseUrl.visibility = View.GONE
                fields.layoutModel.hint = getString(R.string.hint_grounding_model_google)
                fields.layoutApiKey.hint = getString(R.string.hint_grounding_api_key_google)
            }
            LlmProviderSpec.PROVIDER_GEMINI_PLATFORM_EXPRESS -> {
                fields.layoutBaseUrl.visibility = View.GONE
                fields.layoutModel.hint = getString(R.string.hint_grounding_model_gemini_platform_express)
                fields.layoutApiKey.hint = getString(R.string.hint_grounding_api_key_gemini_platform_express)
            }
            else -> {
                fields.layoutBaseUrl.visibility = View.VISIBLE
                fields.layoutBaseUrl.hint = getString(R.string.hint_grounding_base_url_openai)
                fields.layoutModel.hint = getString(R.string.hint_grounding_model_openai)
                fields.layoutApiKey.hint = getString(R.string.hint_grounding_api_key_openai)
            }
        }
    }

    private fun updateWorkerFieldsState(providerKey: String) {
        updateEndpointHints(providerKey, binding.workerFields)
    }

    private fun updateReflectionFieldsState(enabled: Boolean, providerKey: String) {
        binding.containerReflectionSection.visibility = if (enabled) View.VISIBLE else View.GONE
        val normalized = providerKey.trim().lowercase()
        if (!enabled || normalized.isEmpty() || normalized == LlmProviderSpec.PROVIDER_OFF) {
            binding.reflectionFields.root.visibility = View.GONE
        } else {
            binding.reflectionFields.root.visibility = View.VISIBLE
            updateEndpointHints(normalized, binding.reflectionFields)
        }
    }

    private fun updateGroundingFieldsState(providerKey: String) {
        val normalized = providerKey.trim().lowercase()
        if (normalized.isEmpty() || normalized == LlmProviderSpec.PROVIDER_OFF) {
            binding.groundingFields.root.visibility = View.GONE
        } else {
            binding.groundingFields.root.visibility = View.VISIBLE
            updateEndpointHints(normalized, binding.groundingFields)
        }
    }

    private fun registerFormChangeListeners() {
        val textFields = listOf(
            binding.workerFields.inputBaseUrl,
            binding.workerFields.inputModel,
            binding.workerFields.inputApiKey,
            binding.workerFields.inputTimeoutMs,
            binding.reflectionFields.inputBaseUrl,
            binding.reflectionFields.inputModel,
            binding.reflectionFields.inputApiKey,
            binding.reflectionFields.inputTimeoutMs,
            binding.groundingFields.inputBaseUrl,
            binding.groundingFields.inputModel,
            binding.groundingFields.inputApiKey,
            binding.groundingFields.inputTimeoutMs,
            binding.inputMaxSteps,
            binding.inputMaxTrajectoryImages,
            binding.inputMaxToolCallsPerTurn,
            binding.inputToolTimeoutMs,
            binding.inputTavilyApiKey
        )
        for (field in textFields) {
            field.doAfterTextChanged { onFormChanged() }
        }

        binding.inputWorkerProvider.setOnItemClickListener { _, _, _, _ ->
            updateWorkerFieldsState(readWorkerProviderKey())
            onFormChanged()
        }
        binding.inputReflectionProvider.setOnItemClickListener { _, _, _, _ ->
            updateReflectionFieldsState(binding.switchEnableReflection.isChecked, readReflectionProviderKey())
            onFormChanged()
        }
        binding.inputGroundingProvider.setOnItemClickListener { _, _, _, _ ->
            updateGroundingFieldsState(readGroundingProviderKey())
            onFormChanged()
        }

        binding.switchEnableReflection.setOnCheckedChangeListener { _, isChecked ->
            updateReflectionFieldsState(isChecked, readReflectionProviderKey())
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

    private fun buildFormCandidate(): Pair<PromptAgentConfig?, String?> {
        val parsedMaxSteps = binding.inputMaxSteps.text?.toString()?.trim()?.toIntOrNull()
            ?: return null to getString(
                R.string.err_invalid_max_steps,
                PromptAgentConfig.MIN_MAX_STEPS,
                PromptAgentConfig.MAX_MAX_STEPS
            )
        val parsedMaxImages = binding.inputMaxTrajectoryImages.text?.toString()?.trim()?.toIntOrNull()
            ?: return null to getString(
                R.string.err_invalid_max_trajectory_images,
                PromptAgentConfig.MIN_MAX_TRAJECTORY_IMAGES,
                PromptAgentConfig.MAX_MAX_TRAJECTORY_IMAGES
            )
        val parsedMaxToolCalls = binding.inputMaxToolCallsPerTurn.text?.toString()?.trim()?.toIntOrNull()
            ?: return null to getString(
                R.string.err_invalid_max_tool_calls,
                PromptAgentConfig.MIN_MAX_TOOL_CALLS_PER_TURN,
                PromptAgentConfig.MAX_MAX_TOOL_CALLS_PER_TURN
            )

        val workerProvider = readWorkerProviderKey()
        val rawReflectionProvider = LlmProviderSpec.normalizeProvider(readReflectionProviderKey())
        val rawGroundingProvider = LlmProviderSpec.normalizeProvider(readGroundingProviderKey())

        val candidate = PromptAgentConfig(
            workerProvider = workerProvider,
            workerBaseUrl = if (workerProvider == LlmProviderSpec.PROVIDER_OPENAI) {
                binding.workerFields.inputBaseUrl.text?.toString().orEmpty().trim()
            } else {
                ""
            },
            workerModel = binding.workerFields.inputModel.text?.toString().orEmpty().trim(),
            workerApiKey = binding.workerFields.inputApiKey.text?.toString().orEmpty().trim(),
            workerTimeoutMs = binding.workerFields.inputTimeoutMs.text?.toString().orEmpty().trim(),
            enableReflection = binding.switchEnableReflection.isChecked,
            reflectionProvider = rawReflectionProvider,
            reflectionBaseUrl = if (rawReflectionProvider == LlmProviderSpec.PROVIDER_OPENAI) {
                binding.reflectionFields.inputBaseUrl.text?.toString().orEmpty().trim()
            } else {
                ""
            },
            reflectionModel = if (rawReflectionProvider.isNotEmpty()) {
                binding.reflectionFields.inputModel.text?.toString().orEmpty().trim()
            } else {
                ""
            },
            reflectionApiKey = if (rawReflectionProvider.isNotEmpty()) {
                binding.reflectionFields.inputApiKey.text?.toString().orEmpty().trim()
            } else {
                ""
            },
            reflectionTimeoutMs = if (rawReflectionProvider.isNotEmpty()) {
                binding.reflectionFields.inputTimeoutMs.text?.toString().orEmpty().trim()
            } else {
                ""
            },
            groundingProvider = rawGroundingProvider,
            groundingBaseUrl = if (rawGroundingProvider == LlmProviderSpec.PROVIDER_OPENAI) {
                binding.groundingFields.inputBaseUrl.text?.toString().orEmpty().trim()
            } else {
                ""
            },
            groundingModel = if (rawGroundingProvider.isNotEmpty()) {
                binding.groundingFields.inputModel.text?.toString().orEmpty().trim()
            } else {
                ""
            },
            groundingApiKey = if (rawGroundingProvider.isNotEmpty()) {
                binding.groundingFields.inputApiKey.text?.toString().orEmpty().trim()
            } else {
                ""
            },
            groundingTimeoutMs = if (rawGroundingProvider.isNotEmpty()) {
                binding.groundingFields.inputTimeoutMs.text?.toString().orEmpty().trim()
            } else {
                ""
            },
            tavilyApiKey = binding.inputTavilyApiKey.text?.toString().orEmpty().trim(),
            maxSteps = parsedMaxSteps,
            maxTrajectoryImages = parsedMaxImages,
            maxToolCallsPerTurn = parsedMaxToolCalls,
            toolTimeoutMs = binding.inputToolTimeoutMs.text?.toString().orEmpty().trim(),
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
            showTapIndicator = binding.switchShowTapIndicator.isChecked,
            allowAiToSeeOverlay = binding.switchAllowAiToSeeOverlay.isChecked
        )
        return candidate to null
    }

    private fun updateToolbarActionStates() {
        val (candidate, _) = buildFormCandidate()
        val state = computeSettingsActionState(
            savedNormalized = savedConfig,
            currentCandidate = candidate,
            normalize = { it.normalized() },
            isDifferentFromDefaults = { it.isDifferentFromDefaults(preserveApiKeys = true) }
        )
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
                    PromptRuntimeHub.setTapIndicatorEnabled(savedConfig.showTapIndicator)
                    PromptRuntimeHub.setAllowAiToSeeOverlay(savedConfig.allowAiToSeeOverlay)
                    loadConfigIntoForm(savedConfig)
                    showFeedback(getString(R.string.msg_defaults_restored), isError = false)
                }
                .show()
        }
    }

    private fun saveSettings() {
        val (candidate, parseError) = buildFormCandidate()
        if (candidate == null) {
            showFeedback(parseError ?: getString(R.string.status_missing_config), isError = true)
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
        PromptRuntimeHub.setTapIndicatorEnabled(savedConfig.showTapIndicator)
        PromptRuntimeHub.setAllowAiToSeeOverlay(savedConfig.allowAiToSeeOverlay)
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

    companion object {
        private const val KEY_FEEDBACK_VISIBLE = "settings_feedback_visible"
        private const val KEY_FEEDBACK_TEXT = "settings_feedback_text"
        private const val KEY_FEEDBACK_IS_ERROR = "settings_feedback_is_error"
    }
}
