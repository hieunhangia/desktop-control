package com.gehihi.android.ui

import android.Manifest
import android.content.ActivityNotFoundException
import android.content.Intent
import android.os.Build
import android.os.Bundle
import android.provider.Settings
import android.view.View
import android.view.inputmethod.InputMethodManager
import android.widget.TextView
import androidx.activity.enableEdgeToEdge
import androidx.activity.result.contract.ActivityResultContracts
import androidx.appcompat.app.AppCompatActivity
import androidx.core.content.ContextCompat
import androidx.core.net.toUri
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.lifecycleScope
import androidx.lifecycle.repeatOnLifecycle
import com.gehihi.android.R
import com.gehihi.android.config.LlmProviderSpec
import com.gehihi.android.config.PromptAgentConfig
import com.gehihi.android.config.PromptAgentConfigStore
import com.gehihi.android.databinding.ActivityMainBinding
import com.gehihi.android.permissions.PermissionChecker
import com.gehihi.android.permissions.PermissionStatus
import com.gehihi.android.service.PromptForegroundService
import com.gehihi.android.service.PromptPhase
import com.gehihi.android.service.PromptRuntimeHub
import com.gehihi.android.service.PromptUiState
import com.google.android.material.button.MaterialButton
import com.google.android.material.snackbar.Snackbar
import kotlinx.coroutines.launch

class MainActivity : AppCompatActivity() {

    private lateinit var binding: ActivityMainBinding
    private lateinit var configStore: PromptAgentConfigStore
    private var currentConfig: PromptAgentConfig = PromptAgentConfig.defaults()
    private var lastState: PromptUiState = PromptUiState()
    private var lastPermissionStatus: PermissionStatus = PermissionStatus(
        microphone = false,
        notifications = false,
        overlay = false,
        writeSettings = false,
        accessibility = false
    )

    private val notificationPermissionLauncher = registerForActivityResult(
        ActivityResultContracts.RequestPermission()
    ) { refreshState() }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge()
        binding = ActivityMainBinding.inflate(layoutInflater)
        setContentView(binding.root)
        applyScaffoldInsets(binding.root, binding.toolbarContainerMain, binding.scrollMain)

        configStore = PromptAgentConfigStore(this)
        currentConfig = configStore.load()

        bindToolbarAndSummary()
        bindPermissionButtons()
        bindPromptControls()
        observeState()
        refreshState()
    }

    override fun onResume() {
        super.onResume()
        currentConfig = configStore.load()
        refreshState()
    }

    private fun openSettings() {
        startActivity(Intent(this, SettingsActivity::class.java))
    }

    private fun bindToolbarAndSummary() {
        binding.toolbarMain.setOnMenuItemClickListener { item ->
            if (item.itemId == R.id.action_settings) {
                openSettings()
                true
            } else {
                false
            }
        }
        binding.cardConfigSummary.setOnClickListener { openSettings() }
        binding.btnOpenSettings.setOnClickListener { openSettings() }
    }

    private fun bindPermissionButtons() {
        binding.btnGrantNotifications.setOnClickListener {
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
                notificationPermissionLauncher.launch(Manifest.permission.POST_NOTIFICATIONS)
            } else {
                refreshState()
            }
        }
        binding.btnGrantOverlay.setOnClickListener {
            launchPermissionSettings(
                PermissionChecker.buildOverlaySettingsIntent(packageName),
                fallbackToAppDetails = true
            )
        }
        binding.btnGrantWriteSettings.setOnClickListener {
            launchPermissionSettings(
                PermissionChecker.buildWriteSettingsIntent(packageName),
                fallbackToAppDetails = true
            )
        }
        binding.btnGrantAccessibility.setOnClickListener {
            launchPermissionSettings(
                PermissionChecker.buildAccessibilitySettingsIntent(),
                fallbackToAppDetails = false
            )
        }
    }

    private fun launchPermissionSettings(intent: Intent, fallbackToAppDetails: Boolean) {
        try {
            startActivity(intent)
        } catch (_: ActivityNotFoundException) {
            if (fallbackToAppDetails) {
                try {
                    val fallback = Intent(
                        Settings.ACTION_APPLICATION_DETAILS_SETTINGS,
                        "package:$packageName".toUri()
                    )
                    startActivity(fallback)
                    return
                } catch (_: ActivityNotFoundException) {
                    // Fall through to user feedback below.
                }
            }
            Snackbar.make(binding.root, R.string.err_open_permission_settings, Snackbar.LENGTH_LONG)
                .show()
        }
    }

    private fun bindPromptControls() {
        binding.btnRunPrompt.setOnClickListener {
            val prompt = binding.inputPrompt.text?.toString()?.trim().orEmpty()
            if (prompt.isEmpty()) {
                Snackbar.make(binding.root, R.string.err_empty_prompt, Snackbar.LENGTH_SHORT).show()
                return@setOnClickListener
            }

            currentConfig = configStore.load()
            if (currentConfig.validate().isNotEmpty()) {
                updateConfigSummary()
                updatePromptUiState()
                return@setOnClickListener
            }
            if (!lastPermissionStatus.allGrantedWithoutMic) {
                updatePromptUiState()
                return@setOnClickListener
            }

            hideKeyboard()
            PromptForegroundService.runTask(this, prompt)
        }

        binding.btnStopPrompt.setOnClickListener {
            PromptForegroundService.cancel(this)
        }

        binding.btnClearLogs.setOnClickListener {
            PromptRuntimeHub.clearLogs()
        }
    }

    private fun hideKeyboard() {
        val imm = getSystemService(InputMethodManager::class.java) ?: return
        val token = currentFocus?.windowToken ?: binding.inputPrompt.windowToken ?: return
        imm.hideSoftInputFromWindow(token, 0)
        binding.inputPrompt.clearFocus()
    }

    private fun observeState() {
        lifecycleScope.launch {
            repeatOnLifecycle(Lifecycle.State.STARTED) {
                PromptRuntimeHub.state.collect { state ->
                    lastState = state
                    updatePromptUiState()
                }
            }
        }
    }

    private fun refreshState() {
        lastPermissionStatus = PermissionChecker.checkCore(this)
        updatePermissionRow(
            binding.statusNotifications,
            binding.btnGrantNotifications,
            lastPermissionStatus.notifications
        )
        updatePermissionRow(
            binding.statusOverlay,
            binding.btnGrantOverlay,
            lastPermissionStatus.overlay
        )
        updatePermissionRow(
            binding.statusWriteSettings,
            binding.btnGrantWriteSettings,
            lastPermissionStatus.writeSettings
        )
        updatePermissionRow(
            binding.statusAccessibility,
            binding.btnGrantAccessibility,
            lastPermissionStatus.accessibility
        )
        updateConfigSummary()
        updatePromptUiState()
    }

    private fun providerLabel(provider: String): String = when (LlmProviderSpec.normalizeProvider(provider)) {
        LlmProviderSpec.PROVIDER_OPENAI -> getString(R.string.option_grounding_openai)
        LlmProviderSpec.PROVIDER_GOOGLE -> getString(R.string.option_grounding_google)
        LlmProviderSpec.PROVIDER_GEMINI_PLATFORM_EXPRESS ->
            getString(R.string.option_grounding_gemini_platform_express)
        else -> getString(R.string.status_summary_grounding_off)
    }

    private fun updateConfigSummary() {
        val workerProviderLabel = providerLabel(currentConfig.workerProvider)
        val workerModel = currentConfig.workerModel.trim().ifEmpty { "—" }
        binding.textConfigSummaryPrimary.text = getString(
            R.string.prompt_config_summary_primary,
            workerProviderLabel,
            workerModel
        )

        val reflectionStatus = when {
            !currentConfig.enableReflection -> getString(R.string.status_summary_grounding_off)
            currentConfig.isReflectionOverrideConfigured() ->
                currentConfig.reflectionModel.trim().ifEmpty { providerLabel(currentConfig.reflectionProvider) }
            else -> getString(R.string.status_summary_reflection_reuse_worker)
        }
        val groundingStatus = if (currentConfig.isGroundingConfigured()) {
            val gProvider = providerLabel(currentConfig.groundingProvider)
            val gModel = currentConfig.groundingModel.trim()
            if (gModel.isNotEmpty()) {
                getString(R.string.status_summary_grounding_api_model, gProvider, gModel)
            } else {
                getString(R.string.status_summary_grounding_api, gProvider)
            }
        } else {
            getString(R.string.status_summary_grounding_off)
        }
        binding.textConfigSummarySecondary.text = getString(
            R.string.prompt_config_summary_secondary,
            reflectionStatus,
            groundingStatus
        )
    }

    private fun updatePermissionRow(statusView: TextView, button: MaterialButton, granted: Boolean) {
        statusView.text = if (granted) {
            getString(R.string.perm_status_granted)
        } else {
            getString(R.string.perm_status_missing)
        }
        statusView.setTextColor(
            ContextCompat.getColor(
                this,
                if (granted) android.R.color.holo_green_dark else android.R.color.holo_red_dark
            )
        )
        button.isEnabled = !granted
    }

    private fun updatePromptUiState() {
        val state = lastState
        val isActive = state.isActive
        val validationErrors = currentConfig.validate()
        val configValid = validationErrors.isEmpty()
        val permissionsReady = lastPermissionStatus.allGrantedWithoutMic

        binding.btnRunPrompt.isEnabled = !isActive && configValid && permissionsReady
        binding.btnStopPrompt.isEnabled = isActive
        binding.inputPrompt.isEnabled = !isActive

        val errorMsg = state.lastError?.takeIf { it.isNotBlank() }
            ?: if (!isActive && state.phase != PromptPhase.ERROR && validationErrors.isNotEmpty()) {
                validationErrors.joinToString("\n")
            } else {
                null
            }
        if (errorMsg != null) {
            binding.textPromptError.visibility = View.VISIBLE
            binding.textPromptError.text = errorMsg
        } else {
            binding.textPromptError.visibility = View.GONE
            binding.textPromptError.text = ""
        }

        binding.textPromptStatus.text = when {
            isActive -> state.statusText
            state.phase == PromptPhase.ERROR || state.phase == PromptPhase.FAILED || state.phase == PromptPhase.COMPLETED ->
                state.statusText
            !configValid -> getString(R.string.status_missing_config)
            !permissionsReady -> getString(R.string.status_missing_permissions_prompt)
            else -> getString(R.string.status_ready_prompt)
        }

        binding.textPromptLogs.text = if (state.logs.isEmpty()) {
            getString(R.string.msg_no_logs_yet)
        } else {
            state.logs.joinToString("\n") { it.text }
        }
        binding.btnClearLogs.isEnabled = state.logs.isNotEmpty()
    }
}
