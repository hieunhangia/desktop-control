package com.gehihi.android.ui

import com.gehihi.android.config.AgentConfig

data class SettingsActionState(
    val canSave: Boolean,
    val canResetToDefaults: Boolean
)

fun computeSettingsActionState(
    savedNormalized: AgentConfig,
    currentCandidate: AgentConfig?
): SettingsActionState {
    if (currentCandidate == null) {
        return SettingsActionState(
            canSave = true,
            canResetToDefaults = true
        )
    }
    val normalized = currentCandidate.normalized()
    return SettingsActionState(
        canSave = normalized != savedNormalized,
        canResetToDefaults = normalized.isDifferentFromDefaults(preserveApiKeys = true)
    )
}
