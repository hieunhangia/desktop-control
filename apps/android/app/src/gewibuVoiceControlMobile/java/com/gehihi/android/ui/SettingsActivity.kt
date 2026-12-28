package com.gehihi.android.ui

import android.content.Context
import android.net.Uri
import android.os.Bundle
import android.view.View
import android.view.ViewGroup
import android.widget.LinearLayout
import android.widget.Toast
import androidx.activity.result.contract.ActivityResultContracts
import androidx.core.widget.doAfterTextChanged
import androidx.lifecycle.lifecycleScope
import com.gehihi.android.R
import com.gehihi.android.avatar.AvatarScalePreset
import com.gehihi.android.avatar.AvatarStorageManager
import com.gehihi.android.config.AgentConfig
import com.gehihi.android.config.CoreAgentConfigData
import com.gehihi.android.databinding.FieldSettingsVoiceBinding
import com.gehihi.android.databinding.SectionSettingsAvatarBinding
import com.gehihi.android.databinding.SectionSettingsVoiceFxBinding
import com.gehihi.android.service.AgentRuntimeHub
import com.google.android.material.dialog.MaterialAlertDialogBuilder
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

private fun buildVoiceFxOptions(context: Context): List<LabeledOption> = listOf(
    LabeledOption("off", context.getString(R.string.voice_fx_preset_off)),
    LabeledOption("anime_soft", context.getString(R.string.voice_fx_preset_anime_soft)),
    LabeledOption("anime_cute", context.getString(R.string.voice_fx_preset_anime_cute)),
    LabeledOption("anime_bright", context.getString(R.string.voice_fx_preset_anime_bright)),
    LabeledOption("custom", context.getString(R.string.voice_fx_preset_custom))
)

private fun buildAvatarScaleOptions(context: Context): List<LabeledOption> = listOf(
    LabeledOption(AvatarScalePreset.ONE_X.key, context.getString(R.string.avatar_scale_1x)),
    LabeledOption(AvatarScalePreset.ONE_POINT_THREE_X.key, context.getString(R.string.avatar_scale_1_3x)),
    LabeledOption(AvatarScalePreset.ONE_POINT_SIX_X.key, context.getString(R.string.avatar_scale_1_6x)),
    LabeledOption(AvatarScalePreset.TWO_X.key, context.getString(R.string.avatar_scale_2x)),
    LabeledOption(AvatarScalePreset.HALF.key, context.getString(R.string.avatar_scale_0_5x))
)

fun AgentConfig.secondarySummaryLabel(context: Context): String =
    LabeledOptions.labelFor(buildVoiceFxOptions(context), voiceFxPreset)

class SettingsActivity : BaseSettingsActivity() {

    private lateinit var voiceBinding: FieldSettingsVoiceBinding
    private lateinit var voiceFxBinding: SectionSettingsVoiceFxBinding
    private lateinit var avatarBinding: SectionSettingsAvatarBinding
    private lateinit var voiceFxOptions: List<LabeledOption>
    private lateinit var avatarScaleOptions: List<LabeledOption>

    private var avatarModelOptions: List<LabeledOption> = emptyList()
    private var availableModelLabels: Set<String> = emptySet()
    private var selectedAvatarModelKey: String = ""
    private var catalogLoaded: Boolean = false
    private var variantChangeCallback: (() -> Unit)? = null

    private val importModelLauncher =
        registerForActivityResult(ActivityResultContracts.OpenDocument()) { uri ->
            if (uri != null) {
                runAvatarImport {
                    AvatarStorageManager.importModelFile(applicationContext, uri)
                }
            }
        }

    private val importPmxFolderLauncher =
        registerForActivityResult(ActivityResultContracts.OpenDocumentTree()) { uri ->
            if (uri != null) {
                runAvatarImport {
                    AvatarStorageManager.importPmxFolder(applicationContext, uri)
                }
            }
        }

    private val importIdleVrmaLauncher =
        registerForActivityResult(ActivityResultContracts.OpenDocument()) { uri ->
            if (uri != null) {
                runAvatarImport {
                    AvatarStorageManager.importVrmaFile(applicationContext, uri, asIdle = true)
                }
            }
        }

    private val importActionVrmaLauncher =
        registerForActivityResult(ActivityResultContracts.OpenDocument()) { uri ->
            if (uri != null) {
                runAvatarImport {
                    AvatarStorageManager.importVrmaFile(applicationContext, uri, asIdle = false)
                }
            }
        }

    override fun setupVoiceField() {
        voiceBinding = FieldSettingsVoiceBinding.inflate(
            layoutInflater,
            binding.containerVoiceField,
            true
        )
    }

    override fun setupVariantSection() {
        val stackedContainer = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            layoutParams = ViewGroup.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                ViewGroup.LayoutParams.WRAP_CONTENT
            )
        }
        binding.containerVariantSettingsSection.removeAllViews()
        binding.containerVariantSettingsSection.addView(stackedContainer)

        voiceFxBinding = SectionSettingsVoiceFxBinding.inflate(
            layoutInflater,
            stackedContainer,
            true
        )
        avatarBinding = SectionSettingsAvatarBinding.inflate(
            layoutInflater,
            stackedContainer,
            true
        )
        binding.containerVariantSettingsSection.visibility = View.VISIBLE

        voiceFxOptions = buildVoiceFxOptions(this)
        avatarScaleOptions = buildAvatarScaleOptions(this)
        avatarModelOptions = listOf(LabeledOption("", getString(R.string.avatar_model_auto)))

        bindAvatarActionButtons()
        refreshAvatarCatalog()
    }

    override fun onSaveInstanceState(outState: Bundle) {
        super.onSaveInstanceState(outState)
        outState.putString(KEY_SELECTED_AVATAR_MODEL, selectedAvatarModelKey)
        outState.putStringArrayList(KEY_AVAILABLE_MODEL_LABELS, ArrayList(availableModelLabels))
        outState.putBoolean(KEY_CATALOG_LOADED, catalogLoaded)
    }

    override fun onRestoreInstanceState(savedInstanceState: Bundle) {
        selectedAvatarModelKey = savedInstanceState.getString(KEY_SELECTED_AVATAR_MODEL).orEmpty()
        availableModelLabels = savedInstanceState
            .getStringArrayList(KEY_AVAILABLE_MODEL_LABELS)
            ?.toSet()
            .orEmpty()
        catalogLoaded = savedInstanceState.getBoolean(KEY_CATALOG_LOADED, false)
        rebuildAvatarModelDropdown(availableModelLabels.toList().sorted())
        super.onRestoreInstanceState(savedInstanceState)
    }

    override fun setupVariantDropdowns() {
        voiceFxBinding.inputVoiceFxPreset.bindLabeledOptions(voiceFxOptions)
        avatarBinding.inputAvatarScalePreset.bindLabeledOptions(avatarScaleOptions)
        avatarBinding.inputAvatarModel.bindLabeledOptions(avatarModelOptions)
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

        selectedAvatarModelKey = config.avatarModel.trim()
        rebuildAvatarModelDropdown(availableModelLabels.toList().sorted())
        avatarBinding.inputAvatarScalePreset.setText(
            LabeledOptions.labelFor(
                avatarScaleOptions,
                AvatarScalePreset.fromKey(config.avatarScalePreset).key
            ),
            false
        )
        updateDeleteAvatarButtonState()
    }

    override fun syncVariantConditionalSections() {
        updateVoiceFxOverridesVisibility(readVoiceFxPresetKey())
        selectedAvatarModelKey = readAvatarModelKey()
        updateDeleteAvatarButtonState()
    }

    override fun registerVariantChangeListeners(onChanged: () -> Unit) {
        variantChangeCallback = onChanged
        voiceBinding.inputVoice.doAfterTextChanged { onChanged() }
        voiceFxBinding.inputVoicePitch.doAfterTextChanged { onChanged() }
        voiceFxBinding.inputVoiceFormant.doAfterTextChanged { onChanged() }
        voiceFxBinding.inputVoiceChestCut.doAfterTextChanged { onChanged() }
        voiceFxBinding.inputVoiceFxPreset.setOnItemClickListener { _, _, _, _ ->
            updateVoiceFxOverridesVisibility(readVoiceFxPresetKey())
            onChanged()
        }
        avatarBinding.inputAvatarModel.setOnItemClickListener { _, _, _, _ ->
            selectedAvatarModelKey = readAvatarModelKey()
            updateDeleteAvatarButtonState()
            onChanged()
        }
        avatarBinding.inputAvatarScalePreset.setOnItemClickListener { _, _, _, _ ->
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
            voiceChestCutDb = if (fxOff) "" else voiceFxBinding.inputVoiceChestCut.text?.toString().orEmpty(),
            avatarModel = readAvatarModelKey(),
            avatarScalePreset = readAvatarScalePresetKey()
        )
    }

    private fun bindAvatarActionButtons() {
        avatarBinding.btnImportAvatarModel.setOnClickListener {
            importModelLauncher.launch(arrayOf("*/*"))
        }
        avatarBinding.btnImportPmxFolder.setOnClickListener {
            importPmxFolderLauncher.launch(null as Uri?)
        }
        avatarBinding.btnImportIdleVrma.setOnClickListener {
            importIdleVrmaLauncher.launch(arrayOf("*/*"))
        }
        avatarBinding.btnImportActionVrma.setOnClickListener {
            importActionVrmaLauncher.launch(arrayOf("*/*"))
        }
        avatarBinding.btnDeleteSelectedAvatar.setOnClickListener {
            val target = selectedAvatarModelKey.trim()
            if (target.isEmpty() || target !in availableModelLabels) {
                Toast.makeText(this, R.string.msg_avatar_delete_missing, Toast.LENGTH_SHORT).show()
                updateDeleteAvatarButtonState()
                return@setOnClickListener
            }
            confirmDeleteAvatar(target)
        }
    }

    private fun runAvatarImport(block: () -> Result<String>) {
        lifecycleScope.launch {
            val result = withContext(Dispatchers.IO) { block() }
            result.onSuccess { importedName ->
                Toast.makeText(
                    this@SettingsActivity,
                    getString(R.string.msg_avatar_imported, importedName),
                    Toast.LENGTH_SHORT
                ).show()
                refreshAvatarCatalog(autoSelectIfSingleOrMissing = true)
                AgentRuntimeHub.notifyConfigUpdated(configStore.load())
            }.onFailure { err ->
                val msg = err.message ?: err.javaClass.simpleName
                Toast.makeText(
                    this@SettingsActivity,
                    getString(R.string.msg_avatar_import_failed, msg),
                    Toast.LENGTH_LONG
                ).show()
            }
        }
    }

    private fun confirmDeleteAvatar(label: String) {
        val message = if (label.contains('/')) {
            getString(
                R.string.dialog_delete_avatar_pack_message,
                label,
                AvatarStorageManager.topLevelNameForLabel(label)
            )
        } else {
            getString(R.string.dialog_delete_avatar_message, label)
        }
        MaterialAlertDialogBuilder(this)
            .setTitle(R.string.dialog_delete_avatar_title)
            .setMessage(message)
            .setNegativeButton(R.string.btn_cancel, null)
            .setPositiveButton(R.string.btn_delete_confirm) { _, _ ->
                lifecycleScope.launch {
                    val result = withContext(Dispatchers.IO) {
                        AvatarStorageManager.deleteModelByLabel(applicationContext, label)
                    }
                    result.onSuccess { deleted ->
                        if (deleted) {
                            Toast.makeText(
                                this@SettingsActivity,
                                getString(R.string.msg_avatar_deleted, label),
                                Toast.LENGTH_SHORT
                            ).show()
                            if (selectedAvatarModelKey == label) {
                                selectedAvatarModelKey = ""
                                refreshAvatarCatalog(notifyFormChanged = true)
                            } else {
                                refreshAvatarCatalog()
                            }
                            AgentRuntimeHub.notifyConfigUpdated(configStore.load())
                        } else {
                            Toast.makeText(
                                this@SettingsActivity,
                                R.string.msg_avatar_delete_missing,
                                Toast.LENGTH_SHORT
                            ).show()
                            refreshAvatarCatalog()
                        }
                    }.onFailure { err ->
                        val msg = err.message ?: err.javaClass.simpleName
                        Toast.makeText(
                            this@SettingsActivity,
                            getString(R.string.msg_avatar_delete_failed, msg),
                            Toast.LENGTH_LONG
                        ).show()
                    }
                }
            }
            .show()
    }

    private fun refreshAvatarCatalog(
        autoSelectIfSingleOrMissing: Boolean = false,
        notifyFormChanged: Boolean = false
    ) {
        lifecycleScope.launch {
            val snapshot = withContext(Dispatchers.IO) {
                loadAvatarCatalogSnapshot()
            }
            availableModelLabels = snapshot.modelLabels.toSet()
            catalogLoaded = true

            var selectionChanged = notifyFormChanged
            if (autoSelectIfSingleOrMissing) {
                val currentMissing =
                    selectedAvatarModelKey.isNotEmpty() && selectedAvatarModelKey !in availableModelLabels
                if ((selectedAvatarModelKey.isEmpty() || currentMissing) && snapshot.modelLabels.size == 1) {
                    val onlyModel = snapshot.modelLabels.first()
                    if (selectedAvatarModelKey != onlyModel) {
                        selectedAvatarModelKey = onlyModel
                        selectionChanged = true
                    }
                }
            }

            rebuildAvatarModelDropdown(snapshot.modelLabels)
            updateDeleteAvatarButtonState()
            if (selectionChanged) {
                variantChangeCallback?.invoke()
            }

            val idleLabel = getString(
                if (snapshot.hasIdleVrma) R.string.avatar_status_ready else R.string.avatar_status_missing
            )
            avatarBinding.textAvatarStatusSummary.text = getString(
                R.string.avatar_status_summary,
                snapshot.modelLabels.size,
                idleLabel,
                snapshot.actionClipCount
            )
        }
    }

    private data class AvatarCatalogSnapshot(
        val modelLabels: List<String>,
        val hasIdleVrma: Boolean,
        val actionClipCount: Int
    )

    private fun loadAvatarCatalogSnapshot(): AvatarCatalogSnapshot {
        val rootDir = AvatarStorageManager.avatarRootDir(applicationContext)
        val runtime = AgentRuntimeHub.getOrInitRuntime(applicationContext)
        if (runtime != null) {
            val catalog = runCatching { runtime.listAvatarModels(rootDir.absolutePath) }.getOrNull()
            if (catalog != null && catalog.error.isNullOrBlank()) {
                return AvatarCatalogSnapshot(
                    modelLabels = catalog.models.map { it.label }.sorted(),
                    hasIdleVrma = catalog.hasRequiredIdleVrma,
                    actionClipCount = catalog.actionClips.size
                )
            }
        }
        val candidates = AvatarStorageManager.listLocalModelCandidates(rootDir)
        val animations = AvatarStorageManager.listAnimationFiles(applicationContext)
        val hasIdle = animations.any { it.equals(AvatarStorageManager.IDLE_VRMA_NAME, ignoreCase = true) }
        val actionCount = animations.count { !it.equals(AvatarStorageManager.IDLE_VRMA_NAME, ignoreCase = true) }
        return AvatarCatalogSnapshot(
            modelLabels = candidates,
            hasIdleVrma = hasIdle,
            actionClipCount = actionCount
        )
    }

    private fun rebuildAvatarModelDropdown(modelLabels: List<String>) {
        val options = mutableListOf(LabeledOption("", getString(R.string.avatar_model_auto)))
        for (label in modelLabels) {
            options.add(LabeledOption(label, label))
        }
        if (selectedAvatarModelKey.isNotEmpty() && selectedAvatarModelKey !in modelLabels) {
            val displayLabel = if (catalogLoaded) {
                getString(R.string.avatar_model_missing_suffix, selectedAvatarModelKey)
            } else {
                selectedAvatarModelKey
            }
            options.add(LabeledOption(selectedAvatarModelKey, displayLabel))
        }
        avatarModelOptions = options
        avatarBinding.inputAvatarModel.bindLabeledOptions(avatarModelOptions)
        avatarBinding.inputAvatarModel.setText(
            LabeledOptions.labelFor(avatarModelOptions, selectedAvatarModelKey),
            false
        )
    }

    private fun updateDeleteAvatarButtonState() {
        avatarBinding.btnDeleteSelectedAvatar.isEnabled =
            selectedAvatarModelKey.isNotEmpty() && selectedAvatarModelKey in availableModelLabels
    }

    private fun readVoiceFxPresetKey(): String = LabeledOptions.valueForLabel(
        voiceFxOptions,
        voiceFxBinding.inputVoiceFxPreset.text?.toString().orEmpty(),
        AgentConfig.DEFAULT_VOICE_FX_PRESET
    )

    private fun readAvatarModelKey(): String = LabeledOptions.valueForLabel(
        avatarModelOptions,
        avatarBinding.inputAvatarModel.text?.toString().orEmpty(),
        ""
    )

    private fun readAvatarScalePresetKey(): String = LabeledOptions.valueForLabel(
        avatarScaleOptions,
        avatarBinding.inputAvatarScalePreset.text?.toString().orEmpty(),
        AvatarScalePreset.DEFAULT_KEY
    )

    private fun updateVoiceFxOverridesVisibility(presetKey: String) {
        val normalized = presetKey.trim().lowercase()
        voiceFxBinding.containerVoiceFxOverrides.visibility =
            if (normalized == "off") View.GONE else View.VISIBLE
    }

    private companion object {
        private const val KEY_SELECTED_AVATAR_MODEL = "selected_avatar_model_key"
        private const val KEY_AVAILABLE_MODEL_LABELS = "available_avatar_model_labels"
        private const val KEY_CATALOG_LOADED = "avatar_catalog_loaded"
    }
}
